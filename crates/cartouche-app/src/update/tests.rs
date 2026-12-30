//! The app that comes back to the front, as the interface hears of it.

use std::thread;
use std::time::Duration;

use rune::Env;
use tempfile::TempDir;

use super::*;
use crate::github::{Server, until};
use crate::library::Library;
use crate::{Source, app_with};

const APK: &[u8] = b"a whole new version, made up";

struct System;

impl Installer for System {
    fn install(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn an_app_that_comes_back_to_the_front_looks_after_five_minutes_and_not_sooner() {
    for focus in [false, true] {
        let folder = TempDir::new().unwrap();
        let server = Server::start();
        server.publish(&[], ".apk", APK);
        let place = Place {
            memory: folder.path().join("updates.json"),
            download: folder.path().join("update"),
        };
        let releases = format!("{}/releases", server.address);
        let installed = "0.1.0".parse().unwrap();
        let updates = Updates::new(installed, releases, place, System);
        updates.start();
        until("the first look", || {
            folder.path().join("updates.json").exists()
        });
        let source = Source::Library(Library::new(Vec::new()));
        let mut screen = app_with(source, Some(updates.clone()))
            .headless_runtime((360.0, 800.0), Env::default());
        let mut back = || {
            screen.update(move |state, tx| {
                if focus {
                    state.listens(true, tx);
                } else {
                    state.seen(true, tx);
                }
            });
            screen.frame(1.0 / 60.0);
        };

        updates.skip(Duration::from_secs(4 * 60));
        back();
        thread::sleep(Duration::from_millis(100));
        assert_eq!(server.asked("/releases"), 1);

        server.publish(&["v0.2.0"], ".apk", APK);
        updates.skip(Duration::from_secs(2 * 60));
        back();
        let offered = Step::Offered("0.2.0".parse().unwrap());
        until("the new version", || updates.step() == offered);
        assert_eq!(server.asked("/releases"), 2);
    }
}

/// The updates of an app whose download is answered with this time between two pieces.
fn downloads(folder: &TempDir, pause: Duration) -> Updates {
    let server = Server::start();
    server.publish(&["v0.2.0"], ".apk", APK);
    server.serve("/v0.2.0.apk", APK);
    let place = Place {
        memory: folder.path().join("updates.json"),
        download: folder.path().join("update"),
    };
    let releases = format!("{}/releases", server.address);
    let updates = Updates::new("0.1.0".parse().unwrap(), releases, place, System);
    updates.start();
    let offered = Step::Offered("0.2.0".parse().unwrap());
    until("the new version", || updates.step() == offered);
    *server.pause.lock().unwrap() = pause;
    updates.install();
    updates
}

#[test]
fn a_download_that_stalls_is_said_to_have_failed() {
    let folder = TempDir::new().unwrap();
    let updates = downloads(&folder, Duration::from_secs(60));
    let failed = Step::Failed("0.2.0".parse().unwrap());
    until("failure", || updates.step() == failed);
    let kept = fs::read_dir(folder.path().join("update")).unwrap();
    assert_eq!(kept.count(), 0, "a piece of it is kept");
}

#[test]
fn a_slow_download_that_goes_on_is_not_a_stalled_one() {
    let folder = TempDir::new().unwrap();
    // Seven pieces: longer than the silence allowed, which none of them is.
    let updates = downloads(&folder, releases::SILENCE / 4);
    let installing = Step::Installing("0.2.0".parse().unwrap());
    until("the end of the download", || updates.step() == installing);
}
