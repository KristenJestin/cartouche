//! The hidden measure: 200 invented covers scrolled down and back up by the clock, and what the
//! screen showed meanwhile. Five presses in a row on the app's name open it.

use std::time::Instant;

use rune::{FrameEncoded, FrameOutcome, FramePresented};

/// Points per second: a finger's fast scroll.
pub const SPEED: f32 = 1500.0;
/// A gap longer than this is seen as a jolt.
const LONG_GAP: f64 = 0.050;
/// Rune says when the screen showed an image only where the system tells it. Below this share of
/// the images, the time each was drawn at is used instead.
const ENOUGH_TIMES: f64 = 0.9;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub shown_per_second: f64,
    pub missed: u32,
    pub missed_percent: f64,
    /// Milliseconds.
    pub worst: f64,
    pub long_gaps: u32,
    /// Images that showed the same picture of the game as the one before.
    pub repeated: u32,
    /// The interface's own work on one image, at worst, in milliseconds.
    pub layout: f64,
    pub drawing: f64,
    pub hz: f64,
    /// Whether the times are the screen's.
    pub real_times: bool,
}

#[derive(Default)]
struct Images {
    drawn: Vec<Instant>,
    presented: Vec<Instant>,
    /// The game's picture in the last image.
    picture: Option<u64>,
    repeated: u32,
    layout: f64,
    drawing: f64,
}

#[derive(Default)]
pub struct Recorder {
    images: Option<Images>,
    hz: Option<f64>,
    /// How often the screen refreshes, and when it last did.
    pub refreshed: Option<(f64, Instant)>,
}

impl Recorder {
    pub fn start(&mut self) {
        self.images = Some(Images::default());
    }

    /// `None` when nothing was shown.
    pub fn stop(&mut self) -> Option<Pass> {
        let images = self.images.take()?;
        let hz = self.hz.unwrap_or(60.0);
        let real_times = images.presented.len() as f64 >= images.drawn.len() as f64 * ENOUGH_TIMES;
        let times = if real_times {
            images.presented
        } else {
            images.drawn
        };
        let pass = figures(times, hz)?;
        Some(Pass {
            layout: images.layout,
            drawing: images.drawing,
            real_times,
            repeated: images.repeated,
            ..pass
        })
    }

    pub fn encoded(&mut self, frame: &FrameEncoded) {
        if let Some(hz) = frame.refresh_hz().filter(|hz| *hz > 10.0) {
            self.hz = Some(hz);
            self.refreshed = frame.started().map(|at| (hz, at)).or(self.refreshed);
        }
        let Some(images) = &mut self.images else {
            return;
        };
        if frame.outcome() == FrameOutcome::Drawn {
            images.drawn.push(frame.started().unwrap_or(frame.at()));
            images.layout = images.layout.max(frame.update_ms().unwrap_or_default());
            images.drawing = images.drawing.max(frame.encode_ms().unwrap_or_default());
            let picture = frame.sampled_surfaces().first().map(|s| s.frame_id);
            images.repeated += u32::from(picture.is_some() && picture == images.picture);
            images.picture = picture;
        }
    }

    pub fn presented(&mut self, frame: &FramePresented) {
        if let (Some(images), Some(at)) = (&mut self.images, frame.presented_at()) {
            images.presented.push(at);
        }
    }
}

fn figures(mut times: Vec<Instant>, hz: f64) -> Option<Pass> {
    times.sort_unstable();
    let whole = times.last()?.duration_since(times[0]).as_secs_f64();
    if whole == 0.0 {
        return None;
    }
    let gaps = || {
        times
            .windows(2)
            .map(|two| two[1].duration_since(two[0]).as_secs_f64())
    };
    let missed: f64 = gaps().map(|gap| ((gap * hz).round() - 1.0).max(0.0)).sum();
    Some(Pass {
        shown_per_second: gaps().count() as f64 / whole,
        missed: missed as u32,
        missed_percent: 100.0 * missed / (whole * hz),
        worst: gaps().fold(0.0, f64::max) * 1000.0,
        long_gaps: gaps().filter(|gap| *gap > LONG_GAP).count() as u32,
        hz,
        ..Pass::default()
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_missed_refresh_and_a_long_gap_are_counted() {
        let start = Instant::now();
        // 60 images per second for a second, but for 100 ms without any in the middle.
        let times = (0..=60)
            .filter(|i| !(31..36).contains(i))
            .map(|i| start + Duration::from_secs_f64(f64::from(i) / 60.0))
            .collect();
        let pass = figures(times, 60.0).unwrap();
        assert_eq!(pass.missed, 5);
        assert_eq!(pass.long_gaps, 1);
        assert!((pass.worst - 100.0).abs() < 0.1);
        assert!((pass.shown_per_second - 55.0).abs() < 0.1);
        assert!((pass.missed_percent - 100.0 * 5.0 / 60.0).abs() < 0.1);
    }

    #[test]
    fn a_measure_without_an_image_says_nothing() {
        let mut recorder = Recorder::default();
        assert_eq!(recorder.stop(), None);
        recorder.start();
        assert_eq!(recorder.stop(), None);
    }
}
