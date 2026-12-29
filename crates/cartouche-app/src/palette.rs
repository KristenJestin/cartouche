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
    /// Its main button and its card.
    pub card: CardColours,
}

/// The colours of a card and of its buttons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardColours {
    /// Continue, on every screen: the main colour of the game.
    pub main: SlabColours,
    /// The button beside it.
    pub second: SlabColours,
    /// What a card is made of, from its darkest, and what is under it.
    pub tones: [Rgb; 5],
    pub deep: Rgb,
    /// Its edge: the light at its top, the line around it, the base it stands on.
    pub light: Rgb,
    pub line: Rgb,
    pub base: Rgb,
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

    /// Of the one that is chosen among a few: light, its words dark.
    pub fn chosen() -> SlabColours {
        SlabColours {
            light: [255; 3],
            face: oklch(0.92, 0.012, SLATE_HUE),
            base: oklch(0.72, 0.03, SLATE_HUE),
            ink: oklch(0.2, 0.03, SLATE_HUE),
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
        let card = CardColours::of(pixels);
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
            return Palette::new(HOUSE_HUE, 0.1, card);
        }
        let sum = |part: usize| around(best).iter().map(|i| sums[*i][part]).sum::<f32>();
        let hue = sum(1).atan2(sum(0)).to_degrees().rem_euclid(360.0);
        Palette::new(hue, (sum(2) / total / 0.2).min(1.0), card)
    }

    /// With the button and the card of a game whose logo is made of `pixels`.
    pub fn with_logo(self, pixels: &[Rgb]) -> Palette {
        Palette {
            card: CardColours::of(pixels),
            ..self
        }
    }

    /// For a game that has no image: always the same ones for the same name.
    pub fn named(name: &str) -> Palette {
        let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        // The low bits of such a hash alone are poor.
        let hue = FALLBACKS[(hash ^ (hash >> 32)) as usize % FALLBACKS.len()];
        let card = CardColours::new([0.76, 0.14, hue], (0.09, hue));
        Palette::new(hue, 0.5, card)
    }

    /// Of the app itself, when no game gives its own.
    pub fn house() -> Palette {
        let card = CardColours::new([0.76, 0.14, HOUSE_HUE], (0.05, HOUSE_HUE));
        let palette = Palette::new(HOUSE_HUE, 0.35, card);
        let KeyColours {
            face,
            edge,
            lip,
            ink,
        } = palette.keys().light;
        let main = SlabColours {
            light: edge,
            face,
            base: lip,
            ink,
        };
        Palette {
            card: CardColours { main, ..card },
            ..palette
        }
    }

    fn new(hue: f32, strength: f32, card: CardColours) -> Palette {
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
            card,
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

/// Hues told apart when the main colour of a game is looked for, of 10 degrees each.
const FINE_HUES: usize = 36;
/// How many degrees there are from one to the other.
fn apart(one: f32, other: f32) -> f32 {
    ((one - other + 180.0).rem_euclid(360.0) - 180.0).abs()
}

/// A colour that a picture has much of: its lightness, its chroma, its hue, and how much.
#[derive(Clone, Copy)]
struct Found {
    colour: [f32; 3],
    weight: f32,
}

impl CardColours {
    /// The one rule that finds the colours of a game, in its logo, or in its cover without one. Each
    /// pixel speaks for its hue, a vivid and light one louder; greys, blacks and whites say nothing.
    /// The hue the most is heard of is the main button. The card takes the second one, when there is
    /// one that counts.
    pub fn of(pixels: &[Rgb]) -> CardColours {
        let mut heard = [0.0f32; FINE_HUES];
        let mut vivid = Vec::new();
        let (mut whole, mut lit) = (0.0, 0.0f32);
        for pixel in pixels {
            let [lightness, a, b] = oklab(*pixel);
            whole += lightness;
            let chroma = a.hypot(b);
            // A game in the dark has the colour of what is lit in it.
            lit += f32::from(lightness >= 0.13);
            if chroma < 0.035 || !(0.13..=0.975).contains(&lightness) {
                continue;
            }
            let hue = b.atan2(a).to_degrees().rem_euclid(360.0);
            let weight = chroma * (lightness / 0.5).clamp(0.35, 1.0);
            heard[(hue / 10.0) as usize % FINE_HUES] += weight;
            vivid.push(([lightness, chroma, hue], weight));
        }
        let count = pixels.len().max(1) as f32;
        if heard.iter().sum::<f32>() / lit.max(1.0) < 0.006 {
            // Silver, on the slate: no lighter than what a white game gives.
            let light = (whole / count).clamp(0.8, 0.88);
            return CardColours::new([light, 0.012, HOUSE_HUE], (0.022, HOUSE_HUE));
        }
        // A hue may sit on the border of two.
        let around = |at: usize| {
            let (before, after) = ((at + FINE_HUES - 1) % FINE_HUES, (at + 1) % FINE_HUES);
            heard[before] * 0.6 + heard[at] + heard[after] * 0.6
        };
        let most = |is_wanted: &dyn Fn(f32) -> bool| -> Option<Found> {
            let middle = |at: usize| at as f32 * 10.0 + 5.0;
            let best = (0..FINE_HUES)
                .filter(|at| is_wanted(middle(*at)))
                .max_by(|one, other| around(*one).total_cmp(&around(*other)))?;
            let (mut weight, mut sums) = (0.0, [0.0f32; 4]);
            let near = vivid
                .iter()
                .filter(|(colour, _)| apart(colour[2], middle(best)) <= 20.0);
            for ([lightness, chroma, hue], heard) in near {
                // The vivid and light ones are what the eye keeps.
                let part = heard * chroma * lightness * lightness;
                let (sin, cos) = hue.to_radians().sin_cos();
                weight += part;
                for (sum, value) in sums.iter_mut().zip([*lightness, *chroma, cos, sin]) {
                    *sum += value * part;
                }
            }
            let [lightness, chroma, cos, sin] = sums;
            let hue = sin.atan2(cos).to_degrees().rem_euclid(360.0);
            (weight > 0.0).then(|| Found {
                colour: [lightness / weight, chroma / weight, hue],
                weight: around(best),
            })
        };
        let Some(first) = most(&|_| true) else {
            return CardColours::new([0.8, 0.012, HOUSE_HUE], (0.022, HOUSE_HUE));
        };
        let hue = first.colour[2];
        // Yellow and orange turn to mud once they are dark.
        let is_mud = |hue: f32| (50.0..125.0).contains(&hue);
        let second = most(&|other| apart(other, hue) >= 60.0)
            .filter(|second| second.weight >= first.weight * 0.3 && !is_mud(second.colour[2]));
        let [_, chroma, floor] = second.unwrap_or(first).colour;
        let [lightness, main, _] = first.colour;
        CardColours::new([lightness, main * 1.08, hue], (chroma, floor))
    }

    /// `main`: the lightness, the chroma and the hue that were found, `ground` the chroma and the
    /// hue of the card. Both are brought to where words are read.
    fn new([lightness, chroma, hue]: [f32; 3], ground: (f32, f32)) -> CardColours {
        let chroma = chroma.min(0.2);
        let ink = oklch(0.19, chroma.min(0.06), hue);
        let mut lightness = lightness.clamp(0.62, 0.88);
        while contrast(oklch(lightness, chroma, hue), ink) < 6.0 && lightness < 0.92 {
            lightness += 0.01;
        }
        let vivid = ground.0.clamp(0.02, 0.17);
        let tone = |lightness: f32, chroma: f32| oklch(lightness, vivid.min(chroma), ground.1);
        CardColours {
            main: SlabColours {
                light: oklch((lightness + 0.1).min(0.97), chroma * 0.55, hue),
                face: oklch(lightness, chroma, hue),
                base: oklch(lightness - 0.24, chroma * 0.95, hue),
                ink,
            },
            second: SlabColours {
                light: tone(0.76, 0.12),
                face: until(0.55, -0.01, vivid.min(0.14), ground.1, |face| {
                    contrast(face, [255; 3]) >= 5.0
                }),
                base: tone(0.33, 0.1),
                ink: [255; 3],
            },
            tones: [
                tone(0.29, 0.09),
                tone(0.35, 0.11),
                tone(0.42, 0.13),
                tone(0.49, 0.14),
                tone(0.56, 0.15),
            ],
            deep: tone(0.17, 0.055),
            light: tone(0.86, 0.08),
            line: tone(0.7, 0.13),
            base: tone(0.24, 0.08),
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

/// From 0 to 1, even to the eye.
pub(crate) fn lightness(colour: Rgb) -> f32 {
    oklab(colour)[0]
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
        let card = palette.card;
        for (name, slab) in [("the main button", card.main), ("Saves", card.second)] {
            let read = contrast(slab.face, slab.ink);
            assert!(read >= WORDS, "{name} of {of}: {read}");
        }
        // The words are over the three darkest, and at the foot of a small card.
        for ground in [card.tones[0], card.tones[1], card.tones[2], card.base] {
            let read = contrast(ground, TEXT);
            assert!(read >= WORDS, "the words on the card of {of}: {read}");
        }
        // Whatever the game its card stands out.
        for ground in slate() {
            assert!(contrast(card.line, ground) >= 4.5, "the edge of {of}");
            assert!(contrast(card.light, ground) >= 7.0, "the light of {of}");
        }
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

    /// So many pixels of each colour.
    fn picture(parts: &[(usize, Rgb)]) -> Vec<Rgb> {
        let parts = parts.iter();
        parts
            .flat_map(|(count, colour)| vec![*colour; *count])
            .collect()
    }

    /// The hue of a colour, and its chroma.
    fn hue(colour: Rgb) -> (f32, f32) {
        let [_, a, b] = oklab(colour);
        (b.atan2(a).to_degrees().rem_euclid(360.0), a.hypot(b))
    }

    #[test]
    fn the_main_button_takes_the_main_colour_of_the_game_and_the_card_the_second() {
        let (yellow, blue) = ([0xf5, 0xc8, 0x10], [0x20, 0x60, 0xc0]);
        let of = |parts: &[(usize, Rgb)]| CardColours::of(&picture(parts));
        let close = |one: Rgb, other: Rgb| apart(hue(one).0, hue(other).0) < 12.0;
        // A logo as many are: yellow letters, a blue line, white and black around.
        let two = of(&[(50, yellow), (40, blue), (30, [255; 3]), (30, [4; 3])]);
        assert!(close(two.main.face, yellow), "{:?}", two.main);
        assert!(close(two.tones[2], blue), "{:?}", two.tones);
        // The second one is yellow: a dark yellow is mud, the card stays blue.
        let mud = of(&[(60, blue), (30, yellow)]);
        assert!(close(mud.main.face, blue) && close(mud.tones[2], blue));
        // A spot of another colour says nothing.
        let spot = of(&[(95, blue), (5, yellow)]);
        assert!(close(spot.main.face, blue));
    }

    #[test]
    fn a_very_dark_game_a_grey_one_and_a_blue_one_have_a_button_that_is_read() {
        // Nearly black, with a hint of violet.
        let dark = Palette::of(&picture(&[(900, [8, 6, 12]), (100, [40, 16, 60])]));
        check(&dark, "a very dark game");
        assert!(
            lightness(dark.card.main.face) >= 0.6,
            "it is brought to light"
        );
        assert!(hue(dark.card.main.face).1 > 0.03, "and keeps its colour");
        let grey = Palette::of(&picture(&[(50, [90; 3]), (50, [160; 3])]));
        check(&grey, "a grey game");
        assert!(hue(grey.card.main.face).1 < 0.03, "silver");
        for blue in [[10, 20, 90], [20, 60, 200], [150, 200, 255]] {
            let blue_one = Palette::of(&picture(&[(100, blue)]));
            check(&blue_one, "a blue game");
            assert!(apart(hue(blue_one.card.main.face).0, hue(blue).0) < 15.0);
        }
    }

    #[test]
    fn a_logo_gives_the_button_and_the_cover_what_is_around_a_game() {
        let cover = Palette::of(&[[40, 80, 200]; 16]);
        let with = cover.with_logo(&[[220, 40, 30]; 16]);
        assert_eq!(with.around, cover.around);
        assert_eq!(with.card, Palette::of(&[[220, 40, 30]; 16]).card);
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
