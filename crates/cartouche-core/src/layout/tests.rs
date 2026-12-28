use super::Button::*;
use super::*;

const CONSOLES: [Console; 2] = [Console::Gba, Console::Ds];

const HOLDS: [Hold; 3] = [Hold::Portrait, Hold::Landscape, Hold::HandsOff];

fn placed(
    console: Console,
    hold: Hold,
    placement: Placement,
    window: (f32, f32),
    covered: [f32; 4],
) -> Fitted {
    let [top, right, bottom, left] = covered;
    let area = (window.0 - left - right, window.1 - top - bottom);
    let layout = Layout::ready(console, hold, placement, area);
    layout.fit(layout.area(window, covered))
}

/// The mock-ups' phone: 360 by 800, with 24 points of camera at the top.
fn upright(console: Console, placement: Placement) -> Fitted {
    let covered = [24.0, 0.0, 0.0, 0.0];
    placed(console, Hold::Portrait, placement, (360.0, 800.0), covered)
}

fn portrait(console: Console) -> Fitted {
    upright(console, Placement::Standard)
}

/// The same on its side, the camera at the left.
fn on_its_side(console: Console, placement: Placement) -> Fitted {
    let covered = [0.0, 0.0, 0.0, 28.0];
    placed(console, Hold::Landscape, placement, (800.0, 360.0), covered)
}

fn landscape(console: Console) -> Fitted {
    on_its_side(console, Placement::Standard)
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

/// A, B, X and Y are round: the corners of what they are drawn in are empty.
fn are_over((part, a): (Part, Rect), (other, b): (Part, Rect)) -> bool {
    let is_round = |part| matches!(part, Part::Button(A | B | X | Y));
    let ((ax, ay), (bx, by)) = (a.centre(), b.centre());
    let is_apart = (ax - bx).hypot(ay - by) >= (a.width + b.width) / 2.0;
    covers(a, b) && !(is_round(part) && is_round(other) && is_apart)
}

/// Every part where the mock-up has it.
fn is_drawn(on: &Fitted, parts: &[(Part, [f32; 4])]) {
    for (part, [x, y, width, height]) in parts {
        let place = at(on, *part);
        let is = [place.x, place.y, place.width, place.height];
        let wanted = [*x, *y, *width, *height];
        assert!(
            is.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 0.01),
            "{part:?}: {is:?}, not {wanted:?}"
        );
    }
    assert_eq!(on.parts.len(), parts.len());
}

#[test]
fn each_default_placement_is_the_one_of_the_mock_ups() {
    let b = Part::Button;
    is_drawn(
        &landscape(Console::Ds),
        &[
            (Part::Main, [148.0, 0.0, 480.0, 360.0]),
            (Part::Second, [636.0, 8.0, 136.0, 102.0]),
            (Part::Menu, [28.0, 8.0, 54.0, 40.0]),
            (Part::Swap, [90.0, 8.0, 54.0, 40.0]),
            (b(Select), [28.0, 60.0, 54.0, 40.0]),
            (b(Start), [90.0, 60.0, 54.0, 40.0]),
            (b(L), [28.0, 126.0, 80.0, 40.0]),
            (Part::Dpad, [28.0, 232.0, 116.0, 116.0]),
            (b(R), [692.0, 126.0, 80.0, 40.0]),
            (b(A), [712.0, 244.0, 60.0, 60.0]),
            (b(B), [674.0, 296.0, 48.0, 48.0]),
            (b(X), [674.0, 204.0, 48.0, 48.0]),
            (b(Y), [632.0, 250.0, 48.0, 48.0]),
        ],
    );
    is_drawn(
        &landscape(Console::Gba),
        &[
            (Part::Main, [160.0, 20.0, 480.0, 320.0]),
            (b(Select), [28.0, 20.0, 60.0, 40.0]),
            (b(Start), [96.0, 20.0, 60.0, 40.0]),
            (b(L), [28.0, 86.0, 80.0, 40.0]),
            (Part::Dpad, [28.0, 220.0, 128.0, 128.0]),
            (Part::Menu, [712.0, 20.0, 60.0, 40.0]),
            (b(R), [692.0, 86.0, 80.0, 40.0]),
            (b(A), [696.0, 204.0, 76.0, 76.0]),
            (b(B), [644.0, 284.0, 64.0, 64.0]),
        ],
    );
    // Upright, what is under the game starts at 294, or at 264.
    is_drawn(
        &portrait(Console::Ds),
        &[
            (Part::Main, [0.0, 24.0, 360.0, 270.0]),
            (Part::Second, [64.0, 302.0, 232.0, 174.0]),
            (Part::Swap, [8.0, 404.0, 48.0, 48.0]),
            (Part::Menu, [304.0, 404.0, 48.0, 48.0]),
            (b(L), [8.0, 484.0, 128.0, 48.0]),
            (b(R), [224.0, 484.0, 128.0, 48.0]),
            (Part::Dpad, [10.0, 544.0, 152.0, 152.0]),
            (b(A), [286.0, 582.0, 64.0, 64.0]),
            (b(B), [238.0, 638.0, 56.0, 56.0]),
            (b(X), [242.0, 544.0, 48.0, 48.0]),
            (b(Y), [190.0, 594.0, 48.0, 48.0]),
            (b(Select), [96.0, 718.0, 72.0, 48.0]),
            (b(Start), [192.0, 718.0, 72.0, 48.0]),
        ],
    );
    is_drawn(
        &portrait(Console::Gba),
        &[
            (Part::Main, [0.0, 24.0, 360.0, 240.0]),
            (b(L), [8.0, 412.0, 144.0, 56.0]),
            (b(R), [208.0, 412.0, 144.0, 56.0]),
            (Part::Dpad, [8.0, 492.0, 168.0, 168.0]),
            (b(A), [272.0, 502.0, 80.0, 80.0]),
            (b(B), [196.0, 570.0, 69.33, 69.33]),
            (b(Select), [60.0, 704.0, 72.0, 48.0]),
            (Part::Menu, [156.0, 704.0, 48.0, 48.0]),
            (b(Start), [228.0, 704.0, 72.0, 48.0]),
        ],
    );
}

#[test]
fn a_few_other_placements_are_ready_for_each_console_and_each_way_of_holding() {
    for console in CONSOLES {
        for hold in HOLDS {
            let ready = Placement::ready(console, hold);
            assert_eq!(ready[0], Placement::Standard);
            assert_eq!(ready.len() > 1, hold != Hold::HandsOff);
            let window = (800.0, 800.0);
            let standard = Layout::ready(console, hold, Placement::Standard, window);
            for other in &ready[1..] {
                assert_ne!(Layout::ready(console, hold, *other, window), standard);
            }
        }
    }
    // What was chosen for another console is no choice here.
    let window = (800.0, 360.0);
    let of = |placement| Layout::ready(Console::Gba, Hold::Landscape, placement, window);
    assert_eq!(of(Placement::SideBySide), of(Placement::Standard));
}

#[test]
fn no_button_is_over_another_nor_over_a_screen_on_any_device() {
    // Phones from 16:9 to 21:9, a foldable, tablets, split windows.
    let windows = [
        (360.0, 640.0),
        (360.0, 800.0),
        (360.0, 780.0),
        (411.0, 914.0),
        (384.0, 860.0),
        (344.0, 840.0),
        (400.0, 420.0),
        (673.0, 841.0),
        (768.0, 1024.0),
        (800.0, 1280.0),
    ];
    for console in CONSOLES {
        for (short, long) in windows {
            for hold in HOLDS {
                let covered = [30.0, 0.0, 20.0, 40.0];
                for (width, height) in [(short, long), (long, short)] {
                    let is_other = match hold {
                        Hold::Portrait => width > height,
                        Hold::Landscape => width < height,
                        Hold::HandsOff => false,
                    };
                    for placement in Placement::ready(console, hold) {
                        if !is_other {
                            let window = (width, height);
                            let on = placed(console, hold, *placement, window, covered);
                            let name = format!("{console:?} {placement:?} {window:?}");
                            check(&on, hold, window, covered, &name);
                        }
                    }
                }
            }
        }
    }
}

fn check(on: &Fitted, hold: Hold, window: (f32, f32), covered: [f32; 4], name: &str) {
    let [top, right, bottom, left] = covered;
    for (i, (part, place)) in on.parts.iter().enumerate() {
        let name = format!("{name} {hold:?} {part:?}");
        assert!(place.x >= left - 0.01, "{name}");
        assert!(place.y >= top - 0.01, "{name}");
        assert!(place.right() <= window.0 - right + 0.01, "{name}");
        assert!(place.bottom() <= window.1 - bottom + 0.01, "{name}");
        for (other, there) in &on.parts[i + 1..] {
            // On a computer the two small buttons are in the corner of the game.
            let is_corner = hold == Hold::HandsOff && part.is_screen();
            assert!(
                is_corner || !are_over((*part, *place), (*other, *there)),
                "{name} and {other:?}"
            );
        }
    }
}

#[test]
fn turning_the_phone_the_other_way_moves_nothing() {
    for console in CONSOLES {
        for placement in Placement::ready(console, Hold::Landscape) {
            // A camera as deep as the ends of the drawing, and a deeper one.
            for (width, camera) in [(800.0, 28.0), (780.0, 28.0), (914.0, 40.0), (780.0, 60.0)] {
                let of = |covered| {
                    let window = (width, 360.0);
                    placed(console, Hold::Landscape, *placement, window, covered)
                };
                let on = of([0.0, 0.0, 0.0, camera]);
                assert_eq!(on, of([0.0, camera, 0.0, 0.0]));
                for (part, place) in &on.parts {
                    let name = format!("{part:?} of {placement:?}, {width} wide");
                    assert!(place.x >= camera - 1.0, "{name}: {place:?}");
                    assert!(place.right() <= width - camera + 1.0, "{name}: {place:?}");
                }
            }
        }
    }
}

#[test]
fn a_small_button_is_touched_in_a_larger_zone_than_the_one_it_is_drawn_in() {
    for console in CONSOLES {
        let on = landscape(console);
        let small = |part: &Part| !part.is_screen() && *part != Part::Dpad;
        for (part, place) in on.parts.iter().filter(|(part, _)| small(part)) {
            // Up to half of what is between it and the next one.
            let (x, y) = place.centre();
            let grown = |half: f32, side: f32| half.max(side / 2.0) - 0.1;
            let (across, down) = (grown(24.0, place.width), grown(24.0, place.height));
            for (dx, dy) in [(0.0, -down), (0.0, down), (-across, 0.0), (across, 0.0)] {
                let mut fingers = Fingers::default();
                fingers.down(1, (x + dx, y + dy), &on, None);
                let is_it = match part {
                    Part::Button(button) => fingers.held(&on, None).buttons == [*button],
                    _ => fingers.up(1, (x + dx, y + dy), &on).is_some(),
                };
                assert!(is_it, "{part:?} of {console:?} at {dx}, {dy}");
            }
        }
    }
}

#[test]
fn with_a_gamepad_the_screens_take_the_room() {
    let camera = [0.0, 0.0, 0.0, 28.0];
    let of = |console, window, covered| {
        placed(
            console,
            Hold::HandsOff,
            Placement::Standard,
            window,
            covered,
        )
    };
    let ds = of(Console::Ds, (800.0, 360.0), camera);
    assert_eq!(at(&ds, Part::Main), Rect::new(28.0, 0.0, 480.0, 360.0));
    assert_eq!(at(&ds, Part::Second), Rect::new(516.0, 0.0, 284.0, 213.0));
    assert_eq!(at(&ds, Part::Menu), Rect::new(724.0, 296.0, 48.0, 48.0));
    let ds = of(Console::Ds, (360.0, 800.0), [24.0, 0.0, 0.0, 0.0]);
    assert_eq!(at(&ds, Part::Main), Rect::new(0.0, 24.0, 360.0, 270.0));
    assert_eq!(at(&ds, Part::Second), Rect::new(0.0, 302.0, 360.0, 270.0));
    let gba = of(Console::Gba, (800.0, 360.0), camera);
    assert_eq!(at(&gba, Part::Main).height, 360.0);
    // On a computer.
    let area = (1280.0, 800.0);
    let gba = of(Console::Gba, area, [0.0; 4]);
    assert_eq!(at(&gba, Part::Main), Rect::new(40.0, 0.0, 1200.0, 800.0));
    let ds = of(Console::Ds, area, [0.0; 4]);
    let (main, second) = (at(&ds, Part::Main), at(&ds, Part::Second));
    assert_eq!(main.width, second.width);
    assert!(main.x.abs() < 0.01 && (second.right() - 1280.0).abs() < 0.01);
    let tall = of(Console::Ds, (800.0, 1280.0), [0.0; 4]);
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
    // Over the button beside, which it does not press.
    let (x, y) = middle(&hands.on, Part::Swap);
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
