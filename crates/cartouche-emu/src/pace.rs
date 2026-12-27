//! When each frame of the game is computed. Nothing here reads a clock: time comes in as an
//! argument, so the tests never wait.

use std::time::{Duration, Instant};

/// The screen the game is shown on: how often it refreshes, and when it last did.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Display {
    pub hz: f64,
    pub refreshed: Instant,
}

/// Lateness beyond this is forgotten: the game slows down instead of racing to catch up.
const FORGOTTEN: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq)]
pub(crate) enum Next {
    Wait(Duration),
    /// Compute a frame now, and draw it or not.
    Run {
        draw: bool,
    },
}

#[derive(Default)]
pub(crate) struct Pacer {
    due: Option<Instant>,
    skipped: bool,
}

/// Frames per second for a game made to run at `fps`, and whether they follow the display: its
/// own rate, or a whole fraction of it (120 Hz gives 60), when that is within 1 % of the game's.
fn rate(fps: f64, display: Option<Display>) -> (f64, bool) {
    if let Some(Display { hz, .. }) = display.filter(|d| d.hz > 0.0) {
        let followed = hz / (hz / fps).round().max(1.0);
        if (followed / fps - 1.0).abs() <= 0.01 {
            return (followed, true);
        }
    }
    (fps, false)
}

impl Pacer {
    /// How fast the game runs: 1.0 is its own speed.
    pub fn speed(fps: f64, display: Option<Display>) -> f64 {
        rate(fps, display).0 / fps
    }

    /// Time stopped (a pause): the next frame is due at once, and none is late.
    pub fn restart(&mut self) {
        *self = Pacer::default();
    }

    pub fn next(&mut self, now: Instant, fps: f64, display: Option<Display>) -> Next {
        let (rate, follows) = rate(fps, display);
        let period = Duration::from_secs_f64(1.0 / rate);
        let mut due = self.due.unwrap_or(now);
        if now < due {
            return Next::Wait(due - now);
        }
        if now - due > FORGOTTEN {
            due = now;
        }
        // Late by more than a frame: this one is computed without being drawn, which costs less,
        // so the game keeps its speed and its sound. Never two in a row: the picture still moves.
        let draw = now - due <= period || self.skipped;
        self.skipped = !draw;

        due += period;
        if let Some(display) = display.filter(|_| follows) {
            due = aim(due, display);
        }
        self.due = Some(due);
        Next::Run { draw }
    }
}

/// Moves `due` a little towards a quarter of a refresh after the refresh, so that each picture
/// lands well inside one refresh and never hesitates between two.
fn aim(due: Instant, display: Display) -> Instant {
    let refresh = 1.0 / display.hz;
    let since = if due >= display.refreshed {
        (due - display.refreshed).as_secs_f64()
    } else {
        -(display.refreshed - due).as_secs_f64()
    };
    let mut off = since.rem_euclid(refresh) - refresh / 4.0;
    if off > refresh / 2.0 {
        off -= refresh;
    }
    let step = Duration::from_secs_f64(off.abs() * 0.05);
    if off > 0.0 { due - step } else { due + step }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GBA: f64 = 59.7275;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Runs frames that each take `cost` for `length`, and says which were drawn.
    fn play(cost: Duration, length: Duration, display_hz: Option<f64>) -> Vec<bool> {
        let start = Instant::now();
        let (mut now, mut pacer, mut drawn) = (start, Pacer::default(), Vec::new());
        while now - start < length {
            let display = display_hz.map(|hz| Display {
                hz,
                refreshed: start
                    + Duration::from_secs_f64(((now - start).as_secs_f64() * hz).floor() / hz),
            });
            match pacer.next(now, GBA, display) {
                Next::Wait(wait) => now += wait,
                Next::Run { draw } => {
                    drawn.push(draw);
                    now += cost;
                }
            }
        }
        drawn
    }

    #[test]
    fn a_fast_core_runs_at_the_speed_of_the_display() {
        for (hz, frames) in [(None, 597), (Some(60.0), 600), (Some(120.0), 600)] {
            let drawn = play(ms(3), ms(10_000), hz);
            assert!(drawn.len().abs_diff(frames) <= 1, "{hz:?}: {}", drawn.len());
            assert!(drawn.iter().all(|d| *d));
        }
        // 90 Hz has no whole fraction near the game's speed: it keeps its own.
        let drawn = play(ms(3), ms(10_000), Some(90.0));
        assert!(drawn.len().abs_diff(597) <= 1, "{}", drawn.len());
    }

    #[test]
    fn frames_start_a_quarter_of_a_refresh_after_the_refresh() {
        let start = Instant::now();
        let refresh = Duration::from_secs_f64(1.0 / 120.0);
        let (mut now, mut pacer) = (start + refresh / 2, Pacer::default());
        for _ in 0..200 {
            let refreshes = ((now - start).as_secs_f64() * 120.0).floor() as u32;
            let display = Display {
                hz: 120.0,
                refreshed: start + refresh * refreshes,
            };
            match pacer.next(now, GBA, Some(display)) {
                Next::Wait(wait) => now += wait,
                Next::Run { .. } => now += ms(2),
            }
        }
        let phase = (pacer.due.unwrap() - start).as_secs_f64() % refresh.as_secs_f64();
        assert!((phase / refresh.as_secs_f64() - 0.25).abs() < 0.02);
    }

    #[test]
    fn a_late_core_skips_drawing_but_never_two_frames_in_a_row() {
        let drawn = play(ms(25), ms(2_000), None);
        assert!(drawn.iter().any(|d| !d));
        assert!(drawn.windows(2).all(|two| two[0] || two[1]));
    }

    #[test]
    fn no_catching_up_beyond_100_ms() {
        let start = Instant::now();
        let mut pacer = Pacer::default();
        assert_eq!(pacer.next(start, GBA, None), Next::Run { draw: true });
        // The core hung for five seconds: one frame now, then the usual wait.
        let back = start + ms(5_000);
        assert_eq!(pacer.next(back, GBA, None), Next::Run { draw: true });
        assert!(matches!(
            pacer.next(back + ms(1), GBA, None),
            Next::Wait(w) if w > ms(14)
        ));
    }
}
