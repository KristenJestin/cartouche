//! The logo on a screen: what it says there, from one image to the next. An image goes straight to
//! its texture, so that nothing builds the view again, and nothing wakes once it stands still.

use cartouche_sync::Doing;
use rune::{El, ImageFilter, Pixels, Tx, el};

use super::{Body, CELL, Contacts, Drawing, Eyes, LEFT, Pose, Recipe, WIDE, paint};
use crate::brush::{Brush, Grid};
use crate::home::{Screen, State};
use crate::library::{Game, Place};
use crate::play::Mode;
use crate::theme::motion;

/// How long its contacts are blown on, in images.
const BREATH: f64 = 8.0;

/// What there is to say. Those after `Failed` last, and are only said when they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Says {
    Nothing,
    /// A part of it is here, and nothing comes.
    Partly,
    /// It looks at the button that adds the first game.
    Welcome,
    /// The server is.
    Away,
    Failed,
    Coming,
    /// Saves, to the server or from it.
    Sending,
    Receiving,
    Looking,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct News {
    pub says: Says,
    /// How much is here of what is to come, from 0 to 1, if anything is to come.
    pub part: Option<f32>,
}

impl News {
    pub(crate) fn of(says: Says) -> News {
        News { says, part: None }
    }

    fn is_wait(self) -> bool {
        matches!(
            self.says,
            Says::Coming | Says::Sending | Says::Receiving | Says::Looking
        )
    }

    pub(super) fn recipe(self) -> Recipe {
        let held = match self.part {
            Some(_) => Contacts::Held,
            None => Contacts::Full,
        };
        let (body, eyes, contacts) = match self.says {
            Says::Nothing => (Body::InPlace, Eyes::Open, Contacts::Full),
            Says::Partly => (Body::InPlace, Eyes::Closed, held),
            Says::Welcome => (Body::InPlace, Eyes::Guiding, Contacts::Full),
            Says::Away => (Body::Out, Eyes::Closed, held),
            Says::Failed => (Body::Tilted, Eyes::Closed, held),
            Says::Coming => (Body::InPlace, Eyes::Open, Contacts::Filling),
            Says::Sending => (Body::InPlace, Eyes::Open, Contacts::Leaving),
            Says::Receiving => (Body::InPlace, Eyes::Open, Contacts::Arriving),
            Says::Looking => (Body::InPlace, Eyes::Searching, Contacts::Full),
        };
        Recipe {
            body,
            eyes,
            contacts,
        }
    }
}

/// Whether it may move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goes {
    Freely,
    /// Something else moves, or nobody sees it: it stays as it is.
    Later,
    /// The system asks for less motion: it goes from one still pose to the other.
    Never,
}

pub(crate) struct Logo {
    drawing: Drawing,
    image: Pixels,
    /// `None`: it is not shown.
    pose: Option<Pose>,
    said: News,
    recipe: Recipe,
    /// When `recipe` began.
    since: f64,
    last: f64,
    next: Option<f64>,
    /// Since when something is awaited.
    waits: Option<f64>,
    blown: Option<f64>,
}

impl Logo {
    pub(crate) fn new(drawing: Drawing) -> Logo {
        let said = News::of(Says::Nothing);
        Logo {
            drawing,
            image: Pixels::new(),
            pose: None,
            said,
            recipe: said.recipe(),
            since: 0.0,
            last: 0.0,
            next: None,
            waits: None,
            blown: None,
        }
    }

    /// It is about something else from now on.
    pub(crate) fn forget(&mut self) {
        if self.pose.is_some() || self.waits.is_some() {
            let image = self.image.clone();
            image.set(0, 0, Vec::new());
            *self = Logo {
                image,
                ..Logo::new(self.drawing)
            };
        }
    }

    #[cfg(test)]
    pub(crate) fn pose(&self) -> Option<Pose> {
        self.pose
    }

    /// Something is tried again: its contacts are blown on.
    pub(super) fn blow(&mut self, now: f64) {
        self.blown = Some(now);
    }

    /// Follows what there is to say. Returns when to look again: `None` once it stands still.
    pub(crate) fn follow(&mut self, news: News, now: f64, goes: Goes) -> Option<f64> {
        // Times that are added up fall a hair short.
        let now = now + 1e-6;
        let is_new = self.pose.is_none();
        if !news.is_wait() {
            self.waits = None;
        } else if self.waits.is_none() {
            // A game that already comes when it is first seen has nothing else to say.
            let is_known = is_new && news.says == Says::Coming;
            self.waits = Some(if is_known {
                now - motion::PATIENCE
            } else {
                now
            });
        }
        let early = self.waits.map(|since| since + motion::PATIENCE);
        let early = early.filter(|until| now < *until);
        if early.is_none() {
            self.said = news;
        } else if news.says == Says::Looking {
            // Nothing of it is there before.
            return early;
        }
        if goes != Goes::Freely {
            self.blown = None;
        }
        let breath = self.blown.map(|since| since + BREATH * motion::STEP);
        let breath = breath.filter(|until| now < *until);
        let mut recipe = self.said.recipe();
        if breath.is_some() {
            (recipe.body, recipe.eyes) = (Body::Blown, Eyes::Open);
        } else {
            self.blown = None;
        }
        let part = self.said.part.unwrap_or(1.0);
        if goes == Goes::Never || is_new {
            self.recipe = recipe;
            // It starts from what it says, when it cannot do it now.
            let image = if goes == Goes::Freely {
                0
            } else {
                recipe.still()
            };
            self.shows(recipe.pose(image, part));
            (self.since, self.last) = (now, now);
            self.next = Some(now + motion::STEP);
        }
        match goes {
            Goes::Never => return early,
            Goes::Later => {
                // What it does starts again after.
                (self.since, self.next) = (now, Some(now));
                return early;
            }
            Goes::Freely => {}
        }
        if recipe != self.recipe {
            self.recipe = recipe;
            self.since = now.max(self.last + motion::STEP);
            self.next = Some(self.since);
        }
        let image = |now: f64| ((now - self.since) / motion::STEP).max(0.0) as u32;
        let mut pose = self.pose?;
        if now >= self.last + motion::STEP && pose.contacts != recipe.pose(0, part).contacts {
            // More came.
            self.next = Some(now);
        }
        if self.next.is_some_and(|next| now >= next) {
            let image = image(now);
            let wanted = recipe.pose(image, part);
            pose = pose.towards(wanted);
            let next = if pose == wanted {
                recipe.next_change(image, part)
            } else {
                Some(image + 1)
            };
            // What came was drawn between two images: the next one still waits its turn.
            let next = next.map(|image| {
                (self.since + f64::from(image) * motion::STEP).max(now + motion::STEP)
            });
            (self.next, self.last) = (next, now);
            self.shows(pose);
        }
        [self.next, early, breath]
            .into_iter()
            .flatten()
            .reduce(f64::min)
    }

    fn shows(&mut self, pose: Pose) {
        if self.pose.replace(pose) != Some(pose) {
            let side = self.drawing.side() as u32;
            self.image.set(side, side, paint(&pose, self.drawing));
        }
    }

    /// Its image, from a point of what holds it. `unit`: the points to a dot.
    fn drawn(&self, (x, y): (f32, f32), unit: f32) -> El {
        let side = self.drawing.side() as f32 * unit;
        el().key("logo")
            .absolute(x, y)
            .size(side, side)
            .pixels(&self.image)
            .image_filter(ImageFilter::Nearest)
            .inert()
            // The words beside it say the same.
            .a11y_hidden()
    }
}

/// Between it and the words, in squares.
const GAP: usize = 6;

/// What is before the line of the game that is shown large, when there is room: `needs` is as wide
/// as the words are, and they come first.
pub(crate) fn before_line(brush: &Brush, logo: &Logo, needs: f32, room: f32) -> Option<El> {
    let dot = brush.grid.dot;
    let wide = (WIDE + GAP) as f32 * dot;
    // Its middle is the one of the capitals.
    let at = (-(LEFT as f32) * dot, (8.0 - CELL as f32 / 2.0) * dot);
    (needs + wide <= room).then(|| {
        el().size(WIDE as f32 * dot, 16.0 * dot)
            .mr(GAP as f32 * dot)
            .inert()
            .child(logo.drawn(at, dot))
    })
}

/// The large one in the middle of a picture, about half as high, in whole squares.
pub(crate) fn over(logo: &Logo, grid: Grid, (width, height): (f32, f32)) -> El {
    let dots = logo.drawing.side() as f32;
    let least = width.min(height);
    let unit = if dots * grid.unit > least {
        grid.dot
    } else {
        grid.unit * (least * 0.55 / (dots * grid.unit)).floor().max(1.0)
    };
    let middle = |side: f32| grid.snap((side - dots * unit) / 2.0);
    logo.drawn((middle(width), middle(height)), unit)
}

impl Logo {
    /// At its place on a ground whose dots are `unit` points: `middle` is in these dots.
    pub(crate) fn on_ground(&self, (x, y): (f32, f32), unit: f32) -> El {
        let half = self.drawing.side() as f32 / 2.0;
        self.drawn(((x - half).round() * unit, (y - half).round() * unit), unit)
    }
}

/// The player asked for something again after it failed.
pub(crate) fn ask_again(s: &mut State, tx: &mut Tx) {
    let now = tx.clock();
    match &mut s.screen {
        Screen::Game(page) => page.logo.blow(now),
        _ => {
            s.front_logo.blow(now);
            s.large_logo.blow(now);
        }
    }
}

impl State {
    /// What there is to say of the game that is shown large.
    fn news_of(&self, game: &Game) -> News {
        let (part, is_coming, is_here) = match game.place {
            Place::OnDevice(_) => (None, false, true),
            Place::Elsewhere {
                done,
                total,
                downloading,
            } => {
                let part = done as f64 / total.max(1) as f64;
                let has_part = downloading || done > 0;
                (has_part.then_some(part as f32), downloading, false)
            }
        };
        let known = self.games.as_ref().zip(game.key);
        let known = known.map(|(games, key)| games.known_of(&key));
        let known = known.unwrap_or_default();
        let says = if is_coming {
            Says::Coming
        } else if known.is_away {
            Says::Away
        } else if known.has_failed && !is_here {
            Says::Failed
        } else {
            match known.doing {
                Doing::Sending(_) => Says::Sending,
                Doing::Receiving(_) => Says::Receiving,
                _ if part.is_some() => Says::Partly,
                _ => Says::Nothing,
            }
        };
        News { says, part }
    }

    /// Called at each image, once all else moved: one logo at most does, and only when nothing else
    /// does.
    pub(crate) fn poll_logos(&mut self, now: f64, tx: &mut Tx) {
        if self.opening.is_some() {
            // It is on its way there.
            return;
        }
        let is_passing = self.passage.as_ref().is_some_and(|it| !it.is_waiting());
        let goes = if self.is_still.get() {
            Goes::Never
        } else if self.curtain.is_some() || is_passing || self.is_covered() || self.is_hidden {
            Goes::Later
        } else {
            Goes::Freely
        };
        let large = match &self.screen {
            Screen::Home if self.unreadable().is_some() => Some(Says::Failed),
            Screen::Home if self.shown().is_none() && self.library.is_some() => Some(Says::Welcome),
            Screen::Play(play) if matches!(play.mode, Mode::Looking) => Some(Says::Looking),
            _ => None,
        };
        let front = match &self.screen {
            Screen::Home if large.is_none() => self.shown().cloned(),
            _ => None,
        };
        let mut next = None;
        match large {
            Some(says) => next = self.large_logo.follow(News::of(says), now, goes),
            // On its way out it is still seen.
            None if self.curtain.is_none() => self.large_logo.forget(),
            None => {}
        }
        if let Some(game) = front {
            let news = self.news_of(&game);
            if !(self.front_logo_of.as_ref()).is_some_and(|before| before.is(&game)) {
                self.front_logo.forget();
                self.front_logo_of = Some(game);
            }
            next = self.front_logo.follow(news, now, goes);
        }
        let news = match &self.screen {
            Screen::Game(page) => Some(self.news_of(&page.game)),
            _ => None,
        };
        if let (Some(news), Screen::Game(page)) = (news, &mut self.screen) {
            next = page.logo.follow(news, now, goes);
        }
        if let Some(next) = next {
            tx.wake_at(next);
        }
    }
}
