use std::{fmt, io};

/// What went wrong, in words the player can read. It never holds an address, a token or a name
/// given by a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// No network, or nothing answers at this address.
    Offline,
    /// The connection stopped before the end: what arrived is kept, and the next try goes on.
    Cut,
    /// The server's certificate is not one this device trusts.
    NotTrusted,
    /// The server sends to another address, where the token must not go.
    Moved,
    /// The server no longer accepts the sign-in: the player has to sign in again.
    SignedOut,
    /// The server knows who asks, and says no.
    Refused,
    /// The server holds something newer, and did not take what was sent.
    Conflict,
    /// The source no longer has it.
    NotFound,
    /// The server has too much to do, or is broken.
    Unavailable,
    /// The answer makes no sense.
    Nonsense(&'static str),
    /// This source does not do that.
    Unsupported,
    /// More than the source, or this app, takes.
    TooLarge,
    /// The file is not a game Cartouche plays.
    NotAGame(&'static str),
    /// What arrived is not the game that was listed. It was thrown away.
    WrongFile,
    /// The player stopped it: what arrived is kept, and the next try goes on.
    Stopped,
    DiskFull,
    /// The device's storage failed.
    Disk(io::ErrorKind),
    /// The system's secure storage failed.
    Vault,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::Offline => "nothing answers at this address, or there is no network",
            Error::Cut => "the connection was cut",
            Error::NotTrusted => "the certificate of the server is not trusted by this device",
            Error::Moved => "the server sends to another address",
            Error::SignedOut => "the server asks to sign in again",
            Error::Refused => "the server refuses",
            Error::Conflict => "the server holds something newer",
            Error::NotFound => "it is no longer there",
            Error::Unavailable => "the server cannot answer now",
            Error::Nonsense(why) => return write!(f, "the server's answer makes no sense: {why}"),
            Error::Unsupported => "this cannot be done here",
            Error::TooLarge => "it is too large",
            Error::NotAGame(why) => return write!(f, "this is not a game: {why}"),
            Error::WrongFile => "the file received is not the game that was listed",
            Error::Stopped => "stopped",
            Error::DiskFull => "there is no room left on the device",
            Error::Disk(kind) => return write!(f, "the device's storage failed: {kind}"),
            Error::Vault => "the system's secure storage failed",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

/// Of the device's own files only: a source says itself what its failures mean.
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::DiskFull,
            kind => Error::Disk(kind),
        }
    }
}
