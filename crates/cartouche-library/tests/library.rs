//! The library in a temporary folder, with games made up from bytes and a source that does what
//! each test asks of it.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use cartouche_library::{
    Body, Console, Error, Files, Format, Game, Key, Library, Listed, Listing, NewSave, Place, Save,
    SaveKey, Sha1, Source,
};
use sha1::Digest;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmade up";

fn sha1_of(bytes: &[u8]) -> Sha1 {
    let hash = sha1::Sha1::digest(bytes);
    let text: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    text.parse().unwrap()
}

/// Bytes that no other seed gives, long enough to be cut in the middle of a read.
fn game_bytes(seed: u32) -> Vec<u8> {
    (0..100_000_u32)
        .flat_map(|i| (i ^ seed.wrapping_mul(0x9E37_79B9)).to_le_bytes())
        .collect()
}

#[derive(Default)]
struct Fake {
    listing: Mutex<Listing>,
    files: Mutex<HashMap<Key, Vec<u8>>>,
    covers: Mutex<HashMap<Key, Vec<u8>>>,
    /// The connection stops after this many bytes, once.
    cut_after: Mutex<Option<usize>>,
    offline: Mutex<bool>,
    /// Where each request for a game started.
    asked: Mutex<Vec<u64>>,
    covers_asked: AtomicUsize,
    no_ranges: bool,
    /// Reached by a game's first read, then left: the test acts between the two.
    gate: Option<Arc<Barrier>>,
}

struct CutAfter {
    bytes: Cursor<Vec<u8>>,
    left: usize,
    gate: Option<Arc<Barrier>>,
}

impl Read for CutAfter {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(gate) = self.gate.take() {
            gate.wait();
            gate.wait();
        }
        if self.left == 0 {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        let most = buffer.len().min(self.left);
        let read = self.bytes.read(&mut buffer[..most])?;
        self.left -= read;
        Ok(read)
    }
}

impl Fake {
    fn has(&self, title: &str, bytes: &[u8]) -> Key {
        let sha1 = sha1_of(bytes);
        self.lists(Key::of_content(&sha1), title, Some(sha1), bytes)
    }

    fn lists(&self, key: Key, title: &str, sha1: Option<Sha1>, bytes: &[u8]) -> Key {
        self.listing.lock().unwrap().games.push(Listed {
            key,
            title: title.into(),
            console: Console::Gba,
            format: Format::Gba,
            size: bytes.len() as u64,
            sha1,
            cover: None,
        });
        self.files.lock().unwrap().insert(key, bytes.to_vec());
        key
    }

    fn cut(&self, after: usize) {
        *self.cut_after.lock().unwrap() = Some(after);
    }

    fn asked(&self) -> Vec<u64> {
        self.asked.lock().unwrap().clone()
    }

    fn check(&self) -> Result<(), Error> {
        if *self.offline.lock().unwrap() {
            return Err(Error::Offline);
        }
        Ok(())
    }
}

impl Source for Fake {
    fn list(&self) -> Result<Listing, Error> {
        self.check()?;
        Ok(self.listing.lock().unwrap().clone())
    }

    fn game(&self, game: &Key, from: u64) -> Result<Body, Error> {
        self.check()?;
        self.asked.lock().unwrap().push(from);
        let from = if self.no_ranges { 0 } else { from };
        let files = self.files.lock().unwrap();
        let bytes = files.get(game).ok_or(Error::NotFound)?;
        Ok(Body {
            from,
            bytes: Box::new(CutAfter {
                bytes: Cursor::new(bytes[from as usize..].to_vec()),
                left: self.cut_after.lock().unwrap().take().unwrap_or(usize::MAX),
                gate: self.gate.clone(),
            }),
        })
    }

    fn cover(&self, game: &Key) -> Result<Vec<u8>, Error> {
        self.check()?;
        self.covers_asked.fetch_add(1, Ordering::Relaxed);
        let covers = self.covers.lock().unwrap();
        covers.get(game).cloned().ok_or(Error::NotFound)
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

fn only(library: &Library) -> Game {
    let games = library.games();
    assert_eq!(games.len(), 1, "{games:?}");
    games.into_iter().next().unwrap()
}

fn done(game: &Game) -> u64 {
    match &game.place {
        Place::Elsewhere { progress, .. } => progress.done,
        Place::OnDevice { .. } => panic!("{game:?} is on the device"),
    }
}

fn file(game: &Game) -> Vec<u8> {
    match &game.place {
        Place::OnDevice { file, .. } => fs::read(file).unwrap(),
        Place::Elsewhere { .. } => panic!("{game:?} is not on the device"),
    }
}

fn parts(folder: &Path) -> usize {
    let files = fs::read_dir(folder.join("games")).unwrap();
    files
        .filter(|file| file.as_ref().unwrap().path().extension().unwrap() == "part")
        .count()
}

#[test]
fn a_game_is_downloaded_once_then_plays_from_the_device() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    assert_eq!(done(&only(&library)), 0);

    library.download(source.clone(), &key).wait().unwrap();
    let game = only(&library);
    assert_eq!((game.key, &*game.title), (key, "Comet Drift"));
    assert_eq!(file(&game), game_bytes(1));
    assert_eq!(parts(folder.path()), 0);

    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(source.asked(), [0], "the second time asks nothing");
}

#[test]
fn a_cut_download_resumes_even_after_the_app_was_killed() {
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    {
        let library = Library::open(folder.path()).unwrap();
        library.refresh(&*source).unwrap();
        source.cut(150_000);
        assert_eq!(
            library.download(source.clone(), &key).wait(),
            Err(Error::Cut)
        );
        assert_eq!(done(&only(&library)), 150_000);
    }
    let library = Library::open(folder.path()).unwrap();
    assert_eq!(done(&only(&library)), 150_000);
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(source.asked(), [0, 150_000]);
    assert_eq!(file(&only(&library)), game_bytes(1));
}

#[test]
fn a_source_that_cannot_resume_gives_the_whole_file_again() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake {
        no_ranges: true,
        ..Fake::default()
    });
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    source.cut(150_000);
    assert_eq!(
        library.download(source.clone(), &key).wait(),
        Err(Error::Cut)
    );
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(file(&only(&library)), game_bytes(1));
}

#[test]
fn a_wrong_hash_is_refused_and_leaves_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    source.files.lock().unwrap().insert(key, game_bytes(2));
    library.refresh(&*source).unwrap();
    let refused = library.download(source.clone(), &key).wait();
    assert_eq!(refused, Err(Error::WrongFile));
    assert_eq!(done(&only(&library)), 0);
    assert_eq!(parts(folder.path()), 0);

    let mut longer = game_bytes(1);
    longer.push(0);
    source.files.lock().unwrap().insert(key, longer);
    let refused = library.download(source.clone(), &key).wait();
    assert_eq!(refused, Err(Error::WrongFile));
    assert_eq!(parts(folder.path()), 0);
}

#[test]
fn a_first_half_that_is_no_longer_right_is_started_again() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    source.files.lock().unwrap().insert(key, game_bytes(2));
    source.cut(150_000);
    assert_eq!(
        library.download(source.clone(), &key).wait(),
        Err(Error::Cut)
    );
    source.files.lock().unwrap().insert(key, game_bytes(1));
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(source.asked(), [0, 150_000, 0]);
    assert_eq!(file(&only(&library)), game_bytes(1));
}

#[test]
fn without_a_hash_two_halves_are_never_joined() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.lists(Key::of_place(&["a"]), "Comet Drift", None, &game_bytes(1));
    library.refresh(&*source).unwrap();
    source.cut(150_000);
    assert_eq!(
        library.download(source.clone(), &key).wait(),
        Err(Error::Cut)
    );
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(source.asked(), [0, 0]);
}

#[test]
fn a_download_is_stopped_and_resumed() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let source = Arc::new(Fake {
        gate: Some(gate.clone()),
        ..Fake::default()
    });
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();

    let download = library.download(source.clone(), &key);
    gate.wait();
    assert_eq!(download.result(), None);
    let running = only(&library).place;
    assert!(
        matches!(
            running,
            Place::Elsewhere {
                downloading: true,
                ..
            }
        ),
        "{running:?}"
    );
    // Asked twice, it is one download.
    let again = library.download(source.clone(), &key);
    download.stop();
    gate.wait();
    assert_eq!(again.wait(), Err(Error::Stopped));
    let kept = done(&only(&library));
    assert!(kept > 0);

    let download = library.download(source.clone(), &key);
    gate.wait();
    gate.wait();
    download.wait().unwrap();
    assert_eq!(source.asked(), [0, kept]);
}

#[test]
fn without_network_the_games_and_their_covers_stay() {
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    source.has("Low Tide", &game_bytes(2));
    source.listing.lock().unwrap().games[0].cover = Some(Key::of_place(&["cover", "1"]));
    source.covers.lock().unwrap().insert(key, PNG.to_vec());
    {
        let library = Library::open(folder.path()).unwrap();
        library.refresh(&*source).unwrap();
        library.download(source.clone(), &key).wait().unwrap();
        library
            .set_played(&key, UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .unwrap();
    }
    *source.offline.lock().unwrap() = true;
    let library = Library::open(folder.path()).unwrap();
    let before = library.games();
    assert_eq!(library.refresh(&*source), Err(Error::Offline));
    assert_eq!(library.games(), before);
    assert_eq!(before.len(), 2);
    assert_eq!(fs::read(before[0].cover.as_ref().unwrap()).unwrap(), PNG);
    assert_eq!(
        before[0].last_played,
        Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
    );
    assert_eq!(file(&before[0]), game_bytes(1));
}

#[test]
fn a_cover_is_fetched_when_it_changes_and_only_then() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Fake::default();
    let key = source.has("Comet Drift", &game_bytes(1));
    source.listing.lock().unwrap().games[0].cover = Some(Key::of_place(&["1"]));
    // What a server gives in place of an image is not one.
    source
        .covers
        .lock()
        .unwrap()
        .insert(key, b"<html>".to_vec());
    library.refresh(&source).unwrap();
    assert_eq!(only(&library).cover, None);

    source.covers.lock().unwrap().insert(key, PNG.to_vec());
    library.refresh(&source).unwrap();
    library.refresh(&source).unwrap();
    assert_eq!(source.covers_asked.load(Ordering::Relaxed), 2);
    let first = only(&library).cover.unwrap();

    source.listing.lock().unwrap().games[0].cover = Some(Key::of_place(&["2"]));
    library.refresh(&source).unwrap();
    // Another path, or who keeps images by path would show the old one.
    assert_ne!(only(&library).cover.unwrap(), first);
    drop(library);
    Library::open(folder.path()).unwrap();
    assert!(!first.exists());
}

#[test]
fn the_key_of_a_game_survives_the_download_and_a_renamed_file() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    // The server knows no hash: the key comes from the place of the file.
    let key = source.lists(
        Key::of_place(&["a.gba"]),
        "Comet Drift",
        None,
        &game_bytes(1),
    );
    library.refresh(&*source).unwrap();
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(only(&library).key, key);

    // It is renamed there, and hashed: its key changes for the source, not for us.
    source.listing.lock().unwrap().games.clear();
    let renamed = source.has("Comet Drift (Europe)", &game_bytes(1));
    library.refresh(&*source).unwrap();
    let game = only(&library);
    assert_eq!((game.key, game.listed), (key, Some(renamed)));
    assert_eq!(game.title, "Comet Drift (Europe)");
    assert_eq!(file(&game), game_bytes(1));
}

#[test]
fn a_game_that_leaves_the_source_stays_on_the_device() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    source.has("Low Tide", &game_bytes(2));
    library.refresh(&*source).unwrap();
    library.download(source.clone(), &key).wait().unwrap();
    source.listing.lock().unwrap().games.clear();
    library.refresh(&*source).unwrap();
    let game = only(&library);
    assert_eq!((game.key, game.listed), (key, None));
    assert_eq!(file(&game), game_bytes(1));
}

#[test]
fn files_picked_on_the_device_are_added_and_the_others_refused_in_plain_words() {
    let picked = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = picked.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let zip = picked.path().join("Low Tide.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("../../Low Tide.nds", options).unwrap();
    writer.write_all(&game_bytes(2)).unwrap();
    writer.finish().unwrap();
    let files = Files::new([
        write("Comet Drift.gba", &game_bytes(1)),
        zip,
        write("Small Garden.7z", b"made up"),
        write("Empty.nds", b""),
    ]);

    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let added = library.add(&files).unwrap();
    let refused: Vec<(&str, String)> = added
        .iter()
        .filter_map(|added| Some((&*added.name, added.result.clone().err()?.to_string())))
        .collect();
    assert_eq!(
        refused,
        [
            (
                "Small Garden.7z",
                "this is not a game: it is not a .gba, .nds or .zip file".to_owned()
            ),
            (
                "Empty.nds",
                "this is not a game: the file is empty".to_owned()
            ),
        ]
    );
    // The files picked may go: the library has its own.
    drop(picked);
    let library = Library::open(folder.path()).unwrap();
    let games = library.games();
    let shown: Vec<_> = games.iter().map(|g| (&*g.title, g.console)).collect();
    assert_eq!(
        shown,
        [("Comet Drift", Console::Gba), ("Low Tide", Console::Ds)]
    );
    assert_eq!(file(&games[0]), game_bytes(1));
}

#[test]
fn a_game_added_from_a_file_is_the_one_the_server_lists() {
    let picked = tempfile::tempdir().unwrap();
    let path = picked.path().join("comet_v2.gba");
    fs::write(&path, game_bytes(1)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.add(&Files::new([path])).unwrap();
    let source = Fake::default();
    let listed = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&source).unwrap();
    let game = only(&library);
    assert_eq!((&*game.title, game.listed), ("Comet Drift", Some(listed)));
    assert_eq!(file(&game), game_bytes(1));
}

#[test]
fn a_game_downloaded_without_a_hash_joins_the_one_already_here() {
    let picked = tempfile::tempdir().unwrap();
    let path = picked.path().join("comet_v2.gba");
    fs::write(&path, game_bytes(1)).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.add(&Files::new([path])).unwrap();
    let here = only(&library).key;
    let source = Arc::new(Fake::default());
    let key = source.lists(
        Key::of_place(&["a.gba"]),
        "Comet Drift",
        None,
        &game_bytes(1),
    );
    library.refresh(&*source).unwrap();
    assert_eq!(library.games().len(), 2, "nothing tells yet they are one");
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(only(&library).key, here);
    library.refresh(&*source).unwrap();
    assert_eq!(
        (only(&library).key, only(&library).listed),
        (here, Some(key))
    );
}

#[test]
fn a_lost_index_loses_no_game() {
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    {
        let library = Library::open(folder.path()).unwrap();
        library.refresh(&*source).unwrap();
        library.download(source.clone(), &key).wait().unwrap();
    }
    fs::write(folder.path().join("library.json"), b"{ half a").unwrap();
    let library = Library::open(folder.path()).unwrap();
    assert_eq!(file(&only(&library)), game_bytes(1));
    let kept = fs::read(folder.path().join("library.broken")).unwrap();
    assert_eq!(kept, b"{ half a");
    library.refresh(&*source).unwrap();
    assert_eq!(only(&library).title, "Comet Drift");
}

#[test]
fn a_file_taken_away_can_be_downloaded_again() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    library.download(source.clone(), &key).wait().unwrap();
    let Place::OnDevice { file: path, .. } = only(&library).place else {
        panic!("it is on the device");
    };
    fs::remove_file(path).unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(file(&only(&library)), game_bytes(1));
}

#[test]
fn what_no_game_wants_is_cleaned_at_the_next_launch() {
    let folder = tempfile::tempdir().unwrap();
    Library::open(folder.path()).unwrap();
    let stray = folder
        .path()
        .join(format!("games/{}.part", Key::of_place(&["x"])));
    fs::write(&stray, b"half").unwrap();
    let cover = folder.path().join("covers/half.png.part");
    fs::write(&cover, b"half").unwrap();
    // Not one of ours: left alone.
    let foreign = folder.path().join("games/notes.txt");
    fs::write(&foreign, b"hello").unwrap();
    Library::open(folder.path()).unwrap();
    assert!(!stray.exists() && !cover.exists() && foreign.exists());
}

/// `/dev/full` answers to every write as a full disk does.
#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_says_so_and_the_download_works_once_there_is_room() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    let part = folder.path().join(format!("games/{key}.part"));
    std::os::unix::fs::symlink("/dev/full", &part).unwrap();
    let full = library.download(source.clone(), &key).wait();
    assert_eq!(full, Err(Error::DiskFull));
    fs::remove_file(&part).unwrap();
    library.download(source.clone(), &key).wait().unwrap();
    assert_eq!(file(&only(&library)), game_bytes(1));
}

#[test]
fn the_interface_is_told_of_every_change() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    let reader = library.clone();
    library.on_change(move || {
        // Reading from inside the call must not wait for ever.
        reader.games();
        count.fetch_add(1, Ordering::Relaxed);
    });
    let source = Arc::new(Fake::default());
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();
    assert_eq!(told.load(Ordering::Relaxed), 1);
    library.download(source.clone(), &key).wait().unwrap();
    assert!(told.load(Ordering::Relaxed) > 2);
}
