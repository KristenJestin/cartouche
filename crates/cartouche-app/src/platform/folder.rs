//! The folder of the program on a computer, and how a new version takes its place.
//!
//! At every moment a version that starts is there, whole: nothing is ever written over.
//! - **Linux**, as `install.sh` does it and with its names: the new version is unpacked beside, then
//!   the two folders are exchanged in one call of the system. Stopped before it, the version before is
//!   in place; after it, the new one is.
//! - **Windows** neither exchanges two folders nor surely renames the one a program runs from, but a
//!   running program can be renamed. So what is in the folder is, the program last. Stopped before
//!   that, the version before is in place, and puts its emulators back when it starts (`settle`).
//!   Between the last two renames it is there as `cartouche.old.exe`, which takes its place back when
//!   it is started.

mod archive;
#[cfg(test)]
mod tests;

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use cartouche_emu::{System, library_name};

const CORES: &str = "cores";
/// What is at the top of an archive beside the program (`tools/desktop-archive.sh`), but `share`.
const OURS: [&str; 2] = [CORES, "licenses"];
/// The menu entry and the icon, which `install.sh` puts elsewhere.
const SHARE: &str = "share";

/// Where a new version is made and the one before is kept. On Linux a number follows.
const NEW: &str = ".cartouche.new";
const OLD: &str = ".cartouche.old";

/// Cargo and other tools leave it in the folders they build in.
const BUILD_MARK: &str = "CACHEDIR.TAG";

/// What is left of an update stopped that long ago is of no more use to anyone.
const STALE: Duration = Duration::from_secs(60 * 60);

fn program_name() -> String {
    format!("cartouche{EXE_SUFFIX}")
}

/// Windows: the program of the version before, once the new one has its name.
fn old_program_name() -> String {
    format!("cartouche.old{EXE_SUFFIX}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    #[cfg(target_os = "linux")]
    Exchange,
    #[cfg_attr(
        all(target_os = "linux", not(test)),
        expect(dead_code, reason = "Windows's")
    )]
    EachEntry,
}

#[derive(Default)]
struct Held {
    /// The new version, whole, waiting to be put in place.
    ready: Option<PathBuf>,
}

/// The folder of a program that the app may replace.
pub(crate) struct Folder {
    path: PathBuf,
    /// What starts the program: on Linux the link `install.sh` made.
    pub start: PathBuf,
    how: How,
    held: Mutex<Held>,
    /// Where the files of the version that runs were moved. Apart from `held`, which the unpacking
    /// keeps: a game that starts asks for it.
    moved: Mutex<Option<PathBuf>>,
    /// The folder this program was started from: `install.sh` may put another in its place.
    #[cfg(target_os = "linux")]
    identity: Option<(u64, u64)>,
    /// Called after each file unpacked and each rename, for the tests to stop there.
    after: Box<dyn Fn() -> io::Result<()> + Send + Sync>,
}

/// A program and where its emulators are.
pub(crate) struct Program {
    pub path: PathBuf,
    pub cores: PathBuf,
}

impl Folder {
    /// None unless it is surely one that `install.sh` or the unpacking of an archive made, and that
    /// can be written: in doubt it is somebody else's.
    pub fn of(program: &Path) -> Option<Folder> {
        #[cfg(target_os = "linux")]
        return Self::installed(program);
        // macOS stops a downloaded program that is not signed: the player has to allow each one.
        #[cfg(not(target_os = "linux"))]
        cfg!(windows).then(|| Self::unpacked(program)).flatten()
    }

    /// `<prefix>/lib/cartouche`, which `<prefix>/bin/cartouche` leads to.
    #[cfg(target_os = "linux")]
    fn installed(program: &Path) -> Option<Folder> {
        use rustix::fs::{Access, access};

        let path = program.parent()?;
        let lib = path.parent()?;
        let start = lib.parent()?.join("bin/cartouche");
        let is_there = path.file_name()? == "cartouche"
            && lib.file_name()? == "lib"
            && start.is_symlink()
            && fs::canonicalize(&start).ok()? == program;
        let is_writable = |path| access(path, Access::WRITE_OK | Access::EXEC_OK).is_ok();
        (is_there && holds_an_archive(path, &[]) && is_writable(lib) && is_writable(path))
            .then(|| Self::new(path, start, How::Exchange))
    }

    /// Any folder an archive was unpacked in.
    #[cfg(any(not(target_os = "linux"), test))]
    fn unpacked(program: &Path) -> Option<Folder> {
        let path = program.parent()?;
        let ours = [NEW, OLD, &old_program_name()];
        let is_ours = program.file_name()? == &*program_name() && holds_an_archive(path, &ours);
        // Tried, as the rights of Windows say little.
        let is_writable = || {
            let new = path.join(NEW);
            new.is_dir() || (fs::create_dir(&new).is_ok() && fs::remove_dir(&new).is_ok())
        };
        (is_ours && is_writable()).then(|| Self::new(path, program.to_owned(), How::EachEntry))
    }

    fn new(path: &Path, start: PathBuf, how: How) -> Folder {
        Folder {
            path: path.to_owned(),
            start,
            how,
            held: Mutex::default(),
            moved: Mutex::default(),
            #[cfg(target_os = "linux")]
            identity: identity(path),
            after: Box::new(|| Ok(())),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The emulators of the version that runs, once it is no longer in its place.
    pub fn emulators(&self) -> Option<PathBuf> {
        let moved = self.moved.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(target_os = "linux")]
        let moved = moved.clone().or_else(|| self.moved_by_another_copy());
        #[cfg(not(target_os = "linux"))]
        let moved = moved.clone();
        Some(moved?.join(CORES))
    }

    /// Where the folder of the version that runs is, once another copy of the app, or `install.sh`,
    /// has put another in its place.
    #[cfg(target_os = "linux")]
    fn moved_by_another_copy(&self) -> Option<PathBuf> {
        if self.identity.is_none() || identity(&self.path) == self.identity {
            return None;
        }
        let lib = self.path.parent()?;
        let mut beside = names_in(lib).ok()?.into_iter().map(|name| lib.join(name));
        beside.find(|path| identity(path) == self.identity)
    }

    /// Unpacks the archive beside the program, and checks that nothing is missing.
    pub fn prepare(&self, archive: &Path) -> io::Result<()> {
        let mut held = self.held();
        if held.ready.as_ref().is_some_and(|ready| ready.is_dir()) {
            return Ok(());
        }
        let new = match self.how {
            #[cfg(target_os = "linux")]
            // Six characters, as `install.sh` makes and removes them.
            How::Exchange => {
                let number = std::process::id() % 1_000_000;
                self.path.with_file_name(format!("{NEW}.{number:06}"))
            }
            How::EachEntry => {
                self.make_way()?;
                self.path.join(NEW)
            }
        };
        remove(&new)?;
        fs::create_dir(&new)?;
        let made = archive::unpack(archive, &new, &program_name(), &*self.after)
            .and_then(|()| remove(&new.join(SHARE)))
            .and_then(|()| check(&new))
            .and_then(|()| sync_folder(&new));
        if let Err(error) = made {
            let _ = remove(&new);
            return Err(error);
        }
        held.ready = Some(new);
        Ok(())
    }

    /// Puts in place what `prepare` made. When it fails, the version before is in place.
    pub fn swap(&self) -> io::Result<()> {
        let mut held = self.held();
        let new = held.ready.take().ok_or(io::ErrorKind::NotFound)?;
        let moved = match self.how {
            #[cfg(target_os = "linux")]
            How::Exchange => self.exchange(&new),
            How::EachEntry => self.swap_each(&new),
        };
        match moved {
            Ok(moved) => {
                *self.moved.lock().unwrap_or_else(PoisonError::into_inner) = Some(moved);
                Ok(())
            }
            Err(error) => {
                // It says that the swap is still to undo, when that failed too.
                if !is_half_swapped(&self.path) {
                    let _ = remove(&new);
                }
                Err(error)
            }
        }
    }

    /// Returns where the version before is. A file system that cannot do it refuses and nothing has
    /// changed: two renames instead could leave no program at all.
    #[cfg(target_os = "linux")]
    fn exchange(&self, new: &Path) -> io::Result<PathBuf> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};

        if self.identity.is_none() || identity(&self.path) != self.identity {
            return Err(io::Error::other("another version was installed meanwhile"));
        }
        renameat_with(CWD, new, CWD, &self.path, RenameFlags::EXCHANGE)?;
        // The new version is in place: from here on nothing is a failure.
        let _ = (self.after)();
        let old = format!("{OLD}.{}", std::process::id());
        let old = self.path.with_file_name(old);
        let is_moved = remove(&old).is_ok() && fs::rename(new, &old).is_ok();
        let _ = sync_folder(old.parent().unwrap_or(&old));
        Ok(if is_moved { old } else { new.to_owned() })
    }

    /// Nothing is left of the version before when a new one is unpacked: `is_half_swapped` would
    /// take the two for a swap that did not reach its end.
    fn make_way(&self) -> io::Result<()> {
        if !forget(&self.path)? {
            return Err(io::Error::other("the version before still runs"));
        }
        Ok(())
    }

    fn swap_each(&self, new: &Path) -> io::Result<PathBuf> {
        self.make_way()?;
        let old = self.path.join(OLD);
        let swapped = self.move_each(new, &old);
        if swapped.is_err() {
            put_back(&self.path)?;
        }
        swapped.map(|()| old)
    }

    fn move_each(&self, new: &Path, old: &Path) -> io::Result<()> {
        let program = program_name();
        fs::create_dir(old)?;
        for name in OURS {
            rename(&self.path.join(name), &old.join(name))?;
            (self.after)()?;
        }
        for name in names_in(new)? {
            if name != *program {
                rename(&new.join(&name), &self.path.join(&name))?;
                (self.after)()?;
            }
        }
        let place = self.path.join(&program);
        rename(&place, &self.path.join(old_program_name()))?;
        (self.after)()?;
        // This one makes it the version in place.
        rename(&new.join(&program), &place)?;
        let _ = remove(new);
        Ok(())
    }

    /// Removes the version before and what stopped updates left. Returns whether nothing is left to
    /// remove: a version that still runs is not touched.
    pub fn forget_the_version_before(&self) -> bool {
        match self.how {
            #[cfg(target_os = "linux")]
            How::Exchange => {
                let lib = self.path.parent().unwrap_or(&self.path);
                let mut is_done = true;
                for name in names_in(lib).unwrap_or_default() {
                    let path = lib.join(&name);
                    let name = name.to_string_lossy();
                    let number = |of: &str| {
                        let number = name.strip_prefix(of)?.strip_prefix('.')?;
                        (!number.is_empty()).then_some(number)
                    };
                    let is_old = number(OLD).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
                    let is_new = number(NEW).is_some_and(|n| n.len() == 6) && is_stale(&path);
                    if is_old || is_new {
                        let runs = is_running(&path.join(program_name()));
                        is_done &= !runs && remove(&path).is_ok();
                    }
                }
                is_done
            }
            How::EachEntry => {
                let is_done = forget(&self.path).unwrap_or(false);
                let new = self.path.join(NEW);
                if is_stale(&new) && !is_half_swapped(&self.path) {
                    let _ = remove(&new);
                }
                is_done
            }
        }
    }
}

/// Puts right what an update stopped in the middle left (Windows). Called before anything is read
/// from the folder.
pub(crate) fn settle(program: &Path) -> Program {
    let folder = program.parent().unwrap_or(program);
    let place = folder.join(program_name());
    let old_program = folder.join(old_program_name());
    let is_old = program == old_program;
    if is_half_swapped(folder) || (is_old && !place.exists()) {
        if let Err(error) = put_back(folder) {
            eprintln!("the update that was stopped could not be undone: {error}");
        }
        return Program {
            cores: folder.join(CORES),
            path: place,
        };
    }
    // The version before, started by its new name, has its own emulators there.
    let kept = folder.join(OLD).join(CORES);
    Program {
        cores: if is_old && kept.is_dir() {
            kept
        } else {
            program.with_file_name(CORES)
        },
        path: program.to_owned(),
    }
}

/// Whether a swap did not reach its end (Windows). The program is the last to move and the last
/// removed: that of the version before is not there yet, and the new one still waits. Without the
/// second, the player may have deleted the first by hand, and the version in place is the new one,
/// unless it is not whole.
fn is_half_swapped(folder: &Path) -> bool {
    let waits = folder.join(NEW).join(program_name());
    folder.join(OLD).is_dir()
        && !folder.join(old_program_name()).exists()
        && (waits.exists() || check(folder).is_err())
}

/// Undoes a swap that did not reach its end. It may itself be stopped anywhere, and done again.
fn put_back(folder: &Path) -> io::Result<()> {
    let (place, old_program) = (folder.join(program_name()), folder.join(old_program_name()));
    // Stopped from here on, it is to be done again: this is what says so, whatever became of the
    // new program.
    let waits = folder.join(NEW).join(program_name());
    if !waits.exists() {
        let _ = fs::create_dir_all(&waits);
    }
    // First: from here on a program is in place.
    if !place.exists() && old_program.exists() {
        rename(&old_program, &place)?;
    }
    let old = folder.join(OLD);
    for name in names_in(&old)? {
        let at = folder.join(&name);
        remove(&at)?;
        rename(&old.join(&name), &at)?;
    }
    remove(&old)?;
    remove(&folder.join(NEW))
}

/// Removes the version before from a folder. False when it still runs.
fn forget(folder: &Path) -> io::Result<bool> {
    let old_program = folder.join(old_program_name());
    if is_running(&old_program) {
        return Ok(false);
    }
    if is_half_swapped(folder) {
        // These emulators are the only ones.
        put_back(folder)?;
        return Ok(true);
    }
    // In this order: its emulators without its program may be taken for a swap to undo.
    remove(&folder.join(OLD))?;
    remove(&old_program)?;
    Ok(true)
}

/// Whether the folder is what an archive leaves, and holds nothing else but `also`.
fn holds_an_archive(folder: &Path, also: &[&str]) -> bool {
    let program = program_name();
    let is_known = |name: &OsString| {
        let mut known = OURS.iter().chain(also);
        name == &*program || known.any(|known| name == known)
    };
    let is_plain = |name: &str| !folder.join(name).is_symlink();
    let is_built_here = folder.ancestors().any(|at| at.join(BUILD_MARK).exists());
    check(folder).is_ok()
        && folder.join("licenses/README.txt").is_file()
        && names_in(folder).is_ok_and(|names| names.iter().all(is_known))
        && OURS.iter().all(|name| is_plain(name))
        && is_plain(&program)
        && !is_built_here
}

/// The program and both emulators are there.
fn check(folder: &Path) -> io::Result<()> {
    let cores = [System::Gba, System::Ds].map(|system| Path::new(CORES).join(library_name(system)));
    for needed in [PathBuf::from(program_name())].iter().chain(&cores) {
        let file = fs::metadata(folder.join(needed));
        if !file.is_ok_and(|file| file.is_file() && file.len() > 0) {
            let error = format!("it lacks {}", needed.display());
            return Err(io::Error::new(io::ErrorKind::InvalidData, error));
        }
    }
    Ok(())
}

fn names_in(folder: &Path) -> io::Result<Vec<OsString>> {
    let entries = fs::read_dir(folder)?;
    entries.map(|entry| Ok(entry?.file_name())).collect()
}

/// A file or a folder, if it is there.
fn remove(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// On Windows an antivirus may hold for a moment what was just written.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = if cfg!(windows) { 10 } else { 1 };
    loop {
        tries -= 1;
        match fs::rename(from, to) {
            Err(error) if tries > 0 && error.kind() != io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

/// Linux and Windows both refuse to write in a program that runs.
fn is_running(program: &Path) -> bool {
    let opened = OpenOptions::new().write(true).open(program);
    opened.is_err_and(|error| error.kind() != io::ErrorKind::NotFound)
}

fn is_stale(path: &Path) -> bool {
    let changed = fs::metadata(path).and_then(|found| found.modified());
    changed.is_ok_and(|at| {
        let age = SystemTime::now().duration_since(at);
        age.is_ok_and(|age| age > STALE)
    })
}

#[cfg(target_os = "linux")]
fn identity(folder: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;

    let found = fs::symlink_metadata(folder).ok()?;
    Some((found.dev(), found.ino()))
}

/// What was made in it is there after a power cut. Windows opens no folder, and needs none of it.
fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(folder)?.sync_all()?;
    }
    Ok(())
}
