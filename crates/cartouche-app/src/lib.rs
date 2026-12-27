//! Cartouche's interface, drawn with Rune: the same screens on Android, Linux, Windows and macOS.

mod platform;
mod screen;
pub mod strings;

use rune::{App, AppSpec};

/// Android has it in its manifest too; Linux shows it as the window's `app_id`.
const APP_ID: &str = "org.cartouche.app";

/// The app, not started: `run` opens its window, a test plays it without one.
pub fn app() -> App<()> {
    App::new(AppSpec::new(
        strings::APP_NAME,
        (1280.0, 800.0),
        || (),
        screen::view,
    ))
}

pub fn run() {
    rune::set_app_id(APP_ID);
    app().run();
}
