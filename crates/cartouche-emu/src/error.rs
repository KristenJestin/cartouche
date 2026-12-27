use std::fmt;
use std::io;

/// Why a game does not start, or why something asked of it was not done.
#[derive(Debug)]
pub enum Error {
    /// The game's file cannot be read.
    Game(io::Error),
    /// The file is neither a game nor a zip that holds exactly one.
    NotAGame(&'static str),
    /// The emulator refused the game.
    Refused,
    /// The emulator's own library is missing or broken.
    Core(String),
    /// Another game is still running in this program.
    AlreadyPlaying,
    /// The save cannot be read or written.
    Save(io::Error),
    /// The state was made by another emulator, or by another version of this one.
    OtherCore { made_by: String, running: String },
    /// The state is one of another game.
    OtherGame,
    /// The emulator could not make this state or go back to it.
    State,
    /// The player was called from inside its own `Output`, on the thread that would have to answer.
    FromOutput,
    /// The game is no longer running.
    Stopped,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Game(e) => write!(f, "the game cannot be read: {e}"),
            Error::NotAGame(why) => write!(f, "this is not a game: {why}"),
            Error::Refused => write!(f, "the emulator refused this game"),
            Error::Core(why) => write!(f, "the emulator cannot be loaded: {why}"),
            Error::AlreadyPlaying => write!(f, "another game is already running"),
            Error::Save(e) => write!(f, "the save cannot be read or written: {e}"),
            Error::OtherCore { made_by, running } => write!(
                f,
                "this state was made by {made_by} and cannot be loaded by {running}"
            ),
            Error::OtherGame => write!(f, "this state was made in another game"),
            Error::FromOutput => write!(f, "the game cannot be asked this from its own output"),
            Error::State => write!(f, "the emulator cannot take or load this state"),
            Error::Stopped => write!(f, "the game is no longer running"),
        }
    }
}

impl std::error::Error for Error {}
