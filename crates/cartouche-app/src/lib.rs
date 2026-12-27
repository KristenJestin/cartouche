//! Cartouche's interface, drawn with Rune: the same screens on Android, Linux, Windows and macOS.

mod platform;
mod screen;
pub mod strings;
pub mod update;

use rune::{App, AppSpec};

use update::Updates;

/// Android has it in its manifest too; Linux shows it as the window's `app_id`.
const APP_ID: &str = "org.cartouche.app";

/// What the screens show.
#[derive(Default)]
pub struct State {
    /// None where the app does not update itself: on a computer, or in a local build.
    updates: Option<Updates>,
}

/// The app, not started: `run` opens its window, a test plays it without one.
pub fn app(updates: Option<Updates>) -> App<State> {
    let spec = AppSpec {
        setup: Some(|state: &mut State, waker| {
            if let Some(updates) = &state.updates {
                updates.set_waker(waker);
            }
        }),
        poll: Some(|state: &mut State, _, _| {
            state.updates.as_ref().is_some_and(Updates::take_changed)
        }),
        ..AppSpec::new(
            strings::APP_NAME,
            (1280.0, 800.0),
            State::default,
            screen::view,
        )
    };
    spec.with_state(State { updates })
}

pub fn run() {
    rune::set_app_id(APP_ID);
    let updates = platform::updates();
    if let Some(updates) = &updates {
        updates.start();
    }
    app(updates).run();
}
