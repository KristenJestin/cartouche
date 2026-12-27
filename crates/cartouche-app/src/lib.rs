//! Cartouche's interface, drawn with Rune: the same screens on Android, Linux, Windows and macOS.

pub mod covers;
mod home;
pub mod invented;
pub mod layout;
pub mod library;
mod measure;
mod platform;
pub mod play;
pub mod strings;
mod theme;
pub mod update;
mod view;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use rune::{App, AppSpec, ColorScheme, dirs::AppDirs};

pub use home::{Source, State};
pub use play::{Folders, Machine};
use update::Updates;

/// Android has it in its manifest too; Linux shows it as the window's `app_id`.
const APP_ID: &str = "org.cartouche.app";

/// The app, not started: `run` opens its window, a test plays it without one.
pub fn app(source: Source) -> App<State> {
    app_with(source, None)
}

/// The same, which says when a newer version is out. Not on a computer, nor in a local build.
pub fn app_with(source: Source, updates: Option<Updates>) -> App<State> {
    started(source, updates, None)
}

/// The same, which can play, and opens a game at once if it is given one.
pub fn app_that_plays(
    source: Source,
    updates: Option<Updates>,
    machine: Machine,
    game: Option<PathBuf>,
) -> App<State> {
    started(source, updates, Some((machine, game)))
}

fn started(
    source: Source,
    updates: Option<Updates>,
    machine: Option<(Machine, Option<PathBuf>)>,
) -> App<State> {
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
    let mut state = State::new(source, recorder, updates);
    if let Some((machine, game)) = machine {
        state = state.with_machine(machine, game);
    }
    spec.with_state(state)
        .on_visibility(State::seen)
        .on_quit(State::quit)
        // The app is dark whatever the system is: Android would otherwise put dark icons on it.
        .color_scheme(ColorScheme::Dark)
        .on_frame_encoded(move |frame| encoded.borrow_mut().encoded(frame))
        .on_frame_presented(move |frame| presented.borrow_mut().presented(frame))
        .settle_ready(Duration::from_secs(60), State::is_settled)
}

pub fn run() {
    rune::set_app_id(APP_ID);
    let dirs = AppDirs::new(APP_ID);
    let folder = |of: fn(&AppDirs) -> &std::path::Path| {
        dirs.as_ref()
            .map_or_else(|| std::env::temp_dir().join(APP_ID), |d| of(d).to_owned())
    };
    let data = folder(AppDirs::data);
    let game = platform::game_to_open(&data);
    let machine = Machine {
        folders: Folders {
            cores: platform::cores(),
            data,
        },
        speakers: Some(platform::speakers()),
        touch_buttons: platform::HAS_TOUCH,
    };
    // Until the library is there (#9), the app shows invented games.
    let cache = folder(AppDirs::cache);
    let updates = platform::updates();
    if let Some(updates) = &updates {
        updates.start();
    }
    app_that_plays(Source::Invented { cache }, updates, machine, game).run();
}
