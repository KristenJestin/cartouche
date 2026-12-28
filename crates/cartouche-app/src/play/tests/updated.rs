//! An app that is replaced is stopped without a word: what a game leaves is written before.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use sha2::{Digest, Sha256};

use super::*;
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
