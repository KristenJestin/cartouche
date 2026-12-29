//! The logo while the game goes back to a moment, and when one is kept.

use cartouche_core::Cause;

use super::*;
use crate::logo::Face;
use crate::saves::SAVES_IN_GAME;
use crate::theme::motion::PATIENCE;

const GAME: (&str, &str) = ("Comet Drift.gba", "save=512\nwrite=20-28\npicture=scene");

/// The logo that is on top, where it is.
fn logo(phone: &Phone) -> [f32; 4] {
    let all = phone.screen.elements();
    let logo = all.iter().rfind(|each| each.key.as_deref() == Some("logo"));
    logo.expect("the logo").rect
}

#[test]
fn going_back_rewinds_once_it_lasts_and_the_list_stays_there() {
    let mut phone = Phone::playing(GAME, PORTRAIT);
    phone.back();
    phone.take_snapshot();
    phone.open_saves(SAVES_IN_GAME);
    let to = phone.entry(Cause::Asked).id;
    let face = |phone: &Phone| phone.screen.state.large_logo.pose().map(|pose| pose.face);
    assert_eq!(face(&phone), None);
    let goes = |phone: &mut Phone, to: Option<cartouche_core::EntryId>| {
        phone.update(|state, _| state.saves.as_mut().unwrap().pretend(to));
    };
    // It is there in time: nobody saw a thing.
    goes(&mut phone, Some(to.clone()));
    for _ in 0..(PATIENCE * 60.0) as u32 - 4 {
        phone.frame();
        assert_eq!(face(&phone), None);
    }
    goes(&mut phone, None);
    phone.settle();
    assert_eq!(face(&phone), None);

    goes(&mut phone, Some(to));
    phone.until("it rewinds", |phone| {
        matches!(face(phone), Some(Face::Tape(_)))
    });
    for window in [PORTRAIT, LANDSCAPE, DESKTOP] {
        phone.turn(window);
        let [x, y, wide, high] = logo(&phone);
        assert!(x > 0.0 && y > 0.0, "in {window:?}");
        assert!(x + wide < window.0 && y + high < window.1, "in {window:?}");
        assert!(wide > 50.0, "in {window:?}");
    }
    assert!(phone.shows("saves-screen"));
    // It goes on by itself, although the snapshot under it is still.
    assert!(phone.screen.next_wake().is_some());
    goes(&mut phone, None);
    assert_eq!(face(&phone), None);
}

#[test]
fn a_moment_that_is_kept_shows_its_picture_in_the_row_that_took_it() {
    let mut phone = Phone::playing(GAME, PORTRAIT);
    phone.back();
    // The one of the home, which is under the game.
    let logos = |phone: &Phone| {
        let all = phone.screen.elements().into_iter();
        all.filter(|each| each.key.as_deref() == Some("logo"))
            .count()
    };
    let before = logos(&phone);
    let face = |phone: &Phone| phone.play()?.kept_logo.pose().map(|pose| pose.face);
    for _ in 0..2 {
        phone.press("snapshot");
        phone.until("a flash", |phone| face(phone) == Some(Face::Flash));
        phone.until("its picture", |phone| face(phone) == Some(Face::Picture));
    }
    phone.settle();
    assert_eq!(face(&phone), Some(Face::Picture));
    assert_eq!(logos(&phone), before + 1);
    let [x, y, wide, high] = phone.place("snapshot");
    let (left, top) = (logo(&phone)[0], logo(&phone)[1]);
    assert!(left >= x - 2.0 && left + logo(&phone)[2] < x + wide);
    assert!(top > y - high / 2.0 && top < y + high / 2.0);
    // The next time the menu opens there is nothing to say of it.
    phone.press("resume-game");
    phone.back();
    phone.settle();
    assert!(phone.shows("snapshot"));
    assert_eq!(logos(&phone), before);
}
