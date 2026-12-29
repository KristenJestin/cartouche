//! What the home screen reads: a list of games, whatever brings it.

use std::path::PathBuf;
use std::time::SystemTime;

use cartouche_library::Key;

use crate::strings;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Console {
    Ds,
    Gba,
}

impl Console {
    pub const ALL: [Console; 2] = [Console::Ds, Console::Gba];

    pub fn name(self) -> &'static str {
        match self {
            Console::Ds => strings::DS_NAME,
            Console::Gba => strings::GBA_NAME,
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Console::Ds => strings::DS,
            Console::Gba => strings::GBA_SHORT,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Game {
    /// The same for ever. `None` for an invented game.
    pub key: Option<Key>,
    pub title: String,
    pub console: Console,
    pub cover: Option<PathBuf>,
    /// Its title as drawn by its makers, on a transparent ground, of any shape.
    pub logo: Option<PathBuf>,
    pub last_played: Option<SystemTime>,
    /// The game's screen when the player left it: a file, or the folder of its saves, which hold it.
    pub picture: Option<PathBuf>,
    pub place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// With the file to play, which an invented game does not have.
    OnDevice(Option<PathBuf>),
    /// On the player's server. In bytes, what a download already brought here.
    Elsewhere {
        done: u64,
        total: u64,
        downloading: bool,
    },
}

impl Game {
    /// Whether this is the same game, whatever became of it.
    pub fn is(&self, other: &Game) -> bool {
        (self.key, &self.title) == (other.key, &other.title)
    }

    /// What names it in a list: a list that changes keeps its place around the games it still has.
    pub fn name_in_list(&self, index: usize) -> String {
        self.key
            .map_or_else(|| index.to_string(), |key| key.to_string())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    /// The last played first, then those that never were, as they came: the ones that are here
    /// before the others, so that what a server has never takes the place of a game to play.
    games: Vec<Game>,
}

impl Library {
    pub fn new(mut games: Vec<Game>) -> Self {
        games.sort_by_key(|game| {
            let is_elsewhere = matches!(game.place, Place::Elsewhere { .. });
            (std::cmp::Reverse(game.last_played), is_elsewhere)
        });
        Library { games }
    }

    pub fn games(&self) -> &[Game] {
        &self.games
    }

    /// The games whose title holds the words typed, whatever the case and the accents. All of
    /// them when nothing is typed.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let query = plain(query.trim());
        let found = |(i, game): (usize, &Game)| plain(&game.title).contains(&query).then_some(i);
        self.games.iter().enumerate().filter_map(found).collect()
    }
}

/// Lower case and without the accents a phone's keyboard makes tedious.
fn plain(text: &str) -> String {
    let letter = |c: char| match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        '’' => '\'',
        c => c,
    };
    text.to_lowercase().chars().map(letter).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn game(title: &str, console: Console, played: Option<u64>) -> Game {
        Game {
            key: None,
            title: title.into(),
            console,
            cover: None,
            logo: None,
            last_played: played.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s)),
            picture: None,
            place: Place::OnDevice(None),
        }
    }

    #[test]
    fn a_game_of_the_server_does_not_take_the_place_of_one_that_is_here() {
        let mut elsewhere = game("Another", Console::Gba, None);
        elsewhere.place = Place::Elsewhere {
            done: 0,
            total: 1,
            downloading: false,
        };
        let library = Library::new(vec![elsewhere, game("Comet Drift", Console::Gba, None)]);
        assert_eq!(library.games()[0].title, "Comet Drift");
    }

    #[test]
    fn the_last_played_come_first_then_the_others_as_they_are() {
        let library = Library::new(vec![
            game("Petit Potager", Console::Ds, None),
            game("Marée Basse", Console::Ds, Some(10)),
            game("Phare Perdu", Console::Ds, None),
            game("Comètes !", Console::Gba, Some(20)),
        ]);
        let titles: Vec<_> = library.games().iter().map(|game| &game.title).collect();
        assert_eq!(
            titles,
            ["Comètes !", "Marée Basse", "Petit Potager", "Phare Perdu"]
        );
    }

    #[test]
    fn the_search_ignores_case_and_accents() {
        let library = Library::new(vec![
            game("Marée Basse", Console::Ds, None),
            game("Comètes !", Console::Gba, None),
        ]);
        assert_eq!(library.search("MAREE"), [0]);
        assert_eq!(library.search(" comètes"), [1]);
        assert_eq!(library.search(""), [0, 1]);
        assert!(library.search("zzz").is_empty());
    }
}
