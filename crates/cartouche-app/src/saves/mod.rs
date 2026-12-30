//! The saves of a game: one list, and going back to any of its entries. It is over the home when
//! the game does not run, and over the paused game when it does.

pub(crate) mod list;
pub(crate) mod pictures;
pub(crate) mod view;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use cartouche_core::layout::Console;
use cartouche_core::{EntryId, Timeline};
use cartouche_library::Key;
use rune::{
    FileDialogOptions, FileHandle, FileHandleResult, LiveRegion, Pixels, ScrollAnchor, ScrollPos,
    Tx,
};

use crate::home::{Screen, State};
use crate::library::{Game, Place};
use crate::looks::Subject;
use crate::palette::Palette;
use crate::play::{Answer, Asked, Start};
use crate::strings;
use list::{Clerk, Did, Job, Rows, key_of};
use pictures::Pictures;

/// The list, by its name on the screen, and what opens it from the menu of a game.
pub(crate) const LIST: &str = "saves-list";
pub(crate) const SAVES_IN_GAME: &str = "saves-in-game";
/// On the home, on the card of the last game.
pub(crate) const SAVES: &str = "saves";
const GRID: &str = "saves-grid";
const DAYS: &str = "saves-days";
const IMPORT: &str = "import-save";

pub(crate) struct Saves {
    title: String,
    /// What to play, when it is not being played.
    game: Option<(PathBuf, Option<Key>)>,
    /// They are open here, and nowhere else.
    opened: Option<(Console, Timeline)>,
    clerk: Clerk,
    /// What a file picker answers to: this screen, and not the next one.
    this: Rc<()>,
    /// `None` until they are read.
    pub(crate) rows: Option<Rc<Rows>>,
    pub(crate) pictures: Option<Pictures>,
    /// How the game looks, and its colours.
    subject: Subject,
    pub(crate) palette: Palette,
    /// The entry that is open, once the player chose one.
    chosen: Option<EntryId>,
    /// The day the list is at.
    day: Cell<usize>,
    doing: Option<Doing>,
    /// What came of the last thing asked, until the next one.
    said: Option<String>,
    /// The window the view last used. The view only has `&State`.
    window: Cell<(f32, f32)>,
    placed: Placed,
}

/// Where the player is in the list, which a rotation does not change.
#[derive(Default)]
struct Placed {
    /// `None` at its start.
    place: Option<ScrollAnchor>,
    window: Option<(f32, f32)>,
    /// The list is being put at `place`: what it says next is not the player's scroll.
    putting: bool,
}

/// What goes on: nothing else is asked meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Doing {
    /// To an entry, or to where the game was left.
    GoingBack(Option<EntryId>),
    Importing,
    Exporting,
}

impl Saves {
    pub(crate) fn poll(&mut self) -> (bool, Option<Told>) {
        let mut changed = self.pictures.as_ref().is_some_and(Pictures::advance);
        let mut told = None;
        while let Some(did) = self.clerk.take() {
            changed = true;
            match did {
                Did::Opened(Ok(opened)) => self.opened = Some(opened),
                Did::Opened(Err(why)) => told = Some(Told::Said(strings::saves_unreadable(&why))),
                Did::Read(rows) => {
                    if self.rows.is_none() {
                        told = Some(Told::Shown);
                    }
                    self.rows = Some(Rc::new(rows));
                    // One that arrives later must not come under the finger in its place.
                    self.chosen = self.chosen().cloned();
                }
                Did::Imported { result, was_there } => {
                    self.doing = None;
                    told = Some(match result {
                        Ok(id) => Told::Imported { id, was_there },
                        Err(why) => Told::Said(strings::not_imported(&why)),
                    });
                }
                Did::Exported(result) => {
                    self.doing = None;
                    told = Some(Told::Said(match result {
                        Ok(()) => strings::EXPORTED.into(),
                        Err(why) => why,
                    }));
                }
            }
        }
        (changed, told)
    }

    /// The entry that is open: where the player is at first, until they choose.
    pub(crate) fn chosen(&self) -> Option<&EntryId> {
        let rows = self.rows.as_ref()?;
        let chosen = self.chosen.as_ref();
        chosen
            .filter(|id| rows.entry(id).is_some())
            .or_else(|| rows.opens_on())
    }

    /// Where it goes back to, and what both moments look like: the one of now, when it has a
    /// picture, then the other one.
    pub(crate) fn rewinds(&self) -> Option<Option<[Pixels; 2]>> {
        let Some(Doing::GoingBack(Some(to))) = &self.doing else {
            return None;
        };
        let pictures = self.pictures.as_ref();
        let get = |id: &EntryId| pictures.and_then(|pictures| pictures.get(id));
        let now = self.rows.as_ref().and_then(|rows| rows.resumes.as_ref());
        let (now, then) = (now.and_then(get), get(to));
        // The first one may still be on its way.
        let is_all = pictures.is_some_and(Pictures::is_settled);
        Some(
            then.filter(|_| is_all)
                .map(|then| [now.unwrap_or_else(|| then.clone()), then]),
        )
    }

    /// The game is on its way to another moment.
    pub(crate) fn is_moving(&self) -> bool {
        matches!(self.doing, Some(Doing::GoingBack(_)))
    }

    /// As while the game goes there, for as long as a test wants.
    #[cfg(test)]
    pub(crate) fn pretend(&mut self, to: Option<EntryId>) {
        self.doing = to.map(|to| Doing::GoingBack(Some(to)));
    }

    #[cfg(test)]
    pub(crate) fn day(&self) -> usize {
        self.day.get()
    }

    #[cfg(test)]
    pub(crate) fn said(&self) -> Option<&str> {
        self.said.as_deref()
    }

    pub(crate) fn is_settled(&self) -> bool {
        let has_pictures = self.pictures.as_ref().is_none_or(Pictures::is_settled);
        self.rows.is_some() && has_pictures
    }
}

/// What `State` does of an answer.
pub(crate) enum Told {
    /// The list is there for the first time.
    Shown,
    Said(String),
    Imported {
        id: EntryId,
        was_there: bool,
    },
}

impl State {
    /// Something is over the home or over the game: it takes the keys and the gamepad.
    pub(crate) fn is_covered(&self) -> bool {
        self.controls.screen.is_some() || self.saves.is_some()
    }

    /// The saves of a game that does not run.
    pub(crate) fn open_saves_of(&mut self, game: &Game, tx: &mut Tx) {
        let (Some(machine), Some(waker)) = (&self.machine, self.waker.clone()) else {
            return self.say(strings::NO_SAVES_YET, tx);
        };
        let Place::OnDevice(Some(file)) = &game.place else {
            return self.say(strings::SAVES_ELSEWHERE, tx);
        };
        let clerk = Clerk::new(None, waker);
        clerk.ask(Job::Open(file.clone(), machine.folders.clone()));
        let looks = (Subject::of(game), self.palette_of(game));
        let played = Some((file.clone(), game.key));
        self.open_saves(game.title.clone(), looks, played, clerk);
    }

    /// The same, with this entry open.
    pub(crate) fn open_saves_at(&mut self, game: &Game, id: EntryId, tx: &mut Tx) {
        self.open_saves_of(game, tx);
        if let Some(saves) = &mut self.saves {
            saves.chosen = Some(id);
        }
    }

    /// The saves of the game that is paused.
    pub(crate) fn open_saves_in_game(&mut self, tx: &mut Tx) {
        let (Screen::Play(play), Some(waker)) = (&self.screen, self.waker.clone()) else {
            return;
        };
        let Some(timeline) = play.timeline() else {
            return;
        };
        let title = play.title().to_owned();
        let clerk = Clerk::new(Some(timeline.clone()), waker.clone());
        clerk.ask(Job::Read);
        let looks = (self.played_subject(play), play.palette);
        self.open_saves(title, looks, None, clerk);
        if let Some(saves) = &mut self.saves {
            saves.pictures = Some(Pictures::new(timeline, waker));
        }
        tx.blur();
    }

    fn open_saves(
        &mut self,
        title: String,
        (subject, palette): (Subject, Palette),
        game: Option<(PathBuf, Option<Key>)>,
        clerk: Clerk,
    ) {
        self.notice = None;
        self.saves = Some(Saves {
            title,
            game,
            opened: None,
            clerk,
            this: Rc::new(()),
            rows: None,
            pictures: None,
            subject,
            palette,
            chosen: None,
            day: Cell::new(0),
            doing: None,
            said: None,
            window: Cell::default(),
            placed: Placed::default(),
        });
    }

    /// Opens an entry of the list. Nothing else happens until its button is pressed.
    pub(crate) fn choose_save(&mut self, id: &EntryId, tx: &mut Tx) {
        let Some(saves) = &mut self.saves else {
            return;
        };
        saves.chosen = Some(id.clone());
        if self.controls.by_pad || tx.by_keys() {
            tx.focus_when_shown(view::go_key(id), true);
        }
        tx.scroll_into_view(key_of(id));
        // For the picture the view is about to ask.
        tx.wake_after(Duration::ZERO);
    }

    /// The list goes to one of its days.
    pub(crate) fn show_day(&mut self, day: usize, tx: &mut Tx) {
        let Some(saves) = &mut self.saves else {
            return;
        };
        saves.day.set(day);
        tx.scroll_key_to(view::day_key(day), 0.0);
    }

    /// Back to the home, or to the menu of the game.
    pub(crate) fn back_from_saves(&mut self, tx: &mut Tx) {
        if self.saves.as_ref().is_none_or(Saves::is_moving) {
            return;
        }
        self.saves = None;
        let opener = match &mut self.screen {
            Screen::Play(_) => SAVES_IN_GAME.into(),
            Screen::Game(page) => page.back_from_saves(),
            _ => SAVES.to_owned(),
        };
        tx.focus_when_shown(opener, self.controls.by_pad);
    }

    /// The list moved, or its window changed.
    pub(crate) fn saves_scrolled(&mut self, at: ScrollPos, tx: &mut Tx) {
        let Some(saves) = &mut self.saves else {
            return tx.live_only();
        };
        if at.offset[1] > 0.0 || saves.day.replace(0) == 0 {
            tx.live_only();
        }
        let window = Some(saves.window.get());
        let placed = &mut saves.placed;
        let is_turned = placed.window.is_some() && placed.window != window;
        placed.window = window;
        if is_turned {
            if let Some(place) = placed.place.clone() {
                placed.putting = true;
                tx.scroll_to_anchor(place);
            }
        } else if !std::mem::take(&mut placed.putting) {
            if at.offset[1] <= 0.0 {
                placed.place = None;
                return;
            }
            // At its end the last days may never come to the top.
            let is_end = at.offset[1] >= at.max[1] - 1.0;
            tx.read_anchor(GRID, move |s: &mut State, anchor, tx| {
                let Some((saves, (key, top))) = s.saves.as_mut().zip(anchor) else {
                    return tx.live_only();
                };
                let day = saves.rows.as_ref().and_then(|rows| rows.day_of(&key));
                let place = ScrollAnchor::from_viewport_offset(key, top.into());
                saves.placed.place = Some(place);
                match day {
                    Some(day) if !is_end && saves.day.replace(day) != day => {}
                    _ => tx.live_only(),
                }
            });
        }
    }

    fn say_in_saves(&mut self, words: String, tx: &mut Tx) {
        tx.announce(words.as_str(), LiveRegion::Polite);
        if let Some(saves) = &mut self.saves {
            saves.said = Some(words);
        }
    }

    /// Goes back to an entry, or with `None` to where the game was left, once: a second press
    /// finds the first under way.
    pub(crate) fn go_back(&mut self, to: Option<EntryId>, tx: &mut Tx) {
        let Some(saves) = self.saves.as_mut().filter(|saves| saves.doing.is_none()) else {
            return;
        };
        saves.said = None;
        if let Some((file, key)) = saves.game.clone() {
            let Some(opened) = saves.opened.clone() else {
                return;
            };
            saves.doing = Some(Doing::GoingBack(to.clone()));
            let share = self.share_of(key);
            // The game starts under the list, which leaves once it runs.
            let starts = self.start_game(
                Start {
                    file,
                    saves: Some(opened),
                    from: to,
                    share,
                },
                tx,
            );
            if !starts {
                if let Some(saves) = &mut self.saves {
                    saves.doing = None;
                }
                return;
            }
            self.played_key = key;
            let title = self.saves.as_ref().map(|saves| saves.title.clone());
            let palette = self.library.as_ref().and_then(|library| {
                let mut games = library.games().iter();
                let is_it = |game: &&Game| key.is_some() && game.key == key;
                games.find(is_it).map(|game| self.palette_of(game))
            });
            if let (Screen::Play(play), Some(title)) = (&mut self.screen, title) {
                play.set_title(&title);
                if let Some(palette) = palette {
                    play.set_palette(palette);
                }
            }
        } else if let (Screen::Play(play), Some(id)) = (&mut self.screen, to)
            && play.go_back(id.clone())
        {
            saves.doing = Some(Doing::GoingBack(Some(id)));
        }
    }

    /// The game that starts under the list runs, or could not go there: then all is as it was.
    /// Returns whether the view changed.
    pub(crate) fn poll_going_back(&mut self, tx: &mut Tx) -> bool {
        let (Some(saves), Screen::Play(play)) = (&mut self.saves, &self.screen) else {
            return false;
        };
        let Some(Doing::GoingBack(to)) = saves.doing.clone() else {
            return false;
        };
        if saves.game.is_none() {
            return false;
        }
        // It may ask something before it runs.
        if play.has_started() || play.is_asking() {
            let was_somewhere = saves
                .rows
                .as_ref()
                .is_some_and(|rows| rows.resumes.is_some());
            self.saves = None;
            self.played(tx);
            if to.is_some() && was_somewhere {
                self.say(strings::WAS_KEPT, tx);
            }
            return true;
        }
        let Some(why) = play.failure().map(strings::not_gone_back) else {
            return false;
        };
        saves.doing = None;
        saves.clerk.ask(Job::Read);
        self.end_game(tx);
        self.say_in_saves(why, tx);
        true
    }

    /// The game did what it was asked, or says why it did not.
    pub(crate) fn answered(&mut self, (asked, result): Answer, tx: &mut Tx) {
        match (asked, result) {
            (Asked::Snapshot, Ok(())) => self.say(strings::SNAPSHOT_KEPT, tx),
            (Asked::Snapshot, Err(why)) => self.say(strings::not_kept(&why), tx),
            (Asked::Reset | Asked::GoBack, Ok(())) => {
                self.saves = None;
                self.played(tx);
                self.say(strings::WAS_KEPT, tx);
            }
            (Asked::Reset, Err(why)) => {
                self.played(tx);
                self.say(strings::not_reset(&why), tx);
            }
            (Asked::GoBack, Err(why)) => {
                if let Some(saves) = &mut self.saves {
                    saves.doing = None;
                    // Where the player is may have been kept before it failed.
                    saves.clerk.ask(Job::Read);
                }
                let words = strings::not_gone_back(&why);
                if self.saves.is_some() {
                    self.say_in_saves(words, tx);
                } else {
                    // It was the save of the server, offered over the game.
                    self.say(words, tx);
                }
            }
        }
    }

    // Files of other apps.

    pub(crate) fn pick_save(&mut self, tx: &mut Tx) {
        let Some(saves) = &mut self.saves else {
            return;
        };
        if saves.doing.is_some() || saves.rows.is_none() {
            return;
        }
        saves.said = None;
        let options = FileDialogOptions {
            title: strings::IMPORT_SAVE.into(),
            ..FileDialogOptions::default()
        }
        .filter(strings::SAVE_FILES, &["sav", "srm", "dsv", "zip"]);
        let asker = Rc::downgrade(&saves.this);
        tx.pick_file(
            options,
            move |s: &mut State, picked: FileHandleResult, tx| {
                s.with_file(&asker, picked, Doing::Importing, Job::Import, tx);
            },
        );
    }

    pub(crate) fn pick_export(&mut self, id: EntryId, tx: &mut Tx) {
        let Some(saves) = &mut self.saves else {
            return;
        };
        if saves.doing.is_some() {
            return;
        }
        saves.said = None;
        let options = FileDialogOptions {
            title: strings::EXPORT_SAVE.into(),
            file_name: Some(format!("{}.sav", crate::games::safe_name(&saves.title))),
            ..FileDialogOptions::default()
        }
        .filter(strings::SAVE_FILES, &["sav"]);
        let asker = Rc::downgrade(&saves.this);
        tx.pick_save_file(
            options,
            move |s: &mut State, picked: FileHandleResult, tx| {
                let updates = s.updates.clone();
                let export = |file| Job::Export(id, file, updates);
                s.with_file(&asker, picked, Doing::Exporting, export, tx);
            },
        );
    }

    /// The player chose a file, or changed their mind.
    fn with_file(
        &mut self,
        asker: &Weak<()>,
        picked: FileHandleResult,
        doing: Doing,
        job: impl FnOnce(FileHandle) -> Job,
        tx: &mut Tx,
    ) {
        let asker = asker.upgrade();
        let is_it = |saves: &Saves| asker.is_some_and(|asker| Rc::ptr_eq(&asker, &saves.this));
        if !self.saves.as_ref().is_some_and(is_it) {
            return;
        }
        match picked {
            Ok(Some(file)) => {
                // Something else may have been asked while the picker was open.
                if let Some(saves) = self.saves.as_mut().filter(|saves| saves.doing.is_none()) {
                    saves.doing = Some(doing);
                    saves.clerk.ask(job(file));
                }
            }
            Ok(None) => {}
            Err(_) => self.say_in_saves(strings::NO_PICKER.into(), tx),
        }
    }

    /// Called at each image; returns whether the view changed.
    pub(crate) fn poll_saves(&mut self, tx: &mut Tx) -> bool {
        let added = matches!(&self.screen, Screen::Play(play) if play.take_added());
        let Some(saves) = &mut self.saves else {
            return false;
        };
        if added {
            saves.clerk.ask(Job::Read);
        }
        let (mut changed, told) = saves.poll();
        if let (None, Some((_, timeline)), Some(waker)) =
            (&saves.pictures, &saves.opened, &self.waker)
        {
            saves.pictures = Some(Pictures::new(timeline.clone(), waker.clone()));
            changed = true;
        }
        match told {
            None => {}
            Some(Told::Shown) => {
                let first = saves.chosen();
                // It may be far down the list, after a clock was set back.
                if let Some(id) = first {
                    tx.scroll_into_view(key_of(id));
                }
                let first = first.map_or_else(|| IMPORT.into(), view::go_key);
                tx.focus_when_shown(first, self.controls.by_pad);
                // For the pictures the view is about to ask.
                tx.wake_after(Duration::ZERO);
            }
            Some(Told::Said(words)) => self.say_in_saves(words, tx),
            Some(Told::Imported { id, was_there }) => {
                saves.chosen = Some(id.clone());
                // The list first: the entry is on it by then.
                tx.scroll_key_to(key_of(&id), 0.0);
                tx.focus_when_shown(view::go_key(&id), self.controls.by_pad);
                let words = if was_there {
                    strings::ALREADY_IN_LIST
                } else {
                    strings::IMPORTED
                };
                self.say_in_saves(words.into(), tx);
            }
        }
        changed
    }
}
