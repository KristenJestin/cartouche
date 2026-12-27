//! A fake output that takes its sound when the test says so. Nothing is heard.

use super::*;

/// The game: 60 frames per second of a tone that never falls to 0.
const GAME_RATE: f64 = 32_768.0;
const LOUD: i16 = 1000;

#[derive(Default)]
struct Fake {
    rate: AtomicU32,
    burst: AtomicU32,
    /// Each opening, quick or not.
    opened: Mutex<Vec<bool>>,
    refuses: AtomicBool,
    refuses_quick: AtomicBool,
    unplugged: Arc<AtomicBool>,
    open_now: Arc<AtomicU32>,
}

struct FakeSpeaker {
    rate: u32,
    burst: u32,
    unplugged: Arc<AtomicBool>,
    open_now: Arc<AtomicU32>,
}

impl Speaker for FakeSpeaker {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn burst(&self) -> u32 {
        self.burst
    }
    fn is_lost(&self) -> bool {
        self.unplugged.load(Ordering::Relaxed)
    }
}

impl Drop for FakeSpeaker {
    fn drop(&mut self) {
        self.open_now.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Speakers for Fake {
    fn open(&self, _: &Pipe, quick: bool) -> Result<Box<dyn Speaker>, String> {
        lock(&self.opened).push(quick);
        let refuses = |refuses: &AtomicBool| refuses.load(Ordering::Relaxed);
        if refuses(&self.refuses) || (quick && refuses(&self.refuses_quick)) {
            return Err("refused".into());
        }
        self.unplugged.store(false, Ordering::Relaxed);
        self.open_now.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(FakeSpeaker {
            rate: self.rate.load(Ordering::Relaxed),
            burst: self.burst.load(Ordering::Relaxed),
            unplugged: self.unplugged.clone(),
            open_now: self.open_now.clone(),
        }))
    }
}

/// A game, its output, and the time there.
struct Scene {
    fake: Arc<Fake>,
    watch: Watch,
    pipe: Pipe,
    feed: Feed,
    now: Instant,
    heard: Vec<i16>,
    /// Seconds of sound the output owes, and of the game.
    due: (f64, f64),
}

impl Scene {
    fn new(rate: u32, burst: u32) -> Scene {
        let fake = Arc::new(Fake::default());
        fake.rate.store(rate, Ordering::Relaxed);
        fake.burst.store(burst, Ordering::Relaxed);
        let pipe = Pipe::default();
        let mut scene = Scene {
            watch: Watch::new(fake.clone(), pipe.clone()),
            feed: Feed::new(pipe.clone()),
            fake,
            pipe,
            now: Instant::now(),
            heard: Vec::new(),
            due: (0.0, 0.0),
        };
        scene.look();
        scene
    }

    fn look(&mut self) {
        self.watch.look(true, self.now);
    }

    /// Both sides at their pace: the game a frame at a time, the output `gulp` pairs at a time.
    fn play(&mut self, seconds: f64, gulp: usize, game_rate: f64) {
        let rate = f64::from(self.fake.rate.load(Ordering::Relaxed));
        let frame = [LOUD; 2 * 546];
        let tick = 0.001;
        for _ in 0..(seconds / tick) as usize {
            self.now += Duration::from_secs_f64(tick);
            self.due.0 += tick;
            self.due.1 += tick;
            if self.due.1 >= 546.0 / game_rate {
                self.due.1 -= 546.0 / game_rate;
                // It says its own rate, and really plays at `game_rate`.
                self.feed.push(&frame, GAME_RATE);
            }
            if self.due.0 >= gulp as f64 / rate {
                self.due.0 -= gulp as f64 / rate;
                let mut out = vec![0i16; 2 * gulp];
                self.pipe.pull(&mut out, |sample| sample);
                self.heard.extend(out);
            }
        }
    }

    /// Silences after the first sound.
    fn silent(&self) -> usize {
        let start = self.heard.iter().position(|s| *s != 0);
        let heard = &self.heard[start.expect("something was heard")..];
        heard.iter().filter(|s| **s == 0).count()
    }

    fn opened(&self) -> Vec<bool> {
        lock(&self.fake.opened).clone()
    }
}

#[test]
fn the_sound_never_stops_whatever_the_output_takes_at_once() {
    // 2 ms, 20 ms, and the 80 ms of a Bluetooth headset that does not say so.
    for gulp in [96, 960, 3840] {
        let mut scene = Scene::new(48_000, 96);
        scene.play(3.0, gulp, GAME_RATE);
        // The output's own size is known from its first gulp on: one cut there is accepted.
        let learnt = usize::from(gulp == 3840);
        assert!(scene.pipe.cuts() as usize <= learnt, "{gulp} pairs");
        scene.heard.clear();
        scene.play(20.0, gulp, GAME_RATE);
        assert_eq!(scene.silent(), 0, "{gulp} pairs at once");
    }
}

#[test]
fn a_game_a_little_slow_or_fast_is_stretched_not_cut_and_never_late() {
    for speed in [0.99, 1.004] {
        let mut scene = Scene::new(48_000, 240);
        scene.play(60.0, 240, GAME_RATE * speed);
        assert_eq!(scene.pipe.cuts(), 0, "at {speed}");
        let waiting = lock(&scene.pipe.0.store).len() / 2;
        assert!(waiting < 48_000 / 5, "{waiting} pairs wait, at {speed}");
    }
}

#[test]
fn an_output_that_takes_nothing_is_opened_again_without_the_short_delay() {
    let mut scene = Scene::new(48_000, 240);
    assert_eq!(scene.opened(), [true]);
    for _ in 0..4 {
        scene.now += LOOK;
        scene.look();
        assert_eq!(scene.opened(), [true]);
    }
    scene.now += LOOK;
    scene.look();
    assert_eq!(scene.opened(), [true, false]);
    // This one plays: it stays.
    for _ in 0..20 {
        scene.play(0.2, 240, GAME_RATE);
        scene.look();
    }
    assert_eq!(scene.opened(), [true, false]);
    assert!(scene.heard.iter().any(|s| *s != 0));
}

#[test]
fn a_bluetooth_headset_that_comes_or_goes_moves_the_sound_at_once_with_its_rate() {
    let mut scene = Scene::new(48_000, 240);
    scene.play(1.0, 240, GAME_RATE);
    scene.look();
    // The system says it on the output's thread, or the output knows it.
    scene.fake.rate.store(44_100, Ordering::Relaxed);
    scene.pipe.lost();
    scene.look();
    assert_eq!(scene.opened(), [true, true]);
    assert_eq!(scene.pipe.0.rate.load(Ordering::Relaxed), 44_100);
    scene.fake.unplugged.store(true, Ordering::Relaxed);
    scene.look();
    assert_eq!(scene.opened().len(), 3);
    assert_eq!(scene.fake.open_now.load(Ordering::Relaxed), 1);
    scene.heard.clear();
    scene.play(5.0, 240, GAME_RATE);
    assert_eq!(scene.silent(), 0);
}

#[test]
fn without_any_output_the_game_goes_on_and_one_is_looked_for_every_second() {
    let mut scene = Scene::new(48_000, 240);
    scene.fake.refuses.store(true, Ordering::Relaxed);
    scene.pipe.lost();
    scene.look();
    scene.feed.push(&[LOUD; 100], GAME_RATE);
    assert_eq!(lock(&scene.pipe.0.store).len(), 0);
    let tries = scene.opened().len();
    scene.now += LOOK;
    scene.look();
    assert_eq!(scene.opened().len(), tries);
    scene.fake.refuses.store(false, Ordering::Relaxed);
    scene.now += SILENT;
    scene.look();
    assert_eq!(scene.opened().len(), tries + 1);
    assert_eq!(scene.fake.open_now.load(Ordering::Relaxed), 1);
}

#[test]
fn an_output_that_refuses_the_short_delay_opens_without_it() {
    let mut scene = Scene::new(48_000, 240);
    scene.fake.refuses_quick.store(true, Ordering::Relaxed);
    scene.pipe.lost();
    scene.look();
    assert_eq!(scene.opened(), [true, true, false]);
    assert_eq!(scene.fake.open_now.load(Ordering::Relaxed), 1);
}

#[test]
fn a_pause_is_silent_and_closes_the_output() {
    let fake = Arc::new(Fake::default());
    fake.rate.store(48_000, Ordering::Relaxed);
    let keeper = Keeper::new(fake.clone());
    let wait_for = |open: u32| {
        let start = Instant::now();
        while fake.open_now.load(Ordering::Relaxed) != open {
            assert!(start.elapsed() < Duration::from_secs(10), "{open} open");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    keeper.play(true);
    wait_for(1);
    let mut feed = Feed::new(keeper.pipe().clone());
    // The device is open just before its rate is known.
    while lock(&keeper.pipe().0.store).is_empty() {
        feed.push(&[LOUD; 1000], GAME_RATE);
    }
    keeper.play(false);
    let mut out = [1i16; 4000];
    keeper.pipe().pull(&mut out, |sample| sample);
    assert_eq!(out, [0; 4000]);
    assert_eq!(keeper.pipe().cuts(), 0, "a pause is not a cut");
    wait_for(0);
    keeper.play(true);
    wait_for(1);
    drop(keeper);
    wait_for(0);
}
