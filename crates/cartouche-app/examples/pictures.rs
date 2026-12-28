//! Draws the home into a picture, without a window:
//!
//! `cargo run --example pictures -- two --snap home.png --settle --size 360x800 --scale 3`
//!
//! The first word is what there is: `empty`, `one`, `two`, `second` (the second game first),
//! `six`, `few`, `thirty`, `many`, or one game that is `new`, `bare` (without an image), `long`,
//! `elsewhere`, `partly` or `coming`. The rest goes to Rune.

use cartouche_app::library::{Game, Library, Place};
use cartouche_app::{Source, invented};

fn main() {
    let cache = std::env::temp_dir().join("cartouche-pictures");
    let few = || {
        let few = invented::few(&cache).expect("the covers are drawn");
        few.games().to_vec()
    };
    let elsewhere = |done, downloading| {
        let mut games = few();
        games.truncate(1);
        games[0].last_played = None;
        games[0].picture = None;
        games[0].place = Place::Elsewhere {
            done,
            total: 64 << 20,
            downloading,
        };
        games
    };
    let one = |change: fn(&mut Game)| {
        let mut games = few();
        games.truncate(1);
        change(&mut games[0]);
        games
    };
    let games = match std::env::args().nth(1).as_deref() {
        Some("empty") => Vec::new(),
        Some("one") => one(|_| {}),
        Some("two") => few().into_iter().take(2).collect(),
        Some("second") => few().into_iter().skip(1).take(2).collect(),
        Some("six") => few().into_iter().take(6).collect(),
        Some("few") => few(),
        Some("thirty") => invented::thirty(&cache).expect("drawn").games().to_vec(),
        Some("new") => one(|game| {
            (game.last_played, game.picture) = (None, None);
        }),
        Some("bare") => one(|game| {
            (game.last_played, game.picture, game.cover) = (None, None, None);
            game.logo = None;
            game.title = "Moss Harbour".into();
        }),
        Some("long") => one(|game| {
            game.logo = None;
            game.title =
                "Les Très Longues Aventures du Capitaine Mirabelle au Pays des Nuages".into();
        }),
        Some("elsewhere") => elsewhere(0, false),
        Some("partly") => elsewhere(27 << 20, false),
        Some("coming") => elsewhere(27 << 20, true),
        Some("many") => {
            return cartouche_app::app(Source::InventedMany { cache }).run();
        }
        _ => panic!("which games? See the top of this file."),
    };
    cartouche_app::app(Source::Library(Library::new(games))).run();
}
