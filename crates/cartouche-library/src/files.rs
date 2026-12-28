use std::collections::HashMap;
use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::source::{Body, Listed, Listing, NewSave, Refused, Save, Source, plain_text};
use crate::{Error, Format, Key, SaveKey, rom};

/// The files picked on the device. They are read, never changed: the library takes a copy.
pub struct Files {
    picked: Vec<PathBuf>,
    listed: Mutex<HashMap<Key, PathBuf>>,
}

impl Files {
    pub fn new(picked: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            picked: picked.into_iter().collect(),
            listed: Mutex::default(),
        }
    }
}

fn look(path: &Path, name: &str) -> Result<Listed, Error> {
    let format = Format::of(name).ok_or(Error::NotAGame("it is not a .gba, .nds or .zip file"))?;
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > format.largest() {
        return Err(Error::NotAGame("it is larger than any DS card"));
    }
    let rom = rom::read(file, format)?;
    let title = plain_text(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
    Ok(Listed {
        key: Key::of_content(&rom.sha1),
        title,
        console: rom.console,
        format,
        size,
        sha1: Some(rom.sha1),
        cover: None,
        logo: None,
    })
}

impl Source for Files {
    fn list(&self) -> Result<Listing, Error> {
        let mut listing = Listing::default();
        let mut listed = HashMap::new();
        for path in &self.picked {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match look(path, &name) {
                Ok(game) => {
                    // The same game picked twice is one game.
                    if listed.insert(game.key, path.clone()).is_none() {
                        listing.games.push(game);
                    }
                }
                Err(why) => listing.refused.push(Refused {
                    name: plain_text(&name),
                    why,
                }),
            }
        }
        *self.listed.lock().unwrap_or_else(PoisonError::into_inner) = listed;
        Ok(listing)
    }

    fn game(&self, game: &Key, from: u64) -> Result<Body, Error> {
        let listed = self.listed.lock().unwrap_or_else(PoisonError::into_inner);
        let mut file = File::open(listed.get(game).ok_or(Error::NotFound)?)?;
        file.seek(SeekFrom::Start(from))?;
        Ok(Body {
            from,
            bytes: Box::new(file),
        })
    }

    fn cover(&self, _: &Key) -> Result<Vec<u8>, Error> {
        Err(Error::NotFound)
    }

    fn saves(&self, _: &Key) -> Result<Vec<Save>, Error> {
        Ok(Vec::new())
    }

    fn save(&self, _: &Key, _: &SaveKey) -> Result<Vec<u8>, Error> {
        Err(Error::NotFound)
    }

    fn send_save(&self, _: &Key, _: &NewSave) -> Result<Save, Error> {
        Err(Error::Unsupported)
    }
}
