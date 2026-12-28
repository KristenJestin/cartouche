use std::fmt;
use std::io::Read;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::{Console, Error, Format, Key, SaveId, SaveKey, Sha1};

/// Whatever brings games: what the app needs of it, and no more. Every call may wait for a network:
/// none is made from the thread of the interface.
pub trait Source: Send + Sync {
    /// The GBA and DS games it has.
    fn list(&self) -> Result<Listing, Error>;

    /// The game's file, from this byte on, or from its start when the source cannot do that.
    fn game(&self, game: &Key, from: u64) -> Result<Body, Error>;

    /// The game's cover, whole. What it holds is checked by who asks.
    fn cover(&self, game: &Key) -> Result<Vec<u8>, Error>;

    /// The game's logo, its title as drawn by its makers, as a PNG on a transparent ground, whole
    /// and of any size. [`Listed::logo`] says which games have one: none, from a source that does
    /// not know logos.
    fn logo(&self, _game: &Key) -> Result<Vec<u8>, Error> {
        Err(Error::NotFound)
    }

    /// The saves it has of this game, in any order.
    fn saves(&self, game: &Key) -> Result<Vec<Save>, Error>;

    /// The bytes of one of them, whole.
    fn save(&self, game: &Key, save: &SaveKey) -> Result<Vec<u8>, Error>;

    /// Adds a save, and never takes the place of another. Nothing is added, and the one there is
    /// returned, when the newest save there has the same bytes, or when one has the same bytes and
    /// was made at the same second: a send tried again after a cut. The bytes of an older save are
    /// a new save: the player went back to it. [`Error::Conflict`] when the server holds something
    /// newer.
    fn send_save(&self, game: &Key, save: &NewSave) -> Result<Save, Error>;

    /// The snapshots it has of this game, in any order, whatever emulator made them. None from a
    /// source that keeps none.
    ///
    /// This and the two below come after the saves, which wait meanwhile: they give up with
    /// [`Error::Cut`] rather than take their time, however little by little the answer comes.
    fn moments(&self, _game: &Key) -> Result<Vec<Save>, Error> {
        Ok(Vec::new())
    }

    /// The bytes of one of them, whole.
    fn moment(&self, _game: &Key, _moment: &SaveKey) -> Result<Vec<u8>, Error> {
        Err(Error::NotFound)
    }

    /// Adds a snapshot, and never takes the place of another. Nothing is added, and the one there is
    /// returned, when it was sent before.
    fn send_moment(&self, _game: &Key, _moment: &NewMoment) -> Result<Save, Error> {
        Err(Error::Unsupported)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub games: Vec<Listed>,
    pub refused: Vec<Refused>,
}

/// A game a source has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub key: Key,
    pub title: String,
    pub console: Console,
    pub format: Format,
    /// The size of the file, a zip's own when it is one.
    pub size: u64,
    /// Of the game itself. Without it a cut download starts again, and only its size is checked.
    pub sha1: Option<Sha1>,
    /// Changes when the cover does. `None`: it has no cover.
    pub cover: Option<Key>,
    /// Changes when the logo does. `None`: it has no logo.
    pub logo: Option<Key>,
}

/// A file that Cartouche does not play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// To be shown, never a path.
    pub name: String,
    pub why: Error,
}

/// A game's file on its way.
pub struct Body {
    /// The place of its first byte in the file: what was asked, or 0.
    pub from: u64,
    pub bytes: Box<dyn Read + Send>,
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Body")
            .field("from", &self.from)
            .finish_non_exhaustive()
    }
}

/// A save a source has: the game's own memory, or for [`Source::moments`] a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    pub key: SaveKey,
    /// The one it was sent with. `None` when another app made it, when the source does not keep
    /// ids, or when its bytes may no longer be the ones that were sent.
    pub id: Option<SaveId>,
    pub made: SystemTime,
    pub size: u64,
    /// The device it comes from, by the name its player gave it.
    pub origin: Option<String>,
    /// The emulator that wrote it, when the source says so.
    pub emulator: Option<String>,
    /// The libretro core that wrote it, when it is a snapshot and the source says so.
    pub core: Option<String>,
    /// The name of its file: its end tells how it is made. Never a path.
    pub file_name: String,
}

/// A save to add to a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewSave<'a> {
    pub id: SaveId,
    pub bytes: &'a [u8],
    pub made: SystemTime,
}

/// A snapshot to add to a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewMoment<'a> {
    pub id: SaveId,
    /// The file of its entry, which says by itself what it is.
    pub bytes: &'a [u8],
    pub made: SystemTime,
    /// The emulator that made it, and its version.
    pub emulator: (&'a str, &'a str),
}

/// A text that comes from outside, fit to be shown on one line.
pub fn plain_text(text: &str) -> String {
    // The marks that turn the direction of the text around could disguise the end of a name.
    let is_shown = |c: &char| {
        !c.is_control() && !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    };
    let shown: String = text.chars().filter(is_shown).take(200).collect();
    shown.trim().to_owned()
}
