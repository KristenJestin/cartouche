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
