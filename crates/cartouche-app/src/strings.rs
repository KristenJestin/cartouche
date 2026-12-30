//! Every text the player reads.

use cartouche_core::layout::{Button, Placement};
use cartouche_core::{Cause, Entry, Kind, MadeBy};
use cartouche_input::{Action, Control, Letters, Way};
use cartouche_library::{Error, plain_text};
use rune::LocalTime;

use crate::sharing::Unshared;
use crate::update::Version;

pub const APP_NAME: &str = "Cartouche";

pub const RESUME: &str = "Resume";
pub const PLAY: &str = "Play";
pub const GET_GAME: &str = "Get this game";
pub const GET_REST: &str = "Get the rest";
pub const STOP: &str = "Stop";
/// Of a game that takes its time to start.
pub const STARTING: &str = "Starting";
pub const NEVER_PLAYED: &str = "Never played";
/// The same on a small card.
pub const NEW: &str = "New";
pub const ON_YOUR_SERVER: &str = "On your server";
pub const ALL_GAMES: &str = "All games";
/// Beside "All games", where there is only room for a word.
pub const ADD: &str = "Add";
/// What a press on a small card of the home does.
pub const OPEN: &str = "Open";
pub const EARLIER_SAVES: &str = "Earlier saves";
pub const SEARCH: &str = "Search";
pub const CLEAR_SEARCH: &str = "Clear the search";
/// The filter that keeps every console.
pub const EVERY_CONSOLE: &str = "All";
/// A filter, with how many games it keeps.
pub fn filter(name: &str, count: usize) -> String {
    format!("{name} {count}")
}
/// The same, for a screen reader.
pub fn filter_said(name: &str, count: usize) -> String {
    let games = if count == 1 { "game" } else { "games" };
    format!("{name}, {count} {games}")
}
/// The filter shows nothing.
pub fn none_of(console: &str) -> String {
    format!("No {console} game")
}
pub const SEARCH_HINT: &str = "Search your games";
pub const ADD_GAME: &str = "Add a game";
pub const FROM_WHERE: &str = "From this device or your server";

// What a key does, at the bottom of a computer's window.
pub const ENTER: &str = "Enter";
pub const ARROWS: &str = "Arrows";
pub const MOVE: &str = "Move";

pub const DS: &str = "DS";
pub const GBA_SHORT: &str = "GBA";
pub const DS_NAME: &str = "Nintendo DS";
pub const GBA_NAME: &str = "Game Boy Advance";

pub const EMPTY_TITLE: &str = "No game yet";
pub const EMPTY_TEXT: &str = "Your DS and Game Boy Advance games will be here.";

// Said by the buttons whose screen does not exist yet.
pub const NO_PLAY_YET: &str = "Playing is not ready yet.";
pub const NO_SAVES_YET: &str = "Earlier saves are not ready yet.";
pub const SAVES_ELSEWHERE: &str = "Bring this game to this device to see its saves.";

pub const BACK: &str = "Back";
pub const DONE: &str = "Done";
pub const TRY_AGAIN: &str = "Try again";
pub const FROM_DEVICE: &str = "From this device";
pub const FROM_DEVICE_TEXT: &str = "GBA and DS games, zipped or not";
pub const FROM_SERVER: &str = "From your RomM server";
pub const FROM_SERVER_TEXT: &str = "Sign in once to see its games";
pub const PICK_TITLE: &str = "Choose your games";
pub const PICK_FILTER: &str = "GBA and DS games";
pub const NO_PICKER: &str = "The files of this device could not be opened.";
pub const DROP_HERE: &str = "Drop your games to add them";
pub const REFUSED_FILES: &str = "These files were not added";

pub const ADDRESS_TITLE: &str = "Where is your server?";
pub const ADDRESS_TEXT: &str = "The address you type in your browser to open RomM.";
pub const ADDRESS_HINT: &str = "games.example.com";
pub const NO_ADDRESS: &str = "Type the address of your server.";
pub const CONTINUE: &str = "Continue";
pub const LOOKING: &str = "Looking for your server…";
pub const TRY_NOT_PRIVATE: &str = "Try without a private connection";
pub const NOT_PRIVATE_TITLE: &str = "This connection is not private";
pub const NOT_PRIVATE_TEXT: &str =
    "Others on the network could read what you exchange with your server, your sign-in included.";
pub const GO_ON: &str = "Go on anyway";
pub const CHANGE_ADDRESS: &str = "Change the address";
pub const CODE_TITLE: &str = "Confirm this code";
pub const CODE_TEXT: &str =
    "Open the page, check that it shows the same code, and accept. Then come back here.";
pub const OPEN_PAGE: &str = "Open the page";
pub const WAITING: &str = "Waiting for your answer…";
pub const STILL_TRYING: &str = "Your server does not answer. Still trying…";
pub const DENIED: &str = "The code was refused on your server.";
pub const EXPIRED: &str = "This code is too old.";
pub const NEW_CODE: &str = "Get a new code";
pub const CLOSED_MEANWHILE: &str = "The app was closed meanwhile. Continue to get a new code.";
pub const SIGNED_IN: &str = "You are signed in.";

pub const OFFLINE: &str = "Server away";
pub const RETRY: &str = "Retry";
pub const SIGNED_OUT: &str = "Your server asks you to sign in again.";
pub const SIGN_IN: &str = "Sign in";
pub const NOT_KEPT: &str = "Signed in until you close Cartouche: nothing safe here to keep it.";
pub const OK: &str = "OK";
pub const SIGN_IN_FIRST: &str = "Sign in to your server to get this game.";

pub const UNREADABLE_TITLE: &str = "Your games cannot be read";

pub const PAUSED: &str = "Paused";
pub const LEAVE_GAME: &str = "Leave";
pub const SNAPSHOT: &str = "Snapshot";
/// Of a snapshot just taken, beside the time.
pub const KEPT: &str = "Kept";
pub const SNAPSHOT_KEPT: &str = "Snapshot kept in the saves.";
pub const RESET: &str = "Restart";
pub const RESET_TITLE: &str = "Restart the game?";
pub const RESET_TEXT: &str = "Where you are is kept first: you can come back to it from the saves.";
pub const KEEP_PLAYING: &str = "Keep playing";
pub const RESETTING: &str = "Restarting…";
pub const CANCEL: &str = "Cancel";
/// The keys, where there is only room for a word.
pub const KEYS_CELL: &str = "Keys";
/// Where the touch buttons are: one of a few, chosen from the menu of a game.
pub const PLACEMENT: &str = "Layout";
pub const PLACEMENTS: &str = "Where the buttons are";
pub const CHOSEN: &str = "chosen";
pub const PLACEMENT_NOT_KEPT: &str = "Your layout could not be kept for the next time.";
pub fn placement(placement: Placement) -> &'static str {
    match placement {
        Placement::Standard => "Standard",
        Placement::Balanced => "Balanced",
        Placement::SideBySide => "Side by side",
        Placement::FullHeight => "Full height",
        Placement::Stylus => "Stylus",
        Placement::Higher => "Higher",
    }
}
pub const GAME_STOPPED: &str = "The game had to stop";

pub const LOOKING_FOR_SAVE: &str = "Looking for your save";
pub const LOOKING_FOR_SAVE_TEXT: &str = "Your server may have one of this game.";
pub const START_WITHOUT: &str = "Start without it";
pub const FIRST_SAVE: &str = "Your server has a save";
pub const NEWER_SAVE: &str = "Your server has a newer save";
/// The exact moment, not only the game's save.
pub const FIRST_MOMENT: &str = "Your server has where you left off";
pub const NEWER_MOMENT: &str = "Your server has a newer moment";
pub const OPENS_ON_TITLE: &str = "It opens on the title screen: choose \u{201c}Continue\u{201d}.";
pub const OPENS_ON_MOMENT: &str = "It goes on from that exact moment.";
pub const PLAY_FROM_IT: &str = "Play from it";
pub const STAY_HERE: &str = "Stay here";
/// After when it was made. Whatever is answered.
pub const NEWER_SAVE_TEXT: &str = "Where you are is kept, and both stay in the saves.";
pub const FIRST_SAVE_TEXT: &str = "Without it the game starts from its beginning. \
     It stays in the saves.";

/// The newest save of the server is not the one that is offered. The home says why.
pub const UNREAD_THERE: &str = "A more recent one cannot be read.";

pub const SAVES: &str = "Saves";
pub const NOTHING_ERASED: &str = "Your saves are never erased.";
pub const NOTHING_ERASED_TEXT: &str = " Going back first keeps where you are, in this list.";
pub const GO_BACK_HERE: &str = "Go back here";
pub const GOING_BACK: &str = "Going back…";
pub const WAS_KEPT: &str = "Where you were is kept in the saves.";
pub const NOT_WHERE_LEFT: &str =
    "Where you left the game cannot be opened: it starts from its last save.";
pub const NO_SAVES_TITLE: &str = "No save yet";
pub const NO_SAVES_TEXT: &str =
    "Those the game makes come here, with your snapshots. You can also import one.";
/// On the page of a game.
pub const GAMES: &str = "Games";
pub const ALL_SAVES: &str = "All saves";
pub const SAVES_WILL_BE_HERE: &str = "Those the game makes will be here, with their picture.";
pub const SAVE_IN_GAME: &str = "These are only snapshots, and an update may make them unusable. \
     Save in the game too.";
pub const IMPORT: &str = "Import";
pub const IMPORT_SAVE: &str = "Import a save";
pub const IMPORTING: &str = "Importing…";
pub const IMPORTED: &str = "The save is in the list. To play from it, go back to it.";
pub const ALREADY_IN_LIST: &str = "This save was already in the list: here it is.";
pub const SAVE_FILES: &str = "Saves";
pub const EXPORT_SAVE: &str = "Export this save";
pub const EXPORTING: &str = "Exporting…";
pub const EXPORTED: &str = "The save is exported.";
pub const TOO_LARGE_SAVE: &str = "This file is larger than any save.";
pub const UNREADABLE_ENTRY: &str = "Unreadable";
pub const UNREADABLE_WHY: &str =
    "This save is damaged, or a newer Cartouche made it. The others are not touched.";
pub const BACK_TO_GAMES: &str = "Back to your games";
pub const MENU: &str = "Menu";
pub const SWAP_SCREENS: &str = "Swap the screens";
pub const GAME_FAILED: &str = "This game did not start";
pub const SAVE_FAILED: &str = "The game's save could not be written.";
pub const START_BUTTON: &str = "Start";
pub const SELECT_BUTTON: &str = "Select";

pub const CHANGE_KEYS: &str = "Change the keys";
pub const KEYS_TITLE: &str = "Keys";
pub const KEYBOARD: &str = "Keyboard";
pub const KEYS_TEXT: &str = "Choose a button of the console, then press the key you want for it.";
pub const NO_GAMEPAD: &str = "Connect a gamepad to change its keys here too.";
pub const PRESS_ON_GAMEPAD: &str = "Press a button…";
pub const PRESS_ON_KEYBOARD: &str = "Press a key…";
pub const DEFAULT_KEYS: &str = "Back to the default keys";
pub const KEYS_UNREADABLE: &str =
    "Your changed keys could not be read: these are the default ones.";
pub const KEYS_NOT_KEPT: &str =
    "These keys last until you close Cartouche: they could not be written.";
pub const STYLUS: &str = "Stylus";
pub const ON_DS: &str = "DS";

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

/// The buttons by the console's names.
pub fn action(action: Action) -> &'static str {
    match action {
        Action::Button(button) => match button {
            Button::A => "A",
            Button::B => "B",
            Button::X => "X",
            Button::Y => "Y",
            Button::L => "L",
            Button::R => "R",
            Button::Start => START_BUTTON,
            Button::Select => SELECT_BUTTON,
            Button::Up => "Up",
            Button::Down => "Down",
            Button::Left => "Left",
            Button::Right => "Right",
        },
        Action::Menu => MENU,
        Action::Touch => STYLUS,
    }
}

/// What a screen reader says of a button of the console and of its keys.
pub fn key_line(action: &str, keys: &str) -> String {
    format!("{action}, {keys}")
}

/// The keys of the button whose next one is awaited.
pub fn key_now(keys: &str) -> String {
    match keys {
        "" => "It has none now.".into(),
        keys => format!("Now: {keys}"),
    }
}

/// A button of a gamepad: the four under the right thumb by what is printed on them.
pub fn control(control: Option<Control>, letters: Letters) -> String {
    let way = |way| match way {
        Way::Up => "up",
        Way::Down => "down",
        Way::Left => "left",
        Way::Right => "right",
    };
    match control {
        Some(Control::South) => printed(letters, ["A", "B", "Cross"]),
        Some(Control::East) => printed(letters, ["B", "A", "Circle"]),
        Some(Control::West) => printed(letters, ["X", "Y", "Square"]),
        Some(Control::North) => printed(letters, ["Y", "X", "Triangle"]),
        Some(Control::L1) => "L1".into(),
        Some(Control::R1) => "R1".into(),
        Some(Control::L2) => "L2".into(),
        Some(Control::R2) => "R2".into(),
        Some(Control::L3) => "Left stick pressed".into(),
        Some(Control::R3) => "Right stick pressed".into(),
        Some(Control::Select) => "Select".into(),
        Some(Control::Start) => "Start".into(),
        Some(Control::Middle) => "Middle button".into(),
        Some(Control::Dpad(to)) => format!("D-pad {}", way(to)),
        Some(Control::Stick(to)) => format!("Stick {}", way(to)),
        Some(Control::Other(number)) => format!("Button {number}"),
        None => "Unknown button".into(),
    }
}

/// On Xbox's, Nintendo's and Sony's.
fn printed(letters: Letters, on: [&str; 3]) -> String {
    let [xbox, nintendo, playstation] = on;
    match letters {
        Letters::Xbox => xbox,
        Letters::Nintendo => nintendo,
        Letters::PlayStation => playstation,
    }
    .into()
}

/// A key by its W3C name, for a keyboard that did not say what is written on it.
pub fn keyboard_key(code: &str) -> String {
    let short = code.strip_prefix("Key").or(code.strip_prefix("Digit"));
    if let Some(short) = short {
        return short.to_owned();
    }
    let (code, arrow) = match code.strip_prefix("Arrow") {
        Some(way) => (way, " arrow"),
        None => (code, ""),
    };
    // "ShiftRight" is "Shift right".
    let mut words = String::new();
    for letter in code.chars() {
        if letter.is_ascii_uppercase() && !words.is_empty() {
            words.push(' ');
            words.push(letter.to_ascii_lowercase());
        } else {
            words.push(letter);
        }
    }
    words + arrow
}

pub fn no_match(query: &str) -> String {
    format!("No game called “{query}”")
}
/// The same with a filter.
pub fn no_match_of(console: &str, query: &str) -> String {
    format!("No {console} game called “{query}”")
}

/// When a game was left: "Last night, 22:44".
pub fn last_played(at: LocalTime, today: LocalTime, yesterday: LocalTime) -> String {
    let date = |of: LocalTime| (of.year, of.month, of.day);
    let time = time(at);
    if date(at) == date(yesterday) && at.hour >= 18 {
        format!("Last night, {time}")
    } else {
        format!("{}, {time}", day(at, today, yesterday))
    }
}

/// The same, then in fewer words: a small card has little room.
pub fn last_played_forms(at: LocalTime, today: LocalTime, yesterday: LocalTime) -> Vec<String> {
    let day = day(at, today, yesterday);
    let short: Vec<&str> = day.split(' ').collect();
    let short = match short[..] {
        [day, month, ..] => format!("{day} {}", month.get(..3).unwrap_or(month)),
        _ => day.clone(),
    };
    vec![
        last_played(at, today, yesterday),
        format!("{short}, {}", time(at)),
        short,
    ]
}

/// Of a game that is only on the player's server. Like the ones after it, in fewer and fewer words.
pub fn not_here_yet(size: u64) -> Vec<String> {
    let size = megabytes(size);
    vec![
        format!("{ON_YOUR_SERVER}, {size}"),
        format!("Server, {size}"),
        size,
    ]
}

pub fn coming_down(percent: u64) -> Vec<String> {
    vec![format!("Getting it, {percent}%"), self::percent(percent)]
}

pub fn partly_here(percent: u64) -> Vec<String> {
    vec![
        format!("{percent}% here, the rest on your server"),
        format!("{percent}% here"),
        self::percent(percent),
    ]
}

/// A reason given by the core or by the system, as a sentence.
pub fn sentence(why: &str) -> String {
    let why = plain_text(why);
    let mut letters = why.trim().trim_end_matches('.').chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).chain(['.']).collect()
}

pub fn not_kept(why: &str) -> String {
    format!("The snapshot was not taken. {}", sentence(why))
}

pub fn not_reset(why: &str) -> String {
    format!("The game goes on as it was. {}", sentence(why))
}

pub fn not_gone_back(why: &str) -> String {
    format!("Nothing changed: you are where you were. {}", sentence(why))
}

pub fn not_imported(why: &str) -> String {
    format!("Nothing was added. {}", sentence(why))
}

pub fn not_exported(why: &str) -> String {
    format!("The save was not exported. {}", sentence(why))
}

/// Where the file is written in place.
pub fn half_exported(why: &str) -> String {
    let why = sentence(why);
    format!("The export failed, and the file may be incomplete: do not use it. {why}")
}

pub fn saves_unreadable(why: &str) -> String {
    format!("The saves cannot be opened. {}", sentence(why))
}

pub fn not_listed(why: &str) -> String {
    format!("Some saves are not in the list yet. {}", sentence(why))
}

pub fn stopped_by_itself(why: &str) -> String {
    format!("Where you were is kept in the saves. {}", sentence(why))
}

/// When a save of the server was made, and by what.
pub fn made_there(day: &str, time: &str, from: &str) -> String {
    format!("{day} at {time}, from {}.", plain_text(from))
}

/// What of the saves is not on the player's server, on one line of the home. Empty when all is.
pub(crate) fn unshared(saves: &Unshared) -> String {
    let mut parts = Vec::new();
    // The first one says what they are.
    let mut part = |count: usize, words: &str| {
        let noun = match (parts.is_empty(), count) {
            (false, _) => "",
            (true, 1) => "save ",
            (true, _) => "saves ",
        };
        if count > 0 {
            parts.push(format!("{count} {noun}{words}"));
        }
    };
    let because = |words: &str, reasons: &[String]| {
        let mut reasons: Vec<&str> = reasons.iter().map(String::as_str).collect();
        reasons.sort_unstable();
        reasons.dedup();
        format!("{words}: {}", plain_text(&reasons.join(", ")))
    };
    let unread = because("of your server cannot be read", &saves.unread);
    part(saves.unread.len(), &unread);
    let refused = because("not taken by your server", &saves.refused);
    part(saves.refused.len(), &refused);
    part(saves.waiting, "not sent yet");
    part(saves.unfinished, "maybe not finished by the game");
    part(saves.only_here, "kept only here");
    parts.join(" · ")
}

/// What an entry of the saves is.
pub fn entry_kind(entry: &Entry) -> &'static str {
    match (entry.kind, entry.cause.made_by()) {
        (Kind::Save, _) => "Game save",
        (Kind::Snapshot, MadeBy::Automatic) => "Auto snapshot",
        (Kind::Snapshot, _) => SNAPSHOT,
    }
}

/// Where an entry comes from.
pub fn entry_cause(entry: &Entry) -> String {
    if let Some(from) = &entry.from {
        return format!("Made on {}", plain_text(from));
    }
    match entry.cause {
        Cause::Saved => "Made in the game",
        Cause::Unfinished => "Maybe not finished by the game",
        Cause::Imported => "Imported from a file",
        Cause::Asked => "Made by you",
        Cause::BeforeReset => "Kept before a restart",
        Cause::BeforeGoingBack => "Kept before going back",
        Cause::Leaving => "Kept when you left",
    }
    .into()
}

/// In place of the cause of the entry where the player is.
pub const WHERE_YOU_ARE: &str = "Where you are";

/// What a screen reader says of the button of an entry.
pub fn go_back_to(time: &str, kind: &str) -> String {
    format!("{GO_BACK_HERE}, {time}, {kind}")
}

pub fn time(at: LocalTime) -> String {
    format!("{:02}:{:02}", at.hour, at.minute)
}

/// A day of the list, where there is little room.
pub fn short_day(day: &str) -> String {
    let mut words = day.split(' ');
    match (words.next(), words.next()) {
        (Some(number), Some(month)) => format!("{number} {}", month.get(..3).unwrap_or(month)),
        _ => day.to_owned(),
    }
}

pub fn day_of(day: &str, count: usize) -> String {
    match count {
        1 => format!("{day}, 1 save"),
        count => format!("{day}, {count} saves"),
    }
}

/// The way to all the saves of a game.
pub fn all_saves(count: Option<usize>) -> String {
    match count {
        Some(count) if count > 1 => format!("All {count} saves"),
        _ => ALL_SAVES.to_owned(),
    }
}

/// What a screen reader says of an entry of the saves.
pub fn entry_line(time: &str, kind: &str, cause: &str) -> String {
    format!("{time}, {kind}, {cause}")
}

/// The day of an entry, above the entries of that day.
pub fn day(at: LocalTime, today: LocalTime, yesterday: LocalTime) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let date = |of: LocalTime| (of.year, of.month, of.day);
    let month = MONTHS[(at.month as usize - 1) % 12];
    match () {
        () if date(at) == date(today) => "Today".into(),
        () if date(at) == date(yesterday) => "Yesterday".into(),
        () if at.year == today.year => format!("{} {month}", at.day),
        () => format!("{} {month} {}", at.day, at.year),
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
pub const CHECK_FOR_UPDATES: &str = "Check for updates";
pub const CHECK_LOOKING: &str = "Looking…";
pub const CHECK_LATEST: &str = "You have the latest version";
pub const CHECK_UNANSWERED: &str = "GitHub did not answer";
pub fn version(version: Version) -> String {
    format!("Version {version}")
}

pub const UPDATE_INSTALL: &str = "Install";
pub const UPDATE: &str = "Update";
pub const UPDATE_PAGE: &str = "Open its page";
pub const UPDATE_RESTART: &str = "Restart";
pub const UPDATE_RETRY: &str = "Try again";
pub const UPDATE_FAILED: &str = "The update did not install.";
pub const UPDATE_FIRST: &str = "Cartouche is installing its update. Play once it is done.";
pub const EXPORT_AFTER_UPDATE: &str =
    "Cartouche is installing its update. Export it once it is done.";

pub fn update_offered(version: Version) -> String {
    format!("Cartouche {version} is out.")
}

pub fn update_ready(version: Version) -> String {
    format!("Cartouche {version} is ready.")
}

pub fn update_downloading(percent: u8) -> String {
    format!("Downloading the update, {percent}%")
}

pub fn update_installing(version: Version) -> String {
    format!("Installing Cartouche {version}…")
}

pub fn signed_in_to(address: &str) -> String {
    let name = address.split_once("://").map_or(address, |(_, name)| name);
    format!("Signed in to {name}")
}

pub fn no_browser(page: &str) -> String {
    format!("No browser opened. Go to {page}")
}

pub fn adding(at: usize, count: usize) -> String {
    match count {
        1 => "Adding your game".into(),
        count => format!("Adding game {at} of {count}"),
    }
}

pub fn added(count: usize) -> String {
    match count {
        0 => "No game was added.".into(),
        1 => "1 game added.".into(),
        n => format!("{n} games added."),
    }
}

pub fn added_and_refused(added_count: usize, refused: usize) -> String {
    let files = if refused == 1 { "file" } else { "files" };
    format!("{} {refused} {files} refused.", added(added_count))
}

pub fn percent(percent: u64) -> String {
    format!("{percent}%")
}

pub fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1 << 20).max(1))
}

/// What a screen reader says of a game that is not on the device.
pub fn not_here(title: &str, state: &str) -> String {
    format!("{title}, not on this device, {state}")
}

pub fn downloading(title: &str, state: &str) -> String {
    format!("{title}, downloading, {state}")
}

/// Why the server at the address typed cannot be used.
pub fn no_server(why: &Error) -> &'static str {
    match why {
        Error::Offline | Error::Cut => "Nothing answers at this address.",
        Error::NotTrusted => "This device does not trust the certificate of this server.",
        Error::Moved => "This address leads to another one. Type that one.",
        Error::Unsupported => "This RomM is too old. Update it, then try again.",
        Error::Unavailable => "This server is busy. Try again in a moment.",
        _ => "There is no RomM server at this address.",
    }
}

/// Why a download ended before its end.
pub fn not_downloaded(why: &Error) -> &'static str {
    match why {
        Error::Offline | Error::Cut => "The connection was cut. Tap the game to go on.",
        Error::Unavailable => "Your server is busy. Tap the game to try again.",
        Error::NotFound => "Your server no longer has this game.",
        Error::Refused => "Your server refuses to give this game.",
        Error::DiskFull => "There is no room left on this device.",
        Error::Disk(_) => "This device could not write the game.",
        Error::WrongFile | Error::NotAGame(_) | Error::TooLarge => {
            "Your server sent something else than this game."
        }
        _ => "The download failed. Tap the game to try again.",
    }
}

/// Why a file picked on the device was refused, after its name.
pub fn not_added(why: &Error) -> String {
    match why {
        Error::NotAGame(why) => {
            let mut letters = why.chars();
            let first = letters.next().map(|first| first.to_ascii_uppercase());
            first.into_iter().chain(letters).chain(['.']).collect()
        }
        Error::DiskFull => "There is no room left on this device.".into(),
        _ => "It could not be read or copied.".into(),
    }
}

/// Why the games of the device cannot be shown.
pub fn unreadable(why: &Error) -> &'static str {
    match why {
        Error::DiskFull => "There is no room left on this device. Nothing was erased.",
        _ => "This device refuses to open their folder. Nothing was erased.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_of_the_keyboard_has_a_name_to_read() {
        let names = ["KeyX", "Digit4", "ArrowUp", "ShiftRight", "Enter", "F5"];
        assert_eq!(
            names.map(keyboard_key),
            ["X", "4", "Up arrow", "Shift right", "Enter", "F5"]
        );
    }

    #[test]
    fn a_day_is_named_from_today() {
        let at = |days: i64| LocalTime::at_offset(days * 86_400_000, 0);
        // 1970-01-01 is day 0.
        let named = |of| day(at(of), at(400), at(399));
        assert_eq!(named(400), "Today");
        assert_eq!(named(399), "Yesterday");
        assert_eq!(named(398), "3 February");
        assert_eq!(named(10), "11 January 1970");
        // A clock that went backwards.
        assert_eq!(named(401), "6 February");
    }

    #[test]
    fn the_saves_that_are_not_on_the_server_fit_on_a_line() {
        let mut saves = Unshared::default();
        assert_eq!(unshared(&saves), "");
        saves.waiting = 1;
        assert_eq!(unshared(&saves), "1 save not sent yet");
        saves.waiting = 2;
        saves.only_here = 1;
        saves.unfinished = 1;
        assert_eq!(
            unshared(&saves),
            "2 saves not sent yet · 1 maybe not finished by the game · 1 kept only here"
        );
        saves = Unshared {
            refused: vec!["it is too large".into(), "it is too large".into()],
            ..Unshared::default()
        };
        assert_eq!(
            unshared(&saves),
            "2 saves not taken by your server: it is too large"
        );
        saves.unread = vec!["it is damaged".into()];
        saves.refused.clear();
        assert_eq!(
            unshared(&saves),
            "1 save of your server cannot be read: it is damaged"
        );
    }

    #[test]
    fn a_reason_reads_as_a_sentence() {
        assert_eq!(sentence("the disk is full"), "The disk is full.");
        assert_eq!(sentence("It is done."), "It is done.");
    }

    #[test]
    fn a_game_says_when_it_was_left() {
        let at = |hours: i64| LocalTime::at_offset(hours * 3_600_000, 0);
        let said = |hours| last_played(at(hours), at(50 * 24 + 12), at(49 * 24 + 12));
        assert_eq!(said(50 * 24 + 9), "Today, 09:00");
        assert_eq!(said(49 * 24 + 22), "Last night, 22:00");
        assert_eq!(said(49 * 24 + 9), "Yesterday, 09:00");
        assert_eq!(said(40 * 24 + 9), "10 February, 09:00");
    }
}
