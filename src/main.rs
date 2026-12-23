#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod albums;
mod app;
mod catalog;
mod conversion;
mod edit;
mod editor;
mod gallery;
mod info;
mod marks;
mod metadata;
mod motion;
mod raw;
#[cfg(windows)]
mod register;
mod scan;
mod settings;
mod shell_queue;
mod sidebar;
mod thumbs;
mod trim;
mod update;
mod video;
mod video_viewer;
mod viewer;
mod wallpaper;

use app::PixoraApp;
use std::path::{Path, PathBuf};

use gpui_kit::assets::AllAssets;
use gpui_kit::{
    AppContext, Bounds, KeyBinding, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, px, size,
};

gpui_kit::actions!(
    pixora,
    [
        Next,
        Prev,
        NextFile,
        PrevFile,
        Back,
        Edit,
        ToggleFullscreen,
        ZoomIn,
        ZoomOut,
        ZoomFit,
        ToggleInfo,
        Pick,
        Reject,
        Unflag,
        Rate0,
        Rate1,
        Rate2,
        Rate3,
        Rate4,
        Rate5,
        Refresh,
        MoveToRecycleBin,
        TogglePlayback,
        NextFrame,
        PrevFrame,
        SelectAll,
        ClearSelection,
        ToggleMute,
        VolumeUp,
        VolumeDown,
        SetTrimStart,
        SetTrimEnd,
    ]
);

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    // `--system` targets all users (HKLM); the installer passes it for an all-users install.
    let system = args.iter().any(|arg| arg == "--system");
    if let Some(i) = args.iter().position(|arg| arg == "--install-update") {
        match args.get(i + 1..=i + 3) {
            Some([staged, sha256, version]) => {
                let staged = Path::new(staged);
                let sha256 = sha256.to_string_lossy();
                let version = version.to_string_lossy();
                if let Err(error) = update::install(staged, &sha256, &version) {
                    eprintln!("Could not install the update: {error:#}");
                    std::process::exit(1);
                }
                std::process::exit(0);
            }
            _ => usage_error("Usage: pixora --install-update <file> <sha256> <version>"),
        }
    }
    if args.iter().any(|arg| arg == "--apply-update") {
        match update::install_elevated() {
            Ok(()) => std::process::exit(0),
            Err(error) if update::declined(&error) => std::process::exit(0),
            Err(error) => {
                eprintln!("Could not update Pixora: {error}");
                std::process::exit(1);
            }
        }
    }
    if let Some(i) = args.iter().position(|arg| arg == "--convert") {
        let target = args
            .get(i + 1)
            .and_then(|t| conversion::Target::from_ext(&t.to_string_lossy()));
        match (target, args.get(i + 2).map(PathBuf::from)) {
            (Some(target), Some(file)) => run_shell_command(
                &format!("convert-{}", target.ext()),
                "convert",
                file,
                move |path| conversion::convert(path, target, 100),
            ),
            _ => usage_error("Usage: pixora --convert png|jpg|webp|gif|ico|pdf <file>"),
        }
    }
    if let Some(i) = args.iter().position(|arg| arg == "--strip-metadata") {
        match args.get(i + 1).map(PathBuf::from) {
            Some(file) => run_shell_command(
                "strip-metadata",
                "remove metadata from",
                file,
                metadata::strip_metadata,
            ),
            None => usage_error("Usage: pixora --strip-metadata <file>"),
        }
    }
    if args.iter().any(|arg| arg == "--register") {
        attach_console();
        if let Err(error) = register::register(system) {
            eprintln!("Could not register Pixora: {error}");
            std::process::exit(1);
        }
        println!("Pixora registered. Choose it in Settings > Apps > Default apps > Pixora.");
        return;
    }
    if args.iter().any(|arg| arg == "--unregister") {
        attach_console();
        if let Err(error) = register::unregister(system) {
            eprintln!("Could not unregister Pixora: {error}");
            std::process::exit(1);
        }
        println!("Pixora unregistered.");
        return;
    }

    let start = args
        .iter()
        .skip(1)
        .find(|arg| !arg.to_string_lossy().starts_with("--"))
        .map(PathBuf::from);

    gpui_kit::application().with_assets(AllAssets).run(|cx| {
        gpui_kit::init(cx);
        // Windows "Animation effects" off (Settings → Accessibility → Visual effects) turns Pixora's motion off too.
        cx.set_reduce_motion(!client_area_animation());
        // The window is Acrylic-blurred; the Root surface must not paint over it.
        // shortcut: a light/dark system theme switch reloads the opaque theme colour, restart restores it.
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.colors.background = gpui_kit::transparent_black();
        });
        cx.bind_keys([
            KeyBinding::new("right", Next, Some("Viewer && !Input")),
            KeyBinding::new("left", Prev, Some("Viewer && !Input")),
            KeyBinding::new("ctrl-right", NextFile, Some("Viewer && !Input")),
            KeyBinding::new("ctrl-left", PrevFile, Some("Viewer && !Input")),
            KeyBinding::new("pagedown", NextFile, Some("Viewer && !Input")),
            KeyBinding::new("pageup", PrevFile, Some("Viewer && !Input")),
            KeyBinding::new("escape", Back, Some("Viewer && !Input")),
            KeyBinding::new("escape", Back, Some("Editor")),
            KeyBinding::new("e", Edit, Some("Viewer && !Input")),
            KeyBinding::new("f11", ToggleFullscreen, Some("Viewer && !Input")),
            KeyBinding::new("=", ZoomIn, Some("Viewer && !Input")),
            KeyBinding::new("+", ZoomIn, Some("Viewer && !Input")),
            KeyBinding::new("-", ZoomOut, Some("Viewer && !Input")),
            KeyBinding::new("0", ZoomFit, Some("Viewer && !Input")),
            KeyBinding::new("i", ToggleInfo, Some("Viewer && !Input")),
            KeyBinding::new("p", Pick, Some("Viewer && !Input")),
            KeyBinding::new("x", Reject, Some("Viewer && !Input")),
            KeyBinding::new("u", Unflag, Some("Viewer && !Input")),
            KeyBinding::new("1", Rate1, Some("Viewer && !Input")),
            KeyBinding::new("2", Rate2, Some("Viewer && !Input")),
            KeyBinding::new("3", Rate3, Some("Viewer && !Input")),
            KeyBinding::new("4", Rate4, Some("Viewer && !Input")),
            KeyBinding::new("5", Rate5, Some("Viewer && !Input")),
            KeyBinding::new("`", Rate0, Some("Viewer && !Input")),
            KeyBinding::new("f5", Refresh, Some("Gallery")),
            KeyBinding::new("ctrl-a", SelectAll, Some("Gallery")),
            KeyBinding::new("escape", ClearSelection, Some("Gallery")),
            KeyBinding::new("p", Pick, Some("Gallery")),
            KeyBinding::new("x", Reject, Some("Gallery")),
            KeyBinding::new("u", Unflag, Some("Gallery")),
            KeyBinding::new("1", Rate1, Some("Gallery")),
            KeyBinding::new("2", Rate2, Some("Gallery")),
            KeyBinding::new("3", Rate3, Some("Gallery")),
            KeyBinding::new("4", Rate4, Some("Gallery")),
            KeyBinding::new("5", Rate5, Some("Gallery")),
            KeyBinding::new("`", Rate0, Some("Gallery")),
            KeyBinding::new("delete", MoveToRecycleBin, Some("Gallery")),
            KeyBinding::new("f5", Refresh, Some("Viewer && !Input")),
            KeyBinding::new("delete", MoveToRecycleBin, Some("Viewer && !Input")),
            KeyBinding::new("space", TogglePlayback, Some("Viewer && !Input")),
            KeyBinding::new(".", NextFrame, Some("Viewer && !Input")),
            KeyBinding::new(",", PrevFrame, Some("Viewer && !Input")),
            KeyBinding::new("m", ToggleMute, Some("Viewer && !Input")),
            KeyBinding::new("up", VolumeUp, Some("Viewer && !Input")),
            KeyBinding::new("down", VolumeDown, Some("Viewer && !Input")),
            KeyBinding::new("[", SetTrimStart, Some("Viewer && !Input")),
            KeyBinding::new("]", SetTrimEnd, Some("Viewer && !Input")),
        ]);

        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Pixora".into()),
                appears_transparent: false,
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1200.0), px(740.0)),
                cx,
            ))),
            window_background: WindowBackgroundAppearance::Blurred,
            // An unfocused window would otherwise drop to 30 fps and stutter a playing video.
            inactive_frame_interval: None,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| PixoraApp::new(start, window, cx))
        })
        .expect("failed to open Pixora window");
    });
}

#[cfg(windows)]
fn attach_console() {
    // SAFETY: AttachConsole only attaches this process to its parent's console.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

/// shortcut: read once at startup; changing the Windows setting applies after a restart.
fn client_area_animation() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL through the pointer.
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
    };
    ok == 0 || enabled != 0 // a failed query keeps animations on
}

/// Explorer menu commands run without a window. Explorer starts one process per selected file;
/// they share a queue so one process does the work and shows at most one dialog, for failures only.
fn run_shell_command(
    command: &str,
    verb: &str,
    file: PathBuf,
    work: impl Fn(&Path) -> anyhow::Result<PathBuf>,
) -> ! {
    let dir = marks::store_path()
        .parent()
        .map_or_else(std::env::temp_dir, Path::to_path_buf);
    let queue = shell_queue::Queue::new(&dir, command);
    let mut total = 0usize;
    let mut failures: Vec<(String, String)> = Vec::new();
    let mut queue_error = None;
    let mut run = |path: &Path| {
        total += 1;
        if let Err(error) = work(path) {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            failures.push((name, format!("{error:#}")));
        }
    };
    match std::fs::create_dir_all(&dir).and_then(|()| queue.enqueue(&file)) {
        // Another Pixora process is leading and will handle this file.
        Ok(None) => std::process::exit(0),
        Ok(Some(mut leader)) => loop {
            std::thread::sleep(shell_queue::QUIET);
            match leader.take() {
                Ok(files) if files.is_empty() => break,
                Ok(files) => files.iter().for_each(|path| run(path)),
                Err(error) => {
                    queue_error = Some(error.to_string());
                    break;
                }
            }
        },
        // No usable queue (e.g. LOCALAPPDATA not writable): handle just this file.
        Err(_) => run(&file),
    }
    if let Some(error) = queue_error {
        failures.push(("Explorer queue".to_owned(), error));
    }
    if failures.is_empty() {
        std::process::exit(0);
    }
    show_error(&failure_summary(verb, total, &failures));
    std::process::exit(1);
}

/// One file: the 0.4.0 wording. Several: a count plus the first 10 failures.
fn failure_summary(verb: &str, total: usize, failures: &[(String, String)]) -> String {
    if let ([(name, error)], 1) = (failures, total) {
        return format!("Pixora could not {verb} \"{name}\": {error}");
    }
    let mut text = format!(
        "Pixora could not {verb} {} of {total} photos:\n",
        failures.len()
    );
    for (name, error) in failures.iter().take(10) {
        text.push_str(&format!("\n\"{name}\": {error}"));
    }
    if failures.len() > 10 {
        text.push_str(&format!("\n…and {} more", failures.len() - 10));
    }
    text
}

fn usage_error(text: &str) -> ! {
    show_error(text);
    std::process::exit(1);
}

fn show_error(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let (text, caption) = (wide(text), wide("Pixora"));
    // SAFETY: both buffers are NUL-terminated UTF-16 that outlive the call; a null owner window is allowed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::failure_summary;

    #[test]
    fn failure_summary_formats_single_and_many() {
        assert_eq!(
            failure_summary("convert", 1, &[("a.jpg".into(), "boom".into())]),
            "Pixora could not convert \"a.jpg\": boom"
        );
        let failures: Vec<(String, String)> = (0..12)
            .map(|i| (format!("f{i}.jpg"), "boom".to_owned()))
            .collect();
        let text = failure_summary("convert", 20, &failures);
        assert!(text.starts_with("Pixora could not convert 12 of 20 photos:"));
        assert!(text.contains("\"f9.jpg\"") && !text.contains("\"f10.jpg\""));
        assert!(text.ends_with("…and 2 more"));
    }
}
