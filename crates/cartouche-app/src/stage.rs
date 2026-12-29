//! What every screen beside the home and the game is made of: a head with the way back, words on
//! one side, a picture on the other that ends in squares.

use cartouche_core::layout::Rect;
use rune::{Color, El, ImageFilter, Pixels, PixelsWrap, ScrollSpec, Tx, col, el, row, text};

use crate::brush::{Brush, Button, HIGH};
use crate::home::State;
use crate::layout::Shape;
use crate::logo::{self, Logo};
use crate::looks::{Room, Subject, Wanted};
use crate::pages::Window;
use crate::sprites::Mark;
use crate::strings;
use crate::theme::{colour, motion, size, type_};

/// Where the ground takes over from a picture.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum End {
    Left,
    Bottom,
}

#[derive(Clone, Copy)]
pub(crate) struct Stage<'a> {
    pub window: &'a Window,
    pub brush: Brush<'a>,
}

/// What a page of words and a picture shows.
pub(crate) struct Scene<'a> {
    pub key: &'static str,
    /// Above everything, or above the words.
    pub head: Option<El>,
    /// `None`: a phone held upright shows only the words, from the top.
    pub upright: Option<Subjects>,
    pub beside: Subjects,
    /// How high the words are: a picture above them leaves them that much.
    pub needs: f32,
    pub words: El,
    /// Over the middle of the picture.
    pub logo: Option<&'a Logo>,
}

/// What a picture is of.
#[derive(Clone)]
pub(crate) enum Subjects {
    /// A moment of a game.
    Moment(Pixels),
    Game(Subject),
}

impl<'a> Stage<'a> {
    pub fn is_upright(&self) -> bool {
        self.window.layout.shape == Shape::Portrait
    }

    /// From the edge of the window to the buttons and the words.
    pub fn side(&self) -> f32 {
        match self.window.layout.shape {
            Shape::Portrait => self.window.safe[3] + 16.0,
            _ => self.window.left().min(self.window.safe[3] + 36.0),
        }
    }

    /// The whole window, for what it holds.
    pub fn screen(&self, key: &'static str) -> El {
        let (width, height) = self.window.layout.window;
        el().key(key)
            .absolute(0.0, 0.0)
            .size(width, height)
            .fill(colour::rgb(self.brush.palette.ground))
            .transition(motion::fade())
            .child(self.brush.slate((width, height)))
    }

    /// Words of a page.
    pub fn line(&self, words: impl Into<String>, ink: Color) -> El {
        text(words.into())
            .w_full()
            .font(self.brush.words())
            .color(ink)
            .wrap()
    }

    /// The one title of a screen.
    pub fn title(&self, words: &str) -> El {
        text(words)
            .font(type_::title(self.window.layout.scale))
            .color(colour::words())
            .wrap()
    }

    pub const HEAD: f32 = 64.0;

    /// The way back, then the title of the screen, and what can be done at the right.
    pub fn head(
        &self,
        back: impl Fn(&mut State, &mut Tx) + 'static,
        title: Option<El>,
        right: Option<El>,
        width: f32,
    ) -> El {
        let back = Button::new("back", Mark::Back, strings::BACK, back).alone();
        let side = self.brush.grid.dots(size::TOUCH);
        row()
            .key("head")
            .w(width)
            .h(Self::HEAD)
            .gap(12.0)
            .items_center()
            .child(self.brush.button(back, (side, side), (0.0, 0.0)))
            .children(title.map(|title| title.grow(1.0).min_w(0.0)))
            .children(right)
    }

    /// Buttons, one under the other on a phone held upright, side by side elsewhere.
    pub fn buttons(&self, all: Vec<Button>, width: f32) -> El {
        let high = self.brush.grid.dots(HIGH);
        if self.is_upright() {
            let wide = self.brush.grid.dots(width);
            return col().gap(12.0).children(
                all.into_iter()
                    .map(|one| self.brush.button(one, (wide, high), (0.0, 0.0))),
            );
        }
        let wanted = |one: &Button| self.brush.wanted(&one.name).max(150.0);
        let whole = all.iter().map(|one| wanted(one) + 12.0).sum::<f32>() - 12.0;
        row()
            .max_w(width)
            .flex_wrap()
            .gap(12.0)
            .children(all.into_iter().map(|one| {
                // Narrower, they may still be on one line.
                let wide = if whole <= width {
                    wanted(&one)
                } else {
                    self.brush.needs(&one).min(width)
                };
                self.brush.button(one, (wide, high), (0.0, 0.0))
            }))
    }

    /// The picture of a moment over a whole place, its middle in the middle: each of its pixels is
    /// a whole number of the screen's.
    pub fn moment(&self, pixels: &Pixels, (width, height): (f32, f32)) -> El {
        let scale = self.window.layout.scale;
        let (wide, high) = pixels.size();
        let (wide, high) = (wide.max(1) as f32, high.max(1) as f32);
        // Of the two screens of a DS, the main one, which is on top.
        let main = if (wide, high) == (256.0, 384.0) {
            192.0
        } else {
            high
        };
        let times = (width * scale / wide).max(height * scale / main);
        let cell = (times - 0.01).ceil().max(1.0) / scale;
        let place = [
            self.brush.grid.snap((width - wide * cell) / 2.0),
            self.brush.grid.snap((height - main * cell) / 2.0),
            wide * cell,
            high * cell,
        ];
        el().key("picture")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .pixels_wrap(pixels, place, PixelsWrap::Extend)
            .image_filter(ImageFilter::Nearest)
            .transition(motion::fade())
    }

    /// What a game looks like, likewise. Nothing until it is drawn.
    fn game(&self, s: &State, subject: &Subject, size: (f32, f32)) -> Option<El> {
        let (frame, unit) = self.window.layout.part(size);
        let look = s.looks.as_ref()?.get(&Wanted {
            game: subject.clone(),
            room: Room::Frame(frame),
        })?;
        let whole = [frame.width, frame.height].map(|units| f32::from(units) * unit);
        Some(
            el().key("look")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_wrap(
                    look.image.pixels(),
                    [0.0, 0.0, whole[0], whole[1]],
                    PixelsWrap::Extend,
                )
                .image_filter(ImageFilter::Nearest)
                .transition(motion::fade()),
        )
    }

    /// A picture that goes away under the ground at some of its sides.
    pub fn picture(&self, s: &State, of: &Subjects, place: Rect, ends: &[End]) -> El {
        let size = (place.width, place.height);
        let shown = match of {
            Subjects::Moment(pixels) => Some(self.moment(pixels, size)),
            Subjects::Game(subject) => self.game(s, subject, size),
        };
        el().absolute(place.x, place.y)
            .size(place.width, place.height)
            .inert()
            .children(shown)
            .children(self.ends(size, 14, self.brush.palette.ground, ends))
    }

    /// `deep`: in squares.
    pub fn ends(
        &self,
        (width, height): (f32, f32),
        deep: usize,
        ground: crate::palette::Rgb,
        ends: &[End],
    ) -> Vec<El> {
        let deep = deep as f32 * self.brush.grid.unit;
        let one = |end: &End| match end {
            End::Left => {
                let place = Rect::new(0.0, 0.0, deep, height);
                self.brush.seam(place, true, (1.05, -0.05), ground)
            }
            End::Bottom => {
                let place = Rect::new(0.0, height - deep, width, deep);
                self.brush.seam(place, false, (-0.05, 1.05), ground)
            }
        };
        ends.iter().map(one).collect()
    }

    /// How wide the words of a scene are.
    pub fn words(&self) -> f32 {
        let (width, _) = self.window.layout.window;
        match self.window.layout.shape {
            Shape::Portrait => width - 2.0 * self.side(),
            Shape::Landscape => width * 0.58 - self.side(),
            Shape::Wide => (width * 0.45 - self.side()).min(520.0),
        }
    }

    /// The words, above the bottom of the window, and the picture over them or beside them.
    pub fn scene(&self, s: &State, scene: Scene) -> El {
        let (width, height) = self.window.layout.window;
        let (side, inside) = (self.side(), self.words());
        let above = match scene.head {
            Some(_) => self.window.safe[0] + 6.0 + Self::HEAD,
            None => 0.0,
        };
        let mut screen = self.screen(scene.key);
        let logo = |place: Rect| {
            let size = (place.width, place.height);
            (scene.logo).map(|logo| logo::over(logo, self.brush.grid, size))
        };
        let wide = if self.is_upright() {
            width
        } else {
            side + inside + 12.0
        };
        let under = self.window.under().max(self.window.bottom);
        let mut page = col()
            .w(wide)
            .min_h(height - above)
            .pl(side)
            .pt(8.0)
            .pb(under);
        if !self.is_upright() {
            let left = self.brush.grid.snap(wide);
            let place = Rect::new(left, 0.0, width - left, height);
            let picture = self.picture(s, &scene.beside, place, &[End::Left]);
            screen = screen.child(picture.children(logo(place)));
            page = page.justify_end();
        } else if let Some(of) = &scene.upright {
            let high = ((height - above) * 0.5).min(height - above - under - 22.0 - scene.needs);
            let high = self.brush.grid.whole(high.max(120.0));
            // It goes with the words, when they do not all fit.
            let place = Rect::new(0.0, 0.0, width, high);
            let picture = self.picture(s, of, place, &[End::Bottom]);
            let picture = picture.children(logo(place));
            page = page.pt(high + 14.0).justify_end().child(picture);
        }
        screen
            .child(
                col()
                    .key("page")
                    .absolute(0.0, above)
                    .size(wide, height - above)
                    .scroll(ScrollSpec::default())
                    .child(page.child(scene.words.w(inside))),
            )
            .children(
                scene
                    .head
                    .map(|head| head.absolute(side, above - Self::HEAD)),
            )
    }
}
