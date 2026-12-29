//! What the images of the games take in memory, with real files, and what each is made of.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cartouche_app::invented;
use cartouche_app::layout::Layout;
use cartouche_app::library::{Console, Game, Place};
use cartouche_app::looks::{Look, Looks, MOST_BYTES, Room, Subject, Wanted};
use cartouche_app::palette::Palette;

/// A phone's window, and its scale.
const PHONE: (f32, f32) = (360.0, 800.0);
const SCALE: f32 = 3.0;

/// A new folder in the build's, for one test.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    folder
}

fn tile(name: &str, cover: Option<&Path>) -> Wanted {
    let game = Game {
        key: None,
        title: name.into(),
        console: Console::Ds,
        cover: cover.map(Path::to_owned),
        logo: None,
        last_played: None,
        picture: None,
        place: Place::OnDevice(None),
    };
    // About as large as a card of the grid.
    let part = Layout::new(PHONE, 0.0, SCALE).part((160.0, 108.0));
    Wanted {
        game: Subject::of(&game),
        room: Room::Frame(part.0),
    }
}

struct Shown(Looks, Instant);

impl Shown {
    fn new() -> Self {
        Shown(Looks::new(Arc::new(|| {})), Instant::now())
    }

    fn get(&self, wanted: &Wanted) -> Look {
        let asked = Instant::now();
        loop {
            self.0.advance(self.1.elapsed().as_secs_f64());
            if let Some(look) = self.0.get(wanted) {
                return look;
            }
            let waited = asked.elapsed();
            assert!(waited < Duration::from_secs(60), "{wanted:?} never came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn three_hundred_tiles_never_take_more_than_the_bound() {
    let folder = folder("three-hundred");
    let few = invented::few(&folder).expect("the covers are drawn");
    let cover = few.games().iter().find_map(|game| game.cover.clone());
    let cover = cover.expect("a cover");
    // Each is another game, with the same picture.
    let games: Vec<_> = (0..300)
        .map(|i| tile(&format!("Game {i}"), Some(&cover)))
        .collect();
    let looks = Shown::new();
    for screen in games.chunks(40) {
        for game in screen {
            looks.0.get(game);
        }
        let bytes = looks.0.bytes();
        assert!(bytes <= MOST_BYTES, "{bytes} bytes");
        for game in screen {
            let look = looks.get(game);
            let Room::Frame(frame) = game.room else {
                panic!("a tile")
            };
            let expected = [frame.width, frame.height].map(u32::from);
            assert_eq!(
                look.image.size(),
                Some(expected),
                "a dot of the image is one"
            );
        }
    }
    assert!(looks.0.len() < 260, "the first were forgotten");
    assert!(looks.0.len() >= 80, "two screens stay: {}", looks.0.len());
    // Going back up makes them again.
    looks.get(&games[0]);
}

#[test]
fn a_cover_that_is_missing_or_is_not_a_picture_gives_the_look_of_a_game_without_one() {
    let folder = folder("not-a-picture");
    let bad = folder.join("cover.jpg");
    std::fs::write(&bad, "not a picture").expect("written");
    let missing = folder.join("nowhere.jpg");
    let looks = Shown::new();
    let without = looks.get(&tile("Comet Drift", None));
    assert_eq!(without.palette, Palette::named("Comet Drift"));
    for cover in [bad, missing] {
        let look = looks.get(&tile("Comet Drift", Some(&cover)));
        assert_eq!(look.palette, without.palette);
        assert_eq!(look.image.size(), without.image.size());
    }
}

#[test]
fn a_game_has_the_colours_of_its_cover() {
    let folder = folder("colours");
    let few = invented::few(&folder).expect("the covers are drawn");
    let cover = few.games().iter().find_map(|game| game.cover.clone());
    let looks = Shown::new();
    let look = looks.get(&tile("Comet Drift", cover.as_deref()));
    assert_ne!(look.palette, Palette::named("Comet Drift"));
}
