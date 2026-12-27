use cartouche_app::app;
use rune::Env;

const PORTRAIT: (f32, f32) = (400.0, 800.0);
const LANDSCAPE: (f32, f32) = (800.0, 400.0);

fn assert_near(actual: Option<(f32, f32)>, expected: (f32, f32)) {
    let (x, y) = actual.expect("the app's name is on the screen");
    assert!(
        (x - expected.0).abs() < 1.0 && (y - expected.1).abs() < 1.0,
        "the name is at ({x}, {y}), not {expected:?}"
    );
}

#[test]
fn the_empty_screen_shows_the_name_of_the_app() {
    let mut runtime = app(None).headless_runtime(PORTRAIT, Env::default());
    runtime.frame(0.0);
    assert_near(runtime.find("app-name"), (200.0, 400.0));
}

#[test]
fn the_empty_screen_lays_itself_out_again_after_a_rotation() {
    let mut runtime = app(None).headless_runtime(PORTRAIT, Env::default());
    // The camera is at the top of the phone, then on its left side once the phone is turned.
    runtime.set_safe_area([40.0, 0.0, 0.0, 0.0]);
    runtime.frame(0.0);
    assert_near(runtime.find("app-name"), (200.0, 420.0));

    runtime.set_viewport(LANDSCAPE, 1.0);
    runtime.set_safe_area([0.0, 0.0, 0.0, 40.0]);
    runtime.frame(1.0 / 60.0);
    assert_near(runtime.find("app-name"), (420.0, 200.0));
}
