//! The names of things: digests all of them, so that none can hold a server's id, nor a path.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

macro_rules! digest {
    ($(#[$doc:meta])* $name:ident, $length:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name([u8; $length]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = &'static str;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let digits = text.as_bytes();
                if digits.len() != $length * 2 || !digits.iter().all(u8::is_ascii_hexdigit) {
                    return Err("not a digest");
                }
                let mut bytes = [0; $length];
                for (byte, two) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
                    let digit = |d: u8| (d as char).to_digit(16).unwrap_or_default() as u8;
                    *byte = digit(two[0]) << 4 | digit(two[1]);
                }
                Ok(Self(bytes))
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                text.parse()
            }
        }

        impl From<$name> for String {
            fn from(digest: $name) -> String {
                digest.to_string()
            }
        }
    };
}

digest!(
    /// Our own id of a game: the sha256 of the game itself, as `cartouche-emu` computes it.
    GameId, 32
);
digest!(
    /// The sha1 of the game itself, the hash a server is likely to know.
    Sha1, 20
);
digest!(
    /// What a source calls a game: the same from one list to the next.
    Key, 32
);
digest!(
    /// What a source calls a save. Other bytes make another key, even in the same place.
    SaveKey, 32
);
digest!(
    /// Our own id of a save, the same on every device: the one its entry has where it was made.
    SaveId, 16
);

impl GameId {
    pub(crate) fn new(hash: Sha256) -> Self {
        Self(hash.finalize().into())
    }
}

impl Sha1 {
    pub(crate) fn new(hash: sha1::Sha1) -> Self {
        Self(hash.finalize().into())
    }
}

impl Key {
    /// The key of a game whose content is known: every source gives it the same one, whatever the
    /// file is called and wherever it is.
    pub fn of_content(sha1: &Sha1) -> Self {
        Self(digest(&["content", &sha1.to_string()]))
    }

    /// The key of a game whose content is not known, from what makes it that one for its source.
    pub fn of_place(parts: &[&str]) -> Self {
        Self(digest(&[&["place"], parts].concat()))
    }
}

impl SaveKey {
    pub fn of(parts: &[&str]) -> Self {
        Self(digest(parts))
    }
}

fn digest(parts: &[&str]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        // Its length first: "ab" and "c" are not "a" and "bc".
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_reads_back_what_it_writes() {
        let key = Key::of_place(&["a", "b"]);
        assert_eq!(key.to_string().parse(), Ok(key));
        for wrong in [
            "",
            "zz",
            "../../etc/passwd",
            &"g".repeat(64),
            &"é".repeat(32),
        ] {
            assert!(wrong.parse::<Key>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn what_differs_has_another_key() {
        assert_ne!(Key::of_place(&["ab", "c"]), Key::of_place(&["a", "bc"]));
    }
}
