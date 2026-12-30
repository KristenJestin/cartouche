//! An app that is replaced is stopped without a word: what a game leaves is written before.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};

use cartouche_core::Cause;
use rune::FileHandle;
use sha2::{Digest, Sha256};

use super::saves::with_many;
use super::*;
use crate::saves::SAVES;
use crate::saves::view::{export_key, go_key};
use crate::update::{Installer, Place, Step, Updates};

const APK: &[u8] = b"a whole new version, made up";

/// What the save holds after the 60 frames that write it, and not before.
const FINISHED: [u8; 8] = [0x5d, 0x5d, 0x5d, 0x5d, 0x5c, 0x5c, 0x5c, 0x5c];

/// Stands for Android: stops the app as soon as it has the file, so what the disk holds then is
/// all that is left of the game.
struct System {
    saves: PathBuf,
    found: Arc<Mutex<Vec<Option<Vec<u8>>>>>,
    prepared: Arc<AtomicBool>,
}

impl Installer for System {
    fn prepare(&self, _: &Path) -> Result<(), String> {
        self.prepared.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn install(&self, _: &Path) -> Result<(), String> {
        let game = std::fs::read_dir(&self.saves).unwrap().flatten().next();
        let save = game.and_then(|game| std::fs::read(game.path().join("game.sav")).ok());
        self.found.lock().unwrap().push(save);
        Ok(())
    }
}

/// An update that is offered, its file downloaded already: nobody is asked anything.
fn offered(phone: &Phone, system: System) -> Updates {
    let folder = phone.folder.path();
    let place = Place {
        memory: folder.join("updates.json"),
        download: folder.join("update"),
    };
    std::fs::create_dir(&place.download).unwrap();
    std::fs::write(place.download.join("cartouche.apk"), APK).unwrap();
    let (size, sum) = (APK.len(), format!("{:x}", Sha256::digest(APK)));
    let memory = format!(
        r#"{{"offer":{{"version":"0.2.0","url":"http://127.0.0.1:9","size":{size},"sha256":"{sum}"}}}}"#
    );
    std::fs::write(&place.memory, memory).unwrap();
    let updates = Updates::new(
        "0.1.0".parse().unwrap(),
        "http://127.0.0.1:9",
        place,
        system,
    );
    assert!(matches!(updates.step(), Step::Offered(_)));
    updates
}

#[test]
fn the_save_of_a_game_is_written_before_the_app_is_replaced() {
    // The player leaves in the middle of a save, which the game ends first.
    let mut phone = Phone::opening(("a-game.gba", "save=8\nwrite=0-60"), PORTRAIT, true);
    let (found, prepared) = (Arc::default(), Arc::<AtomicBool>::default());
    let system = System {
        saves: phone.folder.path().join("data/saves"),
        found: Arc::clone(&found),
        prepared: prepared.clone(),
    };
    let updates = offered(&phone, system);
    let ours = updates.clone();
    phone
        .app
        .update(move |state, _| state.updates = Some(updates));
    phone.frame();
    phone.play().unwrap().computed.start();
    phone.until("the game runs", |phone| phone.frames() > 0);
    ours.install();
    std::thread::sleep(Duration::from_millis(100));
    assert!(!prepared.load(Ordering::Relaxed), "during the game");
    assert!(found.lock().unwrap().is_empty(), "during the game");

    phone.app.update(|state, tx| state.close_game(tx));
    phone.until("the system has the new version", |_| {
        !found.lock().unwrap().is_empty()
    });
    assert_eq!(*found.lock().unwrap(), [Some(FINISHED.to_vec())]);

    // From then on the app may be stopped at any time.
    let file = phone.folder.path().join("a-game.gba");
    phone
        .app
        .update(move |state, tx| state.open_game(file, None, tx));
    phone.frame();
    assert!(phone.play().is_none(), "a game starts and will be cut");
    assert!(phone.shows("notice"), "it does not say why");
}

/// A file of another app: emptied as its writing begins, and not written before the test says so.
/// Without a word from the test, it cannot be.
struct Elsewhere {
    begun: Arc<AtomicBool>,
    answer: Mutex<Receiver<()>>,
}

impl rune::FileHandleProvider for Elsewhere {
    fn reader(&self) -> std::io::Result<Box<dyn std::io::Read + Send>> {
        unreachable!("it is only written")
    }

    fn writer(&self) -> std::io::Result<Box<dyn std::io::Write + Send>> {
        self.begun.store(true, Ordering::Relaxed);
        let answer = self.answer.lock().unwrap().recv();
        answer.map_err(std::io::Error::other)?;
        Ok(Box::new(std::io::sink()))
    }
}

/// The saves of a game that does not run are open, and an update is offered.
struct Exporting {
    phone: Phone,
    updates: Updates,
    prepared: Arc<AtomicBool>,
    begun: Arc<AtomicBool>,
}

impl Exporting {
    fn new() -> Exporting {
        let mut phone = with_many(0, PORTRAIT);
        let prepared = Arc::<AtomicBool>::default();
        let system = System {
            saves: phone.folder.path().join("data/saves"),
            found: Arc::default(),
            prepared: prepared.clone(),
        };
        let updates = offered(&phone, system);
        let ours = updates.clone();
        phone.update(move |state, _| state.updates = Some(ours));
        phone.open_saves(SAVES);
        Exporting {
            phone,
            updates,
            prepared,
            begun: Arc::default(),
        }
    }

    /// Up to the system's file picker.
    fn asks(&mut self) {
        let save = self.phone.entry(Cause::Saved);
        self.phone.choose(&save);
        self.phone.press(&export_key(&save.id));
    }

    fn picks(&mut self) -> Sender<()> {
        let (answer, waits) = mpsc::channel();
        let file = Elsewhere {
            begun: self.begun.clone(),
            answer: Mutex::new(waits),
        };
        let file = FileHandle::from_provider("elsewhere.sav", file);
        self.phone.pick(Some(file));
        answer
    }

    fn installs(&mut self) {
        let prepared = self.prepared.clone();
        self.phone
            .until("the installation", |_| prepared.load(Ordering::Relaxed));
    }
}

#[test]
fn an_export_being_written_holds_the_installation_back_until_it_ends_or_fails() {
    for (fails, closes) in [(false, false), (true, false), (false, true)] {
        let mut it = Exporting::new();
        it.asks();
        let answer = it.picks();
        let begun = it.begun.clone();
        it.phone
            .until("the writing", |_| begun.load(Ordering::Relaxed));
        if closes {
            it.phone.back();
            assert!(it.phone.screen.state.saves.is_none());
        }
        it.updates.install();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!it.prepared.load(Ordering::Relaxed), "during the export");
        if fails {
            drop(answer);
            it.phone.until_said("the file may be incomplete");
        } else {
            answer.send(()).unwrap();
        }
        it.installs();
    }
}

#[test]
fn an_export_the_player_gives_up_does_not_hold_the_installation_back() {
    let mut it = Exporting::new();
    it.asks();
    it.phone.pick(None);
    it.updates.install();
    it.installs();
}

#[test]
fn an_export_asked_while_the_system_installs_does_not_touch_the_file() {
    let mut it = Exporting::new();
    it.asks();
    it.updates.install();
    it.installs();
    let answer = it.picks();
    drop(answer);
    it.phone.until_said("The save was not exported.");
    assert!(!it.begun.load(Ordering::Relaxed), "the file is emptied");
}

#[test]
fn going_back_from_the_list_while_the_system_installs_leaves_the_list_usable() {
    let mut it = Exporting::new();
    it.updates.install();
    it.installs();
    let save = it.phone.entry(Cause::Saved);
    it.phone.go_back_to(&save);
    it.phone.settle();
    assert!(it.phone.play().is_none(), "a game starts and will be cut");
    let notice = it.phone.screen.state.notice.clone();
    assert_eq!(notice, Some(strings::UPDATE_FIRST.into()));
    assert!(it.phone.shows(&go_key(&save.id)), "the list is gone");

    // The player refused the update: the same button goes there.
    it.updates.not_installed(false);
    it.phone.press(&go_key(&save.id));
    it.phone.runs();
}
