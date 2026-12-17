fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/pixora.ico");
    println!("cargo:rerun-if-changed=assets/file-image.ico");
    println!("cargo:rerun-if-changed=assets/file-video.ico");
    // Resource ID 1 is the icon GPUI loads for the window, taskbar and Alt-Tab.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/pixora.ico")
            .set_icon_with_id("assets/file-image.ico", "2")
            .set_icon_with_id("assets/file-video.ico", "3")
            .set("ProductName", "Pixora")
            .set("FileDescription", "Pixora photo viewer")
            .compile()
            .expect("failed to embed Windows resources");
    }
}
