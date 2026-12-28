//! Draws the screen that changes the keys into pictures, without a window, with an invented
//! gamepad:
//!
//! `cargo run --example keys_pictures -- <folder> [360x800@3]`

use std::path::PathBuf;

use cartouche_app::{Source, State, app, library::Library};
use cartouche_input::{Control, Device, Event, Way};
use rune::render::write_png;
use rune::tooling::{HeadlessStepper, HeadlessStepperConfig};

struct Screen {
    stepper: HeadlessStepper<State>,
    folder: PathBuf,
}

impl Screen {
    fn rest(&mut self) {
        for _ in 0..40 {
            self.stepper.step_frame().unwrap();
        }
    }

    fn click(&mut self, key: &str) {
        self.stepper.runtime_mut().click(key);
        self.rest();
    }

    fn says(&mut self, event: Event) {
        let runtime = self.stepper.runtime_mut();
        runtime.update(move |state: &mut State, tx| {
            state.gamepad(event, tx);
        });
        self.rest();
    }

    fn press(&mut self, control: Control) {
        for is_down in [true, false] {
            self.says(Event::Button(1, control, is_down));
        }
    }

    fn draw(&mut self, name: &str) {
        let frame = self.stepper.read_rgba_buffer().unwrap();
        let file = self.folder.join(format!("{name}.png"));
        write_png(&file, frame.width, frame.height, &frame.bytes).unwrap();
    }
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("the folder of the pictures"));
    let window = std::env::args().nth(2).unwrap_or("360x800@3".into());
    let (size, scale) = window.split_once('@').unwrap_or((&window, "1"));
    let (width, height) = size.split_once('x').expect("a width and a height");
    let number = |text: &str| text.parse::<f32>().unwrap();
    std::fs::create_dir_all(&folder).unwrap();

    let config = HeadlessStepperConfig::default()
        .size(number(width), number(height))
        .scale(number(scale));
    let app = app(Source::Library(Library::default()));
    let mut screen = Screen {
        stepper: app.headless_stepper(config).unwrap(),
        folder,
    };
    screen.rest();
    screen.click("change-keys");
    screen.draw("keyboard");
    screen.click("key-b");
    screen.draw("keyboard-awaited");
    screen.click("cancel-key");

    let gamepad = Device {
        name: "A wireless gamepad with a long name".into(),
        has_face_buttons: true,
        has_directions: true,
        ..Device::default()
    };
    screen.says(Event::Came(1, gamepad));
    screen.click("device-0");
    screen.draw("gamepad");
    screen.click("key-up");
    screen.draw("gamepad-awaited");
    screen.press(Control::L2);
    screen.press(Control::Dpad(Way::Down));
    screen.draw("gamepad-changed");
}
