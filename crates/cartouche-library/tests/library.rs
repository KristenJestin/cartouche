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
    Body, Console, Error, Files, Format, Game, Key, Library, Listed, Listing, NewSave, Place,
    Refused, Save, SaveKey, Sha1, Source,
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
    /// The covers that cannot be had, and why.
    bad_covers: Mutex<HashMap<Key, Error>>,
    /// The connection stops after this many bytes, once.
    cut_after: Mutex<Option<usize>>,
    offline: Mutex<bool>,
    /// Where each request for a game started.
    asked: Mutex<Vec<u64>>,
    covers_asked: AtomicUsize,
    logos: Mutex<HashMap<Key, Result<Vec<u8>, Error>>>,
    logos_asked: AtomicUsize,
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
            logo: None,
        });
        self.files.lock().unwrap().insert(key, bytes.to_vec());
        key
    }

    fn has_with_cover(&self, title: &str, bytes: &[u8]) -> Key {
        let key = self.has(title, bytes);
        let mut listing = self.listing.lock().unwrap();
        listing.games.last_mut().unwrap().cover = Some(Key::of_place(&["cover", title]));
        self.covers.lock().unwrap().insert(key, PNG.to_vec());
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
        if let Some(error) = self.bad_covers.lock().unwrap().get(game) {
            return Err(error.clone());
        }
        let covers = self.covers.lock().unwrap();
        covers.get(game).cloned().ok_or(Error::NotFound)
    }

    fn logo(&self, game: &Key) -> Result<Vec<u8>, Error> {
        self.logos_asked.fetch_add(1, Ordering::Relaxed);
        let logos = self.logos.lock().unwrap();
        logos.get(game).cloned().unwrap_or(Err(Error::NotFound))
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
        library.write().unwrap();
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

#[test]
fn a_download_asked_after_a_stop_goes_on_once_the_first_has_ended() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let source = Arc::new(Fake {
        gate: Some(gate.clone()),
        ..Fake::default()
    });
    let key = source.has("Comet Drift", &game_bytes(1));
    library.refresh(&*source).unwrap();

    // The first is held in the middle of a read, as on a network that says nothing.
    let first = library.download(source.clone(), &key);
    gate.wait();
    first.stop();
    let second = library.download(source.clone(), &key);
    second.stop();
    let third = library.download(source.clone(), &key);
    assert_eq!(source.asked(), [0], "two never write at once");
    gate.wait();
    assert_eq!(first.wait(), Err(Error::Stopped));
    assert_eq!(second.wait(), Err(Error::Stopped));
    assert_ne!(third.result(), Some(Err(Error::Stopped)));
    // Once the third asks, it is the only one, and what the first brought serves.
    gate.wait();
    let asked = source.asked();
    assert!(asked.len() == 2 && asked[1] > 0, "{asked:?}");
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
    gate.wait();
    third.wait().unwrap();
    assert_eq!(file(&only(&library)), game_bytes(1));
}

/// A library with two games, their covers, one played and the other half downloaded.
fn lived_in(folder: &Path, source: &Arc<Fake>) -> (Key, Key) {
    let played = source.has_with_cover("Comet Drift", &game_bytes(1));
    let half = source.has_with_cover("Low Tide", &game_bytes(2));
    let library = Library::open(folder).unwrap();
    library.refresh(&**source).unwrap();
    library.download(source.clone(), &played).wait().unwrap();
    library
        .set_played(&played, UNIX_EPOCH + Duration::from_secs(1000))
        .unwrap();
    library.write().unwrap();
    source.cut(150_000);
    assert_eq!(
        library.download(source.clone(), &half).wait(),
        Err(Error::Cut)
    );
    (played, half)
}

fn count(folder: &Path) -> usize {
    fs::read_dir(folder).unwrap().count()
}

#[test]
fn a_game_that_cannot_be_read_in_the_index_does_not_take_the_others_away() {
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(Fake::default());
    let (played, half) = lived_in(folder.path(), &source);
    let index = folder.path().join("library.json");
    let written = fs::read(&index).unwrap();
    let break_one = |key: Key| {
        let mut json: serde_json::Value = serde_json::from_slice(&written).unwrap();
        let games = json["games"].as_array_mut().unwrap();
        let one = games.iter_mut().find(|game| game["key"] == key.to_string());
        one.unwrap()["console"] = "a later one".into();
        let broken = json.to_string();
        fs::write(&index, &broken).unwrap();
        broken.into_bytes()
    };

    let broken = break_one(half);
    let library = Library::open(folder.path()).unwrap();
    let game = only(&library);
    assert_eq!((game.key, &*game.title), (played, "Comet Drift"));
    assert_eq!(
        game.last_played,
        Some(UNIX_EPOCH + Duration::from_secs(1000))
    );
    assert_eq!(fs::read(game.cover.unwrap()).unwrap(), PNG);
    assert_eq!(
        fs::read(folder.path().join("library.broken")).unwrap(),
        broken
    );
    // What belongs to the other waits for the source to list it again.
    library.refresh(&*source).unwrap();
    assert_eq!(source.covers_asked.load(Ordering::Relaxed), 2);
    library.download(source.clone(), &half).wait().unwrap();
    assert_eq!(source.asked().last(), Some(&150_000));

    let before = count(folder.path());
    Library::open(folder.path()).unwrap();
    assert_eq!(count(folder.path()), before, "it is set aside once");
}

#[test]
fn an_index_that_cannot_be_read_cleans_nothing_and_keeps_every_broken_one() {
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(Fake::default());
    let (_, half) = lived_in(folder.path(), &source);
    let index = folder.path().join("library.json");
    fs::write(&index, b"{ first").unwrap();
    let library = Library::open(folder.path()).unwrap();
    assert_eq!(count(&folder.path().join("covers")), 2);
    assert_eq!(parts(folder.path()), 1);
    library.refresh(&*source).unwrap();
    assert_eq!(source.covers_asked.load(Ordering::Relaxed), 2);
    library.download(source.clone(), &half).wait().unwrap();
    assert_eq!(source.asked().last(), Some(&150_000));
    drop(library);

    fs::write(&index, b"{ second").unwrap();
    Library::open(folder.path()).unwrap();
    let files = fs::read_dir(folder.path()).unwrap();
    let files = files
        .map(|file| file.unwrap().path())
        .filter(|path| path.is_file());
    let kept: Vec<Vec<u8>> = files.map(|path| fs::read(path).unwrap()).collect();
    for broken in [&b"{ first"[..], b"{ second"] {
        assert!(kept.iter().any(|kept| kept == broken));
    }
}

#[test]
fn a_cover_that_never_comes_does_not_cost_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Fake::default();
    let games: Vec<Key> = (0..9)
        .map(|i| source.has_with_cover(&format!("Game {i}"), &game_bytes(i)))
        .collect();
    for (bad, error) in [
        (0, Error::Unavailable),
        (4, Error::Cut),
        (6, Error::Offline),
    ] {
        source.bad_covers.lock().unwrap().insert(games[bad], error);
    }
    let refused = Refused {
        name: "Small Garden.7z".into(),
        why: Error::NotAGame("made up"),
    };
    source.listing.lock().unwrap().refused.push(refused.clone());
    let refreshed = library.refresh(&source).unwrap();
    assert_eq!(with_cover(&library), 6);
    assert_eq!(refreshed.covers, Ok(()));
    assert_eq!(refreshed.refused, [refused]);
}

fn with_cover(library: &Library) -> usize {
    let games = library.games();
    games.iter().filter(|game| game.cover.is_some()).count()
}

#[test]
fn a_source_that_is_gone_is_not_asked_for_every_cover() {
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let source = Fake::default();
    let refused = Refused {
        name: "Small Garden.7z".into(),
        why: Error::NotAGame("made up"),
    };
    source.listing.lock().unwrap().refused.push(refused.clone());
    for i in 0..9 {
        let key = source.has_with_cover(&format!("Game {i}"), &game_bytes(i));
        if i < 3 {
            let mut bad = source.bad_covers.lock().unwrap();
            bad.insert(key, Error::Unavailable);
        }
    }
    let refreshed = library.refresh(&source).unwrap();
    assert_eq!(source.covers_asked.load(Ordering::Relaxed), 3);
    assert_eq!(refreshed.covers, Err(Error::Unavailable));
    assert_eq!(refreshed.refused, [refused]);
    // Only those three were bad: the next refresh starts with the others.
    library.refresh(&source).unwrap();
    assert_eq!(with_cover(&library), 6);
}

// Logos.

/// A PNG made here: `pixel` says the red, green, blue and alpha of each place.
fn png(width: u32, height: u32, interlaced: bool, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().unwrap();
    assert!(
        !interlaced,
        "the encoder cannot write it: see interlaced_png"
    );
    let mut stream = writer.stream_writer().unwrap();
    let mut row = Vec::new();
    for y in 0..height {
        row.clear();
        row.extend((0..width).flat_map(|x| pixel(x, y)));
        stream.write_all(&row).unwrap();
    }
    stream.finish().unwrap();
    writer.finish().unwrap();
    file
}

fn pixels(file: &Path) -> (u32, u32, Vec<[u8; 4]>) {
    let decoder = png::Decoder::new(Cursor::new(fs::read(file).unwrap()));
    let mut reader = decoder.read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut bytes).unwrap();
    assert_eq!(frame.color_type, png::ColorType::Rgba);
    let (pixels, _) = bytes.as_chunks::<4>();
    (frame.width, frame.height, pixels.to_vec())
}

const RED: [u8; 4] = [255, 0, 0, 255];
/// Transparent, with a colour that must not show in what is around it.
const CLEAR: [u8; 4] = [0, 255, 0, 0];

fn logo() -> Vec<u8> {
    png(4, 2, false, |x, _| if x < 2 { RED } else { CLEAR })
}

/// A game whose logo the source gives as `bytes`, under this version.
fn has_logo(source: &Fake, bytes: Result<Vec<u8>, Error>, version: &str) -> Key {
    let key = source.has("Comet Drift", &game_bytes(1));
    gives_logo(source, key, bytes, version);
    key
}

fn gives_logo(source: &Fake, key: Key, bytes: Result<Vec<u8>, Error>, version: &str) {
    let mut listing = source.listing.lock().unwrap();
    let game = listing.games.iter_mut().find(|game| game.key == key);
    game.unwrap().logo = Some(Key::of_place(&["logo", version]));
    source.logos.lock().unwrap().insert(key, bytes);
}

fn asked(source: &Fake) -> usize {
    source.logos_asked.load(Ordering::Relaxed)
}

#[test]
fn a_source_made_for_the_test_gives_a_logo_that_stays_without_network() {
    let folder = tempfile::tempdir().unwrap();
    let source = Fake::default();
    has_logo(&source, Ok(logo()), "1");
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&source).unwrap();
    let kept = only(&library).logo.unwrap();
    assert_eq!(pixels(&kept), pixels_of_logo());

    library.refresh(&source).unwrap();
    assert_eq!(asked(&source), 1, "fetched once");
    *source.offline.lock().unwrap() = true;
    assert_eq!(library.refresh(&source).unwrap_err(), Error::Offline);
    let library = Library::open(folder.path()).unwrap();
    assert_eq!(only(&library).logo.unwrap(), kept);
    assert_eq!(pixels(&kept), pixels_of_logo());
}

fn pixels_of_logo() -> (u32, u32, Vec<[u8; 4]>) {
    // A transparent pixel has no colour of its own.
    let row = [RED, RED, [0; 4], [0; 4]];
    (4, 2, [row, row].concat())
}

#[test]
fn a_game_without_a_logo_is_never_asked_for_one() {
    let folder = tempfile::tempdir().unwrap();
    let source = Fake::default();
    source.has("Comet Drift", &game_bytes(1));
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&source).unwrap();
    library.refresh(&source).unwrap();
    assert_eq!((only(&library).logo, asked(&source)), (None, 0));
}

#[test]
fn a_huge_logo_is_reduced_and_keeps_its_transparency() {
    let folder = tempfile::tempdir().unwrap();
    let source = Fake::default();
    let wide = png(7050, 3822, false, |x, _| if x < 3525 { RED } else { CLEAR });
    has_logo(&source, Ok(wide), "1");
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&source).unwrap();
    let (width, height, pixels) = pixels(&only(&library).logo.unwrap());
    assert_eq!((width, height), (1024, 555));
    for row in pixels.chunks(1024) {
        assert_eq!((row[0], row[511]), (RED, RED));
        assert_eq!((row[512], row[1023]), ([0; 4], [0; 4]));
    }
}

#[test]
fn a_logo_that_is_no_picture_or_too_large_is_refused_and_the_game_stays() {
    // Says it is 30000 pixels each way, and holds none of them.
    let mut lies = Vec::new();
    let encoder = png::Encoder::new(&mut lies, 30_000, 30_000);
    drop(encoder.write_header().unwrap());
    let whole = png(64, 64, false, |x, y| [x as u8, y as u8, 7, 200]);
    for bytes in [
        b"<html>not a picture</html>".to_vec(),
        PNG.to_vec(),
        whole[..whole.len() / 2].to_vec(),
        lies,
        vec![0; (16 << 20) + 1],
    ] {
        let folder = tempfile::tempdir().unwrap();
        let source = Fake::default();
        has_logo(&source, Ok(bytes), "1");
        let library = Library::open(folder.path()).unwrap();
        assert_eq!(library.refresh(&source).unwrap().covers, Ok(()));
        assert_eq!(only(&library).logo, None);
        assert_eq!(count(&folder.path().join("logos")), 0);
        // Not fetched again, even after a restart.
        let library = Library::open(folder.path()).unwrap();
        library.refresh(&source).unwrap();
        assert_eq!(asked(&source), 1);
        assert_eq!(only(&library).title, "Comet Drift");
    }
}

#[test]
fn a_logo_is_taken_again_when_it_changes_and_forgotten_with_the_game() {
    let folder = tempfile::tempdir().unwrap();
    let source = Fake::default();
    let key = has_logo(&source, Ok(logo()), "1");
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&source).unwrap();
    let first = only(&library).logo.unwrap();

    // One that cannot be had leaves the last one.
    gives_logo(&source, key, Err(Error::Unavailable), "2");
    assert_eq!(library.refresh(&source).unwrap().covers, Ok(()));
    assert_eq!(only(&library).logo.unwrap(), first);
    gives_logo(&source, key, Ok(logo()), "2");
    library.refresh(&source).unwrap();
    assert_ne!(only(&library).logo.unwrap(), first);
    assert_eq!(asked(&source), 3);

    source.listing.lock().unwrap().games.clear();
    library.refresh(&source).unwrap();
    Library::open(folder.path()).unwrap();
    assert_eq!(count(&folder.path().join("logos")), 0);
}

#[test]
fn a_library_written_without_logos_is_read_and_gets_them() {
    let folder = tempfile::tempdir().unwrap();
    let source = Fake::default();
    has_logo(&source, Ok(logo()), "1");
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&source).unwrap();
    // As the app wrote it before.
    let index = folder.path().join("library.json");
    let mut written: serde_json::Value =
        serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let game = written["games"][0].as_object_mut().unwrap();
    game.remove("logo");
    game.remove("no_logo");
    game["listed"].as_object_mut().unwrap().remove("logo");
    fs::write(&index, written.to_string()).unwrap();
    fs::remove_dir_all(folder.path().join("logos")).unwrap();

    let library = Library::open(folder.path()).unwrap();
    assert_eq!(only(&library).logo, None);
    library.refresh(&source).unwrap();
    assert!(only(&library).logo.is_some());
    assert!(!folder.path().join("library.broken").exists());
}
