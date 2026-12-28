//! The press of a button: down at once, seen for a while even when the finger is already gone, then
//! back with one small step past its place.

use std::rc::Rc;

use rune::Tx;

use crate::home::State;
use crate::theme::motion;

/// How a button is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pose {
    Rest,
    /// The mouse is over it.
    Hover,
    /// The keyboard or the gamepad is on it.
    Focus,
    Down,
    /// On its way up, then one step past its place.
    Mid,
    Over,
    /// There is nothing to press.
    Off,
}

/// What a button does.
pub(crate) type Press = Rc<dyn Fn(&mut State, &mut Tx)>;

struct Pressed {
    key: String,
    /// When it may start to come back: `None` while it is held.
    back: Option<f64>,
    since: f64,
    /// What it does, once it was seen down.
    then: Option<Press>,
    pose: Pose,
}

/// The buttons that are pressed or come back, each by its key, and the one under the mouse.
#[derive(Default)]
pub(crate) struct Presses {
    pressed: Vec<Pressed>,
    over: Option<String>,
}

impl Presses {
    fn find(&mut self, key: &str) -> Option<&mut Pressed> {
        self.pressed.iter_mut().find(|one| one.key == key)
    }

    fn down(&mut self, key: &str, now: f64) {
        // What an earlier press still has to do is done all the same.
        let then = self.find(key).and_then(|one| one.then.take());
        self.pressed.retain(|one| one.key != key);
        self.pressed.push(Pressed {
            key: key.to_owned(),
            back: None,
            since: now,
            then,
            pose: Pose::Down,
        });
    }

    fn up(&mut self, key: &str, now: f64) {
        if let Some(one) = self.find(key) {
            one.back.get_or_insert(now.max(one.since + motion::PRESSED));
        }
    }

    /// The button does what it does. Returns it when that is now.
    fn act(&mut self, key: &str, press: Press, now: f64) -> Option<Press> {
        match self.find(key) {
            Some(one) if now < one.since + motion::PRESSED => {
                one.then = Some(press);
                None
            }
            Some(_) => Some(press),
            // By a key, which has no way down: it is only drawn.
            None => {
                self.down(key, now);
                self.up(key, now);
                Some(press)
            }
        }
    }

    pub fn pose(&self, key: &str) -> Option<Pose> {
        let one = self.pressed.iter().find(|one| one.key == key);
        let is_over = || self.over.as_deref() == Some(key);
        one.map(|one| one.pose)
            .or_else(|| is_over().then_some(Pose::Hover))
    }

    /// Whether something that was pressed still has to be done.
    #[cfg(test)]
    pub fn has_to_act(&self) -> bool {
        self.pressed.iter().any(|one| one.then.is_some())
    }

    /// Moves them on. Returns whether one is drawn otherwise, what has to be done now, and when to
    /// look again.
    fn turn(&mut self, now: f64, is_still: bool) -> (bool, Vec<Press>, Option<f64>) {
        const STEP: f64 = motion::PRESS_STEP;
        // Times that are added up fall a hair short.
        let now = now + 1e-6;
        let (mut changed, mut acts, mut next) = (false, Vec::new(), None);
        let mut wake = |at: f64| next = Some(next.map_or(at, |next: f64| next.min(at)));
        self.pressed.retain_mut(|one| {
            if now >= one.since + motion::PRESSED {
                acts.extend(one.then.take());
            } else if one.then.is_some() {
                wake(one.since + motion::PRESSED);
            }
            let Some(back) = one.back else {
                return true;
            };
            let (pose, until) = if now < back {
                (Pose::Down, back)
            } else if is_still || now >= back + 2.0 * STEP {
                changed = true;
                return false;
            } else if now < back + STEP {
                (Pose::Mid, back + STEP)
            } else {
                (Pose::Over, back + 2.0 * STEP)
            };
            changed |= pose != one.pose;
            one.pose = pose;
            wake(until);
            true
        });
        (changed, acts, next)
    }
}

impl State {
    /// A finger, the mouse or a key goes down on a button, or leaves it.
    pub(crate) fn pressing(&mut self, key: &str, is_down: bool, tx: &mut Tx) {
        let now = tx.clock();
        if is_down {
            self.presses.down(key, now);
        } else {
            self.presses.up(key, now);
        }
        tx.wake_at(now);
    }

    pub(crate) fn pressed(&mut self, key: &str, press: &Press, tx: &mut Tx) {
        let now = tx.clock();
        let act = self.presses.act(key, press.clone(), now);
        tx.wake_at(now);
        if let Some(act) = act {
            act(self, tx);
        }
    }

    /// The mouse comes over a button, or leaves it.
    pub(crate) fn hovered(&mut self, key: &str, is_over: bool) {
        if is_over {
            self.presses.over = Some(key.to_owned());
        } else if self.presses.over.as_deref() == Some(key) {
            self.presses.over = None;
        }
    }

    pub(crate) fn poll_presses(&mut self, now: f64, tx: &mut Tx) -> bool {
        let (changed, acts, next) = self.presses.turn(now, self.is_still.get());
        if let Some(next) = next {
            tx.wake_at(next);
        }
        let has_acted = !acts.is_empty();
        for act in acts {
            act(self, tx);
        }
        changed || has_acted
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rune::{AppSpec, Cx, El, Env, Runtime, TouchPhase};

    use super::*;
    use crate::brush::{Brush, Button, Grid, HIGH};
    use crate::home::Source;
    use crate::library::Library;
    use crate::palette::Palette;
    use crate::sprites::Mark;
    use crate::theme;

    const KEY: &str = "a button";

    fn nothing() -> Press {
        Rc::new(|_, _| {})
    }

    /// The poses of a button touched for so long, each with when it starts, in milliseconds.
    fn poses(held: f64, is_still: bool) -> Vec<(Option<Pose>, i32)> {
        let mut presses = Presses::default();
        presses.down(KEY, 0.0);
        let mut seen = vec![(presses.pose(KEY), 0)];
        for ms in 1..400 {
            let now = f64::from(ms) / 1000.0;
            if (held * 1000.0).round() as i32 == ms {
                presses.up(KEY, now);
            }
            presses.turn(now, is_still);
            let pose = presses.pose(KEY);
            if seen.last().is_some_and(|(last, _)| *last != pose) {
                seen.push((pose, ms));
            }
        }
        seen
    }

    #[test]
    fn a_touch_of_ten_milliseconds_is_still_seen_pressed() {
        let seen = poses(0.01, false);
        let all = [Pose::Down, Pose::Mid, Pose::Over].map(Some);
        assert_eq!(seen.iter().map(|(pose, _)| *pose).collect::<Vec<_>>(), {
            let mut all = all.to_vec();
            all.push(None);
            all
        });
        assert_eq!((seen[0].1, seen[1].1), (0, 90));
    }

    #[test]
    fn a_long_press_comes_back_when_it_is_released() {
        let seen = poses(0.3, false);
        assert_eq!(seen[1], (Some(Pose::Mid), 300));
        assert_eq!(seen.last(), Some(&(None, 384)));
    }

    #[test]
    fn with_reduced_motion_there_is_no_step_past() {
        assert_eq!(poses(0.01, true), [(Some(Pose::Down), 0), (None, 90)]);
    }

    #[test]
    fn a_short_press_acts_once_when_it_was_seen_and_a_long_one_at_its_release() {
        let mut presses = Presses::default();
        presses.down(KEY, 0.0);
        assert!(presses.act(KEY, nothing(), 0.01).is_none());
        presses.up(KEY, 0.01);
        let (_, acts, next) = presses.turn(0.05, false);
        assert!(acts.is_empty());
        assert_eq!(next, Some(0.09));
        assert_eq!(presses.turn(0.09, false).1.len(), 1);
        assert_eq!(presses.turn(0.1, false).1.len(), 0);

        presses.down(KEY, 1.0);
        assert!(presses.act(KEY, nothing(), 1.2).is_some());
    }

    #[test]
    fn a_key_acts_at_once_and_its_button_is_seen_pressed() {
        let mut presses = Presses::default();
        assert!(presses.act(KEY, nothing(), 0.0).is_some());
        assert_eq!(presses.pose(KEY), Some(Pose::Down));
        presses.turn(0.5, false);
        assert_eq!(presses.pose(KEY), None);
    }

    thread_local! {
        static DONE: Cell<usize> = const { Cell::new(0) };
    }

    /// Two buttons in a window: one that acts, one with nothing to press.
    fn two(s: &State, cx: &mut Cx<State>) -> El {
        s.is_still.set(cx.is_reduced_motion());
        let brush = Brush {
            grid: Grid::new((360.0, 640.0), 3.0),
            ..s.brush(Palette::house())
        };
        let one = |key: &str, is_off| Button {
            is_off,
            ..Button::new(key, Mark::Play, "Play", |_, _| DONE.set(DONE.get() + 1))
        };
        let size = (brush.grid.dots(150.0), brush.grid.dots(HIGH));
        rune::col()
            .gap(12.0)
            .child(brush.button(one("on", false), size, (0.0, 0.0)))
            .child(brush.button(one("off", true), size, (0.0, 0.0)))
    }

    fn window() -> Runtime<State> {
        DONE.set(0);
        let spec = AppSpec {
            fonts: theme::FONTS,
            families: theme::FAMILIES,
            poll: Some(State::poll),
            ..AppSpec::new("Buttons", (360.0, 640.0), || unreachable!(), two)
        };
        let source = Source::Library(Library::new(Vec::new()));
        let state = State::new(source, Rc::default(), None);
        let mut screen = spec
            .with_state(state)
            .headless_runtime((360.0, 640.0), Env::new(true, 3.0));
        screen.frame(FRAME);
        screen
    }

    const FRAME: f64 = 1.0 / 60.0;

    fn touch(screen: &mut Runtime<State>, key: &str, phase: TouchPhase, now: f64) {
        let [x, y, width, height] = screen.presented(key).unwrap().0;
        screen.touch(1, phase, x + width / 2.0, y + height / 2.0, now);
    }

    #[test]
    fn the_press_is_drawn_at_once_and_not_at_the_release() {
        let mut screen = window();
        touch(&mut screen, "on", TouchPhase::Started, 0.02);
        screen.frame(FRAME);
        assert_eq!(screen.state.presses.pose("on"), Some(Pose::Down));
        assert_eq!(DONE.get(), 0, "it acts at the release");
        for _ in 0..30 {
            screen.frame(FRAME);
        }
        assert_eq!(screen.state.presses.pose("on"), Some(Pose::Down));
        touch(&mut screen, "on", TouchPhase::Ended, 0.6);
        screen.frame(FRAME);
        assert_eq!(DONE.get(), 1);
    }

    #[test]
    fn a_short_touch_is_drawn_then_acts_once() {
        let mut screen = window();
        touch(&mut screen, "on", TouchPhase::Started, 0.02);
        touch(&mut screen, "on", TouchPhase::Ended, 0.03);
        screen.frame(FRAME);
        assert_eq!(screen.state.presses.pose("on"), Some(Pose::Down));
        assert_eq!(DONE.get(), 0);
        for _ in 0..30 {
            screen.frame(FRAME);
        }
        assert_eq!(screen.state.presses.pose("on"), None);
        assert_eq!(DONE.get(), 1);
    }

    #[test]
    fn a_disabled_button_does_not_press() {
        let mut screen = window();
        touch(&mut screen, "off", TouchPhase::Started, 0.02);
        screen.frame(FRAME);
        assert_eq!(screen.state.presses.pose("off"), None);
        touch(&mut screen, "off", TouchPhase::Ended, 0.03);
        for _ in 0..30 {
            screen.frame(FRAME);
        }
        assert_eq!(DONE.get(), 0);
    }
}
