use std::fmt;
use std::io;

/// Why something asked of a game or of its timeline was not done. Each reads as a sentence for the
/// player.
#[derive(Debug)]
pub enum Error {
    /// Another window of the program has this game's saves open.
    InUse,
    /// There is no such entry in the timeline.
    NoEntry,
    /// The entry is there but cannot be read any more, and why.
    Damaged(String),
    /// A snapshot was asked for as a save file.
    NotASave,
    /// The imported file is not the size of a save of this game: how large it is, then what was
    /// expected, in words.
    WrongSize { size: u64, expected: String },
    /// A file cannot be read or written.
    Disk(io::Error),
    /// The game had to stop and could not start again, and why. Nothing is lost: the present moment
    /// is in the list, and the game's save is the one it had.
    Ended(Box<Error>),
    /// The emulation refused, and why.
    Game(cartouche_emu::Error),
}

/// A size as a person says it.
pub(crate) fn size_in_words(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 && b % (1 << 20) == 0 => format!("{} MB", b >> 20),
        b if b >= 1 << 10 && b % (1 << 10) == 0 => format!("{} KB", b >> 10),
        b => format!("{b} bytes"),
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InUse => write!(f, "this game is already open in another window"),
            Error::NoEntry => write!(f, "this entry is not in the list any more"),
            Error::Damaged(why) => write!(f, "this entry cannot be read: {why}"),
            Error::NotASave => write!(
                f,
                "this is a snapshot: only the game's own saves can be exported"
            ),
            Error::WrongSize { size, expected } => write!(
                f,
                "this file is not a save of this game: it is {}, and {expected}",
                size_in_words(*size)
            ),
            Error::Disk(e) if e.kind() == io::ErrorKind::StorageFull => {
                write!(f, "there is no space left on this device")
            }
            Error::Disk(e) => write!(f, "the saves cannot be read or written: {e}"),
            Error::Ended(e) => write!(
                f,
                "the game had to stop, and where you were is in the list: {e}"
            ),
            Error::Game(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Disk(e)
    }
}

impl From<cartouche_emu::Error> for Error {
    fn from(e: cartouche_emu::Error) -> Error {
        match e {
            cartouche_emu::Error::Save(e) => Error::Disk(e),
            e => Error::Game(e),
        }
    }
}
