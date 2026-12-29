//! Opens the app's real window and quits once its first frame is on it: what CI runs on each
//! desktop system. An example and not a test, because macOS wants the window on the main thread.

use std::time::{Duration, Instant};

use cartouche_app::library::Library;
use cartouche_app::{Folders, Machine, Source};

const PATIENCE: Duration = Duration::from_secs(60);

fn opened() -> bool {
    rune::marks::marks()
        .iter()
        .any(|(name, _)| *name == "frame.first.presented")
}

fn main() {
    let folder = std::env::temp_dir().join("cartouche-window-opens");
    let machine = Machine {
        folders: Folders {
            cores: folder.clone(),
            data: folder,
        },
        speakers: None,
        touch_buttons: false,
    };
    let library = Source::Library(Library::default());
    let app = cartouche_app::app_that_opens(library, None, machine, None);
    let handle = app.handle();
    let start = Instant::now();
    std::thread::spawn(move || {
        while !opened() {
            if start.elapsed() > PATIENCE {
                let reached: Vec<_> = rune::marks::marks().iter().map(|(name, _)| *name).collect();
                eprintln!("no frame in {PATIENCE:?}; the launch reached: {reached:?}");
                std::process::exit(1);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        println!("the window opened in {} ms", start.elapsed().as_millis());
        handle.quit();
    });
    app.run();
    assert!(opened(), "the app left before its first frame");
}
