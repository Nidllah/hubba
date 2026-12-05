//! Windows: put the app icon into hubba.exe, so Explorer, the Start menu and the taskbar
//! show it. Other systems take the icon from the window and the menu entry instead.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        if let Err(e) = res.compile() {
            // A missing resource compiler only costs the icon, never the build.
            println!("cargo:warning=hubba.exe gets no icon: {e}");
        }
    }
}
