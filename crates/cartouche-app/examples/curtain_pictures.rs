//! Draws each image of the curtain between the home and all the games into pictures, without a
//! window, and measures what one costs:
//!
//! `cargo run --release --example curtain_pictures -- <folder> [360x800@3] [how many games]`

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cartouche_app::library::{Console, Game, Library, Place};
use cartouche_app::{Source, State, app};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};
use rune::{ShaderSpec, ShaderStatus};

const NAMES: [&str; 4] = [
    "Mist Lanterns",
    "Comet Drift",
    "Paper Harbor",
    "Night Ferry",
];
/// At sixty images a second.
const IMAGES: usize = 24;
const ROUNDS: usize = 5;

type Screen = HeadlessStepper<State>;

/// The images from this press on, each with the time it took until the picture could be read.
fn pass(screen: &mut Screen, key: &str, mut each: impl FnMut(&mut Screen, usize, [f64; 2])) {
    screen.runtime_mut().click(key);
    for image in 0..IMAGES {
        let start = Instant::now();
        let times = screen.step_frame().unwrap();
        // The layout and the painting are in the update.
        let ours = times.update_ms + times.encode_ms;
        // The picture is read only once it is drawn.
        screen.read_rgba_buffer().unwrap();
        each(
            screen,
            image,
            [ours, start.elapsed().as_secs_f64() * 1000.0],
        );
    }
    for _ in 0..60 {
        screen.step_frame().unwrap();
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("the folder of the pictures"));
    let window = arguments.next().unwrap_or("360x800@3".into());
    let count = arguments.next().map_or(2, |count| count.parse().unwrap());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    std::fs::create_dir_all(&folder).unwrap();

    let game = |i: usize| Game {
        key: None,
        title: NAMES[i % NAMES.len()].into(),
        console: Console::ALL[i % 2],
        cover: None,
        logo: None,
        last_played: None,
        picture: None,
        place: Place::OnDevice(None),
    };
    let library = Library::new((0..count).map(game).collect());
    let config = HeadlessStepperConfig::default()
        .size(number(width), number(height))
        .scale(number(scale));
    let mut screen = app(Source::Library(library))
        .headless_stepper(config)
        .unwrap();
    println!("drawn by {}", screen.gpu().adapter.get_info().name);
    // A window says it once the shader is compiled; this has none to say it.
    let wave = ShaderSpec::new(include_str!("../src/curtain.wgsl"));
    let runtime = screen.runtime_mut();
    runtime.set_shader_status(&wave, ShaderStatus::Ready);
    for _ in 0..90 {
        screen.step_frame().unwrap();
        std::thread::sleep(Duration::from_millis(16));
    }

    let door = if count >= 7 { "search" } else { "all-games" };
    let write = |name: &'static str| {
        let folder = folder.clone();
        move |screen: &mut Screen, image: usize, _: [f64; 2]| {
            let picture = screen.read_rgba_buffer().unwrap();
            let file = folder.join(format!("{name}-{image:02}.png"));
            write_png(&file, picture.width, picture.height, &picture.bytes).unwrap();
        }
    };
    // The shader compiles beside, at its first use.
    pass(&mut screen, door, |_, _, _| {});
    pass(&mut screen, "close-search", |_, _, _| {});
    pass(&mut screen, door, write("over"));
    pass(&mut screen, "close-search", write("back"));

    for (name, key) in [("over", door), ("back", "close-search")] {
        let mut times: Vec<[f64; 2]> = Vec::new();
        for _ in 0..ROUNDS {
            if key == "close-search" {
                pass(&mut screen, door, |_, _, _| {});
            }
            // The first image builds the view, and the last ones are after the end.
            pass(&mut screen, key, |_, image, time| {
                if (1..22).contains(&image) {
                    times.push(time);
                }
            });
            if key == door {
                pass(&mut screen, "close-search", |_, _, _| {});
            }
        }
        let figures = [0, 1].map(|which| {
            let mut all: Vec<_> = times.iter().map(|time| time[which]).collect();
            all.sort_by(f64::total_cmp);
            (all[all.len() / 2], all[all.len() - 1])
        });
        let [(ours, ours_worst), (whole, whole_worst)] = figures;
        println!(
            "{name}: the app's work {ours:.2} ms, at worst {ours_worst:.2}; \
             until the picture is read {whole:.2} ms, at worst {whole_worst:.2}"
        );
    }
}
