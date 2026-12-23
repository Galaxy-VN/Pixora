//! Self-update from GitHub Releases: download the portable exe, check it against the SHA-256 in
//! the release's `update.json`, and swap it in place. Windows lets a running exe be renamed, so the next start
//! already runs the new version. A copy whose folder is not writable stages the download in
//! `updates/` and asks for administrator approval when installing.

use std::cmp::Ordering;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE};

use crate::settings::{Channel, Settings};

const RELEASES: &str = "https://github.com/Galaxy-VN/Pixora/releases";
pub(crate) const CHECK_EVERY: Duration = Duration::from_secs(3600);
pub(crate) const RETRY_EVERY: Duration = Duration::from_secs(15 * 60);
const LOCK_STALE: Duration = Duration::from_secs(15 * 60);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Inno Setup's per-user uninstall entry; the AppId comes from `installer/pixora.iss`.
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{178B20EC-428A-4DCD-8569-5FFDA5BCF364}_is1";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stage {
    Alpha,
    Beta,
    Rc,
}

/// `X.Y.Z` or `X.Y.Z-(alpha|beta|rc).N`, ordered as SemVer 2.0.0 defines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    core: (u64, u64, u64),
    pre: Option<(Stage, u64)>,
}

fn number(text: &str) -> Option<u64> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.').map(number);
        let core = (parts.next()??, parts.next()??, parts.next()??);
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => None,
            Some(pre) => {
                let (stage, n) = pre.split_once('.')?;
                let stage = match stage {
                    "alpha" => Stage::Alpha,
                    "beta" => Stage::Beta,
                    "rc" => Stage::Rc,
                    _ => return None,
                };
                Some((stage, number(n)?))
            }
        };
        Some(Self { core, pre })
    }

    pub fn is_pre(&self) -> bool {
        self.pre.is_some()
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml version is SemVer")
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => a.cmp(b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Tag without the leading `v`.
    pub version: String,
    url: String,
    pub size: u64,
    sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// A newer exe is already in place; the next start runs it.
    Ready(String),
    /// A verified download waits in `updates/`; installing it needs administrator approval.
    NeedsAdmin(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    Available(Release),
    UpToDate,
    Throttled(Duration),
}

fn asset_name(version: &str) -> String {
    format!("Pixora-{version}-portable-x64.exe")
}

/// `update.json`, published with every release; `installer/build.ps1` writes it.
#[derive(Deserialize)]
struct Manifest {
    version: String,
    size: u64,
    sha256: String,
}

/// The release `json` describes, when it is newer than `current` and allowed on `channel`.
fn parse_manifest(json: &[u8], current: &Version, channel: Channel) -> Result<Option<Release>> {
    let manifest: Manifest =
        serde_json::from_slice(json).map_err(|error| anyhow!("invalid update.json: {error}"))?;
    let hex = manifest.sha256.len() == 64 && manifest.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    let version = Version::parse(&manifest.version)
        .filter(|_| hex && !manifest.version.starts_with('v'))
        .ok_or_else(|| anyhow!("invalid update.json"))?;
    if version <= *current || (channel == Channel::Stable && version.is_pre()) {
        return Ok(None);
    }
    let name = manifest.version;
    Ok(Some(Release {
        url: format!("{RELEASES}/download/v{name}/{}", asset_name(&name)),
        size: manifest.size,
        sha256: manifest.sha256.to_ascii_lowercase(),
        version: name,
    }))
}

/// The highest version tag in GitHub's `releases.atom`, which lists pre-releases too.
fn newest_tag(feed: &str) -> Option<(Version, &str)> {
    feed.split("/releases/tag/")
        .skip(1)
        .filter_map(|piece| {
            let tag = piece.split('"').next()?;
            Some((Version::parse(tag)?, tag))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

fn curl() -> Command {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    // shortcut: System32 curl.exe ignores the Windows proxy setting; move to WinHTTP if users behind a proxy report failed updates.
    Command::new(PathBuf::from(root).join("System32").join("curl.exe"))
}

/// curl's own `(22) The requested URL returned error: 404` line, or its exit code when silent.
fn curl_error(code: Option<i32>, stderr: &str) -> anyhow::Error {
    let text = stderr.trim();
    let text = text.strip_prefix("curl: ").unwrap_or(text);
    if text.is_empty() {
        anyhow!("curl exit {}", code.unwrap_or(-1))
    } else {
        anyhow!("{text}")
    }
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let output = curl()
        .args([
            "-fsSL",
            "--max-time",
            "60",
            "--connect-timeout",
            "15",
            "-H",
            "User-Agent: Pixora",
        ])
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !output.status.success() {
        return Err(curl_error(
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
        ));
    }
    Ok(output.stdout)
}

fn check_in(
    dir: &Path,
    settings: &Settings,
    current: &Version,
    throttle: bool,
    fetcher: impl Fn(&str) -> Result<Vec<u8>>,
) -> Result<CheckOutcome> {
    let stamp = dir.join("last-check");
    if throttle && let Some(age) = age(&stamp).filter(|age| *age < CHECK_EVERY) {
        return Ok(CheckOutcome::Throttled(CHECK_EVERY.saturating_sub(age)));
    }
    let release = match settings.update_channel {
        Channel::Stable => {
            let json = fetcher(&format!("{RELEASES}/latest/download/update.json"))?;
            parse_manifest(&json, current, Channel::Stable)?
        }
        Channel::PreRelease => {
            let feed = String::from_utf8(fetcher(&format!("{RELEASES}.atom"))?)?;
            let (version, tag) = newest_tag(&feed)
                .ok_or_else(|| anyhow!("no version found in the GitHub release feed"))?;
            if version > *current {
                let json = fetcher(&format!("{RELEASES}/download/{tag}/update.json"))?;
                parse_manifest(&json, current, Channel::PreRelease)?
            } else {
                None
            }
        }
    };
    fs::create_dir_all(dir)?;
    fs::write(&stamp, b"")?;
    Ok(release.map_or(CheckOutcome::UpToDate, CheckOutcome::Available))
}

/// Checks GitHub Releases without downloading; `throttle` skips a recent successful check.
pub fn check(settings: &Settings, throttle: bool) -> Result<CheckOutcome> {
    check_in(
        &updates_dir(),
        settings,
        &Version::current(),
        throttle,
        fetch,
    )
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn updates_dir() -> PathBuf {
    crate::marks::store_path().with_file_name("updates")
}

/// `exe` with `suffix` appended to the full file name (`pixora.exe` -> `pixora.exe.new`).
fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

fn age(path: &Path) -> Option<Duration> {
    fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

/// Puts the verified `new` in place of `exe`, keeping the old one as `<exe>.old`.
fn swap_in(new: &Path, exe: &Path) -> io::Result<()> {
    let old = with_suffix(exe, ".old");
    // An older Pixora can still be running from `.old`; it cannot be deleted, so step aside.
    if fs::remove_file(&old).is_err() && old.exists() {
        let spare = (1..100)
            .map(|n| with_suffix(exe, &format!(".old{n}")))
            .find(|path| !path.exists())
            .ok_or_else(|| io::Error::other("no free .old name"))?;
        fs::rename(&old, spare)?;
    }
    fs::rename(exe, &old)?;
    if let Err(error) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(error);
    }
    Ok(())
}

/// The version in `updates/ready` when it is newer than this build.
fn ready_version() -> Option<String> {
    let text = fs::read_to_string(updates_dir().join("ready")).ok()?;
    let text = text.trim();
    (Version::parse(text)? > Version::current()).then(|| text.to_string())
}

/// A verified download staged in `updates/` waiting for administrator approval.
pub struct Pending {
    pub version: String,
    sha256: String,
    file: PathBuf,
}

fn parse_pending(text: &str, dir: &Path, current: &Version, channel: Channel) -> Option<Pending> {
    let mut lines = text.lines();
    let version_text = lines.next()?.trim();
    let sha256 = lines.next()?;
    let version = Version::parse(version_text)?;
    if version <= *current || (channel == Channel::Stable && version.is_pre()) {
        return None;
    }
    if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let file = dir.join(asset_name(version_text));
    if !file.is_file() {
        return None;
    }
    Some(Pending {
        version: version_text.to_string(),
        sha256: sha256.to_string(),
        file,
    })
}

pub fn pending(channel: Channel) -> Option<Pending> {
    let dir = updates_dir();
    let text = fs::read_to_string(dir.join("pending")).ok()?;
    parse_pending(&text, &dir, &Version::current(), channel)
}

/// An update already swapped in, or optionally a downloaded elevated update.
pub fn installed_status(channel: Channel, include_pending: bool) -> Option<Status> {
    if let Some(version) = ready_version() {
        return Some(Status::Ready(version));
    }
    if include_pending {
        pending(channel).map(|p| Status::NeedsAdmin(p.version))
    } else {
        None
    }
}

/// Startup housekeeping, run on a background thread.
pub fn clean_up() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let prefix = format!(
        "{}.old",
        exe.file_name().unwrap_or_default().to_string_lossy()
    );
    let mut updated = false;
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let leftover = name
            .strip_prefix(&prefix)
            .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()));
        if leftover && fs::remove_file(entry.path()).is_ok() {
            updated = true;
        }
    }

    let updates = updates_dir();
    if !age(&updates.join("lock")).is_some_and(|age| age < LOCK_STALE) {
        let _ = fs::remove_file(with_suffix(&exe, ".new"));
    }
    let ready = updates.join("ready");
    let stale = fs::read_to_string(&ready)
        .ok()
        .and_then(|text| Version::parse(&text))
        .is_some_and(|version| version <= Version::current());
    if stale {
        let _ = fs::remove_file(ready);
    }
    if let Ok(text) = fs::read_to_string(updates.join("pending"))
        && let Some(first_line) = text.lines().next()
        && Version::parse(first_line).is_some_and(|version| version <= Version::current())
    {
        let _ = fs::remove_file(updates.join(asset_name(first_line.trim())));
        let _ = fs::remove_file(updates.join("pending"));
    }

    if updated {
        if let Err(error) = fix_display_version(
            RegKey::predef(HKEY_CURRENT_USER),
            &exe,
            env!("CARGO_PKG_VERSION"),
        ) {
            eprintln!("update: could not refresh the installed version: {error}");
        }
        if crate::register::registered_here(false)
            && let Err(error) = crate::register::register(false)
        {
            eprintln!("update: could not refresh file associations: {error:#}");
        }
    }
}

/// Settings > Apps shows the installer's `DisplayVersion`; keep it current after an update.
fn fix_display_version(hive: RegKey, exe: &Path, version: &str) -> io::Result<()> {
    let key = hive.open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | KEY_WRITE)?;
    let location: String = key.get_value("InstallLocation")?;
    let folder = exe.parent().unwrap_or(exe).to_string_lossy();
    if location
        .trim_end_matches('\\')
        .eq_ignore_ascii_case(&folder)
    {
        key.set_value("DisplayVersion", &version)?;
    }
    Ok(())
}

fn install_at(exe: &Path, staged: &Path, sha256: &str) -> Result<()> {
    let bytes = fs::read(staged)?;
    if sha256_hex(&bytes) != sha256 {
        return Err(anyhow!("download does not match GitHub's SHA-256"));
    }
    let new = with_suffix(exe, ".new");
    fs::write(&new, &bytes)?;
    if let Err(error) = swap_in(&new, exe) {
        let _ = fs::remove_file(&new);
        return Err(error.into());
    }
    Ok(())
}

/// Runs elevated, from `--install-update`: swaps in the staged download, then refreshes the
/// all-users uninstall entry and file associations.
pub fn install(staged: &Path, sha256: &str, version: &str) -> Result<()> {
    let exe = std::env::current_exe()?;
    install_at(&exe, staged, sha256)?;
    if let Err(error) = fix_display_version(RegKey::predef(HKEY_LOCAL_MACHINE), &exe, version) {
        eprintln!("update: could not refresh the installed version: {error}");
    }
    if crate::register::registered_here(true)
        && let Err(error) = Command::new(&exe)
            .args(["--register", "--system"])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
    {
        eprintln!("update: could not refresh file associations: {error}");
    }
    Ok(())
}

/// Asks for UAC and waits for `--install-update` to finish.
pub fn install_elevated() -> io::Result<()> {
    let channel = crate::settings::load().update_channel;
    let pending = pending(channel)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no downloaded update"))?;
    let exe = std::env::current_exe()?;
    let params = format!(
        "--install-update \"{}\" {} {}",
        pending.file.display(),
        pending.sha256,
        pending.version
    );
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let parameters = wide(&params);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: parameters.as_ptr(),
        nShow: 0, // SW_HIDE
        ..Default::default()
    };
    // SAFETY: the wide strings outlive the call, `info` is a valid SHELLEXECUTEINFOW, and
    // ShellExecuteExW returns a process handle in `hProcess` that is closed below.
    unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        WaitForSingleObject(info.hProcess, u32::MAX);
        let mut code: u32 = 0;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        if code == 0 {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "the installer exited with code {code}"
            )))
        }
    }
}

/// True when the user declined the UAC prompt.
pub fn declined(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_CANCELLED as i32)
}

/// Launches `--apply-update` for the close path; returns its pid for foreground rights.
pub fn install_on_exit() -> io::Result<u32> {
    let child = Command::new(std::env::current_exe()?)
        .arg("--apply-update")
        .spawn()?;
    Ok(child.id())
}

/// Removes the download lock when the holder finishes or fails.
struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// `None` when another process holds a fresh lock; a stale one is taken over.
fn lock(path: &Path) -> io::Result<Option<Lock>> {
    for _ in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(_) => return Ok(Some(Lock(path.to_path_buf()))),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if age(path).is_some_and(|age| age < LOCK_STALE) {
                    return Ok(None);
                }
                let _ = fs::remove_file(path);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

fn download_file(url: &str, out: &Path, total: u64, progress: &AtomicU64) -> Result<()> {
    let _ = fs::remove_file(out);
    progress.store(0, AtomicOrdering::Relaxed);
    let mut child = curl()
        .args([
            "-fsSL",
            "--max-time",
            "900",
            "--connect-timeout",
            "15",
            "-H",
            "User-Agent: Pixora",
            "-o",
        ])
        .arg(out)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow!("curl stderr unavailable"))?;
    let stderr_reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if let Ok(meta) = fs::metadata(out) {
            progress.store(meta.len().min(total), AtomicOrdering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let _ = fs::remove_file(out);
        return Err(curl_error(status.code(), &stderr));
    }
    if total > 0 {
        progress.store(total, AtomicOrdering::Relaxed);
    }
    Ok(())
}

fn download(release: &Release, new: &Path, progress: &AtomicU64) -> Result<()> {
    download_file(&release.url, new, release.size, progress)?;
    let bytes = fs::read(new)?;
    if bytes.len() as u64 != release.size || sha256_hex(&bytes) != release.sha256 {
        return Err(anyhow!("download does not match GitHub's SHA-256"));
    }
    Ok(())
}

/// Downloads and stages/installs a newer release; `Ok(None)` means another process holds the lock.
pub fn download_install(
    release: &Release,
    channel: Channel,
    progress: &AtomicU64,
) -> Result<Option<Status>> {
    let dir = updates_dir();
    fs::create_dir_all(&dir)?;
    progress.store(0, AtomicOrdering::Relaxed);
    let exe = std::env::current_exe()?;
    let probe = exe.with_file_name(".pixora-update-probe");
    let writable = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe)
        .is_ok();
    let _ = fs::remove_file(&probe);
    if !writable {
        let staged = pending(channel);
        if staged
            .as_ref()
            .is_some_and(|p| p.version == release.version)
        {
            return Ok(Some(Status::NeedsAdmin(release.version.clone())));
        }
        let Some(_lock) = lock(&dir.join("lock"))? else {
            return Ok(None);
        };
        let new = dir.join(asset_name(&release.version));
        if let Err(error) = download(release, &new, progress) {
            let _ = fs::remove_file(&new);
            return Err(error);
        }
        fs::write(
            dir.join("pending"),
            format!("{}\n{}\n", release.version, release.sha256),
        )?;
        if let Some(old) = staged.as_ref().filter(|p| p.version != release.version) {
            let _ = fs::remove_file(&old.file);
        }
        return Ok(Some(Status::NeedsAdmin(release.version.clone())));
    }

    let Some(_lock) = lock(&dir.join("lock"))? else {
        return Ok(None);
    };
    let new = with_suffix(&exe, ".new");
    let installed = download(release, &new, progress).and_then(|()| Ok(swap_in(&new, &exe)?));
    if installed.is_err() {
        let _ = fs::remove_file(&new);
    }
    installed?;
    let _ = fs::write(dir.join("ready"), &release.version);
    Ok(Some(Status::Ready(release.version.clone())))
}

/// Starts the exe at its own path, which now holds the new version.
pub fn restart(args: &[String]) -> io::Result<()> {
    Command::new(std::env::current_exe()?)
        .args(args)
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-update-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).expect("valid version")
    }

    fn manifest(version: &str) -> String {
        format!(
            r#"{{"version":"{version}","size":10,"sha256":"{}"}}"#,
            "A".repeat(64)
        )
    }

    fn feed(tags: &[&str]) -> String {
        tags.iter()
            .map(|tag| format!(r#"<link rel="alternate" href="{RELEASES}/tag/{tag}"/>"#))
            .collect()
    }

    #[test]
    fn versions_order_as_semver() {
        let order = [
            "0.9.0-alpha.1",
            "0.9.0-alpha.2",
            "0.9.0-beta.1",
            "0.9.0-rc.1",
            "0.9.0",
            "0.10.0",
        ];
        for pair in order.windows(2) {
            assert!(
                version(pair[0]) < version(pair[1]),
                "{} < {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(version("v0.8.0"), version("0.8.0"));
    }

    #[test]
    fn only_exact_semver_forms_parse() {
        for bad in [
            "v0.8.0-pre.1",
            "0.8",
            "0.8.0-beta",
            "0.8.0+x",
            "0.8.0.1",
            "+1.2.3",
            "",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?} must not parse");
        }
    }

    #[test]
    fn channel_decides_whether_prereleases_count() {
        let json = manifest("0.9.0-beta.1");
        let current = version("0.8.0");
        let stable = parse_manifest(json.as_bytes(), &current, Channel::Stable).expect("valid");
        assert_eq!(stable, None);
        let pre = parse_manifest(json.as_bytes(), &current, Channel::PreRelease).expect("valid");
        assert_eq!(pre.map(|r| r.version).as_deref(), Some("0.9.0-beta.1"));
    }

    #[test]
    fn old_versions_are_skipped_and_unverifiable_ones_rejected() {
        let current = version("0.9.0");
        for old in ["0.9.0", "0.8.0"] {
            let release = parse_manifest(manifest(old).as_bytes(), &current, Channel::PreRelease)
                .expect("valid");
            assert_eq!(release, None, "{old}");
        }
        let good = manifest("0.9.1");
        for bad in [
            good.replace(&"A".repeat(64), &"A".repeat(63)),
            good.replace(&"A".repeat(64), &"g".repeat(64)),
            manifest("v0.9.1"),
            good.replace("sha256", "sha1"),
            "Not Found".to_owned(),
        ] {
            let result = parse_manifest(bad.as_bytes(), &current, Channel::Stable);
            assert!(result.is_err(), "{bad}");
        }
    }

    #[test]
    fn manifest_fields_become_the_release() {
        let json = manifest("0.9.0");
        let release = parse_manifest(json.as_bytes(), &version("0.8.0"), Channel::Stable)
            .expect("valid")
            .expect("newer release");
        assert_eq!(release.version, "0.9.0");
        assert_eq!(
            release.url,
            "https://github.com/Galaxy-VN/Pixora/releases/download/v0.9.0/Pixora-0.9.0-portable-x64.exe"
        );
        assert_eq!(release.size, 10);
        assert_eq!(release.sha256, "a".repeat(64));
    }

    #[test]
    fn newest_tag_reads_the_feed() {
        let notes = format!("&lt;a href=&quot;{RELEASES}/tag/v9.0.0&quot;&gt;");
        let feed = feed(&["v0.9.0-rc.1", "v0.10.0", "v0.9.0", "nightly"]) + &notes;
        assert_eq!(newest_tag(&feed), Some((version("0.10.0"), "v0.10.0")));
        assert_eq!(newest_tag("<feed></feed>"), None);
    }

    #[test]
    fn prerelease_check_reads_feed_then_manifest() {
        let temp = TempDir::new("check-pre");
        let settings = Settings {
            update_channel: Channel::PreRelease,
            ..Settings::default()
        };
        let check = |current: &str| {
            let urls = std::cell::RefCell::new(Vec::new());
            let outcome = check_in(&temp.0, &settings, &version(current), false, |url| {
                urls.borrow_mut().push(url.to_owned());
                Ok(if url.ends_with(".atom") {
                    feed(&["v0.9.0", "v0.10.0-beta.1"]).into_bytes()
                } else {
                    manifest("0.10.0-beta.1").into_bytes()
                })
            })
            .expect("check");
            (outcome, urls.into_inner())
        };

        let (outcome, urls) = check("0.9.0");
        let CheckOutcome::Available(release) = outcome else {
            panic!("expected an available update");
        };
        assert_eq!(release.version, "0.10.0-beta.1");
        assert_eq!(
            urls,
            [
                format!("{RELEASES}.atom"),
                format!("{RELEASES}/download/v0.10.0-beta.1/update.json"),
            ]
        );

        let (outcome, urls) = check("0.10.0-beta.1");
        assert_eq!(outcome, CheckOutcome::UpToDate);
        assert_eq!(urls, [format!("{RELEASES}.atom")]);
    }

    #[test]
    fn curl_error_keeps_only_the_reason() {
        let stderr = "curl: (22) The requested URL returned error: 403\r\n";
        assert_eq!(
            curl_error(Some(22), stderr).to_string(),
            "(22) The requested URL returned error: 403"
        );
        assert_eq!(curl_error(Some(7), "").to_string(), "curl exit 7");
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn swap_keeps_old_exe_beside_new_one() {
        let temp = TempDir::new("swap");
        let exe = temp.0.join("pixora.exe");
        let new = with_suffix(&exe, ".new");
        fs::write(&exe, b"old").expect("write exe");
        fs::write(&new, b"new").expect("write new");

        swap_in(&new, &exe).expect("swap");
        assert_eq!(fs::read(&exe).expect("read exe"), b"new");
        assert_eq!(
            fs::read(with_suffix(&exe, ".old")).expect("read old"),
            b"old"
        );
        assert!(!new.exists());

        // A second update replaces the previous `.old`.
        fs::write(&new, b"newer").expect("write newer");
        swap_in(&new, &exe).expect("second swap");
        assert_eq!(fs::read(&exe).expect("read exe"), b"newer");
        assert_eq!(
            fs::read(with_suffix(&exe, ".old")).expect("read old"),
            b"new"
        );
    }

    #[test]
    fn failed_swap_restores_the_exe() {
        let temp = TempDir::new("restore");
        let exe = temp.0.join("pixora.exe");
        fs::write(&exe, b"old").expect("write exe");

        assert!(swap_in(&with_suffix(&exe, ".new"), &exe).is_err());
        assert_eq!(fs::read(&exe).expect("read exe"), b"old");
    }

    #[test]
    fn parse_pending_requires_newer_matching_download() {
        let temp = TempDir::new("pending");
        let file = temp.0.join("Pixora-0.9.1-portable-x64.exe");
        fs::write(&file, b"new").expect("write staged");
        let hash = "a".repeat(64);
        let current = version("0.9.0");
        let stable = parse_pending(
            &format!("0.9.1\n{hash}\n"),
            &temp.0,
            &current,
            Channel::Stable,
        )
        .expect("valid pending");
        assert_eq!(stable.version, "0.9.1");
        assert_eq!(stable.file, file);
        assert!(
            parse_pending(
                &format!("0.9.0\n{hash}\n"),
                &temp.0,
                &current,
                Channel::Stable
            )
            .is_none()
        );

        let pre = temp.0.join("Pixora-0.9.1-beta.1-portable-x64.exe");
        fs::write(&pre, b"pre").expect("write prerelease");
        let text = format!("0.9.1-beta.1\n{hash}\n");
        assert!(parse_pending(&text, &temp.0, &current, Channel::Stable).is_none());
        assert_eq!(
            parse_pending(&text, &temp.0, &current, Channel::PreRelease).map(|p| p.version),
            Some("0.9.1-beta.1".to_owned())
        );

        assert!(
            parse_pending(
                &format!("0.9.2\n{hash}\n"),
                &temp.0,
                &current,
                Channel::Stable
            )
            .is_none()
        );
        assert!(
            parse_pending(
                &format!("0.9.1\n{}\n", "a".repeat(63)),
                &temp.0,
                &current,
                Channel::Stable
            )
            .is_none()
        );
    }

    #[test]
    fn install_at_checks_hash_then_swaps() {
        let temp = TempDir::new("install-at");
        let exe = temp.0.join("pixora.exe");
        let staged = temp.0.join("staged.exe");
        fs::write(&exe, b"old").expect("write exe");
        fs::write(&staged, b"new").expect("write staged");

        let error = install_at(&exe, &staged, &"0".repeat(64)).expect_err("wrong hash");
        assert!(error.to_string().contains("does not match"));
        assert_eq!(fs::read(&exe).expect("read exe"), b"old");
        assert!(!with_suffix(&exe, ".new").exists());

        install_at(&exe, &staged, &sha256_hex(b"new")).expect("install");
        assert_eq!(fs::read(&exe).expect("read exe"), b"new");
        assert_eq!(
            fs::read(with_suffix(&exe, ".old")).expect("read old"),
            b"old"
        );
    }

    #[test]
    fn failed_check_does_not_write_throttle_stamp() {
        let temp = TempDir::new("check-fail");
        // Not the default, which follows the build's own version.
        let settings = Settings {
            update_channel: Channel::Stable,
            ..Settings::default()
        };
        let current = version("0.9.0");
        let result = check_in(&temp.0, &settings, &current, true, |_| {
            Err(anyhow!("offline"))
        });
        assert!(result.is_err());
        assert!(!temp.0.join("last-check").exists());

        let outcome = check_in(&temp.0, &settings, &current, true, |_| {
            Ok(manifest("0.9.1").into_bytes())
        })
        .expect("retry after failed check");
        let CheckOutcome::Available(release) = outcome else {
            panic!("expected an available update");
        };
        assert_eq!(release.version, "0.9.1");
    }

    #[test]
    fn successful_check_stamps_and_throttles() {
        let temp = TempDir::new("check-throttle");
        let settings = Settings {
            update_channel: Channel::Stable,
            ..Settings::default()
        };
        let current = version("0.9.0");
        let up_to_date = manifest("0.9.0");
        let outcome = check_in(&temp.0, &settings, &current, true, |url| {
            assert_eq!(url, format!("{RELEASES}/latest/download/update.json"));
            Ok(up_to_date.clone().into_bytes())
        })
        .expect("first check");
        assert_eq!(outcome, CheckOutcome::UpToDate);
        assert!(temp.0.join("last-check").exists());

        let throttled = check_in(&temp.0, &settings, &current, true, |_| {
            panic!("throttled check must not fetch")
        })
        .expect("throttled");
        let CheckOutcome::Throttled(remaining) = throttled else {
            panic!("expected throttle");
        };
        assert!(remaining > Duration::ZERO && remaining <= CHECK_EVERY);

        let manual = check_in(&temp.0, &settings, &current, false, |_| {
            Ok(up_to_date.clone().into_bytes())
        })
        .expect("manual check bypasses throttle");
        assert_eq!(manual, CheckOutcome::UpToDate);
    }
}
