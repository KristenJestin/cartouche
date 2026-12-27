use super::Button::*;
use super::*;

const CONSOLES: [Console; 2] = [Console::Gba, Console::Ds];

fn fitted(console: Console, hold: Hold, area: Rect) -> Fitted {
    Layout::standard(console, hold, (area.width, area.height)).fit(area)
}

/// The mock-ups' phone: 360 by 800, with 24 points of camera at the top.
fn portrait(console: Console) -> Fitted {
    fitted(console, Hold::Portrait, Rect::new(0.0, 24.0, 360.0, 776.0))
}

fn landscape(console: Console) -> Fitted {
    fitted(console, Hold::Landscape, Rect::new(0.0, 0.0, 800.0, 360.0))
}

/// Where the parts are asked for, on `Fitted`.
fn at(on: &Fitted, part: Part) -> Rect {
    on.place(part).unwrap_or_else(|| panic!("no {part:?}"))
}

fn middle(on: &Fitted, part: Part) -> (f32, f32) {
    at(on, part).centre()
}

fn covers(a: Rect, b: Rect) -> bool {
    let e = 0.01;
    a.x + e < b.right() && b.x + e < a.right() && a.y + e < b.bottom() && b.y + e < a.bottom()
}

#[test]
fn portrait_is_the_mock_up() {
    let gba = portrait(Console::Gba);
    assert_eq!(at(&gba, Part::Main), Rect::new(0.0, 24.0, 360.0, 240.0));
    assert_eq!(middle(&gba, Part::Dpad), (96.0, 560.0));
    assert_eq!(middle(&gba, Part::Button(A)), (300.0, 530.0));
    let ds = portrait(Console::Ds);
    assert_eq!(at(&ds, Part::Main), Rect::new(0.0, 24.0, 360.0, 270.0));
    assert_eq!(at(&ds, Part::Second), Rect::new(56.0, 302.0, 248.0, 186.0));
    assert_eq!(middle(&ds, Part::Button(B)), (268.0, 674.0));
    assert_eq!(at(&ds, Part::Menu), Rect::new(308.0, 402.0, 48.0, 48.0));
}

#[test]
fn landscape_has_a_layout_of_its_own_with_a_thumb_on_each_side() {
    for console in CONSOLES {
        let on = landscape(console);
        let main = at(&on, Part::Main);
        assert_ne!(main, at(&portrait(console), Part::Main));
        assert!(middle(&on, Part::Dpad).0 < main.x);
        assert!(middle(&on, Part::Button(A)).0 > main.right());
        assert!(middle(&on, Part::Button(L)).0 < main.x);
        assert!(middle(&on, Part::Button(R)).0 > main.right());
    }
    let gba = at(&landscape(Console::Gba), Part::Main);
    assert_eq!(gba, Rect::new(130.0, 0.0, 540.0, 360.0), "the full height");
    let ds = landscape(Console::Ds);
    let (main, second) = (at(&ds, Part::Main), at(&ds, Part::Second));
    assert_eq!(main, Rect::new(168.0, 12.0, 448.0, 336.0));
    assert!(second.x >= main.right() && second.width < main.width);
}

#[test]
fn nothing_leaves_the_screen_nor_covers_another_part_on_any_device() {
    // Phones from 16:9 to 21:9, a camera on a side, a foldable, tablets, split windows.
    let areas = [
        (360.0, 640.0),
        (360.0, 776.0),
        (411.0, 891.0),
        (384.0, 860.0),
        (344.0, 840.0),
        (400.0, 420.0),
        (673.0, 841.0),
        (768.0, 1024.0),
        (800.0, 1280.0),
    ];
    for console in CONSOLES {
        for (short, long) in areas {
            for (hold, width, height) in [
                (Hold::Portrait, short, long),
                (Hold::Landscape, long, short),
                (Hold::HandsOff, long, short),
                (Hold::HandsOff, short, long),
            ] {
                let area = Rect::new(20.0, 30.0, width, height);
                let on = fitted(console, hold, area);
                for (i, (part, place)) in on.parts.iter().enumerate() {
                    let name = format!("{console:?} {hold:?} {width}x{height} {part:?}");
                    assert!(place.x >= area.x - 0.01, "{name}");
                    assert!(place.y >= area.y - 0.01, "{name}");
                    assert!(place.right() <= area.right() + 0.01, "{name}");
                    assert!(place.bottom() <= area.bottom() + 0.01, "{name}");
                    for (other, there) in &on.parts[i + 1..] {
                        // The buttons are see-through: they may cover the edge of a lone screen.
                        let edge = *part == Part::Main
                            && (console == Console::Gba || hold == Hold::HandsOff);
                        let corner = hold == Hold::HandsOff && *part == Part::Second;
                        assert!(
                            edge || corner || !covers(*place, *there),
                            "{name} and {other:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn without_touch_buttons_the_screens_are_as_large_as_they_can() {
    let area = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let gba = fitted(Console::Gba, Hold::HandsOff, area);
    assert_eq!(at(&gba, Part::Main), Rect::new(40.0, 0.0, 1200.0, 800.0));
    let ds = fitted(Console::Ds, Hold::HandsOff, area);
    let (main, second) = (at(&ds, Part::Main), at(&ds, Part::Second));
    assert_eq!(main.width, second.width);
    assert!(main.x.abs() < 0.01 && (second.right() - 1280.0).abs() < 0.01);
    let tall = fitted(
        Console::Ds,
        Hold::HandsOff,
        Rect::new(0.0, 0.0, 800.0, 1280.0),
    );
    assert!(at(&tall, Part::Second).y > at(&tall, Part::Main).bottom());
}

#[test]
fn the_stylus_reaches_the_four_corners() {
    let screen = at(&portrait(Console::Ds), Part::Second);
    let (left, top) = (screen.x + 0.1, screen.y + 0.1);
    let (right, bottom) = (screen.right() - 0.1, screen.bottom() - 0.1);
    assert_eq!(stylus(screen, (left, top)), (0, 0));
    assert_eq!(stylus(screen, (right, top)), (255, 0));
    assert_eq!(stylus(screen, (left, bottom)), (0, 191));
    assert_eq!(stylus(screen, (right, bottom)), (255, 191));
    assert_eq!(stylus(screen, screen.centre()), (128, 96));
}

/// The DS in portrait, and the fingers on it.
struct Hands {
    on: Fitted,
    fingers: Fingers,
}

impl Hands {
    fn new(on: Fitted) -> Hands {
        Hands {
            on,
            fingers: Fingers::default(),
        }
    }

    fn touch(&self) -> Option<Rect> {
        self.on.place(Part::Second)
    }

    fn down(&mut self, id: u64, at: (f32, f32)) {
        self.fingers.down(id, at, &self.on, self.touch());
    }

    fn held(&self) -> Held {
        self.fingers.held(&self.on, self.touch())
    }

    fn buttons(&self) -> Vec<Button> {
        self.held().buttons
    }
}

fn ds() -> Hands {
    Hands::new(portrait(Console::Ds))
}

#[test]
fn a_finger_that_leaves_the_touch_screen_stays_on_its_edge() {
    let mut hands = ds();
    let screen = hands.touch().unwrap();
    hands.down(1, screen.centre());
    assert_eq!(hands.held().stylus, Some((128, 96)));
    // Over the L button, which it does not press.
    let (x, y) = middle(&hands.on, Part::Button(L));
    hands.fingers.moved(1, (x, y));
    let held = hands.held();
    assert_eq!(held.stylus.map(|(x, _)| x), Some(0));
    assert_eq!(held.buttons, []);
    hands.fingers.moved(1, (900.0, 2000.0));
    assert_eq!(hands.held().stylus, Some((255, 191)));
    hands.fingers.up(1, (900.0, 2000.0), &hands.on.clone());
    assert_eq!(hands.held(), Held::default());
}

#[test]
fn a_second_finger_on_the_touch_screen_does_not_move_the_stylus() {
    let mut hands = ds();
    let screen = hands.touch().unwrap();
    hands.down(1, (screen.x + 1.0, screen.y + 1.0));
    hands.down(2, screen.centre());
    assert_eq!(hands.held().stylus, Some((1, 1)));
}

#[test]
fn several_fingers_hold_several_buttons_and_the_stylus_at_once() {
    let mut hands = ds();
    let (dx, dy) = middle(&hands.on, Part::Dpad);
    hands.down(1, (dx - 50.0, dy));
    hands.down(2, middle(&hands.on, Part::Button(A)));
    hands.down(3, middle(&hands.on, Part::Button(R)));
    hands.down(4, hands.touch().unwrap().centre());
    let held = hands.held();
    assert_eq!(held.buttons, [Left, A, R]);
    assert!(held.stylus.is_some());
}

#[test]
fn the_dpad_has_diagonals_and_a_middle_at_rest() {
    let mut hands = ds();
    let (x, y) = middle(&hands.on, Part::Dpad);
    hands.down(1, (x, y));
    for ((dx, dy), held) in [
        ((0.0, 0.0), vec![]),
        ((50.0, 0.0), vec![Right]),
        ((-50.0, 10.0), vec![Left]),
        ((0.0, -50.0), vec![Up]),
        ((40.0, 40.0), vec![Right, Down]),
        ((-40.0, -40.0), vec![Left, Up]),
        // Slid out of the pad.
        ((0.0, 130.0), vec![Down]),
    ] {
        hands.fingers.moved(1, (x + dx, y + dy));
        assert_eq!(hands.buttons(), held, "at {dx}, {dy}");
    }
}

#[test]
fn a_finger_slides_from_one_button_to_another() {
    let mut hands = ds();
    hands.down(1, middle(&hands.on, Part::Button(A)));
    assert_eq!(hands.buttons(), [A]);
    hands.fingers.moved(1, middle(&hands.on, Part::Button(B)));
    assert_eq!(hands.buttons(), [B]);
}

#[test]
fn a_finger_lifted_outside_its_button_lets_go_of_it() {
    let mut hands = ds();
    hands.down(1, middle(&hands.on, Part::Button(A)));
    hands.fingers.moved(1, (180.0, 100.0));
    assert_eq!(hands.buttons(), []);
    let on = hands.on.clone();
    assert_eq!(hands.fingers.up(1, (180.0, 100.0), &on), None);
    assert!(hands.fingers.is_empty());
}

#[test]
fn a_cancelled_touch_lets_go_and_opens_nothing() {
    let mut hands = ds();
    hands.down(1, middle(&hands.on, Part::Button(A)));
    hands.fingers.cancel(1);
    assert_eq!(hands.held(), Held::default());
    let menu = middle(&hands.on, Part::Menu);
    hands.down(2, menu);
    hands.fingers.cancel(2);
    assert_eq!(hands.fingers.up(2, menu, &hands.on.clone()), None);
}

#[test]
fn the_menu_and_the_swap_answer_when_the_finger_is_lifted_on_them() {
    let mut hands = ds();
    let on = hands.on.clone();
    for (part, tap) in [(Part::Menu, Tap::Menu), (Part::Swap, Tap::Swap)] {
        let there = middle(&on, part);
        hands.down(1, there);
        assert_eq!(hands.held(), Held::default());
        assert_eq!(hands.fingers.up(1, there, &on), Some(tap));
        hands.down(1, there);
        assert_eq!(hands.fingers.up(1, (180.0, 100.0), &on), None);
    }
}

#[test]
fn a_finger_still_down_after_a_rotation_holds_nothing() {
    let mut hands = ds();
    hands.down(1, middle(&hands.on, Part::Button(A)));
    hands.fingers.clear();
    hands.on = landscape(Console::Ds);
    hands.fingers.moved(1, middle(&hands.on, Part::Button(B)));
    assert_eq!(hands.held(), Held::default());
}
