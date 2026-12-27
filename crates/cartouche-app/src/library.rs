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
    /// In the order of the shelves.
    pub const ALL: [Console; 2] = [Console::Ds, Console::Gba];

    pub fn name(self) -> &'static str {
        match self {
            Console::Ds => strings::DS,
            Console::Gba => strings::GBA,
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
    pub last_played: Option<SystemTime>,
    /// The game's screen when the player left it.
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
    /// What names it in a list: a list that changes keeps its place around the games it still has.
    pub fn name_in_list(&self, index: usize) -> String {
        self.key
            .map_or_else(|| index.to_string(), |key| key.to_string())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    games: Vec<Game>,
    /// One shelf per console that has games: their places in `games`.
    shelves: Vec<(Console, Vec<usize>)>,
}

impl Library {
    pub fn new(games: Vec<Game>) -> Self {
        let shelves = Console::ALL
            .into_iter()
            .map(|console| {
                let on_it = |(i, game): (usize, &Game)| (game.console == console).then_some(i);
                (
                    console,
                    games.iter().enumerate().filter_map(on_it).collect(),
                )
            })
            .filter(|(_, games): &(_, Vec<usize>)| !games.is_empty())
            .collect();
        Library { games, shelves }
    }

    pub fn games(&self) -> &[Game] {
        &self.games
    }

    pub fn shelves(&self) -> &[(Console, Vec<usize>)] {
        &self.shelves
    }

    /// The game to resume.
    pub fn last_played(&self) -> Option<&Game> {
        self.games
            .iter()
            .filter(|game| game.last_played.is_some())
            .max_by_key(|game| game.last_played)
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
            last_played: played.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s)),
            picture: None,
            place: Place::OnDevice(None),
        }
    }

    #[test]
    fn a_console_without_a_game_has_no_shelf() {
        let library = Library::new(vec![game("Comètes !", Console::Gba, None)]);
        assert_eq!(library.shelves(), [(Console::Gba, vec![0])]);
        assert!(library.last_played().is_none());
    }

    #[test]
    fn the_game_to_resume_is_the_last_one_played() {
        let library = Library::new(vec![
            game("Marée Basse", Console::Ds, Some(10)),
            game("Comètes !", Console::Gba, Some(20)),
            game("Petit Potager", Console::Ds, None),
        ]);
        assert_eq!(library.last_played().unwrap().title, "Comètes !");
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
