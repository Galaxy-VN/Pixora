#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod conversion;
mod edit;
mod editor;
mod gallery;
mod info;
mod marks;
#[cfg(windows)]
mod register;
mod scan;
mod thumbs;
mod viewer;

use app::PixoraApp;
use std::path::PathBuf;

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
    ]
);

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    // `--system` targets all users (HKLM); the installer passes it for an all-users install.
    let system = args.iter().any(|arg| arg == "--system");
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
            KeyBinding::new("right", Next, Some("Viewer")),
            KeyBinding::new("left", Prev, Some("Viewer")),
            KeyBinding::new("escape", Back, Some("Viewer")),
            KeyBinding::new("escape", Back, Some("Editor")),
            KeyBinding::new("e", Edit, Some("Viewer")),
            KeyBinding::new("f11", ToggleFullscreen, Some("Viewer")),
            KeyBinding::new("=", ZoomIn, Some("Viewer")),
            KeyBinding::new("+", ZoomIn, Some("Viewer")),
            KeyBinding::new("-", ZoomOut, Some("Viewer")),
            KeyBinding::new("0", ZoomFit, Some("Viewer")),
            KeyBinding::new("i", ToggleInfo, Some("Viewer")),
            KeyBinding::new("p", Pick, Some("Viewer")),
            KeyBinding::new("x", Reject, Some("Viewer")),
            KeyBinding::new("u", Unflag, Some("Viewer")),
            KeyBinding::new("1", Rate1, Some("Viewer")),
            KeyBinding::new("2", Rate2, Some("Viewer")),
            KeyBinding::new("3", Rate3, Some("Viewer")),
            KeyBinding::new("4", Rate4, Some("Viewer")),
            KeyBinding::new("5", Rate5, Some("Viewer")),
            KeyBinding::new("`", Rate0, Some("Viewer")),
            KeyBinding::new("f5", Refresh, Some("Gallery")),
            KeyBinding::new("f5", Refresh, Some("Viewer")),
            KeyBinding::new("delete", MoveToRecycleBin, Some("Viewer")),
            KeyBinding::new("space", TogglePlayback, Some("Viewer")),
            KeyBinding::new(".", NextFrame, Some("Viewer")),
            KeyBinding::new(",", PrevFrame, Some("Viewer")),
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
