//! What the covers take in memory, with real files.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cartouche_app::covers::{Covers, MOST_BYTES};
use cartouche_app::invented;

/// The size of a cover on a phone, in points, and the phone's scale.
const COVER: [f32; 2] = [100.0, 133.0];
const SCALE: f32 = 3.0;

/// A new folder in the build's, for one test.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn two_hundred_covers_never_take_more_than_the_bound() {
    let folder = folder("two-hundred");
    let few = invented::few(&folder).expect("the covers are drawn");
    let drawn = few.games().iter().flat_map(|game| &game.cover).cycle();
    let copy = |(i, drawn)| {
        let file = folder.join(format!("{i}.jpg"));
        std::fs::copy::<&PathBuf, _>(drawn, &file).expect("copied");
        file
    };
    let files: Vec<_> = drawn.take(200).enumerate().map(copy).collect();
    let covers = Covers::new(std::sync::Arc::new(|| {}));
    let start = Instant::now();
    let shown = |file: &PathBuf| loop {
        covers.advance(start.elapsed().as_secs_f64());
        if let Some(image) = covers.get(file, COVER, SCALE) {
            return image;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "{file:?} never came"
        );
        std::thread::sleep(Duration::from_millis(1));
    };

    for screen in files.chunks(12) {
        for file in screen {
            covers.get(file, COVER, SCALE);
        }
        assert!(covers.bytes() <= MOST_BYTES, "{} bytes", covers.bytes());
        for file in screen {
            let image = shown(file);
            assert_eq!(image.size(), Some([300, 400]), "decoded at the size shown");
        }
    }
    assert!(covers.len() < files.len(), "the first ones were forgotten");
    assert!(covers.len() >= 24, "two screens stay: {}", covers.len());
    // Going back up reads them again.
    shown(&files[0]);
}

#[test]
fn a_cover_that_is_not_a_picture_holds_nothing_up() {
    let file = folder("not-a-picture").join("cover.jpg");
    std::fs::write(&file, "not a picture").expect("written");
    let covers = Covers::new(std::sync::Arc::new(|| {}));
    let start = Instant::now();
    covers.get(&file, COVER, SCALE);
    while !covers.is_settled() {
        covers.advance(start.elapsed().as_secs_f64());
        assert!(start.elapsed() < Duration::from_secs(60), "still waiting");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(covers.get(&file, COVER, SCALE).is_none());
}
