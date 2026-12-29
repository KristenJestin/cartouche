//! Cartouche's interface, drawn with Rune: the same screens on Android, Linux, Windows and macOS.

mod accounts;
mod add;
mod all_games;
mod brush;
mod card;
mod controls;
mod curtain;
mod game_page;
mod games;
/// The fake GitHub of the tests, for those that are inside the crate.
#[cfg(test)]
#[path = "../tests/github/mod.rs"]
mod github;
mod home;
pub mod invented;
pub mod layout;
pub mod library;
mod logo;
pub mod looks;
mod measure;
mod mosaic;
mod pages;
pub mod palette;
mod passage;
pub mod pixel;
mod platform;
pub mod play;
mod press;
mod saves;
mod server;
mod sharing;
mod sprites;
mod stage;
pub mod strings;
mod theme;
pub mod update;
mod view;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{App, AppSpec, ColorScheme, dirs::AppDirs};

pub use games::Games;
pub use home::{Source, State};
pub use play::{Folders, Machine};
use update::Updates;

/// Android has it in its manifest too; Linux shows it as the window's `app_id`.
const APP_ID: &str = "org.cartouche.app";

/// The app, not started: `run` opens its window, a test plays it without one.
pub fn app(source: Source) -> App<State> {
    app_with(source, None)
}

/// The same, which says when a newer version is out. Not in a local build.
pub fn app_with(source: Source, updates: Option<Updates>) -> App<State> {
    started(source, updates, None, false)
}

/// The same, which can play, and opens a game at once if it is given one.
pub fn app_that_plays(
    source: Source,
    updates: Option<Updates>,
    machine: Machine,
    game: Option<PathBuf>,
) -> App<State> {
    started(source, updates, Some((machine, game)), false)
}

/// The same, as the player opens it: the logo first leaves the place of the system's icon.
pub fn app_that_opens(
    source: Source,
    updates: Option<Updates>,
    machine: Machine,
    game: Option<PathBuf>,
) -> App<State> {
    started(source, updates, Some((machine, game)), true)
}

fn started(
    source: Source,
    updates: Option<Updates>,
    machine: Option<(Machine, Option<PathBuf>)>,
    opens: bool,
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
    state.opening = opens.then(logo::Opening::new);
    spec.with_state(state)
        .on_key_capture(State::key_first)
        .on_visibility(State::seen)
        .on_focus(State::listens)
        .on_quit(State::quit)
        .on_network_change(State::network_changed)
        .on_save_state(State::to_find_again)
        .on_restore_state(State::find_again)
        .font_smoothing(theme::SMOOTHING)
        // The app is dark whatever the system is: Android would otherwise put dark icons on it.
        .color_scheme(ColorScheme::Dark)
        .on_frame_encoded(move |frame| encoded.borrow_mut().encoded(frame))
        .on_frame_presented(move |frame| presented.borrow_mut().presented(frame))
        .prewarm_shaders([curtain::WAVE.clone()])
        .settle_ready(Duration::from_secs(60), State::is_settled)
}

pub fn run() {
    rune::set_app_id(APP_ID);
    platform::window_icon();
    let dirs = AppDirs::new(APP_ID);
    let folder = |of: fn(&AppDirs) -> &Path| {
        dirs.as_ref()
            .map_or_else(|| std::env::temp_dir().join(APP_ID), |d| of(d).to_owned())
    };
    let data = folder(AppDirs::data);
    let game = platform::game_to_open(&data);
    let games = Games::new(
        data.join("library"),
        folder(AppDirs::cache),
        Arc::new(platform::Keychain),
    );
    let machine = Machine {
        folders: Folders {
            cores: platform::cores(),
            data: data.clone(),
        },
        speakers: Some(platform::speakers()),
        touch_buttons: platform::HAS_TOUCH,
    };
    let updates = platform::updates(&data, &folder(AppDirs::cache));
    if let Some(updates) = &updates {
        updates.start();
    }
    let app = app_that_opens(Source::Games(games), updates, machine, game);
    let state = app.handle();
    platform::gamepads(move |event| state.update_if(|state, tx| state.gamepad(event, tx)));
    app.run();
}
