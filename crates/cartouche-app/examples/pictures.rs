//! Draws the home screen into a picture, without a window:
//!
//! `cargo run --example pictures -- many --snap home.png --settle --size 360x800 --scale 3`
//!
//! The first word is the library: `empty`, `one`, `few` or `many`. The rest goes to Rune.

use cartouche_app::library::Library;
use cartouche_app::{Source, invented};

fn main() {
    let cache = std::env::temp_dir().join("cartouche-pictures");
    let source = match std::env::args().nth(1).as_deref() {
        Some("empty") => Source::Library(Library::default()),
        Some("one") => {
            let few = invented::few(&cache).expect("the covers are drawn");
            Source::Library(Library::new(
                few.last_played().cloned().into_iter().collect(),
            ))
        }
        Some("few") => Source::Invented { cache },
        Some("many") => Source::InventedMany { cache },
        _ => panic!("which library: empty, one, few or many?"),
    };
    cartouche_app::app(source).run();
}
