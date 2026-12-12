#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod catalog;
mod conversion;
mod edit;
mod editor;
mod gallery;
mod info;
mod marks;
mod metadata;
mod raw;
#[cfg(windows)]
mod register;
mod scan;
mod thumbs;
mod viewer;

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
    ]
);

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    // `--system` targets all users (HKLM); the installer passes it for an all-users install.
    let system = args.iter().any(|arg| arg == "--system");
    if let Some(i) = args.iter().position(|arg| arg == "--convert") {
        let target = args
            .get(i + 1)
            .and_then(|t| conversion::Target::from_ext(&t.to_string_lossy()));
        let file = args.get(i + 2).map(PathBuf::from);
        let result = match (target, &file) {
            (Some(target), Some(file)) => conversion::convert(file, target, 100).map(drop),
            _ => Err(anyhow::anyhow!(
                "Usage: pixora --convert png|jpg|webp|gif|ico|pdf <file>"
            )),
        };
        finish_shell_command(result, "convert", file.as_deref());
    }
    if let Some(i) = args.iter().position(|arg| arg == "--strip-metadata") {
        let file = args.get(i + 1).map(PathBuf::from);
        let result = match &file {
            Some(file) => metadata::strip_metadata(file).map(drop),
            None => Err(anyhow::anyhow!("Usage: pixora --strip-metadata <file>")),
        };
        finish_shell_command(result, "remove metadata from", file.as_deref());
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
        // The window is Acrylic-blurred; the Root surface must not paint over it.
        // shortcut: a light/dark system theme switch reloads the opaque theme colour, restart restores it.
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.colors.background = gpui_kit::transparent_black();
        });
        cx.bind_keys([
            KeyBinding::new("right", Next, Some("Viewer && !Input")),
            KeyBinding::new("left", Prev, Some("Viewer && !Input")),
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

/// Explorer menu commands run without a window; only failures are shown.
fn finish_shell_command(result: anyhow::Result<()>, verb: &str, file: Option<&Path>) -> ! {
    if let Err(error) = result {
        let name = file
            .and_then(Path::file_name)
            .unwrap_or_default()
            .to_string_lossy();
        show_error(&format!("Pixora could not {verb} \"{name}\": {error:#}"));
        std::process::exit(1);
    }
    std::process::exit(0);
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
