//! The colours of a game: a dark ground, a middle one and a light ink, all of the hue its cover
//! shows the most.

/// Red, green, blue.
pub type Rgb = [u8; 3];

/// The words over a ground, and the dimmer ones: the same for every game.
pub const TEXT: Rgb = [0xee, 0xf4, 0xfc];
pub const DIM: Rgb = [0xc3, 0xd3, 0xe8];
/// Something is not as it should be.
pub const WARNING: Rgb = [0xff, 0xd7, 0xa3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Behind everything outside a game, and the words over `ink`: the slate, for every game.
    pub ground: Rgb,
    /// Around the screens of a game that is played.
    pub around: Rgb,
    /// A second button.
    pub mid: Rgb,
    /// The main button.
    pub ink: Rgb,
    /// Degrees.
    hue: f32,
    /// How colourful the game is, from 0 to 1.
    strength: f32,
}

/// The colours of a big letter, for a game that has no image at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LetterColours {
    pub field: Rgb,
    /// The few dots over the field.
    pub dots: Rgb,
    pub edge: Rgb,
    pub light: Rgb,
    pub shade: Rgb,
    pub lip: Rgb,
}

/// A button that is a slab on a base.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlabColours {
    /// At its top edge, on its face, then on what it stands on.
    pub light: Rgb,
    pub face: Rgb,
    pub base: Rgb,
    pub ink: Rgb,
}

impl SlabColours {
    /// Of the buttons that are not the main one, whatever the game.
    pub fn neutral() -> SlabColours {
        SlabColours {
            light: oklch(0.66, 0.035, SLATE_HUE),
            face: oklch(0.4, 0.035, SLATE_HUE),
            base: oklch(0.27, 0.03, SLATE_HUE),
            ink: [255; 3],
        }
    }
}

/// The ground outside a game, from its darkest: nearly black, neutral, the same for every game.
pub fn slate() -> [Rgb; 4] {
    [
        (0.13, 0.012),
        (0.158, 0.014),
        (0.186, 0.016),
        (0.214, 0.018),
    ]
    .map(|(lightness, chroma)| oklch(lightness, chroma, SLATE_HUE))
}

/// Of `b` in `a`, from 0 to 1.
pub(crate) fn mix(a: Rgb, b: Rgb, part: f32) -> Rgb {
    let one = |i: usize| f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * part;
    [0, 1, 2].map(|i| one(i).round() as u8)
}

/// A button of the console, drawn in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyColours {
    pub face: Rgb,
    /// The line of light at its top, then what is seen of its side.
    pub edge: Rgb,
    pub lip: Rgb,
    pub ink: Rgb,
}

/// The buttons over the ground of a game, from the one that is seen first to the one that is not
/// looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Keys {
    pub light: KeyColours,
    pub mid: KeyColours,
    pub low: KeyColours,
    pub dim: KeyColours,
    /// The face of one that is held, and the dots around it.
    pub held: Rgb,
}

/// WCAG's: 4.5 for words, 3 for a drawing.
const WORDS: f32 = 4.5;
/// Hues told apart in a cover, of 15 degrees each.
const HUES: usize = 24;
/// Of a cover without any colour, and of the app when it speaks for itself.
const HOUSE_HUE: f32 = 262.0;
const SLATE_HUE: f32 = 270.0;
/// Of the games that have no image: far enough from one another to be told apart.
const FALLBACKS: [f32; 8] = [180.0, 285.0, 25.0, 145.0, 330.0, 235.0, 60.0, 262.0];

impl Palette {
    /// The colours of `pixels`: the hue that covers the most, a vivid pixel counting for more.
    pub fn of(pixels: &[Rgb]) -> Palette {
        let mut weights = [0.0f32; HUES];
        // Of each hue: the sum of its vectors, then of its chroma.
        let mut sums = [[0.0f32; 3]; HUES];
        for pixel in pixels {
            let [lightness, a, b] = oklab(*pixel);
            let chroma = a.hypot(b);
            // Greys have no hue, nor what is nearly black.
            if chroma < 0.03 || lightness < 0.12 {
                continue;
            }
            let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
            let at = (hue / 360.0 * HUES as f32) as usize % HUES;
            weights[at] += chroma;
            sums[at][0] += a * chroma;
            sums[at][1] += b * chroma;
            sums[at][2] += chroma * chroma;
        }
        // With its neighbours: a hue may sit on the border of two.
        let around = |at: usize| [(at + HUES - 1) % HUES, at, (at + 1) % HUES];
        let weight = |at: usize| around(at).iter().map(|i| weights[*i]).sum::<f32>();
        let best = (0..HUES)
            .max_by(|a, b| weight(*a).total_cmp(&weight(*b)))
            .unwrap_or_default();
        let total = weight(best);
        // A cover that is grey but for a spot is grey.
        if total < pixels.len() as f32 * 0.002 {
            return Palette::new(HOUSE_HUE, 0.1);
        }
        let sum = |part: usize| around(best).iter().map(|i| sums[*i][part]).sum::<f32>();
        let hue = sum(1).atan2(sum(0)).to_degrees().rem_euclid(360.0);
        Palette::new(hue, (sum(2) / total / 0.2).min(1.0))
    }

    /// For a game that has no image: always the same ones for the same name.
    pub fn named(name: &str) -> Palette {
        let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        // The low bits of such a hash alone are poor.
        Palette::new(
            FALLBACKS[(hash ^ (hash >> 32)) as usize % FALLBACKS.len()],
            0.5,
        )
    }

    /// Of the app itself, when no game gives its own.
    pub fn house() -> Palette {
        Palette::new(HOUSE_HUE, 0.35)
    }

    fn new(hue: f32, strength: f32) -> Palette {
        let around = until(0.21, -0.01, 0.03 + 0.045 * strength, hue, |around| {
            contrast(around, DIM) >= 7.0
        });
        let [_, ground, ..] = slate();
        Palette {
            ground,
            around,
            mid: until(0.4, -0.01, 0.07 + 0.12 * strength, hue, |mid| {
                contrast(mid, TEXT) >= WORDS
            }),
            ink: until(0.92, 0.01, 0.02 + 0.03 * strength, hue, |ink| {
                contrast(ink, ground).min(contrast(ink, around)) >= 7.0
            }),
            hue,
            strength,
        }
    }

    pub fn keys(&self) -> Keys {
        let k = 0.4 + 0.6 * self.strength;
        let colour = |lightness, chroma: f32| oklch(lightness, chroma * k, self.hue);
        let key = |face: Rgb, edge, lip| KeyColours {
            face,
            edge: colour(edge, 0.11),
            lip: colour(lip, 0.07),
            ink: TEXT,
        };
        let read = |from, chroma: f32| {
            until(from, -0.01, chroma * k, self.hue, |face| {
                contrast(face, TEXT) >= WORDS
            })
        };
        Keys {
            light: KeyColours {
                face: self.ink,
                edge: [255; 3],
                lip: colour(0.67, 0.07),
                ink: self.ground,
            },
            // Its one letter is large.
            mid: key(
                until(0.6, -0.01, 0.12 * k, self.hue, |face| {
                    contrast(face, TEXT) >= 3.3
                }),
                0.77,
                0.41,
            ),
            low: key(read(0.44, 0.115), 0.61, 0.28),
            dim: key(read(0.31, 0.085), 0.51, 0.16),
            held: colour(0.83, 0.08),
        }
    }

    /// The main button.
    pub fn slab(&self) -> SlabColours {
        let KeyColours {
            face,
            edge,
            lip,
            ink,
        } = self.keys().light;
        SlabColours {
            light: edge,
            face,
            base: lip,
            ink,
        }
    }

    pub fn letter(&self) -> LetterColours {
        let colour = |lightness, chroma| oklch(lightness, chroma, self.hue);
        let k = 0.6 + 0.4 * self.strength;
        LetterColours {
            field: colour(0.47, 0.11 * k),
            dots: colour(0.41, 0.09 * k),
            edge: colour(0.98, 0.02),
            light: colour(0.89, 0.1 * k),
            shade: colour(0.76, 0.14 * k),
            lip: colour(0.34, 0.07 * k),
        }
    }
}

/// The first colour that suits, from `lightness` on by `step`.
fn until(mut lightness: f32, step: f32, chroma: f32, hue: f32, suits: impl Fn(Rgb) -> bool) -> Rgb {
    loop {
        let colour = oklch(lightness, chroma, hue);
        lightness += step;
        if suits(colour) || !(0.0..=1.0).contains(&lightness) {
            return colour;
        }
    }
}

/// How well one is read over the other, from 1 to 21, as WCAG counts it.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let luminance = |colour: Rgb| {
        let [r, g, b] = colour.map(linear);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Björn Ottosson's Oklab: a lightness and two axes of colour, even to the eye.
fn oklab(colour: Rgb) -> [f32; 3] {
    let [r, g, b] = colour.map(linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The colour, with less chroma when the screen has none that vivid.
fn oklch(lightness: f32, chroma: f32, hue: f32) -> Rgb {
    let (sin, cos) = hue.to_radians().sin_cos();
    let mut chroma = chroma;
    loop {
        let (a, b) = (chroma * cos, chroma * sin);
        let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        let rgb = [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ];
        if chroma <= 0.0 || rgb.iter().all(|c| (-0.0005..=1.0005).contains(c)) {
            return rgb.map(|c| {
                let c = c.clamp(0.0, 1.0);
                let c = if c <= 0.003_130_8 {
                    c * 12.92
                } else {
                    1.055 * c.powf(1.0 / 2.4) - 0.055
                };
                (c * 255.0).round() as u8
            });
        }
        chroma -= 0.004;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(palette: &Palette, of: &str) {
        let Palette {
            ground,
            around,
            mid,
            ink,
            ..
        } = *palette;
        for (name, a, b, least) in [
            ("the title", ground, TEXT, 7.0),
            ("the line under it", ground, DIM, 7.0),
            ("the title in a game", around, TEXT, 7.0),
            ("the line under it in a game", around, DIM, 7.0),
            ("the main button", ink, ground, 7.0),
            ("a second button", mid, TEXT, WORDS),
            ("the main button on the ground", ink, mid, 3.0),
        ] {
            let read = contrast(a, b);
            assert!(read >= least, "{name} of {of}: {read}");
        }
        let keys = palette.keys();
        for (name, key, least) in [
            ("A", keys.light, 7.0),
            ("B", keys.mid, 3.0),
            ("L", keys.low, WORDS),
            ("the menu", keys.dim, WORDS),
        ] {
            let read = contrast(key.face, key.ink);
            assert!(read >= least, "{name} of {of}: {read}");
            // It stands out by its light, and by its side.
            assert!(contrast(key.edge, key.lip) >= 2.0, "{name} of {of}");
        }
        let read = contrast(keys.held, around);
        assert!(read >= WORDS, "a held button of {of}: {read}");
        let letter = palette.letter();
        for part in [letter.light, letter.shade, letter.edge] {
            assert!(contrast(part, letter.field) >= 2.0, "the letter of {of}");
        }
    }

    #[test]
    fn whatever_the_cover_its_words_are_read() {
        for red in (0..=255).step_by(51) {
            for green in (0..=255).step_by(51) {
                for blue in (0..=255).step_by(51) {
                    let colour = [red, green, blue].map(|c: i32| c as u8);
                    check(&Palette::of(&[colour; 16]), &format!("{colour:?}"));
                }
            }
        }
        check(&Palette::of(&[]), "nothing");
        check(&Palette::house(), "the app");
    }

    #[test]
    fn the_slate_takes_no_colour_from_a_game_and_its_words_are_read() {
        let games = ["Moss Harbour", "Paper Comet"].map(Palette::named);
        for palette in games.iter().chain([&Palette::house()]) {
            assert_eq!(palette.ground, slate()[1]);
        }
        for ground in slate() {
            assert!(contrast(ground, DIM) >= 7.0, "{ground:?}");
            // Nearly black, and neutral.
            assert!(ground.iter().max() < Some(&40), "{ground:?}");
            let range = ground.iter().max().unwrap() - ground.iter().min().unwrap();
            assert!(range <= 12, "{ground:?}");
        }
    }

    #[test]
    fn a_cover_gives_the_hue_it_shows_the_most() {
        // Mostly grey, some blue, a little red.
        let mut cover = vec![[128, 128, 128]; 60];
        cover.extend([[40, 80, 200]; 30]);
        cover.extend([[220, 40, 30]; 10]);
        let [r, g, b] = Palette::of(&cover).mid;
        assert!(b > r && b > g, "{r} {g} {b}");
        cover.extend([[220, 40, 30]; 60]);
        let [r, g, b] = Palette::of(&cover).mid;
        assert!(r > g && r > b, "{r} {g} {b}");
    }

    #[test]
    fn a_game_without_an_image_has_its_own_colours_and_keeps_them() {
        let names = ["Moss Harbour", "Paper Comet", "Night Ferry", "Tin Garden"];
        for name in names {
            check(&Palette::named(name), name);
            assert_eq!(Palette::named(name), Palette::named(name));
        }
        assert!(
            names
                .iter()
                .any(|name| Palette::named(name) != Palette::named(names[0])),
            "not all the same"
        );
    }
}
