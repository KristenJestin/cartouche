//! The hidden measure of the play screen: the same game with a finger on the screen, without any
//! for ten seconds, then with something drawn over it. Five presses in a row on the title of the
//! pause sheet start it.

use super::output::Took;
use crate::measure::Pass;

/// Seconds measured in each case.
const LENGTH: f64 = 10.0;
/// Before each: the last words go away, and the device settles.
const SETTLE: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    FingerDown,
    NoTouch,
    DrawnOver,
}

impl Case {
    pub const ALL: [Case; 3] = [Case::FingerDown, Case::NoTouch, Case::DrawnOver];
}

/// What the screen and the game did in one case.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Figures {
    /// `None` when no image was shown.
    pub shown: Option<Pass>,
    /// Milliseconds the emulator took for a frame.
    pub average: f64,
    pub most: f64,
    pub worst: f64,
    /// Frames computed without being drawn, to catch up.
    pub skipped: u32,
    pub cuts: u32,
}

impl Figures {
    /// `most`: 95 % of the frames took less.
    pub fn with_frames(mut self, frames: &[Took]) -> Figures {
        let mut times: Vec<f64> = frames
            .iter()
            .map(|(took, _)| took.as_secs_f64() * 1000.0)
            .collect();
        times.sort_unstable_by(f64::total_cmp);
        if let Some(worst) = times.last() {
            self.worst = *worst;
            self.average = times.iter().sum::<f64>() / times.len() as f64;
            self.most = times[(times.len() * 95 / 100).min(times.len() - 1)];
        }
        self.skipped = frames.iter().filter(|(_, drawn)| !drawn).count() as u32;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    /// For the player to do what the case needs.
    Waiting,
    Settling(f64),
    Measuring(f64),
}

#[derive(Debug, PartialEq)]
pub struct Measure {
    pub case: Case,
    now: Now,
    pub done: Vec<Figures>,
    /// How many times the sound had been cut when this case began.
    pub cuts: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// The words on the screen change.
    Show,
    Start,
    /// What was recorded is no use: the fingers did something else.
    Forget,
    /// Hand the figures to [`Measure::record`].
    Stop,
}

impl Measure {
    pub fn new() -> Measure {
        Measure {
            case: Case::FingerDown,
            now: Now::Waiting,
            done: Vec::new(),
            cuts: 0,
        }
    }

    /// The player is told what to do. Nothing else is ever drawn over the game while it is
    /// measured, but for the last case.
    pub fn says(&self) -> Option<Case> {
        (self.now == Now::Waiting).then_some(self.case)
    }

    pub fn step(&mut self, now: f64, finger: bool) -> Do {
        let right = match self.case {
            Case::FingerDown => finger,
            Case::NoTouch => !finger,
            Case::DrawnOver => true,
        };
        match self.now {
            Now::Waiting if right => {
                self.now = Now::Settling(now);
                Do::Show
            }
            Now::Waiting => Do::Nothing,
            Now::Settling(_) if !right => {
                self.now = Now::Waiting;
                Do::Show
            }
            Now::Measuring(_) if !right => {
                self.now = Now::Waiting;
                Do::Forget
            }
            Now::Settling(since) if now - since >= SETTLE => {
                self.now = Now::Measuring(now);
                Do::Start
            }
            Now::Measuring(since) if now - since >= LENGTH => Do::Stop,
            Now::Settling(_) | Now::Measuring(_) => Do::Nothing,
        }
    }

    /// Whether the next case begins; if not, it is over.
    pub fn record(&mut self, figures: Figures) -> bool {
        self.done.push(figures);
        let Some(case) = Case::ALL.get(self.done.len()) else {
            return false;
        };
        (self.case, self.now) = (*case, Now::Waiting);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_three_cases_follow_each_other_and_a_wrong_finger_starts_its_case_again() {
        let mut measure = Measure::new();
        assert_eq!(measure.says(), Some(Case::FingerDown));
        assert_eq!(measure.step(0.0, false), Do::Nothing);
        assert_eq!(measure.step(1.0, true), Do::Show);
        assert_eq!(measure.says(), None);
        assert_eq!(measure.step(2.0, true), Do::Nothing);
        assert_eq!(measure.step(3.0, true), Do::Start);
        // Lifted too early.
        assert_eq!(measure.step(8.0, false), Do::Forget);
        assert_eq!(measure.says(), Some(Case::FingerDown));
        assert_eq!(measure.step(9.0, true), Do::Show);
        assert_eq!(measure.step(11.0, true), Do::Start);
        assert_eq!(measure.step(20.0, true), Do::Nothing);
        assert_eq!(measure.step(21.0, true), Do::Stop);
        assert!(measure.record(Figures::default()));

        assert_eq!(measure.says(), Some(Case::NoTouch));
        assert_eq!(measure.step(21.0, true), Do::Nothing);
        assert_eq!(measure.step(22.0, false), Do::Show);
        assert_eq!(measure.step(24.0, false), Do::Start);
        assert_eq!(measure.step(34.0, false), Do::Stop);
        assert!(measure.record(Figures::default()));

        assert_eq!(measure.step(34.0, false), Do::Show);
        assert_eq!(measure.case, Case::DrawnOver);
        assert_eq!(measure.step(36.0, true), Do::Start);
        assert_eq!(measure.step(46.0, false), Do::Stop);
        assert!(!measure.record(Figures::default()));
        assert_eq!(measure.done.len(), 3);
    }

    #[test]
    fn the_figures_of_the_emulator_are_its_average_and_what_95_in_100_stay_under() {
        let frames: Vec<_> = (1..=100)
            .map(|ms| (Duration::from_millis(ms), ms % 50 != 0))
            .collect();
        let figures = Figures::default().with_frames(&frames);
        assert!((figures.average - 50.5).abs() < 0.01);
        assert_eq!((figures.most, figures.worst), (96.0, 100.0));
        assert_eq!(figures.skipped, 2);
    }
}
