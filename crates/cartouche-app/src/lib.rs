//! Cartouche's interface, drawn with Rune: the same screens on Android, Linux, Windows and macOS.

mod add;
pub mod covers;
mod games;
mod home;
pub mod invented;
pub mod layout;
pub mod library;
mod measure;
mod platform;
mod server;
pub mod strings;
mod theme;
pub mod update;
mod view;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{App, AppSpec, ColorScheme, dirs::AppDirs};

pub use games::Games;
pub use home::{Source, State};
use update::Updates;

/// Android has it in its manifest too; Linux shows it as the window's `app_id`.
const APP_ID: &str = "org.cartouche.app";

/// The app, not started: `run` opens its window, a test plays it without one.
pub fn app(source: Source) -> App<State> {
    app_with(source, None)
}

/// The same, which says when a newer version is out. Not on a computer, nor in a local build.
pub fn app_with(source: Source, updates: Option<Updates>) -> App<State> {
    let recorder = Rc::new(RefCell::new(measure::Recorder::default()));
    let (encoded, presented) = (recorder.clone(), recorder.clone());
    let spec = AppSpec {
        min_size: Some((400.0, 400.0)),
        fonts: theme::FONTS,
        families: theme::FAMILIES,
        setup: Some(State::setup),
        poll: Some(State::poll),
        on_key: Some(State::key),
        ..AppSpec::new(
            strings::APP_NAME,
            (1280.0, 800.0),
            || unreachable!("the state is given"),
            view::view,
        )
    };
    spec.with_state(State::new(source, recorder, updates))
        .on_visibility(State::seen)
        .on_network_change(State::network_changed)
        .on_save_state(State::to_find_again)
        .on_restore_state(State::find_again)
        // The app is dark whatever the system is: Android would otherwise put dark icons on it.
        .color_scheme(ColorScheme::Dark)
        .on_frame_encoded(move |frame| encoded.borrow_mut().encoded(frame))
        .on_frame_presented(move |frame| presented.borrow_mut().presented(frame))
        .settle_ready(Duration::from_secs(60), State::is_settled)
}

pub fn run() {
    rune::set_app_id(APP_ID);
    let dirs = AppDirs::new(APP_ID);
    let folder = |of: fn(&AppDirs) -> &Path| {
        let own = dirs.as_ref().map(|dirs| of(dirs).to_owned());
        own.unwrap_or_else(|| std::env::temp_dir().join(APP_ID))
    };
    let library = folder(AppDirs::data).join("library");
    let games = Games::new(
        library,
        folder(AppDirs::cache),
        Arc::new(platform::Keychain),
    );
    let updates = platform::updates();
    if let Some(updates) = &updates {
        updates.start();
    }
    app_with(Source::Games(games), updates).run();
}
