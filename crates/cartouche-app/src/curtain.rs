//! From one screen to another: a wave of dots, in the colour of a game, starts from what was
//! pressed, covers the window and opens on the next screen. Going back is the same, backwards.
//!
//! One screen is over the other for as long as it lasts, and a shader on that one makes the wave:
//! at each image the processor gives the graphics card one number, and the view is not built again.
//! The state is already the one of the screen that arrives, which has the fingers and the keys.

use std::mem::{Discriminant, discriminant};
use std::sync::LazyLock;
use std::time::Duration;

use rune::{El, ElementShader, Live, ShaderSpec, Tx};

use crate::brush::Grid;
use crate::home::{Screen, State};
use crate::palette::{Palette, Rgb};
use crate::theme::motion;

/// Seconds, from one screen to the other.
const LASTS: f64 = 0.38;
/// An image that comes later than this is one the machine was slow to draw: the wave waits for it,
/// but only for `motion::LATE` in all.
const LONGEST: f64 = 1.0 / 30.0;

/// Compiled when the app opens, before the first curtain.
pub(crate) static WAVE: LazyLock<ShaderSpec> =
    LazyLock::new(|| ShaderSpec::new(include_str!("curtain.wgsl")));

/// What was pressed to go to the screen above, and is gone back to.
pub(crate) struct Door {
    /// The key of the card or of the button, on the screen under.
    pub key: String,
    /// Of the game.
    pub palette: Palette,
}

pub(crate) struct Curtain {
    /// The screen that goes away: it is only drawn.
    left: Screen,
    /// Which one arrives.
    to: Discriminant<Screen>,
    /// The one that arrives is the one above.
    opens: bool,
    /// The window it started in, and its scale.
    window: ((f32, f32), f32),
    pub(crate) door: Door,
    /// Whether the place of the door is known.
    pub(crate) is_aimed: bool,
    /// From 0, the screen under, to 1, the one above.
    gone: f64,
    /// The image before.
    last: f64,
    /// How long images may still come late without the wave going on meanwhile.
    patience: f64,
    /// What the shader reads: how far it went, then the place of the door in pixels.
    wave: Live<f32>,
    place: Live<[f32; 4]>,
}

impl Curtain {
    /// Goes on until now. Returns whether it is not over.
    fn goes_on(&mut self, now: f64) -> bool {
        let mut since = now - std::mem::replace(&mut self.last, now);
        let late = (since - LONGEST).clamp(0.0, self.patience);
        self.patience -= late;
        since -= late;
        self.gone += if self.opens { since } else { -since } / LASTS;
        self.wave.set(self.gone as f32);
        if self.opens {
            self.gone < 1.0
        } else {
            self.gone > 0.0
        }
    }

    /// The door is there, in points. Outside of the window it is on its side.
    fn aim(&mut self, [x, y, width, height]: [f32; 4]) {
        let ((wide, tall), scale) = self.window;
        let side = |start: f32, long: f32, whole: f32| {
            let (first, last) = (start.clamp(0.0, whole), (start + long).clamp(0.0, whole));
            (first * scale, (last - first) * scale)
        };
        let ((x, width), (y, height)) = (side(x, width, wide), side(y, height, tall));
        self.place.set([x, y, width, height]);
        self.is_aimed = true;
    }

    /// The screen that is not the one of the state any more.
    pub(crate) fn left(&self) -> &Screen {
        &self.left
    }

    /// The screen above, as far as it is seen.
    pub(crate) fn over(&self, above: El) -> El {
        let (window, scale) = self.window;
        let dot = (Grid::new(window, scale).unit * scale).round();
        let colour = |[red, green, blue]: Rgb| {
            let [red, green, blue] = [red, green, blue].map(|part| f32::from(part) / 255.0);
            [red, green, blue, 1.0]
        };
        let above = above.shader(
            ElementShader::new(&*WAVE)
                .live_f32(&self.wave)
                .uniform_f32(dot)
                .uniform_vec2([0.0; 2])
                .live_vec4(&self.place)
                .uniform_vec4(colour(self.door.palette.keys().mid.face))
                .uniform_vec4(colour(self.door.palette.mid))
                .hide_while_compiling(),
        );
        if self.opens {
            above
        } else {
            above.inert().a11y_hidden()
        }
    }
}

impl State {
    /// To a screen above the one there is, from a door of this one.
    pub(crate) fn open_curtain(&mut self, to: Screen, door: Door, tx: &mut Tx) {
        self.go(to, true, door, tx);
    }

    /// Back to a screen under the one there is, to a door of that one.
    pub(crate) fn close_curtain(&mut self, to: Screen, door: Door, tx: &mut Tx) {
        self.go(to, false, door, tx);
    }

    /// Whether this screen is going away: going to it turns the curtain round.
    pub(crate) fn is_leaving(&self, screen: &Screen) -> bool {
        let left = self.curtain.as_ref().map(|curtain| &curtain.left);
        left.is_some_and(|left| discriminant(left) == discriminant(screen))
    }

    fn go(&mut self, to: Screen, opens: bool, door: Door, tx: &mut Tx) {
        // Nothing comes nor goes by itself.
        tx.instant();
        if self.is_leaving(&to)
            && let Some(curtain) = &mut self.curtain
        {
            // From where it is, to the screen as it was.
            std::mem::swap(&mut self.screen, &mut curtain.left);
            curtain.to = discriminant(&self.screen);
            curtain.opens = !curtain.opens;
            return;
        }
        let left = std::mem::replace(&mut self.screen, to);
        self.curtain = None;
        let Some(window) = self.window().filter(|_| self.has_curtains.get()) else {
            return;
        };
        let (wide, tall) = window.layout.window;
        let gone = if opens { 0.0 } else { 1.0 };
        let mut curtain = Curtain {
            left,
            to: discriminant(&self.screen),
            opens,
            window: (window.layout.window, window.layout.scale),
            door,
            is_aimed: false,
            gone,
            last: tx.clock(),
            patience: motion::LATE,
            wave: Live::new(gone as f32),
            place: Live::new([0.0; 4]),
        };
        // Until the door is found, if it ever is.
        curtain.aim([wide / 2.0, tall / 2.0, 0.0, 0.0]);
        curtain.is_aimed = false;
        self.curtain = Some(curtain);
        if opens {
            self.find_door(tx);
        }
        tx.wake_after(Duration::ZERO);
    }

    /// Where the door is, if the screen it is on is laid out.
    fn find_door(&self, tx: &mut Tx) {
        let Some(curtain) = &self.curtain else {
            return;
        };
        tx.read_layout(curtain.door.key.clone(), |s: &mut State, place, _| {
            if let (Some(curtain), Some(place)) = (&mut s.curtain, place)
                && place[2] > 0.0
            {
                curtain.aim(place);
            }
        });
    }

    /// The one that is drawn. Nothing of it stays in another window, nor once the player is
    /// elsewhere.
    pub(crate) fn curtain(&self) -> Option<&Curtain> {
        self.curtain.as_ref().filter(|curtain| {
            let layout = self.window().map(|window| window.layout);
            layout.is_some_and(|all| (all.window, all.scale) == curtain.window)
                && curtain.to == discriminant(&self.screen)
                && self.has_curtains.get()
                && !self.is_covered()
        })
    }

    /// Called at each image. Returns whether the view changed.
    pub(crate) fn poll_curtain(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.curtain.is_none() {
            return false;
        }
        let is_drawn = self.curtain().is_some();
        let goes_on = |curtain: &mut Curtain| curtain.goes_on(now);
        if !is_drawn || !self.curtain.as_mut().is_some_and(goes_on) {
            self.curtain = None;
            tx.instant();
            return true;
        }
        if self.curtain.as_ref().is_some_and(|all| !all.is_aimed) {
            // Going back, the screen of the door is laid out from the first image on.
            self.find_door(tx);
        }
        tx.wake_after(Duration::ZERO);
        false
    }
}

#[cfg(test)]
mod tests;
