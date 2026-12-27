use std::io;
use std::path::Path;

use crate::Error;
use crate::save::write_atomic;

/// A moment of a game, to go back to. Only the very version of the emulator that made it can load
/// it, so that version is kept with it, in the same file: one can never be lost without the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The emulator's name, as it says it.
    pub core: String,
    /// The emulator's version, as it says it.
    pub version: String,
    /// The emulator's own bytes.
    pub data: Vec<u8>,
}

const FIRST_LINE: &str = "cartouche state 1";

impl State {
    /// Writes the state at once or not at all: a stop in the middle leaves what was there before.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let mut bytes = format!("{FIRST_LINE}\n{}\n{}\n", self.core, self.version).into_bytes();
        bytes.extend_from_slice(&self.data);
        write_atomic(path, &bytes)
    }

    pub fn read(path: &Path) -> io::Result<State> {
        let bytes = std::fs::read(path)?;
        let mut parts = bytes.splitn(4, |b| *b == b'\n');
        let mut line = || parts.next().and_then(|l| std::str::from_utf8(l).ok());
        let (first, core, version) = (line(), line(), line());
        match (first, core, version, parts.next()) {
            (Some(FIRST_LINE), Some(core), Some(version), Some(data)) => Ok(State {
                core: core.to_owned(),
                version: version.to_owned(),
                data: data.to_vec(),
            }),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "this file is not a state",
            )),
        }
    }

    /// Whether the emulator that runs, this one, can load it.
    pub(crate) fn check(&self, core: &str, version: &str) -> Result<(), Error> {
        if (&*self.core, &*self.version) == (core, version) {
            return Ok(());
        }
        Err(Error::OtherCore {
            made_by: format!("{} {}", self.core, self.version),
            running: format!("{core} {version}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_keeps_the_name_and_version_of_its_core() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.state");
        let state = State {
            core: "a core".into(),
            version: "1.2 beta".into(),
            data: b"\nbytes\n\nwith lines\0".to_vec(),
        };
        state.write(&path).unwrap();
        assert_eq!(State::read(&path).unwrap(), state);

        std::fs::write(&path, b"something else").unwrap();
        assert!(State::read(&path).is_err());
    }
}
