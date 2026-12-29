//! The logo on a screen: what it says there, from one image to the next. An image goes straight to
//! its texture, so that nothing builds the view again, and nothing wakes once it stands still.

use cartouche_sync::Doing;
use rune::{El, ImageFilter, Pixels, Tx, el};

use super::{
    Art, Body, CELL, Contacts, Drawing, Eyes, LEFT, Label, Pose, Recipe, WIDE, art, paint,
};
use crate::brush::{Brush, Grid};
use crate::home::{Screen, State};
use crate::library::{Game, Place};
use crate::play::{Asked, Mode, Play};
use crate::theme::motion;
use crate::update::Step;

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
    /// A game starts: how much of that is done.
    Starting,
    /// A new version of the app comes.
    Building,
    /// The game goes back to another moment.
    Rewinding,
    /// This moment of the game was just kept.
    Kept,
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
            Says::Coming | Says::Building | Says::Sending | Says::Receiving
        ) || self.is_only_late()
    }

    /// Nothing of it is there before it lasts.
    pub(super) fn is_only_late(self) -> bool {
        matches!(self.says, Says::Looking | Says::Starting | Says::Rewinding)
    }

    pub(super) fn recipe(self) -> Recipe {
        let held = match self.part {
            Some(_) => Contacts::Held,
            None => Contacts::Full,
        };
        let label = match self.says {
            Says::Rewinding => Label::Rewinding,
            Says::Kept => Label::Taken,
            _ => Label::Eyes,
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
            Says::Starting => (Body::Sinking, Eyes::Open, Contacts::Full),
            Says::Building => (Body::Building, Eyes::Open, Contacts::Full),
            Says::Rewinding | Says::Kept => (Body::InPlace, Eyes::Open, Contacts::Full),
        };
        Recipe {
            body,
            eyes,
            contacts,
            label,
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
    pub(super) drawing: Drawing,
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
    /// What is only said once it lasts, if that is what there is.
    asked: Option<Says>,
    blown: Option<f64>,
    /// Those of its label.
    pub(super) pictures: Option<[Art; 2]>,
    /// They are not the ones that are drawn.
    is_other: bool,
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
            asked: None,
            blown: None,
            pictures: None,
            is_other: false,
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

    /// What its label shows, when it shows pictures: the one of now, then the one it goes to.
    /// The same until it is about something else.
    pub(crate) fn carries(&mut self, pictures: [&Pixels; 2]) {
        if self.pictures.is_some() {
            return;
        }
        let [now, then] = pictures.map(|pixels| {
            pixels.with_rgba(|width, height, rgba| {
                art(rgba, (width as usize, height as usize), self.drawing)
            })
        });
        self.pictures = now.zip(then).map(Into::into);
        self.is_other = true;
    }

    /// What it does to say this.
    fn recipe_of(&self, news: News) -> Recipe {
        let recipe = news.recipe();
        if recipe.label == Label::Rewinding && self.pictures.is_none() {
            // What comes back has no picture.
            return News::of(Says::Receiving).recipe();
        }
        recipe
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.pose.is_some()
    }

    #[cfg(test)]
    pub(crate) fn pose(&self) -> Option<Pose> {
        self.pose
    }

    /// Something is tried again: its contacts are blown on.
    pub(crate) fn blow(&mut self, now: f64) {
        self.blown = Some(now);
    }

    /// Follows what there is to say. Returns when to look again: `None` once it stands still.
    pub(crate) fn follow(&mut self, news: News, now: f64, goes: Goes) -> Option<f64> {
        // Times that are added up fall a hair short.
        let now = now + 1e-6;
        if news.is_only_late() && self.asked.replace(news.says) != Some(news.says) {
            self.forget();
            self.asked = Some(news.says);
        }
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
        } else if news.is_only_late() || is_new && news.says == Says::Building {
            return early;
        }
        if goes != Goes::Freely {
            self.blown = None;
        }
        let breath = self.blown.map(|since| since + BREATH * motion::STEP);
        let breath = breath.filter(|until| now < *until);
        let mut recipe = self.recipe_of(self.said);
        if breath.is_some() {
            (recipe.body, recipe.eyes) = (Body::Blown, Eyes::Open);
        } else {
            self.blown = None;
        }
        let part = self.said.part.unwrap_or(1.0);
        if goes == Goes::Never || is_new {
            self.recipe = recipe;
            // It starts from what it says, when it cannot do it now.
            self.shows(if goes == Goes::Freely {
                recipe.pose(0, part)
            } else {
                recipe.still(part)
            });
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
        let parts = |pose: &Pose| (pose.contacts, pose.y, pose.build);
        if now >= self.last + motion::STEP && parts(&pose) != parts(&recipe.pose(0, part)) {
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
        if self.pose.replace(pose) != Some(pose) || std::mem::take(&mut self.is_other) {
            let side = self.drawing.side() as u32;
            let image = paint(&pose, self.drawing, self.pictures.as_ref());
            self.image.set(side, side, image);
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
    let gap = GAP as f32 * brush.grid.dot;
    let (logo, wide) = in_line(brush, logo);
    (needs + wide + gap <= room).then(|| logo.mr(gap))
}

/// It as large as an icon is beside words, and how wide that is.
pub(crate) fn in_line(brush: &Brush, logo: &Logo) -> (El, f32) {
    let dot = brush.grid.dot;
    let wide = WIDE as f32 * dot;
    // Its middle is the one of the capitals.
    let at = (-(LEFT as f32) * dot, (8.0 - CELL as f32 / 2.0) * dot);
    let line = el().size(wide, 16.0 * dot).inert();
    (line.child(logo.drawn(at, dot)), wide)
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

    /// A game starts over the home, and nothing is asked of the player.
    fn is_starting(&self) -> bool {
        let is_waiting = (self.passage.as_ref()).is_some_and(|it| it.is_waiting());
        let is_it =
            |play: &Play| !play.has_started() && play.failure().is_none() && !play.is_asking();
        is_waiting && matches!(&self.screen, Screen::Play(play) if is_it(play))
    }

    /// What there is to say of the version that comes, at the top of the home. `None`: it is only
    /// on offer, or came too fast to be shown.
    fn news_of_update(&self) -> Option<News> {
        let is_shown = self.update_logo.is_shown();
        match self.updates.as_ref()?.step() {
            Step::Downloading(_, percent) => Some(News {
                says: Says::Building,
                part: Some(f32::from(percent) / 100.0),
            }),
            Step::Failed(_) => Some(News::of(Says::Failed)),
            Step::Installing(_) | Step::Ready(_) if is_shown => Some(News::of(Says::Nothing)),
            _ => None,
        }
    }

    /// Called at each image, once all else moved: one logo at most does, and only when nothing else
    /// does. Returns whether the view changed: where one takes the place of an icon.
    pub(crate) fn poll_logos(&mut self, now: f64, tx: &mut Tx) -> bool {
        if self.opening.is_some() {
            // It is on its way there.
            return false;
        }
        let is_passing = self.passage.as_ref().is_some_and(|it| !it.is_waiting());
        let mut goes = if self.is_still.get() {
            Goes::Never
        } else if self.curtain.is_some() || is_passing || self.is_covered() || self.is_hidden {
            Goes::Later
        } else {
            Goes::Freely
        };
        let was_shown = self.update_logo.is_shown();
        let mut of_update = None;
        match self.news_of_update() {
            Some(news) if matches!(self.screen, Screen::Home) => {
                of_update = self.update_logo.follow(news, now, goes);
                // It moves alone.
                let moves = of_update.is_some() || news.says == Says::Building;
                if moves && goes == Goes::Freely {
                    goes = Goes::Later;
                }
            }
            Some(_) => {}
            None => self.update_logo.forget(),
        }
        let rewinds = News::of(Says::Rewinding);
        let mut pictures = None;
        let large = match &self.screen {
            _ if let Some(saves) = self.saves.as_ref().filter(|saves| saves.is_moving()) => {
                // Over the list, which is over all the rest.
                if goes == Goes::Later && !self.is_hidden && self.curtain.is_none() {
                    goes = Goes::Freely;
                }
                match (saves.rewinds(), &self.screen) {
                    (Some(both), _) => {
                        pictures = both;
                        Some(rewinds)
                    }
                    // To where the player is: it only starts.
                    (None, Screen::Play(play)) => Some(News {
                        says: Says::Starting,
                        part: Some(play.started_part()),
                    }),
                    (None, _) => None,
                }
            }
            Screen::Play(play) if play.asked() == Some(Asked::GoBack) => {
                pictures = play.offered_picture().map(|then| [then.clone(), then]);
                Some(rewinds)
            }
            Screen::Home if self.unreadable().is_some() => Some(News::of(Says::Failed)),
            Screen::Home if self.shown().is_none() && self.library.is_some() => {
                Some(News::of(Says::Welcome))
            }
            Screen::Play(play) if matches!(play.mode, Mode::Looking) => {
                Some(News::of(Says::Looking))
            }
            Screen::Play(play) if self.is_starting() => Some(News {
                says: Says::Starting,
                part: Some(play.started_part()),
            }),
            _ => None,
        };
        let front = match &self.screen {
            Screen::Home if large.is_none() => self.shown().cloned(),
            _ => None,
        };
        let mut next = None;
        match large {
            Some(news) => {
                if let Some([now, then]) = &pictures {
                    self.large_logo.carries([now, then]);
                }
                next = self.large_logo.follow(news, now, goes);
            }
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
        let mut of_kept = None;
        let mut is_changed = self.update_logo.is_shown() != was_shown;
        if let Screen::Play(play) = &mut self.screen
            && let Some(picture) = play.kept_picture()
        {
            let was_shown = play.kept_logo.is_shown();
            play.kept_logo.carries([&picture, &picture]);
            of_kept = play.kept_logo.follow(News::of(Says::Kept), now, goes);
            is_changed |= !was_shown;
        }
        for next in [next, of_update, of_kept].into_iter().flatten() {
            tx.wake_at(next);
        }
        is_changed
    }
}
