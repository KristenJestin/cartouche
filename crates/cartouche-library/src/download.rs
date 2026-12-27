use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use crate::rom::{self, Rom};
use crate::{Error, Listed, Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// A game on its way to the device. A clone is another handle on the same one, and dropping them
/// all does not stop it.
#[derive(Clone, Debug)]
pub struct Download(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    total: u64,
    done: AtomicU64,
    stopped: AtomicBool,
    result: Mutex<Option<Result<(), Error>>>,
    ended: Condvar,
}

impl Download {
    pub(crate) fn new(total: u64) -> Self {
        Self(Arc::new(Shared {
            total,
            done: AtomicU64::new(0),
            stopped: AtomicBool::new(false),
            result: Mutex::new(None),
            ended: Condvar::new(),
        }))
    }

    pub(crate) fn ended(result: Result<(), Error>) -> Self {
        let download = Self::new(0);
        download.end(result);
        download
    }

    pub(crate) fn end(&self, result: Result<(), Error>) {
        *self.0.result.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
        self.0.ended.notify_all();
    }

    pub fn progress(&self) -> Progress {
        Progress {
            done: self.0.done.load(Ordering::Relaxed),
            total: self.0.total,
        }
    }

    /// Asks it to stop; it ends with [`Error::Stopped`], and the next download goes on from there.
    /// On a network that says nothing it ends only when the source gives up, and the next one waits
    /// for that.
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::Relaxed);
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Relaxed)
    }

    pub(crate) fn is(&self, other: &Download) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Takes the place of one that was stopped: it shows what that one brought.
    pub(crate) fn after(total: u64, stopped: &Download) -> Self {
        let download = Self::new(total);
        let done = stopped.0.done.load(Ordering::Relaxed);
        download.0.done.store(done, Ordering::Relaxed);
        download
    }

    /// `None` while it runs.
    pub fn result(&self) -> Option<Result<(), Error>> {
        let result = self.0.result.lock();
        result.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Waits for its end. Not from the thread of the interface.
    pub fn wait(&self) -> Result<(), Error> {
        let mut result = self.0.result.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(result) = &*result {
                return result.clone();
            }
            result = self
                .0
                .ended
                .wait(result)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Brings the game into `part`, whole and checked, going on from what `part` already holds.
/// `tell` is called at each percent. What cannot be the game is thrown away; what is only cut stays.
pub(crate) fn fetch(
    source: &dyn Source,
    listed: &Listed,
    part: &Path,
    download: &Download,
    tell: &dyn Fn(),
) -> Result<Rom, Error> {
    let resumed = receive(source, listed, part, download, tell)?;
    let mut rom = check(listed, part);
    // The server's file may have changed since the first half: the whole of it deserves a try.
    if resumed && matches!(rom, Err(Error::WrongFile)) {
        receive(source, listed, part, download, tell)?;
        rom = check(listed, part);
    }
    rom
}

/// Whether the first bytes come from an earlier try.
fn receive(
    source: &dyn Source,
    listed: &Listed,
    part: &Path,
    download: &Download,
    tell: &dyn Fn(),
) -> Result<bool, Error> {
    if listed.size > listed.format.largest() {
        return Err(Error::TooLarge);
    }
    let mut have = match fs::metadata(part) {
        Ok(part) => part.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    // Without a hash to judge the whole, two halves of different files would pass for a game.
    if listed.sha1.is_none() || have > listed.size {
        have = 0;
    }
    if have == listed.size && have > 0 {
        return Ok(true);
    }
    let mut body = source.game(&listed.key, have)?;
    if body.from != have && body.from != 0 {
        return Err(Error::Nonsense("another part of the file"));
    }
    have = body.from;
    let resumed = have > 0;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(part)?;
    if file.metadata()?.len() != have {
        file.set_len(have)?;
    }
    file.seek(SeekFrom::Start(have))?;

    let mut buffer = vec![0; 64 * 1024];
    let mut told = None;
    loop {
        download.0.done.store(have, Ordering::Relaxed);
        let percent = have * 100 / listed.size.max(1);
        if told.replace(percent) != Some(percent) {
            tell();
        }
        if download.is_stopped() {
            file.sync_all()?;
            return Err(Error::Stopped);
        }
        let read = match body.bytes.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                file.sync_all()?;
                return Err(Error::Cut);
            }
        };
        if have + read as u64 > listed.size {
            drop(file);
            fs::remove_file(part)?;
            return Err(Error::WrongFile);
        }
        file.write_all(&buffer[..read])?;
        have += read as u64;
    }
    file.sync_all()?;
    if have < listed.size {
        return Err(Error::Cut);
    }
    Ok(resumed)
}

fn check(listed: &Listed, part: &Path) -> Result<Rom, Error> {
    let why = match rom::read(File::open(part)?, listed.format) {
        Ok(rom) if listed.sha1.is_none_or(|sha1| sha1 == rom.sha1) => return Ok(rom),
        Ok(_) => Error::WrongFile,
        // The source knew the game inside: this file is another one.
        Err(Error::NotAGame(_)) if listed.sha1.is_some() => Error::WrongFile,
        Err(error) => error,
    };
    if matches!(why, Error::WrongFile | Error::NotAGame(_)) {
        fs::remove_file(part)?;
    }
    Err(why)
}
