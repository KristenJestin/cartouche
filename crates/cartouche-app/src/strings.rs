//! Every text the player reads.

use crate::update::Version;

pub const APP_NAME: &str = "Cartouche";

pub const RESUME: &str = "Resume";
pub const EARLIER_SAVES: &str = "Earlier saves";
pub const SEARCH: &str = "Search";
pub const SEARCH_HINT: &str = "Search your games";
pub const CLOSE_SEARCH: &str = "Close the search";
pub const ADD_GAME: &str = "Add a game";

pub const DS: &str = "DS";
pub const GBA: &str = "Game Boy Advance";
/// The short name, where a line also says something else.
pub const GBA_SHORT: &str = "GBA";

pub const EMPTY_TITLE: &str = "No game yet";
pub const EMPTY_TEXT: &str = "Your DS and Game Boy Advance games will be here.";

// Said by the buttons whose screen does not exist yet.
pub const NO_PLAY_YET: &str = "Playing is not ready yet.";
pub const NO_SAVES_YET: &str = "Earlier saves are not ready yet.";
pub const NO_ADD_YET: &str = "Adding a game is not ready yet.";

pub const PAUSED: &str = "Paused";
pub const RESUME_GAME: &str = "Resume the game";
pub const LEAVE_GAME: &str = "Leave";
pub const BACK_TO_GAMES: &str = "Back to your games";
pub const MENU: &str = "Menu";
pub const SWAP_SCREENS: &str = "Swap the screens";
pub const GAME_FAILED: &str = "This game did not start";
pub const SAVE_FAILED: &str = "The game's save could not be written.";
pub const START_BUTTON: &str = "Start";
pub const SELECT_BUTTON: &str = "Select";

pub const PLAY_MEASURE_FINGER: &str = "Keep a finger on the screen";
pub const PLAY_MEASURE_NO_TOUCH: &str = "Lift your fingers, and wait";
pub const PLAY_MEASURE_OVER: &str = "Something is drawn over the game";
pub const PLAY_MEASURE_COLUMNS: [&str; 3] = ["Finger", "No touch", "Over"];
pub const MEASURE_REPEATED: &str = "Same picture again";
pub const MEASURE_CORE: &str = "Emulator, average";
pub const MEASURE_CORE_MOST: &str = "Emulator, 95 in 100";
pub const MEASURE_CORE_WORST: &str = "Emulator, worst";
pub const MEASURE_SKIPPED: &str = "Not drawn, late";
pub const MEASURE_CUTS: &str = "Sound cuts";

pub const MEASURE_TITLE: &str = "Smoothness";
pub const MEASURE_LOADING: &str = "Down, covers loading";
pub const MEASURE_SEEN: &str = "Back up, covers seen";
pub const MEASURE_SHOWN: &str = "Images per second";
pub const MEASURE_MISSED: &str = "Refreshes missed";
pub const MEASURE_WORST: &str = "Worst gap";
pub const MEASURE_LONG: &str = "Gaps over 50 ms";
pub const MEASURE_LAYOUT: &str = "Longest layout";
pub const MEASURE_DRAWING: &str = "Longest drawing";
pub const MEASURE_AGAIN: &str = "Again";
pub const MEASURE_CLOSE: &str = "Close";
pub const MEASURE_NO_FRAME: &str = "No image was shown.";

pub fn games(count: usize) -> String {
    match count {
        1 => "1 game".into(),
        n => format!("{n} games"),
    }
}

pub fn no_match(query: &str) -> String {
    format!("No game called “{query}”")
}

/// "DS · stopped 2 h ago", under the title of the last game.
pub fn stopped(console: &str, seconds_ago: u64) -> String {
    format!("{console} · stopped {}", ago(seconds_ago))
}

fn ago(seconds: u64) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        s if s < MINUTE => "just now".into(),
        s if s < HOUR => format!("{} min ago", s / MINUTE),
        s if s < DAY => format!("{} h ago", s / HOUR),
        s if s < 2 * DAY => "yesterday".into(),
        s if s < 60 * DAY => format!("{} days ago", s / DAY),
        s => format!("{} months ago", s / (30 * DAY)),
    }
}

pub fn measure_preparing(ready: usize, total: usize) -> String {
    format!("Drawing invented covers, {ready} of {total}")
}

/// What was measured, under the figures.
pub fn measure_conditions(covers: usize, hz: f64, real_times: bool) -> String {
    format!(
        "{covers} covers, screen at {hz:.0} Hz, {}",
        times(real_times)
    )
}

/// What the play screen measured on, under the figures.
pub fn play_measure_conditions(hz: f64, real_times: bool) -> String {
    format!("Screen at {hz:.0} Hz, {}", times(real_times))
}

fn times(real: bool) -> &'static str {
    if real {
        "times given by the screen"
    } else {
        "times of drawing, not of the screen"
    }
}

pub fn milliseconds(ms: f64) -> String {
    format!("{ms:.0} ms")
}

pub fn percent_of(count: u32, percent: f64) -> String {
    format!("{count} ({percent:.1} %)")
}

pub const GET_THE_BETAS: &str = "Get the betas";
pub const UPDATE_INSTALL: &str = "Install";
pub const UPDATE_RETRY: &str = "Try again";
pub const UPDATE_FAILED: &str = "The update did not install.";

pub fn update_offered(version: Version) -> String {
    format!("Cartouche {version} is out.")
}

pub fn update_downloading(percent: u8) -> String {
    format!("Downloading the update, {percent}%")
}

pub fn update_installing(version: Version) -> String {
    format!("Installing Cartouche {version}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_game_says_how_long_ago_it_stopped() {
        assert_eq!(stopped(DS, 5), "DS · stopped just now");
        assert_eq!(stopped(DS, 2 * 3600 + 5), "DS · stopped 2 h ago");
        assert_eq!(stopped(GBA_SHORT, 30 * 3600), "GBA · stopped yesterday");
        assert_eq!(stopped(GBA_SHORT, 5 * 86400), "GBA · stopped 5 days ago");
    }
}
