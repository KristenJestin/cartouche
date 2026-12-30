//! The menu of a game and its saves: what each press does, and that nothing is ever lost.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use cartouche_core::{Cause, Entry, EntryId, Kind, Listed, Received};
use cartouche_input::Control;
use rune::{FileDialogKind, FileHandle, Key as Typed, KeyEvent};

use super::*;
use crate::saves::list::key_of;
use crate::saves::view::{export_key, go_key};
use crate::saves::{LIST, SAVES, SAVES_IN_GAME};

/// It saves late: there is a moment before its save, and one after.
const LATE: (&str, &str) = ("Comet Drift.gba", "save=512\nwrite=120-128");
const EARLY: (&str, &str) = ("Comet Drift.gba", "save=512\nwrite=20-28");

/// What both games save.
fn saved() -> Vec<u8> {
    let mut save = vec![0xff; 512];
    save[..8].fill(0x5a);
    save
}

impl Phone {
    pub(super) fn press(&mut self, key: &str) {
        self.click(key);
        self.frame();
    }

    /// Opens an entry, then goes back to it.
    pub(super) fn go_back_to(&mut self, entry: &Entry) {
        self.choose(entry);
        self.press(&go_key(&entry.id));
    }

    pub(super) fn choose(&mut self, entry: &Entry) {
        if !self.shows(&go_key(&entry.id)) {
            self.press(&key_of(&entry.id));
            self.settle();
        }
    }

    pub(super) fn update(&mut self, what: impl FnOnce(&mut State, &mut rune::Tx) + Send + 'static) {
        self.app.update(what);
        self.frame();
    }

    pub(super) fn at_home((name, script): (&str, &str), window: (f32, f32)) -> Phone {
        let mut phone = Phone::with((name, script), window, true, true);
        phone.until("the home", |phone| phone.shows("resume"));
        phone
    }

    pub(super) fn game_file(&self) -> PathBuf {
        let library = self.screen.state.library.clone().unwrap();
        match &library.games()[0].place {
            crate::library::Place::OnDevice(Some(file)) => file.clone(),
            _ => panic!("the game is on the device"),
        }
    }

    /// Its saves, while nothing else has them open.
    pub(super) fn timeline_of(&self, file: &std::path::Path) -> Timeline {
        let machine = self.screen.state.machine.as_ref().unwrap();
        open_saves(file, &machine.folders).unwrap().1
    }

    fn play_from_home(&mut self) {
        self.click("resume");
        self.runs();
    }

    /// The game is on the screen, with nothing over it.
    pub(super) fn runs(&mut self) {
        self.until("the game runs", |phone| {
            phone.shows("top-screen") && !phone.shows("sheet") && !phone.shows("saves-screen")
        });
        self.play().unwrap().computed.start();
        self.until("it is computed", |phone| phone.frames() > 0);
    }

    /// Until the game has written its save, and has finished to.
    fn saves_by_itself(&mut self) {
        self.until("the game saved", |phone| {
            let list = phone.play().and_then(Play::timeline).map(|it| it.list());
            let mut list = list.unwrap_or_default().into_iter();
            list.any(|each| matches!(each, Listed::Entry(e) if e.cause == Cause::Saved))
        });
    }

    pub(super) fn leave(&mut self) {
        if !self.shows("sheet") {
            self.back();
        }
        self.press("leave-game");
        self.until("the home resumes it", |phone| {
            phone.play().is_none() && phone.is_home_back()
        });
        self.settle();
    }

    pub(super) fn open_saves(&mut self, from: &str) {
        self.press(from);
        self.until("the list is read", |phone| {
            let saves = phone.screen.state.saves.as_ref();
            saves.is_some_and(|saves| saves.rows.is_some())
        });
        self.settle();
    }

    pub(super) fn entries(&self) -> Vec<Entry> {
        let saves = self.screen.state.saves.as_ref().unwrap();
        let rows = saves.rows.as_ref().unwrap().all.iter();
        rows.filter_map(|row| match &row.listed {
            Listed::Entry(entry) => Some(entry.clone()),
            Listed::Unreadable { .. } => None,
        })
        .collect()
    }

    pub(super) fn entry(&self, cause: Cause) -> Entry {
        let found = self.entries().into_iter().find(|e| e.cause == cause);
        found.unwrap_or_else(|| panic!("no {cause:?} in {:?}", self.entries()))
    }

    /// Where the list says the player is.
    fn resumes(&self) -> Entry {
        let saves = self.screen.state.saves.as_ref().unwrap();
        let id = saves.rows.as_ref().unwrap().resumes.clone().unwrap();
        let mut entries = self.entries().into_iter();
        entries.find(|entry| entry.id == id).unwrap()
    }

    pub(super) fn take_snapshot(&mut self) {
        self.press("snapshot");
        self.until("it is kept", |phone| {
            phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
        });
    }

    fn said(&self) -> String {
        let saves = self.screen.state.saves.as_ref();
        saves.and_then(|s| s.said()).unwrap_or_default().to_owned()
    }

    pub(super) fn until_said(&mut self, words: &str) {
        self.until(&format!("“{words}”"), |phone| {
            phone.said().contains(words)
        });
        self.settle();
    }

    /// The frame of the game it was last brought back to, and how many times it was.
    pub(super) fn back_to(&self) -> (u32, usize) {
        let log = self.log();
        let all = log.lines().filter_map(|l| l.strip_prefix("back to frame "));
        let all: Vec<u32> = all.map(|frame| frame.parse().unwrap()).collect();
        (all.last().copied().unwrap_or_default(), all.len())
    }

    pub(super) fn pick(&mut self, file: Option<FileHandle>) {
        self.screen.resolve_file_dialog_handle(file).unwrap();
        self.frame();
    }

    fn import(&mut self, name: &str, bytes: Vec<u8>) {
        self.press("import-save");
        self.pick(Some(FileHandle::from_bytes(name, bytes)));
        self.until("it is done", |phone| !phone.said().is_empty());
        self.settle();
    }

    fn is_inside(&self, key: &str, (width, height): (f32, f32)) {
        let [x, y, w, h] = self.place(key);
        let inside = x >= 0.0 && y >= 0.0 && x + w <= width && y + h <= height;
        assert!(inside, "{key} at {:?} in {width}x{height}", [x, y, w, h]);
    }

    /// It is read as before, but its content is not what it was.
    fn spoil(&self, entry: &Entry) {
        let file = self.file_of(entry);
        let bytes = std::io::Cursor::new(std::fs::read(&file).unwrap());
        let mut zip = zip::ZipArchive::new(bytes).unwrap();
        let mut files = Vec::new();
        for at in 0..zip.len() {
            let mut each = zip.by_index(at).unwrap();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut each, &mut bytes).unwrap();
            if at > 0 {
                bytes.fill(0);
            }
            files.push((each.name().unwrap().to_string(), bytes));
        }
        assert_eq!(files[0].0, "entry.txt");
        let files: Vec<_> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
        std::fs::write(file, zip_of(&files)).unwrap();
    }

    fn damage(&self, entry: &Entry) {
        std::fs::write(self.file_of(entry), b"not an entry").unwrap();
    }

    fn file_of(&self, entry: &Entry) -> PathBuf {
        let games = std::fs::read_dir(self.folder.path().join("data/saves")).unwrap();
        for game in games.flatten() {
            for file in files_under(&game.path()) {
                if file.to_string_lossy().contains(&entry.id.to_string()) {
                    return file;
                }
            }
        }
        panic!("no file for {}", entry.id);
    }
}

fn files_under(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for file in std::fs::read_dir(folder).unwrap().flatten() {
        if file.path().is_dir() {
            all.extend(files_under(&file.path()));
        } else {
            all.push(file.path());
        }
    }
    all
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

// The menu.

#[test]
fn the_menu_fits_without_scrolling_in_both_orientations_and_stays_open_when_turned() {
    let keys = [
        "game-title",
        "resume-game",
        "snapshot",
        SAVES_IN_GAME,
        "change-keys-in-game",
        "reset-game",
        "leave-game",
    ];
    // The smallest phones, with the bars of the system.
    for (tall, safe) in [
        (PORTRAIT, [24.0, 0.0, 24.0, 0.0]),
        ((320.0, 568.0), [0.0; 4]),
        ((360.0, 640.0), [24.0, 0.0, 48.0, 0.0]),
    ] {
        let mut phone = Phone::playing(DS, tall);
        phone.screen.set_safe_area(safe);
        phone.back();
        for window in [tall, (tall.1, tall.0), tall] {
            phone.turn(window);
            for key in keys {
                phone.is_inside(key, window);
            }
        }
    }
}

#[test]
fn a_snapshot_is_taken_once_however_often_the_button_is_pressed() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    phone.update(|state, tx| {
        for _ in 0..5 {
            state.playing(tx, Play::snapshot);
        }
    });
    phone.until("it is said", |phone| {
        phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
    });
    phone.open_saves(SAVES_IN_GAME);
    let asked = phone
        .entries()
        .into_iter()
        .filter(|e| e.cause == Cause::Asked);
    assert_eq!(asked.count(), 1);
}

#[test]
fn a_snapshot_that_cannot_be_kept_is_said_and_the_game_goes_on() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    let games = phone.folder.path().join("data/saves");
    std::fs::remove_dir_all(&games).unwrap();
    std::fs::write(&games, "").unwrap();
    phone.press("snapshot");
    phone.until("it is said", |phone| {
        let notice = phone.screen.state.notice.as_deref().unwrap_or_default();
        notice.contains("The snapshot was not taken.")
    });
    let before = phone.frames();
    phone.press("resume-game");
    phone.until("the game goes on", |phone| phone.frames() > before);
}

#[test]
fn a_reset_asks_first_and_keeps_where_the_player_was() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.until("it played a little", |phone| phone.frames() > 30);
    phone.back();
    phone.press("reset-game");
    phone.settle();
    assert!(phone.shows("do-reset") && !phone.log().contains("reset"));
    // Android's back, then the button, change nothing.
    phone.back();
    assert!(phone.shows("leave-game") && !phone.shows("do-reset"));
    phone.press("reset-game");
    phone.settle();
    phone.press("cancel-reset");
    phone.settle();
    assert!(!phone.shows("sheet") && !phone.log().contains("reset"));

    phone.back();
    phone.press("reset-game");
    phone.settle();
    phone.update(|state, tx| {
        state.playing(tx, Play::reset);
        state.playing(tx, Play::reset);
    });
    phone.runs();
    assert_eq!(phone.log().matches("reset").count(), 1);
    assert_eq!(phone.screen.state.notice, Some(strings::WAS_KEPT.into()));
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    phone.entry(Cause::BeforeReset);
}

#[test]
fn a_reset_that_cannot_keep_where_the_player_is_does_not_happen() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    let games = phone.folder.path().join("data/saves");
    std::fs::remove_dir_all(&games).unwrap();
    std::fs::write(&games, "").unwrap();
    phone.press("reset-game");
    phone.settle();
    phone.press("do-reset");
    phone.until("it is said", |phone| {
        let notice = phone.screen.state.notice.as_deref().unwrap_or_default();
        notice.contains("The game goes on as it was.")
    });
    phone.settle();
    assert!(phone.shows("sheet") && !phone.log().contains("reset"));
}

// Going back.

#[test]
fn going_back_in_game_then_undoing_it_gives_the_same_moment_byte_for_byte() {
    let mut phone = Phone::playing(LATE, PORTRAIT);
    phone.back();
    phone.take_snapshot();
    phone.press("resume-game");
    phone.saves_by_itself();
    phone.until("it goes on", |phone| phone.frames() > 180);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    let old = phone.entry(Cause::Asked);
    let before = phone.entries();

    // Twice at once: the second finds the first under way.
    let to = old.id.clone();
    phone.update(move |state, tx| {
        state.go_back(Some(to.clone()), tx);
        state.go_back(Some(to), tx);
    });
    phone.runs();
    let (early, times) = phone.back_to();
    assert_eq!(times, 1);
    assert_eq!(phone.screen.state.notice, Some(strings::WAS_KEPT.into()));

    // Undone while the app is not on the screen: the game is there, and time does not go on.
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    let present = phone.entry(Cause::BeforeGoingBack);
    for each in &before {
        assert!(phone.entries().contains(each), "{each:?} was lost");
    }
    phone.seen(false);
    phone.go_back_to(&present);
    phone.until("it went back", |phone| phone.back_to().1 == 2);
    phone.until("the list is closed", |phone| !phone.shows("saves-screen"));
    assert!(phone.back_to().0 > early + 100);
    phone.update(|state, tx| state.playing(tx, Play::snapshot));
    phone.until("it is kept", |phone| {
        phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
    });
    phone.seen(true);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    let undone = phone.entry(Cause::Asked);
    assert_ne!(undone.id, old.id);
    assert_eq!((undone.sha256, undone.size), (present.sha256, present.size));
}

#[test]
fn going_back_from_the_home_then_undoing_it_loses_nothing() {
    let mut phone = Phone::at_home(LATE, PORTRAIT);
    phone.play_from_home();
    phone.back();
    phone.take_snapshot();
    phone.press("resume-game");
    phone.saves_by_itself();
    phone.until("it goes on", |phone| phone.frames() > 180);
    phone.leave();

    phone.open_saves(SAVES);
    let (old, left) = (phone.entry(Cause::Asked), phone.entry(Cause::Leaving));
    let before = phone.entries();
    phone.go_back_to(&old);
    phone.runs();
    let (early, _) = phone.back_to();
    assert_eq!(phone.screen.state.notice, Some(strings::WAS_KEPT.into()));
    phone.leave();

    phone.open_saves(SAVES);
    for each in &before {
        assert!(phone.entries().contains(each), "{each:?} was lost");
    }
    phone.go_back_to(&left);
    phone.runs();
    let (late, _) = phone.back_to();
    assert!(late > early + 100, "{late} then {early}");
    phone.leave();
    assert_eq!(phone.save().as_deref(), Some(&saved()[..]));

    // Nobody holds the saves any more.
    let timeline = phone.timeline_of(&phone.game_file());
    assert!(!timeline.list().is_empty());
}

#[test]
fn the_home_says_where_the_player_is_and_resumes_there_from_the_list() {
    let mut phone = Phone::at_home(EARLY, PORTRAIT);
    phone.play_from_home();
    phone.saves_by_itself();
    phone.leave();
    phone.open_saves(SAVES);
    let left = phone.entry(Cause::Leaving);
    let rows = phone.screen.state.saves.as_ref().unwrap().rows.clone();
    assert_eq!(rows.unwrap().resumes, Some(left.id.clone()));
    phone.go_back_to(&left);
    phone.runs();
    assert_eq!(phone.back_to().1, 1);
    assert_eq!(phone.screen.state.notice, None, "nothing was replaced");
}

#[test]
fn going_back_to_what_is_damaged_since_is_said_and_changes_nothing() {
    let mut phone = Phone::at_home(EARLY, PORTRAIT);
    phone.play_from_home();
    phone.back();
    phone.take_snapshot();

    // While the game runs.
    phone.open_saves(SAVES_IN_GAME);
    let old = phone.entry(Cause::Asked);
    phone.damage(&old);
    phone.go_back_to(&old);
    phone.until_said("Nothing changed: you are where you were.");
    assert_eq!(phone.back_to().1, 0);
    phone.back();
    assert!(phone.shows("sheet"), "still paused");
    phone.press("resume-game");
    phone.runs();
    phone.back();
    phone.take_snapshot();
    phone.press("resume-game");
    let before = phone.frames();
    phone.until("it goes on", |phone| phone.frames() > before + 10);
    phone.leave();

    // From the home.
    phone.open_saves(SAVES);
    let old = phone.entry(Cause::Asked);
    phone.damage(&old);
    phone.go_back_to(&old);
    phone.until_said("Nothing changed: you are where you were.");
    assert!(phone.play().is_none() && phone.shows("saves-screen"));
    let left = phone.entry(Cause::Leaving);
    phone.go_back_to(&left);
    phone.runs();
}

#[test]
fn a_game_that_cannot_go_on_ends_says_so_and_loses_nothing() {
    let mut phone = Phone::at_home(EARLY, PORTRAIT);
    phone.play_from_home();
    phone.leave();
    phone.press("resume");
    phone.runs();
    phone.saves_by_itself();
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    let save = phone.entry(Cause::Saved);
    // The game, and not the core: once loaded, Windows does not remove a library, and macOS starts it
    // again without its file.
    let file = phone.game_file();
    let away = file.with_extension("away");
    std::fs::rename(&file, &away).unwrap();
    phone.go_back_to(&save);
    phone.until("it is said", |phone| phone.shows("failed"));
    phone.settle();
    assert!(!phone.shows("saves-screen") && !phone.sounds());
    std::fs::rename(&away, &file).unwrap();
    phone.press("back-to-games");
    phone.until("the home is back", |phone| phone.shows("resume"));
    phone.settle();
    assert_eq!(phone.save(), Some(saved()));
    phone.open_saves(SAVES);
    let kept = phone.entry(Cause::BeforeGoingBack);
    assert_eq!(phone.resumes().sha256, kept.sha256);
    let times = phone.back_to().1;
    phone.back();
    phone.press("resume");
    phone.runs();
    assert_eq!(phone.back_to().1, times + 1);
}

#[test]
fn the_saves_close_at_once_and_leave_the_game_free_to_start() {
    let mut phone = Phone::at_home(EARLY, PORTRAIT);
    phone.play_from_home();
    phone.leave();
    phone.press(SAVES);
    phone.back();
    assert!(!phone.shows("saves-screen") && phone.shows("resume"));
    phone.open_saves(SAVES);
    phone.back();
    phone.press("resume");
    phone.runs();
}

// The list.

/// A game played once, then `count` saves brought to it.
pub(super) fn with_many(count: u32, window: (f32, f32)) -> Phone {
    let mut phone = Phone::at_home(EARLY, window);
    phone.play_from_home();
    phone.saves_by_itself();
    phone.leave();
    let timeline = phone.timeline_of(&phone.game_file());
    for each in 0..count {
        let mut save = vec![1; 512];
        save[..4].copy_from_slice(&each.to_le_bytes());
        timeline.import(&save).unwrap();
    }
    phone
}

#[test]
fn hundreds_of_entries_open_with_only_the_pictures_that_are_seen() {
    let mut phone = with_many(300, PORTRAIT);
    phone.open_saves(SAVES);
    assert!(phone.entries().len() > 300);
    let saves = phone.screen.state.saves.as_ref().unwrap();
    let asked = saves.pictures.as_ref().unwrap().count();
    assert!((1..40).contains(&asked), "{asked} pictures");
}

#[test]
fn turning_the_phone_keeps_the_list_open_at_the_same_place() {
    let mut phone = with_many(120, PORTRAIT);
    phone.open_saves(SAVES);
    phone.update(|_, tx| tx.scroll_to_y(LIST, 6000.0));
    phone.settle();
    let entries = phone.entries();
    let seen = |phone: &Phone, height: f32| -> Vec<usize> {
        let on_screen = |entry: &Entry| {
            let place = phone.screen.presented(&key_of(&entry.id));
            place.is_some_and(|([_, y, _, h], ..)| y >= 70.0 && y + h <= height)
        };
        let all = entries.iter().enumerate();
        all.filter(|(_, e)| on_screen(e))
            .map(|(at, _)| at)
            .collect()
    };
    let before = seen(&phone, PORTRAIT.1);
    assert!(before[0] > 20, "{before:?}");
    for _ in 0..3 {
        phone.turn(LANDSCAPE);
        let turned = seen(&phone, LANDSCAPE.1);
        let first = turned.first().copied().unwrap_or_default();
        assert!(before.contains(&first), "{before:?} then {turned:?}");
        phone.turn(PORTRAIT);
        assert_eq!(seen(&phone, PORTRAIT.1), before);
    }
}

#[test]
fn an_unreadable_entry_has_its_line_and_hurts_no_other() {
    let mut phone = with_many(2, PORTRAIT);
    phone.open_saves(SAVES);
    let hurt = phone.entries()[1].clone();
    let count = phone.entries().len();
    phone.damage(&hurt);
    phone.back();
    phone.open_saves(SAVES);
    assert_eq!(phone.entries().len(), count - 1);
    let saves = phone.screen.state.saves.as_ref().unwrap();
    assert_eq!(saves.rows.as_ref().unwrap().all.len(), count);
    let texts = phone.screen.elements();
    let says = |words: &str| {
        let mut all = texts.iter();
        all.any(|each| each.text.as_deref() == Some(words))
    };
    assert!(says(strings::UNREADABLE_ENTRY));
    let other = phone.entries()[0].clone();
    phone.go_back_to(&other);
    phone.runs();
}

#[test]
fn only_snapshots_remind_to_save_in_the_game() {
    let mut phone = Phone::playing(("a-game.gba", "save=8"), PORTRAIT);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    assert!(phone.shows("no-saves") && !phone.shows("save-in-game"));
    phone.back();
    phone.take_snapshot();
    phone.open_saves(SAVES_IN_GAME);
    assert!(phone.shows("save-in-game"));

    drop(phone);
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    assert!(!phone.shows("save-in-game"));
}

#[test]
fn an_entry_of_another_device_says_from_which() {
    let mut phone = with_many(0, PORTRAIT);
    let timeline = phone.timeline_of(&phone.game_file());
    let received = Received {
        id: EntryId::parse(&"ab".repeat(16)).unwrap(),
        from: "Living room".into(),
        time: std::time::SystemTime::now(),
        save: vec![3; 512],
    };
    timeline.receive(received).unwrap();
    drop(timeline);
    phone.open_saves(SAVES);
    let elements = phone.screen.elements();
    let mut texts = elements.iter().filter_map(|each| each.text.as_deref());
    assert!(texts.any(|text| text == "Made on Living room"));
}

// Files of other apps.

#[test]
fn an_imported_save_joins_the_list_and_the_game_does_not_change() {
    let mut phone = with_many(0, PORTRAIT);
    let before = phone.save();
    phone.open_saves(SAVES);
    let count = phone.entries().len();
    // Without a path, as on Android.
    phone.import("other.sav", vec![1; 512]);
    assert_eq!(phone.said(), strings::IMPORTED);
    assert_eq!(phone.entries().len(), count + 1);
    phone.import("other.zip", zip_of(&[("folder/other.srm", &[2; 512])]));
    assert_eq!(phone.said(), strings::IMPORTED);
    phone.import("again.sav", vec![1; 512]);
    assert_eq!(phone.said(), strings::ALREADY_IN_LIST);
    assert_eq!(phone.entries().len(), count + 2);
    assert_eq!(phone.save(), before);

    let brought = phone.entry(Cause::Imported);
    phone.go_back_to(&brought);
    phone.runs();
    phone.leave();
    assert_eq!(phone.save(), Some(vec![2; 512]));
}

#[test]
fn a_file_that_is_no_save_is_refused_in_plain_words() {
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    let count = phone.entries().len();
    let several = zip_of(&[("a.sav", &[1; 512]), ("b.sav", &[2; 512])]);
    let cases = [
        ("photo.sav", vec![1; 5000], "Nothing was added."),
        ("several.zip", several, "The zip holds several saves."),
        ("film.sav", vec![0; 17 << 20], strings::TOO_LARGE_SAVE),
    ];
    for (name, bytes, why) in cases {
        phone.import(name, bytes);
        assert!(phone.said().contains(why), "{name}: {}", phone.said());
        assert_eq!(phone.entries().len(), count);
    }
    // The player changes their mind: nothing is said, and they can ask again.
    phone.press("import-save");
    phone.pick(None);
    phone.settle();
    assert_eq!(phone.said(), "");
    phone.import("other.sav", vec![1; 512]);
    assert_eq!(phone.said(), strings::IMPORTED);
}

#[test]
fn an_export_writes_the_save_as_the_game_has_it() {
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    let save = phone.entry(Cause::Saved);
    assert_eq!(save.kind, Kind::Save);
    let snapshot = phone.entry(Cause::Leaving);
    assert!(!phone.shows(&export_key(&snapshot.id)));
    phone.choose(&save);
    phone.press(&export_key(&save.id));
    let (kind, options) = phone.screen.file_dialog().unwrap();
    assert_eq!(kind, FileDialogKind::Save);
    assert_eq!(options.file_name.as_deref(), Some("Comet Drift.sav"));
    let to = phone.folder.path().join("exported.sav");
    phone.pick(Some(FileHandle::from_path(&to)));
    phone.until_said(strings::EXPORTED);
    assert_eq!(std::fs::read(&to).unwrap(), saved());

    // A folder that is not there: said, and nothing else.
    phone.choose(&save);
    phone.press(&export_key(&save.id));
    let nowhere = phone.folder.path().join("nowhere/exported.sav");
    phone.pick(Some(FileHandle::from_path(nowhere)));
    phone.until_said("The save was not exported.");
}

// With each way to press.

#[test]
fn the_whole_way_with_the_gamepad_alone() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.plug();
    phone.hit(Control::Middle);
    assert_eq!(phone.focus(), "resume-game");
    phone.go_to("snapshot");
    phone.hit(Control::East);
    phone.until("it is kept", |phone| {
        phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
    });
    phone.go_to(SAVES_IN_GAME);
    // Turned with the menu open, the focus stays.
    phone.turn(LANDSCAPE);
    assert_eq!(phone.focus(), SAVES_IN_GAME);
    phone.turn(PORTRAIT);
    phone.hit(Control::East);
    phone.until("the list", |phone| phone.focus().starts_with("go-"));
    phone.hit(Control::South);
    assert!(phone.shows("sheet") && !phone.shows("saves-screen"));
    assert_eq!(phone.focus(), SAVES_IN_GAME);
    phone.hit(Control::East);
    phone.until("the list", |phone| phone.focus().starts_with("go-"));
    phone.hit(Control::East);
    phone.runs();
    assert_eq!(phone.back_to().1, 1);

    phone.hit(Control::Middle);
    phone.go_to("reset-game");
    phone.hit(Control::East);
    assert_eq!(phone.focus(), "cancel-reset");
    phone.hit(Control::East);
    assert!(!phone.shows("sheet") && !phone.log().contains("reset"));
}

#[test]
fn the_whole_way_with_the_keyboard_alone() {
    let mut phone = Phone::playing(GBA, DESKTOP);
    phone.key(PhysicalKeyCode::KeyA, true);
    phone.key(PhysicalKeyCode::KeyA, false);
    let key = |phone: &mut Phone, name: Typed| {
        phone.screen.key(KeyEvent::from(name));
        phone.settle();
    };
    key(&mut phone, Typed::Escape);
    assert!(phone.shows("sheet"));
    key(&mut phone, Typed::Down);
    assert_eq!(phone.focus(), "snapshot");
    key(&mut phone, Typed::Enter);
    phone.until("it is kept", |phone| {
        phone.screen.state.notice == Some(strings::SNAPSHOT_KEPT.into())
    });
    key(&mut phone, Typed::Down);
    key(&mut phone, Typed::Enter);
    phone.until("the list", |phone| phone.focus().starts_with("go-"));
    key(&mut phone, Typed::Escape);
    assert!(phone.shows("sheet") && !phone.shows("saves-screen"));
}

#[test]
fn androids_back_closes_what_is_on_top_and_never_the_game() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    phone.back();
    assert!(!phone.shows("saves-screen") && phone.shows("sheet"));
    phone.back();
    assert!(!phone.shows("sheet") && phone.play().is_some());
}

// Where the player is.

#[test]
fn a_snapshot_then_leaving_resumes_at_that_moment() {
    // The game saves more than ten seconds after it was first left.
    let late = ("Comet Drift.gba", "save=512\nwrite=720-728");
    let mut phone = Phone::at_home(late, PORTRAIT);
    let mut waits = [false, true].into_iter();
    phone.play_from_home();
    loop {
        // Without an earlier place where it was left, then with one, older than the save.
        let is_late = waits.next();
        if is_late == Some(true) {
            phone.saves_by_itself();
        }
        phone.back();
        phone.take_snapshot();
        phone.leave();
        phone.open_saves(SAVES);
        let asked = phone.entry(Cause::Asked);
        assert_eq!(phone.resumes().sha256, asked.sha256);
        phone.back();
        let times = phone.back_to().1;
        phone.press("resume");
        phone.runs();
        assert_eq!(phone.back_to().1, times + 1);
        if is_late == Some(true) {
            assert!(phone.back_to().0 > 720);
            return;
        }
    }
}

#[test]
fn going_back_or_restarting_then_leaving_at_once_resumes_there() {
    let mut phone = Phone::at_home(EARLY, PORTRAIT);
    phone.play_from_home();
    phone.back();
    phone.take_snapshot();
    phone.press("resume-game");
    let before = phone.frames();
    phone.until("it goes on", |phone| phone.frames() > before + 20);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    let old = phone.entry(Cause::Asked);
    // Time does not go on while the app is not on the screen.
    phone.seen(false);
    phone.go_back_to(&old);
    phone.until("the list is closed", |phone| !phone.shows("saves-screen"));
    phone.leave();
    phone.open_saves(SAVES);
    assert_eq!(phone.resumes().sha256, old.sha256);
    phone.back();
    phone.seen(true);

    phone.press("resume");
    phone.runs();
    phone.back();
    phone.press("reset-game");
    phone.settle();
    phone.seen(false);
    phone.press("do-reset");
    phone.until("it restarted", |phone| phone.log().contains("reset"));
    phone.until("it is said", |phone| {
        phone.screen.state.notice == Some(strings::WAS_KEPT.into())
    });
    phone.leave();
    phone.open_saves(SAVES);
    assert_eq!(phone.resumes().cause, Cause::Leaving);
    phone.back();
    phone.seen(true);
    phone.press("resume");
    phone.runs();
    assert_eq!(phone.back_to().0, 0);
}

#[test]
fn where_the_player_was_that_cannot_be_opened_is_said_from_the_home_and_from_the_list() {
    for from_list in [false, true] {
        let mut phone = Phone::at_home(EARLY, PORTRAIT);
        phone.play_from_home();
        phone.saves_by_itself();
        phone.leave();
        phone.open_saves(SAVES);
        let left = phone.resumes();
        phone.spoil(&left);
        if from_list {
            phone.go_back_to(&left);
        } else {
            phone.back();
            phone.press("resume");
        }
        phone.runs();
        assert_eq!(phone.back_to().1, 0);
        assert_eq!(
            phone.screen.state.notice,
            Some(strings::NOT_WHERE_LEFT.into())
        );
    }
}

#[test]
fn coming_back_to_the_app_reads_the_list_again() {
    let mut phone = Phone::playing(GBA, PORTRAIT);
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    assert!(phone.entries().iter().all(|e| e.cause != Cause::Leaving));
    phone.seen(false);
    phone.seen(true);
    phone.until("where it was left is in the list", |phone| {
        phone.entries().iter().any(|e| e.cause == Cause::Leaving)
    });
}

// A file that is slow, or that cannot be written.

/// Answers once it is told to; what is written stops halfway.
struct Slow(Mutex<Option<std::sync::mpsc::Receiver<()>>>);

impl rune::FileHandleProvider for Slow {
    fn reader(&self) -> std::io::Result<Box<dyn std::io::Read + Send>> {
        let answer = self.0.lock().unwrap().take().unwrap();
        let _ = answer.recv();
        Ok(Box::new(std::io::Cursor::new(vec![1; 512])))
    }

    fn writer(&self) -> std::io::Result<Box<dyn Write + Send>> {
        struct Half(usize);
        impl Write for Half {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.0 > 0 {
                    return Err(std::io::Error::other("no space left"));
                }
                self.0 = (bytes.len() / 2).max(1);
                Ok(self.0)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        Ok(Box::new(Half(0)))
    }
}

#[test]
fn a_slow_file_does_not_hold_the_saves_once_the_screen_is_closed() {
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    phone.press("import-save");
    let (answer, waits) = std::sync::mpsc::channel();
    let slow = Slow(Mutex::new(Some(waits)));
    phone.pick(Some(FileHandle::from_provider("slow.sav", slow)));
    phone.settle();
    phone.back();
    phone.press("resume");
    phone.runs();
    drop(answer);
    phone.settle();
    phone.back();
    phone.open_saves(SAVES_IN_GAME);
    assert!(phone.entries().iter().all(|e| e.cause != Cause::Imported));
}

#[test]
fn the_file_picker_answers_the_screen_that_asked_and_no_other() {
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    phone.press("import-save");
    phone.back();
    phone.open_saves(SAVES);
    let count = phone.entries().len();
    phone.pick(Some(FileHandle::from_bytes("late.sav", vec![1; 512])));
    std::thread::sleep(Duration::from_millis(200));
    phone.settle();
    assert_eq!((phone.said().as_str(), phone.entries().len()), ("", count));
}

#[test]
fn an_export_that_stops_halfway_says_that_the_file_may_be_incomplete() {
    let mut phone = with_many(0, PORTRAIT);
    phone.open_saves(SAVES);
    let save = phone.entry(Cause::Saved);
    phone.choose(&save);
    phone.press(&export_key(&save.id));
    let half = Slow(Mutex::new(None));
    phone.pick(Some(FileHandle::from_provider("half.sav", half)));
    phone.until_said("the file may be incomplete");
}

#[test]
fn a_clock_set_back_leaves_where_you_are_the_right_one_and_the_list_opens_on_it() {
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        let mut phone = Phone::after_a_game(window);
        let file = phone.game_file();
        // Weeks of saves dated after the one the game is about to leave behind.
        let timeline = phone.timeline_of(&file);
        for day in 1..=20_u8 {
            let received = Received {
                id: EntryId::parse(&format!("{day:032x}")).unwrap(),
                from: "Living room".into(),
                time: SystemTime::now() + Duration::from_secs(u64::from(day) * 86_400),
                save: vec![day; 512],
            };
            timeline.receive(received).unwrap();
        }
        drop(timeline);
        phone.open_saves(SAVES);
        let here = phone.resumes();
        assert_eq!(here.cause, Cause::Leaving);
        assert!(phone.entries().len() > 20, "nothing is dropped");
        assert_ne!(phone.entries()[0].id, here.id, "it is not at the top");
        assert_eq!(phone.focus(), go_key(&here.id), "in {window:?}");
        phone.is_inside(&go_key(&here.id), window);
        phone.is_inside(&key_of(&here.id), window);
    }
}
