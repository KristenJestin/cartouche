//! The folder of a made-up program, with a local server for GitHub. Nothing here is on the machine's
//! own Cartouche: everything is in temporary folders.

use std::collections::BTreeMap;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::github::{Server, until};
use tempfile::TempDir;

use super::super::desktop::OwnFolder;
#[cfg(any(target_os = "linux", windows))]
use super::super::desktop::start;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use super::super::desktop::{start_again, wired};
use super::*;
use crate::update::{Installer, Place, Step, Updates, Version};

const HOWS: &[How] = &[
    #[cfg(target_os = "linux")]
    How::Exchange,
    How::EachEntry,
];

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn cores() -> [String; 2] {
    [System::Gba, System::Ds].map(library_name)
}

/// What is in the archive of a version, its folder left out.
fn files(version: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::from([
        (program_name(), format!("program {version}").into_bytes()),
        ("licenses/README.txt".into(), version.into()),
        ("share/applications/made-up.desktop".into(), "entry".into()),
    ]);
    for core in cores() {
        files.insert(format!("{CORES}/{core}"), format!("core {version}").into());
    }
    files
}

fn tar_of(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let zipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut tar = tar::Builder::new(zipped);
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        let name = format!("cartouche-made-up/{name}");
        tar.append_data(&mut header, name, &bytes[..]).unwrap();
    }
    tar.into_inner().unwrap().finish().unwrap()
}

fn zip_of(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.add_directory("cartouche-made-up/", options).unwrap();
    for (name, bytes) in files {
        zip.start_file(format!("cartouche-made-up/{name}"), options)
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A computer with a version of Cartouche, as each system has it.
struct Computer {
    home: TempDir,
    server: Server,
    how: How,
}

impl Computer {
    fn new(how: How, installed: &str) -> Self {
        let computer = Self {
            home: TempDir::new().unwrap(),
            server: Server::start(),
            how,
        };
        for (name, bytes) in files(installed) {
            if !name.starts_with(SHARE) {
                let at = computer.path().join(name);
                fs::create_dir_all(at.parent().unwrap()).unwrap();
                fs::write(at, bytes).unwrap();
            }
        }
        #[cfg(unix)]
        {
            let bin = computer.root().join("bin");
            fs::create_dir(&bin).unwrap();
            let link = bin.join("cartouche");
            std::os::unix::fs::symlink("../lib/cartouche/cartouche", link).unwrap();
        }
        computer
    }

    fn root(&self) -> PathBuf {
        let root = self.home.path();
        // macOS's temporary folder is behind a link. Windows would write another kind of path.
        if cfg!(unix) {
            fs::canonicalize(root).unwrap()
        } else {
            root.to_owned()
        }
    }

    fn path(&self) -> PathBuf {
        self.root().join("lib/cartouche")
    }

    fn program(&self) -> PathBuf {
        self.path().join(program_name())
    }

    fn folder(&self) -> Option<Folder> {
        match self.how {
            #[cfg(target_os = "linux")]
            How::Exchange => Folder::installed(&self.program()),
            How::EachEntry => Folder::unpacked(&self.program()),
        }
    }

    fn suffix(&self) -> &'static str {
        match self.how {
            #[cfg(target_os = "linux")]
            How::Exchange => "-made-up.tar.gz",
            How::EachEntry => "-made-up.zip",
        }
    }

    fn pack(&self, files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
        if self.suffix().ends_with("zip") {
            zip_of(files)
        } else {
            tar_of(files)
        }
    }

    fn publish(&self, version: &str, archive: &[u8]) {
        let tag = format!("v{version}");
        self.server.publish(&[&tag], self.suffix(), archive);
        let path = format!("/{tag}{}", self.suffix());
        self.server.serve(&path, archive);
    }

    fn archive(&self, files: &BTreeMap<String, Vec<u8>>) -> PathBuf {
        let at = self.root().join(format!("archive{}", self.suffix()));
        fs::write(&at, self.pack(files)).unwrap();
        at
    }

    fn open(&self, installed: &str, folder: Option<Folder>) -> Updates {
        let place = Place {
            memory: self.root().join("share/updates.json"),
            download: self.root().join("cache/update"),
        };
        let own = OwnFolder {
            suffix: self.suffix(),
            folder: folder.map(Arc::new),
        };
        let releases = format!("{}/releases", self.server.address);
        let updates = Updates::new(version(installed), releases, place, own);
        updates.start();
        updates
    }

    /// The next start: the version in place, put right first, and whole. Returns which it is.
    fn starts(&self) -> String {
        let place = self.program();
        // Stopped between two renames, it is there under its other name.
        let program = if place.exists() {
            place
        } else {
            self.path().join(old_program_name())
        };
        let settled = settle(&program);
        assert_eq!(settled.path, self.program(), "not in its place");
        let read = |path: &Path| fs::read_to_string(path).unwrap();
        let program = read(&settled.path);
        let version = program.strip_prefix("program ").unwrap();
        for core in cores() {
            let core = read(&settled.cores.join(core));
            assert_eq!(core, format!("core {version}"), "mixed versions");
        }
        assert_eq!(read(&self.path().join("licenses/README.txt")), version);
        version.to_owned()
    }

    /// What is beside the program and its folder, but not theirs.
    fn leftovers(&self) -> Vec<OsString> {
        let mut names = names_in(&self.path()).unwrap();
        names.extend(names_in(self.path().parent().unwrap()).unwrap());
        let ours = [&*program_name(), "cartouche", CORES, "licenses"];
        names.retain(|name| !ours.iter().any(|ours| name == ours));
        names
    }
}

fn reaches(updates: &Updates, step: &Step) {
    until(&format!("{step:?}, but {:?}", updates.step()), || {
        updates.step() == *step
    });
}

#[test]
fn a_new_version_is_offered_downloaded_and_put_in_place_whole() {
    for &how in HOWS {
        let computer = Computer::new(how, "0.1.0");
        let save = computer.root().join("share/a-save");
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        fs::write(&save, "a position").unwrap();
        computer.publish("0.2.0", &computer.pack(&files("0.2.0")));
        let folder = computer.folder().expect("it is ours");
        let updates = computer.open("0.1.0", Some(folder));
        reaches(&updates, &Step::Offered(version("0.2.0")));
        let address = format!("/v0.2.0{}", computer.suffix());
        assert_eq!(computer.server.asked(&address), 0, "downloaded unasked");
        assert_eq!(updates.emulators(), None);

        updates.install();
        reaches(&updates, &Step::Ready(version("0.2.0")));
        // This one still runs, with its own emulators.
        let mine = updates.emulators().unwrap().join(&cores()[0]);
        assert_eq!(fs::read_to_string(mine).unwrap(), "core 0.1.0");

        assert_eq!(computer.starts(), "0.2.0");
        assert!(!computer.path().join(SHARE).exists());
        assert!(!computer.leftovers().is_empty(), "the one before is kept");
        let new = computer.folder().expect("it is still ours");
        assert!(new.forget_the_version_before());
        assert_eq!(computer.leftovers(), Vec::<OsString>::new());
        assert_eq!(computer.starts(), "0.2.0");
        assert_eq!(fs::read_to_string(&save).unwrap(), "a position");
    }
}

#[test]
fn an_archive_that_is_not_whole_changes_nothing() {
    for &how in HOWS {
        let mut lacking = vec![program_name()];
        lacking.extend(cores().map(|core| format!("{CORES}/{core}")));
        let mut archives: Vec<Vec<u8>> = Vec::new();
        let computer = Computer::new(how, "0.1.0");
        for name in lacking {
            let mut files = files("0.2.0");
            files.remove(&name);
            archives.push(computer.pack(&files));
            files.insert(name, Vec::new());
            archives.push(computer.pack(&files));
        }
        let whole = computer.pack(&files("0.2.0"));
        archives.push(whole[..whole.len() / 2].to_vec());
        archives.push(b"not an archive".to_vec());
        for archive in archives {
            computer.publish("0.2.0", &archive);
            let _ = fs::remove_file(computer.root().join("share/updates.json"));
            let updates = computer.open("0.1.0", computer.folder());
            reaches(&updates, &Step::Offered(version("0.2.0")));
            updates.install();
            reaches(&updates, &Step::Failed(version("0.2.0")));
            assert_eq!(updates.emulators(), None);
            assert_eq!(computer.leftovers(), Vec::<OsString>::new());
            assert_eq!(computer.starts(), "0.1.0");
        }
    }
}

#[test]
fn a_wrong_sum_or_a_download_cut_short_changes_nothing() {
    for &how in HOWS {
        let computer = Computer::new(how, "0.1.0");
        let archive = computer.pack(&files("0.2.0"));
        let mut changed = archive.clone();
        *changed.last_mut().unwrap() ^= 1;
        for wrong in [&archive[..archive.len() / 2], &changed] {
            computer.publish("0.2.0", &archive);
            let path = format!("/v0.2.0{}", computer.suffix());
            computer.server.serve(&path, wrong);
            let updates = computer.open("0.1.0", computer.folder());
            reaches(&updates, &Step::Offered(version("0.2.0")));
            updates.install();
            reaches(&updates, &Step::Failed(version("0.2.0")));
            assert_eq!(computer.leftovers(), Vec::<OsString>::new());
            assert_eq!(computer.starts(), "0.1.0");
        }
    }
}

/// `after` of a folder: lets that many files and renames pass, then does `what`.
fn stops_after(
    passes: usize,
    what: fn() -> io::Result<()>,
) -> (
    Arc<AtomicUsize>,
    Box<dyn Fn() -> io::Result<()> + Send + Sync>,
) {
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    let after = move || match counted.fetch_add(1, Ordering::Relaxed) {
        at if at == passes => what(),
        _ => Ok(()),
    };
    (count, Box::new(after))
}

#[test]
fn no_space_left_changes_nothing() {
    for &how in HOWS {
        let computer = Computer::new(how, "0.1.0");
        let archive = computer.archive(&files("0.2.0"));
        for passes in 0..files("0.2.0").len() {
            let mut folder = computer.folder().unwrap();
            let full = || Err(io::ErrorKind::StorageFull.into());
            folder.after = stops_after(passes, full).1;
            let error = folder.prepare(&archive).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::StorageFull);
            assert_eq!(computer.leftovers(), Vec::<OsString>::new());
            assert_eq!(computer.starts(), "0.1.0");
        }
    }
}

#[test]
fn a_swap_that_fails_puts_the_version_before_back() {
    let mut passes = 0;
    loop {
        let computer = Computer::new(How::EachEntry, "0.1.0");
        let mut folder = computer.folder().unwrap();
        folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
        let (count, after) = stops_after(passes, || Err(io::Error::other("refused")));
        folder.after = after;
        let swapped = folder.swap();
        if count.load(Ordering::Relaxed) <= passes {
            swapped.unwrap();
            break;
        }
        swapped.unwrap_err();
        assert_eq!(folder.emulators(), None);
        assert_eq!(computer.leftovers(), Vec::<OsString>::new());
        assert_eq!(computer.starts(), "0.1.0");
        passes += 1;
    }
    // Two folders out, two in, the program out.
    assert_eq!(passes, 5);
}

/// A panic stands for the end of the program: nothing after it runs.
/// A swap failed on Windows, then so did putting things back: the emulators are only among the old.
#[test]
fn trying_again_after_a_swap_that_could_not_be_undone_loses_no_emulator() {
    for clicks in [true, false] {
        let computer = Computer::new(How::EachEntry, "0.1.0");
        let folder = computer.folder().unwrap();
        let old = computer.path().join(OLD);
        fs::create_dir(&old).unwrap();
        fs::rename(computer.path().join(CORES), old.join(CORES)).unwrap();
        if clicks {
            folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
            folder.swap().unwrap();
            assert_eq!(computer.starts(), "0.2.0");
        } else {
            folder.forget_the_version_before();
            assert_eq!(computer.starts(), "0.1.0");
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_version_put_there_since_by_install_sh_is_not_replaced() {
    let computer = Computer::new(How::Exchange, "0.1.0");
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    // As install.sh does.
    let other = Computer::new(How::Exchange, "0.3.0");
    fs::rename(computer.path(), computer.root().join("before")).unwrap();
    fs::rename(other.path(), computer.path()).unwrap();
    assert!(folder.swap().is_err());
    assert_eq!(computer.starts(), "0.3.0");
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
}

#[cfg(target_os = "linux")]
#[test]
fn a_copy_left_open_keeps_its_emulators_when_another_installs_a_version() {
    let computer = Computer::new(How::Exchange, "0.1.0");
    let (open, other) = (computer.folder().unwrap(), computer.folder().unwrap());
    assert_eq!(open.emulators(), None);
    other.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    assert_eq!(open.emulators(), None, "nothing has moved yet");
    other.swap().unwrap();
    let mine = open.emulators().expect("they moved").join(&cores()[0]);
    assert_eq!(fs::read_to_string(mine).unwrap(), "core 0.1.0");
    let new = computer.folder().unwrap();
    assert_eq!(new.emulators(), None, "the new one has its own in place");
}

/// Windows: the player deletes `cartouche.old.exe` before the app does.
#[test]
fn a_finished_swap_whose_old_program_was_deleted_is_not_undone() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    folder.swap().unwrap();
    fs::remove_file(computer.path().join(old_program_name())).unwrap();
    assert_eq!(computer.starts(), "0.2.0");
    let new = computer.folder().expect("it is still ours");
    assert!(new.forget_the_version_before());
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
    assert_eq!(computer.starts(), "0.2.0");
}

/// The same, while the version after is already unpacked beside.
#[test]
fn the_version_before_is_gone_once_the_next_is_unpacked() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    folder.swap().unwrap();
    let new = computer.folder().unwrap();
    new.prepare(&computer.archive(&files("0.3.0"))).unwrap();
    let _ = fs::remove_file(computer.path().join(old_program_name()));
    assert_eq!(computer.starts(), "0.2.0");
}

#[cfg(unix)]
fn allow(folder: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
}

/// The swap fails once the new emulators are in place, and so does undoing it.
#[cfg(unix)]
#[test]
fn a_swap_that_could_not_be_undone_is_undone_at_the_next_start() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let old = computer.path().join(OLD);
    let mut folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    let count = AtomicUsize::new(0);
    let held = old.clone();
    folder.after = Box::new(move || {
        if count.fetch_add(1, Ordering::Relaxed) < 3 {
            return Ok(());
        }
        allow(&held, 0o555);
        Err(io::Error::other("refused"))
    });
    folder.swap().unwrap_err();
    allow(&old, 0o755);
    assert_eq!(computer.starts(), "0.1.0");
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
}

/// The new program was deleted: the version before takes its place back, in two times.
#[cfg(unix)]
#[test]
fn a_version_put_back_halfway_is_put_back_at_the_next_start() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
    folder.swap().unwrap();
    fs::remove_file(computer.program()).unwrap();
    let old = computer.path().join(OLD);
    allow(&old, 0o555);
    settle(&computer.path().join(old_program_name()));
    allow(&old, 0o755);
    assert_eq!(computer.starts(), "0.1.0");
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
}

#[test]
fn a_game_does_not_wait_for_the_unpacking() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let mut folder = computer.folder().unwrap();
    let (goes_on, waits) = std::sync::mpsc::channel::<()>();
    let (unpacks, is_unpacking) = std::sync::mpsc::channel();
    let waits = Mutex::new(waits);
    folder.after = Box::new(move || {
        let _ = unpacks.send(());
        let _ = waits.lock().unwrap().recv();
        Ok(())
    });
    let archive = computer.archive(&files("0.2.0"));
    std::thread::scope(|scope| {
        scope.spawn(|| folder.prepare(&archive).unwrap());
        is_unpacking.recv().unwrap();
        let (says, said) = std::sync::mpsc::channel();
        let asked = &folder;
        scope.spawn(move || says.send(asked.emulators()));
        let answer = said.recv_timeout(Duration::from_secs(5));
        drop(goes_on);
        assert_eq!(answer, Ok(None));
    });
}

#[test]
fn stopped_anywhere_in_the_swap_a_whole_version_still_starts() {
    for &how in HOWS {
        let mut passes = 0;
        loop {
            let computer = Computer::new(how, "0.1.0");
            let mut folder = computer.folder().unwrap();
            folder.prepare(&computer.archive(&files("0.2.0"))).unwrap();
            let (count, after) = stops_after(passes, || panic!("stopped"));
            folder.after = after;
            let end = catch_unwind(AssertUnwindSafe(|| folder.swap()));
            if count.load(Ordering::Relaxed) <= passes {
                end.unwrap().unwrap();
                assert_eq!(computer.starts(), "0.2.0");
                break;
            }
            // Of the exchange the only stop is after it, when all is done.
            let expected = if how == How::EachEntry {
                "0.1.0"
            } else {
                "0.2.0"
            };
            assert_eq!(computer.starts(), expected, "stopped after {passes}");
            assert_eq!(computer.starts(), expected, "the second time");

            // And the next update passes.
            let next = computer.folder().expect("it is still ours");
            next.prepare(&computer.archive(&files("0.3.0"))).unwrap();
            next.swap().unwrap();
            assert_eq!(computer.starts(), "0.3.0");
            passes += 1;
        }
        assert_eq!(passes, if how == How::EachEntry { 5 } else { 1 });
    }
}

#[test]
fn stopped_while_unpacking_the_version_before_starts_and_the_next_update_passes() {
    for &how in HOWS {
        for passes in 0..files("0.2.0").len() {
            let computer = Computer::new(how, "0.1.0");
            let archive = computer.archive(&files("0.2.0"));
            let mut folder = computer.folder().unwrap();
            folder.after = stops_after(passes, || panic!("stopped")).1;
            catch_unwind(AssertUnwindSafe(|| folder.prepare(&archive))).unwrap_err();
            assert_eq!(computer.starts(), "0.1.0");
            let next = computer.folder().expect("it is still ours");
            next.prepare(&archive).unwrap();
            next.swap().unwrap();
            assert_eq!(computer.starts(), "0.2.0");
        }
    }
}

/// Undoing may be stopped too, as may be the removal of the version before.
#[test]
fn what_puts_right_may_be_stopped_too() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let (path, old) = (computer.path(), computer.path().join(OLD));
    // The program is back, one folder is, the other is half removed.
    fs::create_dir(&old).unwrap();
    fs::rename(path.join(CORES), old.join(CORES)).unwrap();
    fs::create_dir(path.join(CORES)).unwrap();
    fs::write(path.join(CORES).join(&cores()[0]), "core 0.2.0").unwrap();
    assert_eq!(computer.starts(), "0.1.0");
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());

    // The version before is half removed: this one is not taken for an update to undo.
    fs::create_dir_all(old.join(CORES)).unwrap();
    fs::write(old.join(CORES).join(&cores()[0]), "core 0.0.9").unwrap();
    fs::write(path.join(old_program_name()), "program 0.0.9").unwrap();
    assert_eq!(computer.starts(), "0.1.0");
    assert!(computer.folder().unwrap().forget_the_version_before());
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
}

#[test]
fn a_folder_that_is_not_ours_is_left_alone() {
    type Spoil = fn(&Computer);
    let spoilt: &[(&str, Spoil)] = &[
        ("a file of the player", |c| {
            fs::write(c.path().join("a-game.gba"), "mine").unwrap();
        }),
        ("a folder of the player", |c| {
            fs::create_dir(c.path().join("saves")).unwrap();
        }),
        ("no emulator", |c| {
            fs::remove_file(c.path().join(CORES).join(&cores()[1])).unwrap();
        }),
        ("no licences: built by hand", |c| {
            fs::remove_dir_all(c.path().join("licenses")).unwrap();
        }),
        ("a folder where programs are built", |c| {
            fs::write(c.root().join(BUILD_MARK), "").unwrap();
        }),
        #[cfg(unix)]
        ("emulators that are elsewhere", |c| {
            let at = c.root().join("elsewhere");
            fs::rename(c.path().join(CORES), &at).unwrap();
            std::os::unix::fs::symlink(at, c.path().join(CORES)).unwrap();
        }),
        #[cfg(unix)]
        ("a folder that cannot be written", |c| {
            use std::os::unix::fs::PermissionsExt;
            let read_only = fs::Permissions::from_mode(0o555);
            fs::set_permissions(c.path(), read_only).unwrap();
        }),
    ];
    for &how in HOWS {
        for (what, spoil) in spoilt {
            let computer = Computer::new(how, "0.1.0");
            assert!(computer.folder().is_some());
            spoil(&computer);
            assert!(computer.folder().is_none(), "{how:?}: {what}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(computer.path(), fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
    }
    // It says that there is a version, and never downloads it.
    let computer = Computer::new(HOWS[0], "0.1.0");
    computer.publish("0.2.0", &computer.pack(&files("0.2.0")));
    let updates = computer.open("0.1.0", None);
    reaches(&updates, &Step::Offered(version("0.2.0")));
    updates.install();
    assert_eq!(updates.step(), Step::Offered(version("0.2.0")));
}

#[cfg(target_os = "linux")]
#[test]
fn only_what_install_sh_made_is_ours_on_linux() {
    let computer = Computer::new(How::Exchange, "0.1.0");
    let link = computer.root().join("bin/cartouche");
    fs::remove_file(&link).unwrap();
    assert!(computer.folder().is_none(), "nothing leads to it");
    std::os::unix::fs::symlink("/bin/sh", &link).unwrap();
    assert!(computer.folder().is_none(), "the link leads elsewhere");
    fs::remove_file(&link).unwrap();
    fs::write(&link, "").unwrap();
    assert!(computer.folder().is_none(), "it is not a link");
}

#[test]
fn an_archive_that_leaves_its_folder_or_holds_a_link_is_refused() {
    let home = TempDir::new().unwrap();
    let into = home.path().join("a/b/into");
    let refused = |name: &str, archive: &[u8]| {
        let _ = fs::remove_dir_all(home.path().join("a"));
        fs::create_dir_all(&into).unwrap();
        let at = home.path().join(name);
        fs::write(&at, archive).unwrap();
        let error = archive::unpack(&at, &into, "cartouche", &|| Ok(())).unwrap_err();
        let written = names_in(&into).unwrap();
        assert!(written.is_empty(), "{written:?} is written");
        assert_eq!(names_in(&home.path().join("a/b")).unwrap(), ["into"]);
        error.to_string()
    };
    // The crates that write archives refuse these names: they are written over good ones.
    let tar_named = |name: &str, kind: tar::EntryType| {
        let mut header = tar::Header::new_gnu();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(kind);
        if kind.is_symlink() || kind.is_hard_link() {
            header.set_link_name("../../out").unwrap();
        }
        let bytes = if kind.is_file() { &b"out"[..] } else { &[] };
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        let zipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(zipped);
        tar.append(&header, bytes).unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    };
    for name in ["x/../../out", "../out", "/out", "x/c:out", "x/..\\out"] {
        let error = refused("a.tar.gz", &tar_named(name, tar::EntryType::Regular));
        assert!(error.contains("leaves the folder"), "{name}: {error}");
    }
    for kind in [tar::EntryType::Symlink, tar::EntryType::Link] {
        let error = refused("a.tar.gz", &tar_named("x/out", kind));
        assert!(error.contains("is not a file"), "{error}");
    }

    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    zip.start_file("x/12/45/out", options).unwrap();
    zip.write_all(b"out").unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    for at in 0..bytes.len() - 11 {
        if &bytes[at..at + 11] == b"x/12/45/out" {
            bytes[at..at + 11].copy_from_slice(b"x/../../out");
        }
    }
    let error = refused("a.zip", &bytes);
    assert!(error.contains("leaves the folder"), "{error}");
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    zip.add_symlink("x/out", "../../out", options).unwrap();
    let error = refused("a.zip", &zip.finish().unwrap().into_inner());
    assert!(error.contains("is not a file"), "{error}");
}

#[test]
fn an_archive_larger_than_it_says_is_refused() {
    let home = TempDir::new().unwrap();
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    zip.start_file("x/file", options).unwrap();
    zip.write_all(&[7; 1000]).unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    // The size once unpacked, in the list at the end of a zip.
    let list = bytes.windows(4).position(|at| at == b"PK\x01\x02").unwrap();
    bytes[list + 24..list + 28].copy_from_slice(&10_u32.to_le_bytes());
    let at = home.path().join("a.zip");
    fs::write(&at, bytes).unwrap();
    let into = home.path().join("into");
    fs::create_dir(&into).unwrap();
    archive::unpack(&at, &into, "cartouche", &|| Ok(())).unwrap_err();
    let written = fs::metadata(into.join("file")).map_or(0, |file| file.len());
    assert!(written <= 11, "{written} bytes were written");
}

const ROLE: &str = "CARTOUCHE_TEST_RUNNING_PROGRAM";

/// Not a test by itself: the program of the test below, which runs from the folder it replaces.
#[test]
fn as_the_program_that_runs() {
    let Some(archive) = std::env::var_os(ROLE) else {
        return;
    };
    let program = std::env::current_exe().unwrap();
    // As a program opened from its folder is.
    std::env::set_current_dir(program.parent().unwrap()).unwrap();
    let folder = Folder::of(&program).expect("it is ours");
    // Its emulator was used, and let go at the end of the game.
    let core = program.with_file_name(CORES).join(&cores()[0]);
    // Safety: the emulator is the made-up one of cartouche-emu's tests.
    drop(unsafe { libloading::Library::new(core) }.unwrap());
    folder.prepare(Path::new(&archive)).unwrap();
    folder.swap().unwrap();
    let mine = folder.emulators().unwrap().join(&cores()[0]);
    // Safety: the same.
    drop(unsafe { libloading::Library::new(mine) }.unwrap());
    let next = Folder::of(&folder.path.join(program_name())).expect("the new one is ours");
    assert!(
        !next.forget_the_version_before(),
        "a version that runs is removed"
    );
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_program_that_runs_puts_another_in_its_place() {
    let computer = Computer::new(HOWS[0], "0.1.0");
    let tests = std::env::current_exe().unwrap();
    let (prefix, suffix) = (std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX);
    // Cargo leaves it beside the tests.
    let fake = tests.with_file_name(format!("{prefix}cartouche_fake_core{suffix}"));
    fs::copy(&tests, computer.program()).unwrap();
    fs::copy(fake, computer.path().join(CORES).join(&cores()[0])).unwrap();
    let archive = computer.archive(&files("0.2.0"));
    let ran = Command::new(computer.program())
        .args([
            "--exact",
            "platform::folder::tests::as_the_program_that_runs",
        ])
        .env(ROLE, archive)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    assert_eq!(computer.starts(), "0.2.0");
    // It has ended: nothing keeps it any more.
    until("removal", || {
        computer.folder().unwrap().forget_the_version_before()
    });
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const WIRED: &str = "CARTOUCHE_TEST_WIRED_PROGRAM";

/// Not a test by itself: the app of the test below, in a process of its own as what it sets is the
/// process's. No window is opened: the test says when the first image is shown, and does what Rune
/// does last.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn as_the_app_that_starts_again() {
    let Some(program) = std::env::var_os(WIRED).map(PathBuf::from) else {
        return;
    };
    let home = TempDir::new().unwrap();
    let updates = wired(version("0.1.0"), &program, home.path(), home.path()).unwrap();
    assert_eq!(updates.way(), crate::update::Way::Itself);
    let lib = program.parent().unwrap().parent().unwrap();
    let before = lib.join(format!("{OLD}.1"));
    // Longer than the time between two looks at the first image.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(before.exists(), "removed before the first image");
    rune::marks::mark("frame.first.presented");
    until("removal", || !before.exists());

    start_again();
    assert!(!updates.restart(), "nothing was installed");
    updates.set_step(Step::Ready(version("0.2.0")));
    assert!(updates.restart());
    start_again();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn the_app_forgets_the_version_before_after_its_first_image_and_starts_the_new_one_at_its_end() {
    let computer = Computer::new(How::Exchange, "0.1.0");
    let trace = computer.root().join("trace");
    let script = format!(
        "#!/bin/sh\necho \"$RUNE_RELAUNCH_AFTER\" >>'{}'\n",
        trace.display()
    );
    fs::write(computer.program(), script).unwrap();
    allow(&computer.program(), 0o755);
    let before = computer.path().with_file_name(format!("{OLD}.1"));
    fs::create_dir(before).unwrap();
    let app = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "platform::folder::tests::as_the_app_that_starts_again",
        ])
        .env(WIRED, computer.program())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let id = app.id();
    let ran = app.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
    let started = || fs::read_to_string(&trace).unwrap_or_default();
    until("start", || started().ends_with('\n'));
    assert_eq!(started(), format!("{id}\n"), "once, after this app");
}

/// The link of Linux still leads to the version in place, which is what is started.
#[cfg(target_os = "linux")]
#[test]
fn restart_starts_the_new_version() {
    let computer = Computer::new(How::Exchange, "0.1.0");
    let trace = computer.root().join("trace");
    let mut new = files("0.2.0");
    let script = format!(
        "#!/bin/sh\necho \"$# $RUNE_RELAUNCH_AFTER\" >'{0}.part'\nmv '{0}.part' '{0}'\n",
        trace.display()
    );
    new.insert(program_name(), script.into_bytes());
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&new)).unwrap();
    folder.swap().unwrap();
    assert_eq!(folder.start, computer.root().join("bin/cartouche"));
    start(&folder.start).unwrap();
    until("start", || trace.exists());
    let said = fs::read_to_string(&trace).unwrap();
    assert_eq!(said, format!("0 {}\n", std::process::id()));
}

#[cfg(windows)]
#[test]
fn restart_starts_the_new_version() {
    let computer = Computer::new(How::EachEntry, "0.1.0");
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let mut new = files("0.2.0");
    // A real program of Windows, which ends at once.
    let program = fs::read(system.join("System32/hostname.exe")).unwrap();
    new.insert(program_name(), program);
    let folder = computer.folder().unwrap();
    folder.prepare(&computer.archive(&new)).unwrap();
    folder.swap().unwrap();
    assert_eq!(folder.start, computer.program());
    start(&folder.start).unwrap();
}

/// `install.sh` in a temporary place, from the same made-up GitHub.
#[cfg(target_os = "linux")]
#[test]
fn install_sh_updates_after_the_app_did_and_the_other_way_round() {
    let mut computer = Computer::new(How::Exchange, "0.0.1");
    computer.home = TempDir::new().unwrap();
    let publish = |version: &str| {
        let mut new = files(version);
        for name in ["org.cartouche.app.desktop", "org.cartouche.app.svg"] {
            let place = if name.ends_with("svg") {
                "icons/hicolor/scalable/apps"
            } else {
                "applications"
            };
            new.insert(format!("{SHARE}/{place}/{name}"), "Exec=x\n".into());
        }
        // install.sh looks at the right to execute, which the app gives itself.
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for (name, bytes) in new {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(if name == program_name() { 0o755 } else { 0o644 });
            let name = format!("cartouche-{version}-linux-x86_64/{name}");
            tar.append_data(&mut header, name, &bytes[..]).unwrap();
        }
        let archive = tar.into_inner().unwrap().finish().unwrap();
        let file = format!("cartouche-{version}-linux-x86_64.tar.gz");
        let path = format!("/download/v{version}/{file}");
        let sum = {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(&archive))
        };
        let list = format!(
            r#"[{{"tag_name":"v{version}","draft":false,"assets":[{{"name":"{file}","size":{},"digest":"sha256:{sum}","browser_download_url":"{}{path}"}}]}}]"#,
            archive.len(),
            computer.server.address
        );
        computer.server.serve("/releases?per_page=100", &*list);
        computer.server.serve("/releases", &*list);
        computer.server.serve(&path, archive);
    };
    let install_sh = || {
        let ran = Command::new("sh")
            .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../install.sh"))
            .env("HOME", computer.root())
            .env("PREFIX", computer.root())
            .env("CARTOUCHE_RELEASES", &computer.server.address)
            .env("CARTOUCHE_SOURCE", "http://127.0.0.1:9")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{said}");
    };
    let app = |from: &str, to: &str| {
        let own = OwnFolder {
            suffix: "-linux-x86_64.tar.gz",
            folder: Some(Arc::new(computer.folder().expect("install.sh made it"))),
        };
        assert_eq!(own.way(), crate::update::Way::Itself);
        let place = Place {
            memory: computer.root().join("data/updates.json"),
            download: computer.root().join("cache/update"),
        };
        let _ = fs::remove_file(&place.memory);
        let releases = format!("{}/releases", computer.server.address);
        let updates = Updates::new(version(from), releases, place, own);
        updates.start();
        reaches(&updates, &Step::Offered(version(to)));
        updates.install();
        reaches(&updates, &Step::Ready(version(to)));
        assert_eq!(computer.starts(), to);
    };

    publish("0.1.0");
    install_sh();
    assert_eq!(computer.starts(), "0.1.0");
    publish("0.2.0");
    app("0.1.0", "0.2.0");
    assert!(!computer.leftovers().is_empty());
    publish("0.3.0");
    install_sh();
    assert_eq!(computer.starts(), "0.3.0");
    // It removed what the app had kept.
    assert_eq!(computer.leftovers(), Vec::<OsString>::new());
    publish("0.4.0");
    app("0.3.0", "0.4.0");
}
