//! The timeline without a game: made-up saves in temporary folders.

use std::collections::HashSet;
use std::time::{Duration, UNIX_EPOCH};

use super::*;

/// A disk whose program dies at step `left`: nothing works from there on, as after a kill. A write
/// that dies has written half.
struct Dying {
    left: usize,
    dead: bool,
}

impl Dying {
    fn step(&mut self) -> io::Result<()> {
        self.dead |= self.left == 0;
        if self.dead {
            return Err(io::Error::other("stopped here"));
        }
        self.left -= 1;
        Ok(())
    }
}

impl Disk for Dying {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let was_dead = self.dead;
        if let Err(stopped) = self.step() {
            if !was_dead {
                std::fs::write(path, &bytes[..bytes.len() / 2])?;
            }
            return Err(stopped);
        }
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.step()?;
        RealDisk.remove(path)
    }
}

/// A disk that has no space left until told otherwise.
struct Full(Arc<AtomicBool>);

impl Disk for Full {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.0.load(Ordering::Relaxed) {
            std::fs::write(path, &bytes[..bytes.len() / 2])?;
            return Err(io::ErrorKind::StorageFull.into());
        }
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        RealDisk.rename(from, to)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        RealDisk.remove(path)
    }
}

/// A made-up save of 512 bytes.
fn save(n: u8) -> Vec<u8> {
    vec![n; 512]
}

fn emulator(version: &str) -> Emulator {
    Emulator {
        name: "Fake core".into(),
        version: version.into(),
    }
}

fn state(n: u8) -> State {
    State {
        core: "Fake core".into(),
        version: "2.0".into(),
        game: "0123abcd".into(),
        data: vec![n; 700],
    }
}

fn picture(red: u8) -> Vec<Picture> {
    vec![Picture {
        width: 2,
        height: 1,
        rgba: vec![red, 0, 0, 255, red, 0, 0, 255],
    }]
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

const DAY: u64 = 24 * 3600;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn open(folder: &tempfile::TempDir) -> Timeline {
    Timeline::open(folder.path(), System::Ds).unwrap()
}

fn put(folder: &tempfile::TempDir, name: &str, bytes: &[u8]) {
    std::fs::write(folder.path().join(name), bytes).unwrap();
}

impl Timeline {
    fn snapshot_at(&self, cause: Cause, time: SystemTime, version: &str, n: u8) -> EntryId {
        let (emulator, state) = (emulator(version), state(n));
        // One line for each version, unless said otherwise.
        let mut new = New::snapshot(cause, &emulator, &state, version);
        new.time = time;
        self.add(new).unwrap().id
    }

    fn leaves(&self, line: &str, time: SystemTime, n: u8) -> EntryId {
        let (emulator, state) = (emulator("2.0"), state(n));
        let mut new = New::snapshot(Cause::Leaving, &emulator, &state, line);
        new.time = time;
        self.add(new).unwrap().id
    }

    fn game_saves(&self, bytes: &[u8]) -> Option<Entry> {
        let found = Found {
            save: bytes.to_vec(),
            cause: Cause::Saved,
            time: SystemTime::now(),
            pictures: picture(9),
            new: true,
        };
        self.add_found(&found, Some(&emulator("2.0"))).unwrap()
    }

    /// The first byte of each entry, the oldest first. Fails if one cannot be read.
    fn contents(&self) -> Vec<u8> {
        let mut list = self.list();
        list.reverse();
        let content = |listed: &Listed| listed.entry().expect("readable").content().unwrap()[0];
        list.iter().map(content).collect()
    }

    fn ids(&self) -> Vec<EntryId> {
        let list = self.list();
        let entries = list.iter().filter_map(Listed::entry);
        entries.map(|e| e.id.clone()).collect()
    }
}

#[test]
fn one_list_mixes_the_saves_of_the_game_and_the_snapshots() {
    let folder = folder();
    let timeline = open(&folder);
    timeline.game_saves(&save(1)).unwrap();
    let (core, moment) = (emulator("2.0"), state(2));
    let mut new = New::snapshot(Cause::Asked, &core, &moment, "a line");
    new.time = at(1_000);
    let red = picture(200);
    new.pictures = &red;
    timeline.add(new).unwrap();
    timeline.snapshot_at(Cause::Leaving, at(2_000), "2.0", 3);

    let before = timeline.list();
    drop(timeline);
    let timeline = open(&folder);
    assert_eq!(
        timeline.list(),
        before,
        "the list is the same after a restart"
    );
    let entries: Vec<_> = before.iter().map(|l| l.entry().unwrap()).collect();
    let said: Vec<_> = entries
        .iter()
        .map(|e| (e.kind, e.cause.made_by()))
        .collect();
    assert_eq!(
        said,
        [
            (Kind::Snapshot, MadeBy::Automatic),
            (Kind::Snapshot, MadeBy::Player),
            (Kind::Save, MadeBy::Game),
        ]
    );
    assert_eq!(entries[1].time, at(1_000));
    for entry in &entries {
        assert_eq!(entry.emulator, Some(emulator("2.0")));
    }
    assert_eq!(timeline.picture(&entries[1].id).unwrap(), picture(200));
    assert_eq!(timeline.picture(&entries[2].id).unwrap(), picture(9));
    match timeline.content(&entries[1].id).unwrap() {
        Content::Snapshot(found) => assert_eq!(found, state(2)),
        Content::Save(_) => panic!("a snapshot"),
    }
}

#[test]
fn the_same_save_twice_in_a_row_is_one_entry() {
    let folder = folder();
    let timeline = open(&folder);
    assert!(timeline.game_saves(&save(1)).is_some());
    assert!(timeline.game_saves(&save(1)).is_none());
    assert!(timeline.game_saves(&save(2)).is_some());
    // Made again after another one: the newest must be on top.
    assert!(timeline.game_saves(&save(1)).is_some());
    assert_eq!(timeline.contents(), [1, 2, 1]);
}

#[test]
fn a_clock_that_goes_backwards_does_not_change_the_order() {
    let folder = folder();
    let timeline = open(&folder);
    for (n, time) in [(1, at(50 * DAY)), (2, at(3)), (3, at(40 * DAY))] {
        timeline.snapshot_at(Cause::Asked, time, "2.0", n);
    }
    let before_1970 = UNIX_EPOCH - Duration::from_millis(1_500);
    timeline.snapshot_at(Cause::Asked, before_1970, "2.0", 4);
    drop(timeline);
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 2, 3, 4]);
    assert_eq!(timeline.list()[0].entry().unwrap().time, before_1970);
}

#[test]
fn an_unreadable_entry_is_kept_and_shown_and_hides_no_other() {
    let folder = folder();
    let timeline = open(&folder);
    timeline.game_saves(&save(1)).unwrap();
    let broken = timeline.game_saves(&save(2)).unwrap();
    let newer = timeline.game_saves(&save(3)).unwrap();
    timeline.game_saves(&save(4)).unwrap();
    drop(timeline);
    std::fs::write(&broken.path, b"not a zip").unwrap();
    // What a newer version could write.
    let mut zip = zip::ZipWriter::new(File::create(&newer.path).unwrap());
    zip.start_file("entry.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    io::Write::write_all(&mut zip, b"cartouche entry 2\nsomething=new\n").unwrap();
    zip.finish().unwrap();
    let stranger = folder.path().join("entries/a file from elsewhere");
    std::fs::write(&stranger, b"?").unwrap();
    let files = [&broken.path, &newer.path, &stranger].map(|p| std::fs::read(p).unwrap());

    let timeline = open(&folder);
    let list = timeline.list();
    let shape: Vec<_> = list.iter().map(|l| l.entry().map(|e| e.order)).collect();
    assert_eq!(shape, [Some(4), None, None, Some(1), None]);
    match &list[1] {
        Listed::Unreadable { why, .. } => assert!(why.contains("another version"), "{why}"),
        Listed::Entry(_) => panic!("unreadable"),
    }
    // Life goes on around them, and they stay as they were.
    assert_eq!(timeline.game_saves(&save(5)).unwrap().order, 5);
    timeline.thin();
    drop(timeline);
    assert_eq!(open(&folder).list().len(), 6);
    let after = [&broken.path, &newer.path, &stranger].map(|p| std::fs::read(p).unwrap());
    assert_eq!(files, after);
}

#[test]
fn an_entry_damaged_inside_says_so_and_does_not_count_as_a_copy() {
    let folder = folder();
    let timeline = open(&folder);
    let entry = timeline.game_saves(&save(1)).unwrap();
    // The same header, with another content.
    let bytes = entry::encode(&entry, &save(7), &[], None).unwrap();
    std::fs::write(&entry.path, bytes).unwrap();
    assert!(matches!(timeline.export(&entry.id), Err(Error::Damaged(_))));
    // The game's own file is then the only good copy: it gets an entry, and is not removed before.
    put(&folder, "game.sav.kept-1", &save(1));
    timeline.adopt(None, &[]);
    assert_eq!(timeline.export(&timeline.ids()[0]).unwrap(), save(1));
}

#[test]
fn a_key_from_a_newer_version_does_not_make_an_entry_unreadable() {
    let folder = folder();
    let timeline = open(&folder);
    let entry = timeline.game_saves(&save(1)).unwrap();
    drop(timeline);
    let mut zip = zip::ZipWriter::new(File::create(&entry.path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let header = format!(
        "cartouche entry 1\nid={}\nmood=happy\ntime=5\nkind=save\ncause=saved\nsha256={}\nsize=512\n",
        entry.id, entry.sha256
    );
    for (name, bytes) in [("entry.txt", header.as_bytes()), ("game.sav", &save(1))] {
        zip.start_file(name, options).unwrap();
        io::Write::write_all(&mut zip, bytes).unwrap();
    }
    zip.finish().unwrap();
    assert_eq!(open(&folder).export(&entry.id).unwrap(), save(1));
}

#[test]
fn what_the_game_left_without_an_entry_gets_one() {
    let folder = folder();
    put(&folder, "game.sav.kept-1", &save(1));
    put(&folder, "game.sav.kept-2", &save(3));
    put(&folder, "game.sav.previous", &save(2));
    put(&folder, "game.sav", &save(3));
    put(&folder, "game.sav.unsettled", &save(4));
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 3, 2, 4]);
    let causes: Vec<_> = timeline
        .list()
        .iter()
        .map(|l| l.entry().unwrap().cause)
        .collect();
    assert_eq!(causes[0], Cause::Unfinished);
    assert_eq!(causes[1], Cause::Saved);
    // What was put aside has an entry now; the rest is the game's.
    let left = |name: &str| folder.path().join(name).exists();
    assert!(!left("game.sav.kept-1") && !left("game.sav.kept-2"));
    assert!(left("game.sav") && left("game.sav.previous") && left("game.sav.unsettled"));
    // And only once.
    drop(timeline);
    assert_eq!(open(&folder).contents().len(), 4);
}

#[test]
fn going_back_to_a_save_drops_what_would_bring_the_later_one_back() {
    let folder = folder();
    put(&folder, "game.sav.previous", &save(1));
    put(&folder, "game.sav", &save(2));
    put(&folder, "game.sav.unsettled", &save(3));
    let timeline = open(&folder);
    let ids = timeline.ids();
    assert_eq!(timeline.current_save().unwrap().as_ref(), Some(&ids[0]));
    for (n, id) in [(1, &ids[2]), (2, &ids[1]), (3, &ids[0]), (1, &ids[2])] {
        timeline.replace(&save(n)).unwrap();
        assert_eq!(std::fs::read(timeline.save_path()).unwrap(), save(n));
        assert!(!folder.path().join("game.sav.unsettled").exists());
        assert_eq!(timeline.current_save().unwrap().as_ref(), Some(id));
    }
    timeline.adopt(None, &[]);
    assert_eq!(timeline.contents(), [1, 2, 3]);
}

/// Runs `act` on a timeline that is stopped at each step in turn, then opens what is left as the
/// next start does. No entry and no save may be missing, whatever the step, and the game finds the
/// save it had or `after`. Says how many steps there are.
fn stopped_everywhere(after: u8, act: impl Fn(&Timeline)) -> usize {
    for left in 0.. {
        let folder = folder();
        {
            let timeline = open(&folder);
            timeline.game_saves(&save(1)).unwrap();
            for n in 0..11 {
                timeline.snapshot_at(Cause::Leaving, at(DAY), "2.0", 100 + n);
            }
            timeline.snapshot_at(Cause::Asked, at(DAY), "2.0", 2);
        }
        // None of these has an entry yet: the program was killed before.
        put(&folder, "game.sav.kept-1", &save(3));
        put(&folder, "game.sav.previous", &save(4));
        put(&folder, "game.sav", &save(5));
        put(&folder, "game.sav.unsettled", &save(6));
        let dead = {
            let disk = Dying { left, dead: false };
            let timeline = Timeline::open_on(folder.path(), System::Ds, Box::new(disk)).unwrap();
            act(&timeline);
            // One more step, which is not one of `act`, says whether it was still alive.
            lock(&timeline.0.disk)
                .remove(Path::new(""))
                .is_err_and(|e| e.to_string() == "stopped here")
        };
        let timeline = open(&folder);
        let contents = timeline.contents();
        for n in [1, 2, 3, 4, 5, 6] {
            assert!(contents.contains(&n), "step {left}: {n} is lost");
        }
        // The first automatic one is what thinning may take.
        for n in 101..111 {
            assert!(contents.contains(&n), "step {left}: {n} is lost");
        }
        let current = timeline.current_save().unwrap().expect("a save");
        let current = timeline.export(&current).unwrap()[0];
        assert!(current == 6 || current == after, "step {left}: {current}");
        let entries = std::fs::read_dir(folder.path().join("entries")).unwrap();
        assert_eq!(
            entries.count(),
            contents.len(),
            "step {left}: something is left behind"
        );
        if !dead {
            assert_eq!(current, after);
            return left - 1;
        }
    }
    unreachable!()
}

#[test]
fn the_app_stopped_at_any_step_of_a_write_loses_no_entry() {
    // Four entries for the game's saves, of two steps each, and the one put aside removed.
    let opening = 9;
    let steps = stopped_everywhere(6, |_| {});
    assert_eq!(steps, opening);

    let steps = stopped_everywhere(6, |timeline| {
        let (core, moment) = (emulator("2.0"), state(50));
        let _ = timeline.add(New::snapshot(Cause::Leaving, &core, &moment, "a line"));
    });
    assert_eq!(steps, opening + 2);

    let steps = stopped_everywhere(6, |timeline| {
        let _ = timeline.import(&save(51));
    });
    assert_eq!(steps, opening + 2);
}

#[test]
fn the_app_stopped_at_any_step_of_going_back_loses_no_entry() {
    let steps = stopped_everywhere(1, |timeline| {
        // As a session does it: what has no entry first.
        if timeline.adopt(None, &[]).1.is_none() {
            let _ = timeline.replace(&save(1));
        }
    });
    assert_eq!(steps, 9 + 5);
}

#[test]
fn the_app_stopped_at_any_step_of_thinning_loses_no_other_entry() {
    let steps = stopped_everywhere(6, |timeline| {
        let ids = timeline.ids();
        timeline.loaded(&ids[ids.len() - 3]);
        timeline.thin();
        timeline.snapshot_at_if_alive();
    });
    assert!(steps > 9 + 2, "{steps}");
}

impl Timeline {
    fn snapshot_at_if_alive(&self) {
        let (core, moment) = (emulator("2.0"), state(60));
        let _ = self.add(New::snapshot(Cause::Leaving, &core, &moment, "a line"));
        self.thin();
    }
}

#[test]
fn an_entry_without_space_fails_says_so_and_leaves_the_others() {
    let folder = folder();
    put(&folder, "game.sav", &save(1));
    let full = Arc::new(AtomicBool::new(false));
    let disk = Box::new(Full(full.clone()));
    let timeline = Timeline::open_on(folder.path(), System::Ds, disk).unwrap();
    let before = timeline.list();
    full.store(true, Ordering::Relaxed);
    let error = timeline.import(&save(2)).unwrap_err();
    assert_eq!(error.to_string(), "there is no space left on this device");
    assert_eq!(timeline.list(), before);
    assert_eq!(timeline.contents(), [1]);
    // The half that was written does not hold the space.
    let entries = std::fs::read_dir(folder.path().join("entries")).unwrap();
    assert_eq!(entries.count(), 1);

    // A save the game left has no entry: it is said, and done when there is space again.
    put(&folder, "game.sav", &save(3));
    let (left, _) = timeline.adopt(None, &[]);
    assert_eq!(left.len(), 1);
    assert!(timeline.trouble().unwrap().contains("no space"));
    full.store(false, Ordering::Relaxed);
    timeline.adopt(None, &[]);
    assert_eq!(timeline.trouble(), None);
    assert_eq!(timeline.contents(), [1, 3]);
}

#[test]
fn automatic_snapshots_are_thinned_with_age_and_nothing_else_is() {
    let folder = folder();
    let timeline = open(&folder);
    // One line played for twenty days, left four times a day, with a save and a snapshot that was
    // asked for each day.
    for day in 0..20u64 {
        timeline.game_saves(&save(day as u8)).unwrap();
        timeline.snapshot_at(Cause::Asked, at(day * DAY + 1), "2.0", 0);
        for hour in 1..=4 {
            timeline.leaves("2.0", at(day * DAY + 3600 * hour), 0);
        }
        timeline.thin();
    }
    let list = timeline.list();
    let entries: Vec<_> = list.iter().filter_map(Listed::entry).collect();
    let made_by = |who| entries.iter().filter(move |e| e.cause.made_by() == who);
    assert_eq!(made_by(MadeBy::Game).count(), 20);
    assert_eq!(made_by(MadeBy::Player).count(), 20);
    let automatic: Vec<_> = made_by(MadeBy::Automatic).collect();
    // The ten newest, then the last of a day, then the last of a month.
    assert!(automatic.len() <= 10 + 14 + 1, "{}", automatic.len());
    let newest: Vec<_> = automatic[..10].iter().map(|e| e.order).collect();
    assert!(newest[0] - newest[9] < 6 * 3, "{newest:?}");
    let older: Vec<_> = automatic[10..].iter().map(|e| e.time).collect();
    for time in &older {
        let seconds = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(seconds % DAY, 4 * 3600, "the last one of its day");
    }
    // Gone from the disk too.
    let count = list.len();
    drop(timeline);
    assert_eq!(open(&folder).list().len(), count);
}

/// The ends of three lines, one of each cause, then `after` entries, `apart` seconds from one
/// another, on one more line or each on its own. Says how many of the three are left.
fn ends_left(after: u64, apart: u64, one_line: bool) -> usize {
    let folder = folder();
    let timeline = open(&folder);
    let start = 100 * DAY;
    // In the middle of its line: only the newest have a reason to stay.
    let middle = timeline.leaves("a", at(start), 1);
    let ends = [
        timeline.leaves("a", at(start + 1), 2),
        timeline.snapshot_at(Cause::BeforeReset, at(start + 2), "2.0", 3),
        timeline.snapshot_at(Cause::BeforeGoingBack, at(start + 3), "2.0", 4),
    ];
    for n in 1..=after {
        let line = if one_line { 0 } else { n };
        timeline.leaves(&format!("line {line}"), at(start + n * apart), 5);
        timeline.thin();
    }
    drop(timeline);
    let ids = open(&folder).ids();
    if after >= 30 {
        assert!(!ids.contains(&middle));
    }
    ends.iter().filter(|id| ids.contains(id)).count()
}

#[test]
fn the_last_snapshot_of_a_line_stays_for_sixty_days_and_thirty_entries() {
    // An evening, however long the list gets.
    assert_eq!(ends_left(100, 60, true), 3);
    assert_eq!(ends_left(100, 60, false), 3);
    // Three months, but little played.
    assert_eq!(ends_left(20, 5 * DAY, false), 3);
    // Both: they are then like the others, one for a day or for a month at most.
    assert!(ends_left(80, DAY, false) <= 1);
    // The same three months on one line, which is thinned: fewer than thirty are newer.
    assert_eq!(ends_left(80, DAY, true), 3);
}

#[test]
fn a_clock_that_jumps_thins_no_end_of_a_line() {
    let folder = folder();
    let timeline = open(&folder);
    let end = timeline.snapshot_at(Cause::BeforeGoingBack, at(100 * DAY), "2.0", 1);
    // The clock goes to another century and back, twice.
    for n in 0..80 {
        let day = if n / 20 % 2 == 0 { 100 } else { 40_000 };
        timeline.leaves(&format!("line {n}"), at(day * DAY + n), 5);
        timeline.thin();
    }
    assert!(timeline.ids().contains(&end));
}

/// An entry that is on no disk: only its place, its time, what made it and its line matter here.
fn imagined(order: u64, time: SystemTime, line: Option<String>) -> Entry {
    let snapshot = line.is_some();
    Entry {
        id: EntryId::parse(&format!("{order:032x}")).unwrap(),
        order,
        time,
        kind: if snapshot { Kind::Snapshot } else { Kind::Save },
        cause: if snapshot {
            Cause::Leaving
        } else {
            Cause::Saved
        },
        emulator: Some(emulator("2.0")),
        from: (!snapshot).then(|| "another device".into()),
        sha256: String::new(),
        size: 0,
        screens: Vec::new(),
        game: None,
        line,
        path: PathBuf::new(),
    }
}

/// A game left at `moments`: when it really was, in seconds, and what the clock said. Thinned each
/// time. Checks when the ends of lines leave, and says which moments are left.
fn left_after(moments: &[(u64, u64)], line: impl Fn(usize) -> String, what: &str) -> Vec<usize> {
    let mut list: Vec<Entry> = Vec::new();
    for (n, (now, clock)) in moments.iter().enumerate() {
        // What another device sends says nothing of the time here, whatever its own clock says.
        let elsewhere = at(if n % 2 == 0 { 0 } else { 90_000 * DAY });
        list.push(imagined(2 * n as u64, elsewhere, None));
        list.push(imagined(2 * n as u64 + 1, at(*clock), Some(line(n))));
        let gone = thin::too_many(&list.iter().collect::<Vec<_>>(), None);
        for entry in &gone {
            let made = (entry.order / 2) as usize;
            if line(made) != line(made + 1) {
                let days = (now - moments[made].0) / DAY;
                let newer = list
                    .iter()
                    .filter(|e| e.line.is_some() && e.order > entry.order);
                let newer = newer.count();
                assert!(
                    days >= 60 && newer >= 30,
                    "{what}: moment {made} left after {days} days and {newer} entries"
                );
            }
        }
        list.retain(|e| !gone.contains(e));
    }
    let snapshots = list.iter().filter(|e| e.line.is_some());
    snapshots.map(|e| (e.order / 2) as usize).collect()
}

/// What a clock says on a day, at the nth moment of the game.
type Clock = fn(u64, u64) -> u64;

const SAME_DAY: &str = "no battery at all: always the same old day";
const CLOCKS: [(&str, Clock); 15] = [
    ("another century and back, all the time", |day, n| {
        day + n % 2 * 40_000
    }),
    (
        "a flat battery: the same old day at each start",
        |day, n| {
            if n % 2 == 0 { 0 } else { day }
        },
    ),
    ("behind for months, then right", |day, _| {
        if (10..80).contains(&(day - 20_000)) {
            day - 9000
        } else {
            day
        }
    }),
    ("ahead for months, then right", |day, _| {
        if (10..80).contains(&(day - 20_000)) {
            day + 9000
        } else {
            day
        }
    }),
    ("a wrong date once, ahead", |day, n| {
        day + if n == 90 { 20_000 } else { 0 }
    }),
    ("a wrong date once, behind", |day, n| {
        day - if n == 90 { 20_000 } else { 0 }
    }),
    ("ahead for good", |day, n| {
        day + if n > 90 { 400 } else { 0 }
    }),
    ("less than a week ahead for good", |day, n| {
        day + if n > 90 { 6 } else { 0 }
    }),
    ("each time another wrong date, and back", |day, n| {
        if n % 2 == 0 { 100 * n } else { day }
    }),
    ("another wrong date for a while, and back", |day, n| {
        if n / 5 % 2 == 0 { 100 * (n / 5) } else { day }
    }),
    ("five days ahead and back, all the time", |day, n| {
        day + n / 2 % 2 * 5
    }),
    (SAME_DAY, |_, _| 0),
    ("back and forth on the last evenings", |day, n| {
        day + if n >= 70 { n % 2 * 3 } else { 0 }
    }),
    (
        "behind at first, and ahead later for good",
        |day, n| match n {
            0..3 => day - 9000,
            3..303 => day,
            _ => day + 400,
        },
    ),
    ("put forward on the last evening", |day, n| {
        day + if n >= 79 { 3 } else { 0 }
    }),
];

#[test]
fn a_clock_that_jumps_never_makes_an_entry_leave_earlier() {
    for (what, clock) in CLOCKS {
        for (a_day, days) in [(1, 100), (6, 100), (20, 40)] {
            // The end of a line each time. Twenty a day, none may leave at all.
            let moments: Vec<_> = (0..days * a_day)
                .map(|n| {
                    let (day, second) = (20_000 + n / a_day, n % a_day * 60);
                    (day * DAY + second, clock(day, n) * DAY + second)
                })
                .collect();
            left_after(&moments, |n| n.to_string(), what);
        }
    }
}

#[test]
fn a_clock_that_jumps_takes_no_day_from_a_line() {
    // Left four times a day for twenty days, on one line: each of the last fourteen is still there.
    let right: Vec<_> = (0..80)
        .map(|n| (20_000 + n / 4) * DAY + n % 4 * 3600)
        .collect();
    let clocks = [("right", (|day, _| day) as Clock)];
    // With one day for them all there is nothing to tell the days by.
    let others = CLOCKS.into_iter().filter(|(what, _)| *what != SAME_DAY);
    for (what, clock) in clocks.into_iter().chain(others) {
        let said = |(n, now): (usize, &u64)| (*now, clock(now / DAY, n as u64) * DAY + now % DAY);
        let moments: Vec<_> = right.iter().enumerate().map(said).collect();
        let left = left_after(&moments, |_| "a".into(), what);
        for day in 6..20 {
            assert!(left.iter().any(|n| n / 4 == day), "{what}: day {day} left");
        }
    }
}

/// A player who comes back `every` days for `years`, each time with `ends` ends of lines. The most
/// entries there ever are besides the one that stays for each month: in the first half of that
/// time, and in the second.
fn seldom(every: u64, years: u64, ends: u64, cause: Cause) -> [usize; 2] {
    let mut list: Vec<Entry> = Vec::new();
    let sessions = years * 365 / every;
    let mut most = [0, 0];
    for session in 0..sessions {
        for n in 0..=ends {
            let order = session * (ends + 1) + n;
            // The next line begins after each end, and the last one goes on in the next session.
            let line = session * ends + n;
            let time = at((20_000 + session * every) * DAY + n * 600);
            let mut entry = imagined(order, time, Some(line.to_string()));
            if n < ends {
                entry.cause = cause;
            }
            list.push(entry);
            let gone = thin::too_many(&list.iter().collect::<Vec<_>>(), None);
            list.retain(|e| !gone.contains(e));
        }
        let month = |e: &Entry| e.time.duration_since(UNIX_EPOCH).unwrap().as_secs() / (30 * DAY);
        let months: HashSet<_> = list.iter().map(month).collect();
        let half = usize::from(session >= sessions / 2);
        most[half] = most[half].max(list.len() - months.len());
    }
    most
}

#[test]
fn a_game_played_seldom_does_not_keep_every_end_for_ever() {
    let (reset, back) = (Cause::BeforeReset, Cause::BeforeGoingBack);
    for (every, years, ends, cause, expected) in [
        (10, 4, 5, reset, 95),
        (10, 20, 5, reset, 95),
        (10, 20, 1, back, 27),
        (30, 20, 5, reset, 85),
        (30, 20, 1, back, 17),
        (182, 40, 5, reset, 85),
        (182, 40, 1, back, 17),
    ] {
        let most = seldom(every, years, ends, cause);
        let what = format!("every {every} days for {years} years, {ends} {cause:?}");
        assert_eq!(most, [expected; 2], "{what}");
    }
}

#[test]
fn a_clock_that_was_wrong_once_does_not_keep_everything_for_ever() {
    let moments = |wrong: fn(u64) -> u64| -> Vec<_> {
        let day = |n: u64| ((20_000 + n) * DAY, wrong(n) * DAY);
        (0..300).map(day).collect()
    };
    for wrong in [
        (|n| 20_000 + n) as fn(u64) -> u64,
        |n| if n == 90 { 0 } else { 20_000 + n },
        |n| if n == 90 { 90_000 } else { 20_000 + n },
    ] {
        let left = left_after(&moments(wrong), |n| n.to_string(), "wrong once");
        // Some seventy days, and one a month.
        assert!(left.len() < 90, "{}", left.len());
    }
}

#[test]
fn a_line_goes_on_from_its_last_snapshot_only() {
    let folder = folder();
    let timeline = open(&folder);
    let first = timeline.leaves("a", at(1), 1);
    let last = timeline.leaves("a", at(2), 2);
    timeline.leaves("b", at(3), 3);
    drop(timeline);
    let timeline = open(&folder);
    assert_eq!(timeline.line_after(&first), None);
    assert_eq!(timeline.line_after(&last).as_deref(), Some("a"));
}

/// A disk where renaming works and still says it failed, or where removing waits.
#[derive(Clone, Default)]
struct Odd {
    says_it_failed: Arc<AtomicBool>,
    waits: Arc<AtomicBool>,
    waiting: Arc<AtomicBool>,
}

impl Disk for Odd {
    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        RealDisk.write(path, bytes)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        RealDisk.rename(from, to)?;
        if self.says_it_failed.load(Ordering::Acquire) {
            return Err(io::Error::other("the folder does not answer"));
        }
        Ok(())
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        while self.waits.load(Ordering::Acquire) {
            self.waiting.store(true, Ordering::Release);
            std::thread::sleep(Duration::from_millis(1));
        }
        RealDisk.remove(path)
    }
}

#[test]
fn an_entry_that_is_there_though_its_folder_failed_is_one_entry() {
    let folder = folder();
    let odd = Odd::default();
    odd.says_it_failed.store(true, Ordering::Release);
    let disk = Box::new(odd);
    let timeline = Timeline::open_on(folder.path(), System::Ds, disk).unwrap();
    // As the writer does: again until it works.
    for _ in 0..3 {
        timeline.game_saves(&save(1));
    }
    assert_eq!(timeline.contents(), [1]);
    timeline.replace(&save(1)).unwrap();
    assert!(timeline.current_save().unwrap().is_some());
    drop(timeline);
    assert_eq!(open(&folder).contents(), [1]);
}

#[test]
fn the_list_does_not_wait_for_old_snapshots_to_be_removed() {
    let folder = folder();
    let odd = Odd::default();
    let disk = Box::new(odd.clone());
    let timeline = Timeline::open_on(folder.path(), System::Ds, disk).unwrap();
    for n in 0..11 {
        timeline.leaves("a", at(n), 1);
    }
    odd.waits.store(true, Ordering::Release);
    std::thread::scope(|scope| {
        scope.spawn(|| timeline.thin());
        while !odd.waiting.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let (tell, told) = std::sync::mpsc::channel();
        let theirs = timeline.clone();
        std::thread::spawn(move || tell.send(theirs.list().len()));
        let listed = told.recv_timeout(Duration::from_secs(5));
        odd.waits.store(false, Ordering::Release);
        assert!(listed.is_ok(), "it waited");
    });
    assert_eq!(timeline.list().len(), 10);
}

#[test]
fn the_last_good_snapshot_is_never_thinned() {
    let folder = folder();
    let timeline = open(&folder);
    // All on the same day, so that only the ten newest have a reason to stay.
    let other_version = timeline.snapshot_at(Cause::Leaving, at(1), "1.0", 1);
    let good = timeline.snapshot_at(Cause::Leaving, at(2), "2.0", 2);
    let plain = timeline.snapshot_at(Cause::Leaving, at(3), "2.0", 3);
    timeline.loaded(&good);
    drop(timeline);
    let timeline = open(&folder);
    // The game then shows an error, and is left again and again.
    for n in 0..30 {
        timeline.leaves("2.0", at(10 + n), 66);
        timeline.thin();
    }
    let ids = timeline.ids();
    assert!(ids.contains(&good), "the last one that loaded");
    assert!(ids.contains(&other_version), "the last one of its emulator");
    assert!(!ids.contains(&plain));
}

#[test]
fn a_game_with_snapshots_only_reminds_to_save_in_the_game() {
    let folder = folder();
    let timeline = open(&folder);
    assert!(!timeline.should_save_in_game());
    timeline.snapshot_at(Cause::Leaving, at(1), "2.0", 1);
    assert!(timeline.should_save_in_game());
    timeline.game_saves(&save(1)).unwrap();
    assert!(!timeline.should_save_in_game());
}

#[test]
fn a_plain_sav_or_srm_comes_in_and_out_as_it_is() {
    let folder = folder();
    let timeline = open(&folder);
    let id = timeline.import(&save(1)).unwrap();
    assert_eq!(timeline.export(&id).unwrap(), save(1));
    assert_eq!(timeline.import(&save(1)).unwrap(), id, "once");
    let list = timeline.list();
    let entry = list[0].entry().unwrap();
    assert_eq!(
        (entry.cause, entry.cause.made_by()),
        (Cause::Imported, MadeBy::Player)
    );
    let snapshot = timeline.snapshot_at(Cause::Asked, at(1), "2.0", 1);
    assert!(matches!(timeline.export(&snapshot), Err(Error::NotASave)));
}

#[test]
fn an_imported_save_of_the_wrong_size_is_refused_in_plain_words() {
    let folder = folder();
    let timeline = open(&folder);
    // Nothing is known of this game yet.
    let error = timeline.import(&[0; 100]).unwrap_err().to_string();
    assert!(
        error.starts_with(
            "this file is not a save of this game: it is 100 bytes, \
             and a Nintendo DS save is one of 512 bytes, 8 KB"
        ),
        "{error}"
    );
    // The game has saved: its size is known.
    timeline.game_saves(&save(1)).unwrap();
    let error = timeline.import(&[0; 8192]).unwrap_err().to_string();
    assert_eq!(
        error,
        "this file is not a save of this game: it is 8 KB, and this game's saves are 512 bytes"
    );
    assert_eq!(timeline.contents(), [1]);
}

#[test]
fn a_gba_save_with_the_time_of_its_clock_is_a_save() {
    let folder = folder();
    let timeline = Timeline::open(folder.path(), System::Gba).unwrap();
    let id = timeline.import(&[7; 131_072 + 16]).unwrap();
    assert_eq!(timeline.export(&id).unwrap(), [7; 131_072]);
}

/// VBA Next writes two memories one after the other: 128 KB, then the 8 KB of another chip. When
/// both hold something, nothing says which one is the game's.
#[test]
fn a_gba_save_of_136_kb_is_refused_with_its_reason_when_its_last_8_kb_hold_data() {
    const K: usize = 1 << 10;
    let folder = folder();
    let timeline = Timeline::open(folder.path(), System::Gba).unwrap();
    let mut file = vec![1; 136 * K];
    file[128 * K..].fill(2);
    // One byte is enough.
    let mut nearly_empty = vec![0xFF; 136 * K];
    nearly_empty[..128 * K].fill(1);
    nearly_empty[128 * K] = 2;
    let refused = |file: &[u8], expected: &str| {
        let error = timeline.import(file).unwrap_err().to_string();
        assert!(error.contains("it is 136 KB, and"), "{error}");
        assert!(error.ends_with(expected), "{error}");
    };
    refused(&file, "128 KB");
    refused(&nearly_empty, "128 KB");
    // Knowing the size of the game's saves does not tell more.
    timeline.game_saves(&vec![9; 128 * K]).unwrap();
    refused(&file, "this game's saves are 128 KB");
    assert_eq!(timeline.contents(), [9]);
    // An empty second memory is no data.
    let id = timeline
        .import(&[vec![3; 128 * K], vec![0xFF; 8 * K]].concat())
        .unwrap();
    assert_eq!(timeline.export(&id).unwrap(), vec![3; 128 * K]);
}

#[test]
fn a_save_cut_for_the_game_keeps_what_was_brought() {
    let folder = folder();
    let timeline = open(&folder);
    timeline.game_saves(&save(1)).unwrap();
    assert_eq!(timeline.save_size(), Some(512));
    // Of a larger memory, as an emulator that does not know the game's writes it.
    let mut file = vec![0xFF; 8192];
    file[..512].fill(2);
    let imported = timeline.import(&file).unwrap();
    let received = Received {
        id: EntryId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        from: "a tablet".into(),
        time: at(5),
        save: [save(3), vec![0; 100]].concat(),
    };
    timeline.receive(received.clone()).unwrap();
    drop(timeline);
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 2, 3]);
    assert_eq!(timeline.export(&imported).unwrap(), save(2));
    assert_eq!(timeline.as_received(&imported).unwrap(), file);
    assert_eq!(timeline.as_received(&received.id).unwrap(), received.save);
    let own = timeline.ids().pop().unwrap();
    assert_eq!(timeline.as_received(&own).unwrap(), save(1));
}

#[test]
fn a_save_the_game_finished_after_its_unfinished_entry_gets_a_finished_one() {
    let folder = folder();
    put(&folder, "game.sav", &save(1));
    put(&folder, "game.sav.unsettled", &save(2));
    drop(open(&folder));
    // The game went on, and the app was killed before the entry.
    std::fs::remove_file(folder.path().join("game.sav.unsettled")).unwrap();
    put(&folder, "game.sav.previous", &save(1));
    put(&folder, "game.sav", &save(2));
    drop(open(&folder));
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 2, 2], "once");
    let list = timeline.list();
    let causes: Vec<_> = list.iter().map(|l| l.entry().unwrap().cause).collect();
    assert_eq!(causes, [Cause::Saved, Cause::Unfinished, Cause::Saved]);
}

#[test]
fn an_unfinished_save_gone_back_to_is_never_a_finished_one() {
    let folder = folder();
    put(&folder, "game.sav.kept-1", &save(1));
    put(&folder, "game.sav.unsettled", &save(2));
    let halves = open(&folder).ids();
    assert_eq!(halves.len(), 2);
    for half in halves {
        let timeline = open(&folder);
        let bytes = timeline.export(&half).unwrap();
        timeline.replace(&bytes).unwrap();
    }
    // Both are where only finished saves are: the last one, and one the game then replaced.
    put(&folder, "game.sav.previous", &save(2));
    drop(open(&folder));
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 2]);
    let list = timeline.list();
    let mut causes = list.iter().map(|listed| listed.entry().unwrap().cause);
    assert!(causes.all(|cause| cause == Cause::Unfinished));
}

#[test]
fn a_save_from_another_device_keeps_its_id_and_says_where_it_comes_from() {
    let folder = folder();
    let timeline = open(&folder);
    timeline.game_saves(&save(1)).unwrap();
    let id = EntryId::parse("0123456789abcdef0123456789abcdef").unwrap();
    let received = Received {
        id: id.clone(),
        from: "a tablet\nid=evil".into(),
        time: at(5),
        save: save(2),
    };
    timeline.receive(received.clone()).unwrap();
    timeline.receive(received).unwrap();
    drop(timeline);
    let timeline = open(&folder);
    assert_eq!(timeline.contents(), [1, 2]);
    let list = timeline.list();
    let entry = list[0].entry().unwrap();
    assert_eq!((&entry.id, entry.time), (&id, at(5)));
    assert_eq!(entry.from.as_deref(), Some("a tablet id=evil"));
    assert_eq!(entry.sha256, entry::sha256(&save(2)));
    assert_eq!(list[1].entry().unwrap().from, None);
    for wrong in ["", "../../../../../../../../etc/passwd1", "0123"] {
        assert_eq!(EntryId::parse(wrong), None);
    }
}

#[test]
fn a_timeline_opens_once_at_a_time() {
    let folder = folder();
    let timeline = open(&folder);
    let again = Timeline::open(folder.path(), System::Ds);
    assert!(matches!(again, Err(Error::InUse)));
    // Without the lock of the file either, as on a system that has none.
    std::fs::remove_file(folder.path().join(LOCK)).unwrap();
    let again = Timeline::open(&folder.path().join("entries/.."), System::Ds);
    assert!(matches!(again, Err(Error::InUse)));
    drop(timeline);
    open(&folder);
}

#[test]
fn saves_made_elsewhere_are_in_the_order_of_their_dates_whichever_comes_first() {
    let folder = folder();
    let timeline = open(&folder);
    let receive = |n: u8, seconds| {
        let received = Received {
            id: EntryId::parse(&format!("{n:032x}")).unwrap(),
            from: "A handheld".into(),
            time: at(seconds),
            save: save(n),
        };
        timeline.receive(received).unwrap();
    };
    timeline.game_saves(&save(9));
    receive(5, 50);
    // The game does not wait for the others.
    timeline.game_saves(&save(8));
    let place = newest_place(folder.path()).unwrap();
    for (n, seconds) in [(1, 10), (3, 30), (2, 20), (4, 45), (6, 60)] {
        receive(n, seconds);
    }
    assert_eq!(timeline.contents(), [9, 1, 2, 3, 4, 5, 8, 6]);
    assert_eq!(newest_place(folder.path()).unwrap(), place + 1);
    drop(timeline);
    assert_eq!(open(&folder).contents(), [9, 1, 2, 3, 4, 5, 8, 6]);
}

#[test]
fn the_last_picture_is_read_beside_an_open_timeline() {
    let folder = folder();
    assert!(last_picture(folder.path()).unwrap().is_none());
    let timeline = open(&folder);
    let (emulator, state) = (emulator("2.0"), state(1));
    for red in [10, 20] {
        let mut screens = picture(red);
        screens.extend(picture(99));
        let mut new = New::snapshot(Cause::Leaving, &emulator, &state, "a line");
        new.pictures = &screens;
        timeline.add(new).unwrap();
    }
    // Without a picture, newer or not.
    timeline.snapshot_at(Cause::Asked, at(5), "2.0", 3);
    put(&folder, "entries/00000009-x.zip.part", b"half");
    let last = last_picture(folder.path()).unwrap().unwrap();
    assert_eq!(
        last.rgba,
        picture(20)[0].rgba,
        "the top screen of the last one"
    );
    assert!(folder.path().join("entries/00000009-x.zip.part").exists());
}
