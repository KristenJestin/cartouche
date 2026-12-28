//! The icon of the window on a computer, for where nothing else names it: a title bar, a window
//! switcher, the Dock of a program that is in no package.

pub(crate) fn window_icon() {
    // The program's own resource, linked in by build.rs.
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    #[cfg(not(target_os = "windows"))]
    {
        #[cfg(target_os = "macos")]
        let picture = include_bytes!("../../../../assets/icon/cartouche.icns");
        #[cfg(not(target_os = "macos"))]
        let picture = include_bytes!("../../../../assets/icon/cartouche-256.png");
        // Without it the window has the system's own icon: nothing to stop for.
        if let Err(error) = rune::set_app_icon(picture.as_slice()) {
            eprintln!("cartouche: no window icon: {error}");
        }
    }
}
