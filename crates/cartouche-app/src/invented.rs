//! Invented games, their covers and a picture, all drawn by code: what the app shows until it has
//! a real library, and the 200 covers of the measure.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use rune::{SvgRasterOptions, encode_jpeg_rgb8, encode_png_rgba8, svg_rgba_with_options};

use crate::library::{Console, Game, Library, Place};
use crate::theme;

/// How many covers the measure scrolls through.
pub const MANY: usize = 200;

/// The drawings change with this name: an older version's are not reused.
const FOLDER: &str = "invented-2";
const COVER: (u32, u32) = (600, 800);

#[derive(Clone, Copy)]
enum Motif {
    Lanterns,
    Mine,
    Road,
    Tower,
    Garden,
    Orb,
    Waves,
    Comets,
}

struct Look {
    motif: Motif,
    back: &'static str,
    ink: &'static str,
}

const fn look(motif: Motif, back: &'static str, ink: &'static str) -> Look {
    Look { motif, back, ink }
}

const LOOKS: [Look; 8] = [
    look(Motif::Road, "#2f8fb0", "#fff4dc"),
    look(Motif::Garden, "#6f9a3e", "#fff8e6"),
    look(Motif::Waves, "#e9dcc0", "#1f4f6e"),
    look(Motif::Lanterns, "#1b2540", "#f2c46a"),
    look(Motif::Mine, "#3a2e25", "#f2c14e"),
    look(Motif::Tower, "#2a1f4a", "#e8c6ff"),
    look(Motif::Orb, "#1e1414", "#ff6a4d"),
    look(Motif::Comets, "#101a33", "#9fe0ff"),
];

/// Title, console, motif, colours (both places in `LOOKS`), hours since it was played.
const GAMES: [(&str, Console, usize, usize, Option<u64>); 14] = [
    ("Rallye Sardine", Console::Ds, 0, 0, Some(5 * 24)),
    ("Petit Potager", Console::Ds, 1, 1, None),
    ("Marée Basse", Console::Ds, 2, 2, None),
    ("Les Lanternes de Brume", Console::Ds, 3, 3, Some(2)),
    ("Soupe aux Étoiles", Console::Ds, 7, 5, None),
    ("Phare Perdu", Console::Ds, 5, 0, None),
    ("Kobo et la Mine", Console::Gba, 4, 4, Some(26)),
    ("La Tour des Mages", Console::Gba, 5, 5, None),
    ("Orbe Écarlate", Console::Gba, 6, 6, None),
    ("Comètes !", Console::Gba, 7, 7, None),
    ("Vallée Creuse", Console::Gba, 4, 1, None),
    ("Grand Large", Console::Gba, 2, 7, None),
    ("Donjon Citron", Console::Gba, 1, 4, None),
    ("Lune Orange", Console::Gba, 6, 3, None),
];

/// Those of `GAMES` that have a logo, by their place there, with its colour and that of its edge:
/// one is nearly black, one nearly white.
const LOGOS: [(usize, &str, &str); 7] = [
    (0, "#ff9a5c", "#7a2412"),
    (1, "#fbfdf6", "#c4cfb4"),
    (3, "#ffd23f", "#2b3f9a"),
    (4, "#c9a6ff", "#3c1f78"),
    (6, "#4a4038", "#0c0a08"),
    (7, "#ff5f7a", "#4a1030"),
    (9, "#8fe6ff", "#164a8c"),
];

/// A small library. Draws what is not drawn yet: not on the interface's thread.
pub fn few(cache: &Path) -> io::Result<Library> {
    let folder = cache.join(FOLDER);
    fs::create_dir_all(&folder)?;
    let picture = folder.join("picture.png");
    if !picture.exists() {
        write(&picture, &village())?;
    }
    let now = SystemTime::now();
    let mut games = Vec::new();
    for (i, (title, console, motif, colours, hours)) in GAMES.into_iter().enumerate() {
        let cover = folder.join(format!("few-{i:02}.jpg"));
        draw(&cover, title, console, motif, colours)?;
        let logo = LOGOS.iter().find(|logo| logo.0 == i).map(|logo| {
            let file = folder.join(format!("logo-{i:02}.png"));
            draw_logo(&file, title, (logo.1, logo.2)).map(|()| file)
        });
        games.push(Game {
            key: None,
            place: Place::OnDevice(None),
            title: title.into(),
            console,
            cover: Some(cover),
            logo: logo.transpose()?,
            last_played: hours.and_then(|h| now.checked_sub(Duration::from_secs(h * 3600))),
            picture: hours.map(|_| picture.clone()),
        });
    }
    Ok(Library::new(games))
}

/// Thirty of them, some without a cover, some on a server.
pub fn thirty(cache: &Path) -> io::Result<Library> {
    let mut games = few(cache)?.games().to_vec();
    let all = many(cache, |_| {})?;
    games.extend(all.games()[20..36].iter().cloned());
    for (i, game) in games.iter_mut().enumerate().skip(3) {
        if i % 6 == 0 {
            game.cover = None;
        }
        if i % 5 == 0 {
            game.place = Place::Elsewhere {
                done: 0,
                total: (i as u64) << 20,
                downloading: false,
            };
        }
    }
    Ok(Library::new(games))
}

/// `MANY` games, half per console, each cover different. `drawn` hears how many are ready.
pub fn many(cache: &Path, mut drawn: impl FnMut(usize)) -> io::Result<Library> {
    let folder = cache.join(FOLDER);
    fs::create_dir_all(&folder)?;
    let picture = folder.join("picture.png");
    if !picture.exists() {
        write(&picture, &village())?;
    }
    let mut games = Vec::with_capacity(MANY);
    for i in 0..MANY {
        let console = Console::ALL[usize::from(i >= MANY / 2)];
        let (motif, colours) = (i % LOOKS.len(), (i / LOOKS.len() + i) % LOOKS.len());
        let name = GAMES[i % GAMES.len()].0;
        let name = name
            .trim_end_matches(" !")
            .split(' ')
            .next_back()
            .unwrap_or(name);
        let title = format!("{name} {}", i + 1);
        let cover = folder.join(format!("many-{i:03}.jpg"));
        draw(&cover, &title, console, motif, colours)?;
        games.push(Game {
            key: None,
            place: Place::OnDevice(None),
            title,
            console,
            cover: Some(cover),
            logo: None,
            last_played: (i == 0)
                .then(|| SystemTime::now().checked_sub(Duration::from_secs(2 * 3600)))
                .flatten(),
            picture: (i == 0).then(|| picture.clone()),
        });
        drawn(i + 1);
    }
    Ok(Library::new(games))
}

fn draw(
    file: &Path,
    title: &str,
    console: Console,
    motif: usize,
    colours: usize,
) -> io::Result<()> {
    if file.exists() {
        return Ok(());
    }
    let look = Look {
        motif: LOOKS[motif].motif,
        ..LOOKS[colours]
    };
    let svg = cover_svg(&look, title, console.short_name());
    let options = SvgRasterOptions::new(COVER.1)
        .font_bytes(theme::FONT)
        .fallback_family(theme::FAMILY);
    let (width, height, rgba) =
        svg_rgba_with_options(svg.as_bytes(), &options).map_err(io::Error::other)?;
    let rgb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    write(
        file,
        &encode_jpeg_rgb8(width, height, &rgb, 85).map_err(io::Error::other)?,
    )
}

/// The title of a game as its makers would draw it, over nothing.
fn draw_logo(file: &Path, title: &str, (ink, edge): (&str, &str)) -> io::Result<()> {
    if file.exists() {
        return Ok(());
    }
    let lines = title_lines(title);
    let height = 60 + lines.len() * 130;
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="{height}" viewBox="0 0 900 {height}">"#
    );
    for (i, line) in lines.iter().enumerate() {
        let (x, y) = (40 + i * 50, 140 + i * 130);
        let text = |of: &str| {
            let family = theme::FAMILY;
            format!(
                r#"<text x="{x}" y="{y}" font-family="{family}" font-size="170" {of}>{line}</text>"#
            )
        };
        svg += &text(&format!(
            r#"fill="{edge}" stroke="{edge}" stroke-width="34" stroke-linejoin="round""#
        ));
        svg += &text(&format!(r#"fill="{ink}""#));
    }
    svg += "</svg>";
    let options = SvgRasterOptions::new(900)
        .font_bytes(theme::FONT)
        .fallback_family(theme::FAMILY);
    let (width, height, rgba) =
        svg_rgba_with_options(svg.as_bytes(), &options).map_err(io::Error::other)?;
    let png = encode_png_rgba8(width, height, &rgba).map_err(io::Error::other)?;
    write(file, &png)
}

/// A file that exists is whole: two threads or a kill never leave half a drawing.
fn write(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let part = file.with_extension("part");
    fs::write(&part, bytes)?;
    fs::rename(&part, file)
}

/// The covers of the mock-ups, on 300 by 400.
fn cover_svg(look: &Look, title: &str, console: &str) -> String {
    let Look { motif, back, ink } = look;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 300 400"><rect width="300" height="400" fill="{back}"/>"#,
        COVER.0, COVER.1
    );
    // Writing to a String does not fail.
    macro_rules! add {
        ($($part:tt)*) => { write!(out, $($part)*).unwrap() };
    }
    match motif {
        Motif::Lanterns => {
            for (x, y, r) in [
                (80., 120., 26.),
                (190., 90., 20.),
                (230., 190., 30.),
                (120., 215., 18.),
                (60., 280., 14.),
            ] {
                add!(
                    r#"<circle cx="{x}" cy="{y}" r="{}" fill="{ink}" opacity=".12"/>"#,
                    r * 2.2
                );
                add!(r#"<circle cx="{x}" cy="{y}" r="{r}" fill="{ink}"/>"#);
                add!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{back}"/>"#,
                    x - r * 0.15,
                    y - r * 1.3,
                    r * 0.3,
                    r * 0.5
                );
            }
        }
        Motif::Mine => add!(
            r##"<path d="M0 300L110 120L200 240L250 170L300 250V400H0Z" fill="#5b4a3a"/><path d="M74 360V320A46 46 0 0 1 166 320V360Z" fill="#120d09"/><circle cx="232" cy="92" r="22" fill="{ink}"/>"##
        ),
        Motif::Road => {
            add!(
                r##"<path d="M0 250H300V400H0Z" fill="#d9c17e"/><path d="M130 250H170L300 400H10Z" fill="#6f6a66"/>"##
            );
            for i in 0..4 {
                add!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{ink}"/>"#,
                    146 + i * 6,
                    262 + i * 34,
                    8 + i * 3,
                    18 + i * 4
                );
            }
            add!(
                r##"<ellipse cx="150" cy="170" rx="70" ry="32" fill="#ff8a5c"/><path d="M210 170L250 140V200Z" fill="#ff8a5c"/><circle cx="112" cy="162" r="7" fill="#14120f"/>"##
            );
        }
        Motif::Tower => {
            add!(r##"<path d="M110 110H190V400H110ZM100 115L150 40L200 115Z" fill="#3b2a5c"/>"##);
            for y in (150..380).step_by(50) {
                add!(r#"<rect x="140" y="{y}" width="20" height="26" fill="{ink}"/>"#);
            }
            for (x, y) in [(40, 60), (250, 80), (60, 180), (240, 230), (30, 300)] {
                add!(r#"<circle cx="{x}" cy="{y}" r="4" fill="{ink}"/>"#);
            }
        }
        Motif::Garden => {
            for i in 0..16 {
                let (x, y) = (55 + i % 4 * 64, 120 + i / 4 * 64);
                let fruit = if i / 4 % 2 == 1 { "#a7d06a" } else { "#f0a04a" };
                add!(r#"<circle cx="{x}" cy="{y}" r="22" fill="{fruit}"/>"#);
                add!(
                    r##"<rect x="{}" y="{}" width="6" height="12" fill="#3f6b2a"/>"##,
                    x - 3,
                    y - 28
                );
            }
        }
        Motif::Orb => add!(
            r##"<circle cx="150" cy="180" r="150" fill="{ink}" opacity=".08"/><circle cx="150" cy="180" r="110" fill="{ink}" opacity=".15"/><circle cx="150" cy="180" r="76" fill="{ink}"/><circle cx="128" cy="156" r="20" fill="#ffd0c0" opacity=".7"/>"##
        ),
        Motif::Waves => {
            for k in 0..7 {
                add!(
                    r#"<polyline fill="none" stroke="{ink}" stroke-width="10" stroke-linecap="round" stroke-linejoin="round" points=""#
                );
                for x in (-10..=310).step_by(6) {
                    let y = 90. + k as f32 * 36. + (x as f32 / 28. + k as f32).sin() * 10.;
                    add!("{x},{y:.1} ");
                }
                add!(r#""/>"#);
            }
            add!(r##"<circle cx="230" cy="60" r="22" fill="#e05a3a"/>"##);
        }
        Motif::Comets => {
            for (x, y, length) in [(220., 90., 140.), (160., 180., 90.), (250., 250., 120.)] {
                add!(
                    r#"<path d="M{x} {y}L{} {}" stroke="{ink}" stroke-width="6" stroke-linecap="round" opacity=".5"/><circle cx="{x}" cy="{y}" r="14" fill="{ink}"/>"#,
                    x - length,
                    y + length * 0.55
                );
            }
            for i in 0..20 {
                add!(
                    r##"<circle cx="{}" cy="{}" r="2" fill="#fff" opacity=".7"/>"##,
                    i * 67 % 300,
                    i * 131 % 300
                );
            }
        }
    }
    let lines = title_lines(title);
    let first = 376 - (lines.len() - 1) * 40;
    add!(
        r#"<rect y="{}" width="300" height="{}" fill="{back}" opacity=".82"/>"#,
        first - 46,
        446 - first
    );
    for (i, line) in lines.iter().enumerate() {
        add!(
            r#"<text x="22" y="{}" font-family="{}" font-size="40" font-weight="800" fill="{ink}">{line}</text>"#,
            first + i * 40,
            theme::FAMILY
        );
    }
    add!(
        r#"<text x="22" y="36" font-family="{}" font-size="18" font-weight="700" fill="{ink}" opacity=".8">{console}</text></svg>"#,
        theme::FAMILY
    );
    out
}

/// About 13 letters fit across a cover.
fn title_lines(title: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in title.split(' ') {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= 13 => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    lines
}

/// The game's screen on the "Resume" card of the mock-ups: a village, 256 by 192.
fn village() -> Vec<u8> {
    const W: i32 = 256;
    const H: i32 = 192;
    const TILE: i32 = 16;
    const COLUMNS: i32 = W / TILE;
    const ROWS: i32 = H / TILE;
    let [grass, grass_light, path, path_dark] = [0x3f6b4c, 0x4c7a57, 0xc9b48a, 0xb8a174];
    let [water, water_light, leaf, leaf_light] = [0x3a6ea5, 0x5a8fc4, 0x244a35, 0x2f5e42];

    let mut pixels = vec![255u8; (W * H * 4) as usize];
    let mut fill = |x: i32, y: i32, w: i32, h: i32, colour: u32| {
        for y in y.max(0)..(y + h).min(H) {
            for x in x.max(0)..(x + w).min(W) {
                let at = ((y * W + x) * 4) as usize;
                pixels[at..at + 3].copy_from_slice(&colour.to_be_bytes()[1..]);
            }
        }
    };
    let mut seed = 3u32;
    let mut random = |below: i32| {
        seed = (seed ^ (seed >> 15)).wrapping_mul(2_246_822_507)
            ^ (seed ^ (seed >> 13)).wrapping_mul(3_266_489_909);
        seed ^= seed >> 16;
        (f64::from(seed) / 4_294_967_296. * f64::from(below)) as i32
    };

    for y in 0..ROWS {
        for x in 0..COLUMNS {
            let tile = if (x + y) % 2 == 1 { grass } else { grass_light };
            fill(x * TILE, y * TILE, TILE, TILE, tile);
            if random(4) == 0 {
                let (dx, dy) = (random(8), random(8));
                fill(x * TILE + 4 + dx, y * TILE + 4 + dy, 2, 2, leaf_light);
            }
        }
    }
    let road = ROWS / 2 - 1;
    for x in 0..COLUMNS {
        fill(x * TILE, road * TILE, TILE, TILE * 2, path);
        for _ in 0..3 {
            let (dx, dy) = (random(14), random(30));
            fill(x * TILE + dx, road * TILE + dy, 2, 2, path_dark);
        }
    }
    let lane = COLUMNS * 62 / 100;
    fill(lane * TILE, 0, TILE * 2, road * TILE, path);
    let (pond_x, pond_y) = (4, road + 3);
    fill(pond_x * TILE, pond_y * TILE, TILE * 5, TILE * 3, water);
    for _ in 0..10 {
        let (dx, dy) = (random(72), random(40));
        fill(pond_x * TILE + dx, pond_y * TILE + dy, 6, 2, water_light);
    }
    for (x, y) in [
        (lane * TILE - 56, (road - 3) * TILE),
        (lane * TILE + 40, (road - 3) * TILE + 4),
    ] {
        fill(x, y, 48, 18, 0x8a3b3b);
        fill(x, y + 14, 48, 4, 0x713030);
        fill(x + 4, y + 18, 40, 22, 0xe8d9b5);
        fill(x + 20, y + 26, 8, 14, 0x4a3a2a);
        fill(x + 8, y + 24, 8, 6, 0x7fb3d9);
        fill(x + 32, y + 24, 8, 6, 0x7fb3d9);
    }
    let mut tree = |x: i32, y: i32| {
        fill(x + 2, y, 12, 12, leaf);
        fill(x, y + 3, 16, 7, leaf);
        fill(x + 4, y + 2, 5, 4, leaf_light);
        fill(x + 6, y + 12, 4, 4, 0x5a3d28);
    };
    for _ in 0..14 {
        let (x, y) = (random(COLUMNS), random(ROWS));
        let by_the_pond =
            (pond_x - 1..=pond_x + 5).contains(&x) && (pond_y - 1..=pond_y + 3).contains(&y);
        if (y - road).abs() > 1 && !by_the_pond {
            tree(x * TILE, y * TILE);
        }
    }
    for x in 0..COLUMNS {
        tree(x * TILE, 0);
    }
    let (x, y) = (COLUMNS * 45 / 100 * TILE, road * TILE + 6);
    fill(x + 3, y + 14, 10, 3, 0);
    fill(x + 3, y, 10, 8, 0xe3624b);
    fill(x + 4, y + 4, 8, 5, 0xf1d0b0);
    fill(x + 5, y + 5, 2, 2, 0);
    fill(x + 9, y + 5, 2, 2, 0);
    fill(x + 4, y + 9, 8, 5, 0x2b3a66);
    encode_png_rgba8(W as u32, H as u32, &pixels).expect("a small picture is encoded")
}
