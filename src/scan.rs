use std::fs::{self, File};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub const EXTS: &[&str] = &[
    "jpg", "jpeg", "jfif", "png", "gif", "webp", "avif", "bmp", "tif", "tiff", "ico", "tga", "qoi",
    "heic", "heif", "hif", "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf",
    "rw2", "raf", "pef", "srw", "3fr", "fff", "iiq", "erf", "kdc", "dcr", "mef", "mos", "mrw",
    "x3f",
];

/// Videos Media Foundation plays; they share the photo list but are never decoded as stills.
pub const VIDEO_EXTS: &[&str] = &["mp4", "m4v", "webm", "mkv", "mov"];

/// HEIF stills decoded by heif-oxide (`hif` is Fujifilm's extension).
pub const HEIF_EXTS: &[&str] = &["heic", "heif", "hif"];
/// Camera RAW formats rawler decodes.
pub const RAW_EXTS: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "rw2", "raf", "pef",
    "srw", "3fr", "fff", "iiq", "erf", "kdc", "dcr", "mef", "mos", "mrw", "x3f",
];
pub const EDITABLE: &[&str] = &["jpg", "jpeg", "jfif", "png", "webp", "bmp", "tif", "tiff"];

pub fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        EXTS.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_editable(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        EDITABLE.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_gif(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"gif"))
}

pub fn is_webp(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"webp"))
}

pub fn is_avif(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.as_encoded_bytes().eq_ignore_ascii_case(b"avif"))
}

pub fn is_heif(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        HEIF_EXTS.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_video(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        VIDEO_EXTS.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

pub fn is_raw(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        RAW_EXTS.iter().any(|allowed| {
            ext.as_encoded_bytes()
                .eq_ignore_ascii_case(allowed.as_bytes())
        })
    })
}

/// Formats the viewer decodes itself (animation, AVIF, HEIF, RAW) instead of passing the path to GPUI's img.
pub fn is_frame_source(path: &Path) -> bool {
    is_gif(path) || is_webp(path) || is_avif(path) || is_heif(path) || is_raw(path)
}

pub fn scan_folder(dir: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let mut subdirs = Vec::new();
    let mut images = Vec::new();

    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            subdirs.push(path);
        } else if file_type.is_file() && (is_image(&path) || is_video(&path)) {
            images.push(path);
        }
    }

    subdirs.sort_by_cached_key(|p| name_key(p));
    images.sort_by_cached_key(|p| name_key(p));
    Ok((subdirs, images))
}

/// Case-insensitive sort key that orders digit runs by value (`12` before `120`): each run is
/// stored as `0`, its length without leading zeros, then the digits. The name itself breaks ties.
fn name_key(path: &Path) -> String {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let mut key = String::with_capacity(name.len() * 2 + 8);
    let mut rest = name.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        key.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let digits = rest[..end].trim_start_matches('0');
        key.push('0');
        // Windows file names hold at most 255 characters, so the length is always a valid char.
        key.push(char::from_u32(digits.len() as u32).unwrap_or(char::MAX));
        key.push_str(digits);
        rest = &rest[end..];
    }
    key.push_str(rest);
    key.push('\0');
    key.push_str(&name);
    key
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Modified,
    Size,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Date modified",
            Self::Size => "Size",
        }
    }
}

/// Sorts photos in place; ties fall back to case-insensitive name.
pub fn sort_images(images: &mut [PathBuf], key: SortKey, descending: bool) {
    match key {
        SortKey::Name => images.sort_by_cached_key(|p| name_key(p)),
        SortKey::Modified => images
            .sort_by_cached_key(|p| (fs::metadata(p).and_then(|m| m.modified()).ok(), name_key(p))),
        SortKey::Size => images
            .sort_by_cached_key(|p| (fs::metadata(p).map(|m| m.len()).unwrap_or(0), name_key(p))),
    }
    if descending {
        images.reverse();
    }
}

pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    if ext.is_empty() {
        let candidate = dir.join(stem);
        if !candidate.exists() {
            return candidate;
        }
    } else {
        let candidate = dir.join(format!("{stem}.{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }

    for suffix in 2.. {
        let name = if ext.is_empty() {
            format!("{stem} ({suffix})")
        } else {
            format!("{stem} ({suffix}).{ext}")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!("an unused numeric suffix always exists")
}

/// Creates a new file named like `unique_path`, retrying if another process takes the name first.
pub fn create_unique(dir: &Path, stem: &str, ext: &str) -> io::Result<(PathBuf, File)> {
    loop {
        let candidate = unique_path(dir, stem, ext);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

pub fn move_files(files: &[PathBuf], dest_dir: &Path) -> Vec<(PathBuf, io::Result<PathBuf>)> {
    let _ = fs::create_dir_all(dest_dir);
    files
        .iter()
        .map(|file| {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let ext = file.extension().unwrap_or_default().to_string_lossy();
            let mut dest = unique_path(dest_dir, &stem, &ext);
            let result = loop {
                match move_no_replace(file, &dest) {
                    Ok(()) => break Ok(dest),
                    Err(error)
                        if error
                            .raw_os_error()
                            .is_some_and(|code| code == 80 || code == 183) =>
                    {
                        dest = unique_path(dest_dir, &stem, &ext);
                    }
                    Err(error) => break Err(error),
                }
            };
            (file.clone(), result)
        })
        .collect()
}

pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let from = from
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let to = to
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    // SAFETY: both UTF-16 buffers are null-terminated and remain alive for the call.
    let moved = unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0)
    };
    if moved == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Sends one file to the Recycle Bin. `path` must not carry the `\\?\` prefix (the shell API rejects it).
pub fn recycle_file(path: &Path) -> io::Result<()> {
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };

    // The shell API needs a double-null-terminated list.
    let from = path
        .as_os_str()
        .encode_wide()
        .chain([0, 0])
        .collect::<Vec<_>>();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16,
        ..Default::default()
    };
    // SAFETY: `from` is double-null-terminated and outlives the call; `op` is fully initialised.
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 {
        Err(io::Error::other(format!("shell error {code}")))
    } else if op.fAnyOperationsAborted != 0 {
        Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"))
    } else {
        Ok(())
    }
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
                "pixora-scan-{label}-{}-{}",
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

    #[test]
    fn scan_filters_and_sorts() {
        let temp = TempDir::new("scan");
        for name in ["b.JPG", "a.png", "notes.txt", ".hidden.jpg"] {
            fs::write(temp.0.join(name), b"test").expect("write test file");
        }
        fs::create_dir(temp.0.join("sub")).expect("create test subdirectory");

        let (subdirs, images) = scan_folder(&temp.0).expect("scan folder");
        assert_eq!(
            images,
            vec![temp.0.join("a.png"), temp.0.join("b.JPG")],
            "image filtering and lowercase sort"
        );
        assert_eq!(subdirs, vec![temp.0.join("sub")]);
    }

    #[test]
    fn videos_are_listed_with_photos() {
        assert!(is_video(Path::new("a.MP4")) && is_video(Path::new("b.webm")));
        assert!(!is_video(Path::new("c.mp3")) && !is_video(Path::new("d.jpg")));

        let temp = TempDir::new("video");
        for name in ["x.mp4", "y.jpg", "z.txt"] {
            fs::write(temp.0.join(name), b"test").expect("write test file");
        }
        let (_, images) = scan_folder(&temp.0).expect("scan folder");
        assert_eq!(images, vec![temp.0.join("x.mp4"), temp.0.join("y.jpg")]);
    }

    #[test]
    fn unique_path_uses_next_numeric_suffix() {
        let temp = TempDir::new("unique");
        fs::write(temp.0.join("x.jpg"), b"existing").expect("write existing file");

        assert_eq!(unique_path(&temp.0, "x", "jpg"), temp.0.join("x (2).jpg"));
    }

    #[test]
    fn move_files_renames_conflicts_without_aborting() {
        let temp = TempDir::new("move");
        let source = temp.0.join("source");
        let dest = temp.0.join("dest");
        fs::create_dir(&source).expect("create source directory");
        fs::create_dir(&dest).expect("create destination directory");
        fs::write(source.join("x.jpg"), b"new x").expect("write x");
        fs::write(source.join("y.jpg"), b"y").expect("write y");
        fs::write(dest.join("x.jpg"), b"old x").expect("write conflicting x");

        let files = vec![source.join("x.jpg"), source.join("y.jpg")];
        let results = move_files(&files, &dest);
        assert!(results[0].1.is_ok(), "first move should succeed");
        assert!(results[1].1.is_ok(), "second move should succeed");
        assert_eq!(results[0].1.as_ref().unwrap(), &dest.join("x (2).jpg"));
        assert_eq!(results[1].1.as_ref().unwrap(), &dest.join("y.jpg"));
        assert_eq!(fs::read(dest.join("x (2).jpg")).unwrap(), b"new x");
        assert_eq!(fs::read(dest.join("x.jpg")).unwrap(), b"old x");
        assert!(!source.join("x.jpg").exists());
        assert!(!source.join("y.jpg").exists());
    }

    #[test]
    fn move_files_reports_missing_source_and_continues() {
        let temp = TempDir::new("missing");
        let source = temp.0.join("source");
        let dest = temp.0.join("dest");
        fs::create_dir(&source).expect("create source directory");
        fs::write(source.join("ok.jpg"), b"ok").expect("write photo");
        let files = vec![source.join("missing.jpg"), source.join("ok.jpg")];

        let results = move_files(&files, &dest);
        assert!(results[0].1.is_err());
        assert!(results[1].1.is_ok());
        assert_eq!(fs::read(dest.join("ok.jpg")).unwrap(), b"ok");
    }

    #[test]
    fn supported_extension_allows_non_utf8_filename() {
        use std::os::windows::ffi::OsStringExt;

        let temp = TempDir::new("non-utf8");
        let name = std::ffi::OsString::from_wide(&[
            0xd800,
            b'x' as u16,
            b'.' as u16,
            b'j' as u16,
            b'p' as u16,
            b'g' as u16,
        ]);
        let path = temp.0.join(name);
        fs::write(&path, b"photo").expect("write non-UTF8 filename");

        assert!(is_image(&path));
        let (_, images) = scan_folder(&temp.0).expect("scan folder");
        assert_eq!(images, vec![path]);
    }

    #[test]
    fn sort_images_orders_by_key() {
        use std::time::{Duration, SystemTime};

        let temp = TempDir::new("sort");
        let mut images = Vec::new();
        for (name, bytes, secs) in [("b.jpg", 3, 100), ("a.jpg", 10, 300), ("c.jpg", 1, 200)] {
            let path = temp.0.join(name);
            fs::write(&path, vec![0u8; bytes]).expect("write photo");
            fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(secs)))
                .expect("set mtime");
            images.push(path);
        }

        let order = |key, descending| {
            let mut sorted = images.clone();
            sort_images(&mut sorted, key, descending);
            sorted
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(order(SortKey::Name, false), ["a.jpg", "b.jpg", "c.jpg"]);
        assert_eq!(order(SortKey::Name, true), ["c.jpg", "b.jpg", "a.jpg"]);
        assert_eq!(order(SortKey::Modified, false), ["b.jpg", "c.jpg", "a.jpg"]);
        assert_eq!(order(SortKey::Size, false), ["c.jpg", "b.jpg", "a.jpg"]);
        assert_eq!(order(SortKey::Size, true), ["a.jpg", "b.jpg", "c.jpg"]);
    }

    #[test]
    fn names_sort_numbers_by_value() {
        let temp = TempDir::new("natural");
        for n in 1..=130 {
            fs::write(temp.0.join(format!("{n}.jpg")), b"photo").expect("write photo");
        }
        let (_, images) = scan_folder(&temp.0).expect("scan folder");
        let names: Vec<_> = images
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            (1..=130).map(|n| format!("{n}.jpg")).collect::<Vec<_>>()
        );

        let mut sorted = images.clone();
        sort_images(&mut sorted, SortKey::Name, true);
        let names: Vec<_> = sorted
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            (1..=130)
                .rev()
                .map(|n| format!("{n}.jpg"))
                .collect::<Vec<_>>()
        );

        let mut mixed = [
            "IMG_10.jpg",
            "img_2.jpg",
            "IMG_1.jpg",
            "a10.jpg",
            "a2.jpg",
            "01.jpg",
            "1.jpg",
            "100000000000000000000000.jpg",
            "99999999999999999999999.jpg",
        ]
        .map(|name| temp.0.join(name));
        sort_images(&mut mixed, SortKey::Name, false);
        let names: Vec<_> = mixed
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "01.jpg",
                "1.jpg",
                "99999999999999999999999.jpg",
                "100000000000000000000000.jpg",
                "a2.jpg",
                "a10.jpg",
                "IMG_1.jpg",
                "img_2.jpg",
                "IMG_10.jpg",
            ]
        );
    }

    #[test]
    fn heif_and_raw_are_images() {
        for name in ["a.HEIC", "b.hif", "c.CR3", "d.nef"] {
            let path = Path::new(name);
            assert!(
                is_image(path) && is_frame_source(path),
                "{name} should be an image the viewer decodes itself"
            );
        }
        assert!(is_heif(Path::new("b.hif")));
        assert!(is_raw(Path::new("c.CR3")));
        assert!(!is_raw(Path::new("a.HEIC")));
        assert!(!is_editable(Path::new("c.CR3")));
        assert!(is_image(Path::new("a.JFIF")) && is_editable(Path::new("a.JFIF")));
    }
}
