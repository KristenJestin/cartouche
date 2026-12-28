//! The logos against a fake RomM, and a second fake for the server its addresses lead to. Here and
//! not beside the other tests, for that second server to be spoken to without encryption.

use std::path::Path;
use std::sync::Arc;

use cartouche_library::{Error, Game, Library, Source};
use serde_json::{Value, json};

use crate::fake::{Answer, FakeRomm};
use crate::romm::Romm;

/// The smallest PNG there is to make: one transparent pixel.
const LOGO: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 0, 2, 0, 0, 5, 0, 1,
    122, 94, 171, 63, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Another server, which has logos.
fn host() -> FakeRomm {
    let host = FakeRomm::start();
    host.instead(|_| Some(Answer::new(200, LOGO)));
    host
}

fn image(host: &FakeRomm, name: &str, kind: &str, region: &str) -> Value {
    let url = format!("{}/{name}", host.address);
    json!({ "url": url, "type": kind, "region": region })
}

fn server(regions: &[&str], launchbox: Value) -> FakeRomm {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", b"made up");
    let mut state = server.state();
    state.roms[0]["regions"] = json!(regions);
    state.roms[0]["launchbox_metadata"] = launchbox;
    drop(state);
    server
}

/// A RomM that may lead to another server without encryption, which only these tests have.
fn romm(server: &FakeRomm) -> Romm {
    let mut romm = Romm::open(&server.signed_in()).unwrap().unwrap();
    romm.plain_elsewhere = true;
    romm
}

/// The only game, once refreshed.
fn refreshed(source: &dyn Source, folder: &Path) -> Game {
    let library = Library::open(folder).unwrap();
    library.refresh(source).unwrap();
    library.games().pop().unwrap()
}

/// The paths asked to a server.
fn asked(server: &FakeRomm) -> Vec<String> {
    let requests = &server.state().requests;
    requests
        .iter()
        .map(|request| request.path.clone())
        .collect()
}

#[test]
fn a_game_with_several_logos_gives_the_one_of_its_region() {
    for (regions, there, wanted) in [
        (&["Europe"][..], &["Japan", "World", "Europe"][..], "Europe"),
        (&["USA"], &["World", "North America"], "North America"),
        (&["France", "Europe"], &["World", "Europe"], "Europe"),
        (&["Brazil"], &["Japan", "World"], "World"),
        (&[], &["Japan", "World"], "World"),
        (&["Europe"], &["Japan", ""], "Japan"),
    ] {
        let host = host();
        let mut images = vec![image(&host, "box.png", "Box - Front", "Europe")];
        for (at, region) in there.iter().enumerate() {
            images.push(image(&host, &format!("{at}.png"), "Clear Logo", region));
        }
        let server = server(regions, json!({ "images": images }));
        let folder = tempfile::tempdir().unwrap();
        let game = refreshed(&romm(&server), folder.path());
        assert!(game.logo.is_some(), "{regions:?} {there:?}");
        let at = there.iter().position(|region| *region == wanted).unwrap();
        assert_eq!(
            asked(&host),
            [format!("/{at}.png")],
            "{regions:?} {there:?}"
        );
    }
}

#[test]
fn a_game_without_a_logo_has_none_and_nothing_is_asked() {
    let local = |url| json!({ "url": url, "type": "Clear Logo", "region": "World" });
    let host = host();
    for launchbox in [
        Value::Null,
        json!({}),
        json!({ "images": null }),
        json!({ "images": [image(&host, "box.png", "Box - Front", "World")] }),
        json!({ "images": [
            local("file:///roms/logo.png"),
            local("launchbox-file://Images/logo.png"),
            json!({ "type": "Clear Logo" }),
        ] }),
    ] {
        let server = server(&[], launchbox.clone());
        let folder = tempfile::tempdir().unwrap();
        let romm = romm(&server);
        assert_eq!(refreshed(&romm, folder.path()).logo, None, "{launchbox}");
        assert_eq!(refreshed(&romm, folder.path()).logo, None, "{launchbox}");
        assert!(asked(&server).iter().all(|path| !path.contains("logo")));
    }
    assert!(asked(&host).is_empty());
}

#[test]
fn the_list_is_asked_with_what_the_providers_found() {
    let server = server(&[], Value::Null);
    romm(&server).list().unwrap();
    let asked = asked(&server);
    let list = asked.iter().find(|path| path.starts_with("/api/roms?"));
    assert!(list.unwrap().contains("with_provider_metadata=true"));
}

#[test]
fn the_token_does_not_leave_for_the_other_server() {
    let host = host();
    let logo = image(&host, "a b.png", "Clear Logo", "World");
    let server = server(&[], json!({ "images": [logo] }));
    let folder = tempfile::tempdir().unwrap();
    assert!(refreshed(&romm(&server), folder.path()).logo.is_some());
    let state = host.state();
    assert_eq!(state.requests.len(), 1);
    assert_eq!(state.requests[0].path, "/a%20b.png");
    assert!(!state.requests[0].headers.contains_key("authorization"));
}

#[test]
fn a_logo_is_not_followed_elsewhere_nor_fetched_without_encryption() {
    let further = host();
    let to = format!("{}/private.png", further.address);
    let host = FakeRomm::start();
    host.instead(move |_| Some(Answer::new(302, "").with("Location", &to)));
    let logo = image(&host, "logo.png", "Clear Logo", "World");
    let server = server(&[], json!({ "images": [logo] }));
    let folder = tempfile::tempdir().unwrap();
    let following = romm(&server);
    assert_eq!(refreshed(&following, folder.path()).logo, None);
    let key = following.list().unwrap().games[0].key;
    assert_eq!(following.logo(&key), Err(Error::Moved));
    assert!(asked(&further).is_empty());

    // As the app has it: an address without encryption is no logo at all.
    host.state().requests.clear();
    let strict = Romm::open(&server.signed_in()).unwrap().unwrap();
    assert_eq!(strict.list().unwrap().games[0].logo, None);
    assert_eq!(strict.logo(&key), Err(Error::NotFound));
    assert!(asked(&host).is_empty());
}

#[test]
fn a_refusal_of_the_other_server_does_not_sign_the_player_out() {
    let host = FakeRomm::start();
    host.instead(|_| Some(Answer::new(401, "")));
    let logo = image(&host, "logo.png", "Clear Logo", "World");
    let server = server(&[], json!({ "images": [logo] }));
    let romm = romm(&server);
    let key = romm.list().unwrap().games[0].key;
    assert_eq!(romm.logo(&key), Err(Error::Refused));
}

#[test]
fn a_logo_too_large_is_cut_short_and_the_game_stays() {
    let host = FakeRomm::start();
    host.instead(|_| Some(Answer::new(200, vec![0; (16 << 20) + 1])));
    let logo = image(&host, "logo.png", "Clear Logo", "World");
    let server = server(&[], json!({ "images": [logo] }));
    let romm = romm(&server);
    let key = romm.list().unwrap().games[0].key;
    assert_eq!(romm.logo(&key), Err(Error::TooLarge));
}

#[test]
fn the_other_provider_s_logo_comes_from_the_server_itself_without_the_token() {
    let server = server(&[], Value::Null);
    server.state().roms[0]["ss_metadata"] = json!({ "logo_path": "roms/1/7/logo/logo.png" });
    server.state().roms[0]["updated_at"] = json!("2026-01-02T03:04:05+00:00");
    server.instead(|request| {
        let is_logo = request.path.contains("/logo/");
        is_logo.then(|| Answer::new(200, LOGO))
    });
    let folder = tempfile::tempdir().unwrap();
    let romm = romm(&server);
    assert!(refreshed(&romm, folder.path()).logo.is_some());
    let state = server.state();
    let asked = state.requests.last().unwrap();
    assert!(
        asked
            .path
            .starts_with("/assets/romm/resources/roms/1/7/logo/logo.png?ts=")
    );
    assert!(!asked.headers.contains_key("authorization"));
}

#[test]
fn the_key_of_a_logo_changes_with_its_address() {
    let host = host();
    let key = |name: &str| {
        let logo = image(&host, name, "Clear Logo", "World");
        let server = server(&[], json!({ "images": [logo] }));
        romm(&server).list().unwrap().games.remove(0).logo.unwrap()
    };
    assert_eq!(key("1.png"), key("1.png"));
    assert_ne!(key("1.png"), key("2.png"));
}

#[test]
fn what_keeps_the_logo_is_the_same_for_any_source() {
    let host = host();
    let logo = image(&host, "logo.png", "Clear Logo", "World");
    let server = server(&[], json!({ "images": [logo] }));
    let folder = tempfile::tempdir().unwrap();
    let source = Arc::new(romm(&server));
    let kept = refreshed(&*source, folder.path()).logo.unwrap();
    drop((source, server, host));
    let library = Library::open(folder.path()).unwrap();
    assert_eq!(library.games()[0].logo.as_ref(), Some(&kept));
    assert!(kept.is_file());
}
