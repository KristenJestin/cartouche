//! This crate against a fake RomM, alone and under the library.

mod fake;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use cartouche_library::{
    Error, Game, Key, Library, NewMoment, NewSave, Place, SaveId, Source, Vault,
};
use cartouche_romm::{Answer, Device, Romm, Server, SignIn};
use fake::{Answer as Reply, COVER, DEVICE, FakeRomm, Memory, Player, TOKEN, rom, sha1_of};
use serde_json::{Value, json};

const PHONE: Device = Device {
    name: "Cartouche on a phone",
    platform: "Android",
    version: "0.1.0",
};

fn game_bytes(seed: u32) -> Vec<u8> {
    (0..100_000_u32)
        .flat_map(|i| (i ^ seed.wrapping_mul(0x9E37_79B9)).to_le_bytes())
        .collect()
}

fn romm(server: &FakeRomm) -> Arc<Romm> {
    Arc::new(Romm::open(&server.signed_in()).unwrap().unwrap())
}

fn sign_in(server: &FakeRomm, vault: &Arc<Memory>) -> SignIn {
    let server = Server::find(&server.address).unwrap();
    server.sign_in(&PHONE, vault.clone()).unwrap()
}

fn only(library: &Library) -> Game {
    let games = library.games();
    assert_eq!(games.len(), 1, "{games:?}");
    games.into_iter().next().unwrap()
}

fn bytes(game: &Game) -> Vec<u8> {
    match &game.place {
        Place::OnDevice { file, .. } => std::fs::read(file).unwrap(),
        Place::Elsewhere { .. } => panic!("{game:?} is not on the device"),
    }
}

fn files_under(folder: &Path) -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            files.push(std::fs::read(path).unwrap());
        }
    }
    files
}

// Signing in.

#[test]
fn sign_in_with_a_code_confirmed_in_the_browser() {
    let server = FakeRomm::start();
    let vault = Arc::new(Memory::default());
    let mut sign_in = sign_in(&server, &vault);
    assert_eq!(sign_in.code(), "K7QX2MPA");
    assert_eq!(
        sign_in.page(),
        format!("{}/pair/device?user_code=K7QX2MPA", server.address)
    );
    let answer = sign_in.check().unwrap();
    assert!(
        matches!(answer, Answer::Waiting(time) if time == Duration::from_secs(5)),
        "{answer:?}"
    );
    assert!(vault.read().unwrap().is_none());

    server.state().player = Player::Accepts;
    let Answer::SignedIn(romm) = sign_in.check().unwrap() else {
        panic!("the player accepted");
    };
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    assert_eq!(romm.list().unwrap().games.len(), 1);
    // The next launch reads it from the vault, and asks nothing again.
    let vault: Arc<dyn Vault> = vault;
    let again = Romm::open(&vault).unwrap().unwrap();
    assert_eq!(again.list().unwrap().games.len(), 1);
    again.sign_out(&vault).unwrap();
    assert!(Romm::open(&vault).unwrap().is_none());
}

#[test]
fn a_refused_or_forgotten_code_says_so() {
    let server = FakeRomm::start();
    let vault = Arc::new(Memory::default());
    let mut sign_in = sign_in(&server, &vault);
    server.state().player = Player::Denies;
    assert!(matches!(sign_in.check(), Ok(Answer::Denied)));
    server.state().player = Player::Forgets;
    assert!(matches!(sign_in.check(), Ok(Answer::Expired)));
    assert!(vault.read().unwrap().is_none());
}

#[test]
fn a_server_that_asks_for_calm_is_asked_less_often() {
    let server = FakeRomm::start();
    let mut sign_in = sign_in(&server, &Arc::new(Memory::default()));
    server.instead(|_| Some(Reply::detail(400, "slow_down")));
    let answer = sign_in.check().unwrap();
    assert!(
        matches!(answer, Answer::Waiting(time) if time == Duration::from_secs(10)),
        "{answer:?}"
    );
    server.instead(|_| Some(Reply::detail(429, "Too many polling attempts.")));
    let answer = sign_in.check().unwrap();
    assert!(
        matches!(answer, Answer::Waiting(time) if time == Duration::from_secs(15)),
        "{answer:?}"
    );
}

#[test]
fn signing_in_again_is_the_same_device() {
    let server = FakeRomm::start();
    server.state().player = Player::Accepts;
    let vault = Arc::new(Memory::default());
    for _ in 0..2 {
        sign_in(&server, &vault).check().unwrap();
    }
    let state = server.state();
    let names: Vec<Value> = state
        .requests
        .iter()
        .filter(|request| request.path == "/api/auth/device/init")
        .map(|request| serde_json::from_slice::<Value>(&request.body).unwrap())
        .map(|sent| sent["client_device_identifier"].clone())
        .collect();
    assert_eq!(names.len(), 2);
    assert_eq!(names[0], names[1]);
}

/// Signs in to this server, or to another name of it.
fn signs_in(server: &FakeRomm, address: &str, vault: &Arc<Memory>) -> Romm {
    server.state().player = Player::Accepts;
    let device = Device {
        name: "Cartouche on a phone",
        platform: "Android",
        version: "0.1.0",
    };
    let found = Server::find(address).unwrap();
    let Answer::SignedIn(romm) = found
        .sign_in(&device, vault.clone())
        .unwrap()
        .check()
        .unwrap()
    else {
        panic!("the player accepted");
    };
    *romm
}

#[test]
fn an_account_is_the_player_whatever_the_address_and_the_install() {
    let server = FakeRomm::start();
    let vault = Arc::new(Memory::default());
    let account = signs_in(&server, &server.address, &vault).account();
    assert!(account.is_some());
    {
        let state = server.state();
        let init = |request: &&fake::Request| request.path == "/api/auth/device/init";
        let init = state.requests.iter().find(init).unwrap();
        let sent: Value = serde_json::from_slice(&init.body).unwrap();
        let scopes = sent["requested_scopes"].as_array().unwrap();
        assert!(scopes.contains(&"me.read".into()), "{scopes:?}");
    }
    // The next launch asks nothing.
    let asked = server.state().requests.len();
    let kept: Arc<dyn Vault> = vault.clone();
    let opened = Romm::open(&kept).unwrap().unwrap();
    assert_eq!(opened.account(), account);
    assert_eq!(server.state().requests.len(), asked);

    let elsewhere = server.address.replace("127.0.0.1", "localhost");
    assert_eq!(signs_in(&server, &elsewhere, &vault).account(), account);
    // Another install is another device for the server.
    server.state().device = "another-device".into();
    let new = Arc::new(Memory::default());
    assert_eq!(signs_in(&server, &server.address, &new).account(), account);
    // They changed their name.
    server.state().user["username"] = "someone".into();
    let new = Arc::new(Memory::default());
    assert_eq!(signs_in(&server, &server.address, &new).account(), account);
}

#[test]
fn two_players_or_two_servers_are_two_accounts() {
    let (server, other) = (FakeRomm::start(), FakeRomm::start());
    let account = |server: &FakeRomm| {
        let vault = Arc::new(Memory::default());
        signs_in(server, &server.address, &vault).account().unwrap()
    };
    let first = account(&server);
    // The first player of every server has the same id, and here the same name.
    assert_eq!(server.state().user["id"], other.state().user["id"]);
    assert_eq!(
        server.state().user["username"],
        other.state().user["username"]
    );
    assert_ne!(first, account(&other));
    let since = server.state().user["created_at"].clone();
    server.state().user = fake::user(2, 0);
    server.state().user["created_at"] = since;
    assert_ne!(first, account(&server));
}

#[test]
fn a_server_that_does_not_say_who_the_player_is_is_asked_later() {
    let server = FakeRomm::start();
    let busy = |request: &fake::Request| {
        (request.path == "/api/users/me").then(|| Reply::detail(503, "Busy"))
    };
    server.instead(busy);
    let vault = Arc::new(Memory::default());
    let romm = signs_in(&server, &server.address, &vault);
    assert_eq!(romm.account(), None);
    let vault: Arc<dyn Vault> = vault;
    let romm = Romm::open(&vault).unwrap().unwrap();
    assert_eq!(romm.account(), None);
    assert_eq!(romm.ask_account(), Err(Error::Unavailable));
    server.state().instead = None;
    romm.ask_account().unwrap();
    let account = romm.account();
    assert!(account.is_some());
    romm.keep_account(&vault).unwrap();
    assert_eq!(Romm::open(&vault).unwrap().unwrap().account(), account);

    // Known from the last sign-in of this device: it is not asked again.
    server.instead(busy);
    let kept = Arc::new(Memory(std::sync::Mutex::new(vault.read().unwrap())));
    let again = signs_in(&server, &server.address, &kept);
    assert_eq!(again.account(), account);
    // What an old sign-in learns late does not go to the one that took its place.
    server.state().device = "another-device".into();
    let new = signs_in(&server, &server.address, &kept);
    assert_eq!(new.account(), None);
    romm.keep_account(&(kept.clone() as Arc<dyn Vault>))
        .unwrap();
    let kept: Arc<dyn Vault> = kept;
    assert_eq!(Romm::open(&kept).unwrap().unwrap().account(), None);
}

#[test]
fn a_sign_in_that_may_not_ask_is_named_after_its_device() {
    let server = FakeRomm::start();
    let before = Romm::open(&server.signed_in()).unwrap().unwrap();
    assert_eq!(before.account(), Some(before.device_account()));
    server.state().may_ask_who = false;
    let vault = Arc::new(Memory::default());
    let refused = signs_in(&server, &server.address, &vault);
    assert_eq!(refused.account(), before.account());
    refused.ask_account().unwrap();
    let state = server.state();
    let asks_who = |request: &fake::Request| request.path == "/api/users/me";
    assert!(!state.requests.iter().any(asks_who));
    drop(state);
    // The next sign-in says that both names are of the same player.
    server.state().may_ask_who = true;
    let known = signs_in(&server, &server.address, &vault);
    assert_ne!(known.account(), before.account());
    assert_eq!(Some(known.device_account()), before.account());
}

#[test]
fn an_expired_token_asks_to_sign_in_again_and_loses_nothing() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let romm = romm(&server);
    library.refresh(&*romm).unwrap();
    let key = only(&library).key;
    library.download(romm.clone(), &key).wait().unwrap();
    let before = library.games();

    server.state().token_is_good = false;
    assert_eq!(library.refresh(&*romm), Err(Error::SignedOut));
    assert_eq!(romm.saves(&key), Err(Error::SignedOut));
    assert_eq!(library.games(), before);
    assert_eq!(bytes(&before[0]), game_bytes(1));
}

// The games.

#[test]
fn only_the_gba_and_ds_games_are_listed_and_the_others_refused_in_plain_words() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    server.has(8, "Low Tide.nds", &game_bytes(2));
    {
        let mut state = server.state();
        state.roms.push(rom(9, 3, "Other Console.zip", 10));
        state.roms.push(rom(10, 1, "Small Garden.7z", 10));
        let mut gone = rom(11, 1, "Gone.gba", 10);
        gone["missing_from_fs"] = json!(true);
        state.roms.push(gone);
        let mut several = rom(12, 2, "Several.zip", 10);
        several["files"][0]["archive_members"] = json!([
            { "name": "a.nds", "sha1_hash": sha1_of(b"a") },
            { "name": "b.nds", "sha1_hash": sha1_of(b"b") },
        ]);
        state.roms.push(several);
    }
    let listing = romm(&server).list().unwrap();
    let titles: Vec<&str> = listing.games.iter().map(|game| &*game.title).collect();
    assert_eq!(titles, ["Comet Drift", "Low Tide"]);
    let refused: Vec<String> = listing
        .refused
        .iter()
        .map(|refused| format!("{}: {}", refused.name, refused.why))
        .collect();
    assert_eq!(
        refused,
        [
            "Small Garden.7z: this is not a game: the server has no .gba, .nds or .zip file of it",
            "Several.zip: this is not a game: the zip holds several games",
        ]
    );
}

#[test]
fn a_long_list_is_read_page_after_page() {
    let server = FakeRomm::start();
    for id in 0..1203 {
        let game = rom(id, 1, &format!("Game {id}.gba"), 10);
        server.state().roms.push(game);
    }
    assert_eq!(romm(&server).list().unwrap().games.len(), 1203);
}

#[test]
fn a_cut_download_is_resumed_where_it_stopped() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let romm = romm(&server);
    library.refresh(&*romm).unwrap();
    let key = only(&library).key;
    server.state().cut_next_file = Some(150_000);
    assert_eq!(library.download(romm.clone(), &key).wait(), Err(Error::Cut));
    library.download(romm, &key).wait().unwrap();
    assert_eq!(bytes(&only(&library)), game_bytes(1));
    let state = server.state();
    let last = state.requests.last().unwrap();
    let range = last.headers.get("range").unwrap();
    let from: u64 = range[6..range.len() - 1].parse().unwrap();
    assert!((1..=150_000).contains(&from), "{range}");
}

#[test]
fn a_file_with_a_wrong_hash_is_refused() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    server.state().files.insert(1007, game_bytes(2));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let romm = romm(&server);
    library.refresh(&*romm).unwrap();
    let key = only(&library).key;
    let refused = library.download(romm, &key).wait();
    assert_eq!(refused, Err(Error::WrongFile));
    assert!(matches!(only(&library).place, Place::Elsewhere { .. }));
}

#[test]
fn a_file_replaced_by_a_shorter_one_is_taken_from_its_start() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let key = romm.list().unwrap().games[0].key;
    server.state().files.insert(1007, b"short".to_vec());
    let mut body = romm.game(&key, 100_000).unwrap();
    assert_eq!(body.from, 0);
    let mut read = Vec::new();
    body.bytes.read_to_end(&mut read).unwrap();
    assert_eq!(read, b"short");
}

#[test]
fn the_covers_come_from_the_server_itself_without_the_token() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&*romm(&server)).unwrap();
    let cover = only(&library).cover.unwrap();
    assert_eq!(std::fs::read(cover).unwrap(), COVER);
    let state = server.state();
    let asked = state.requests.last().unwrap();
    assert!(asked.path.starts_with("/assets/romm/resources/"));
    assert!(!asked.headers.contains_key("authorization"));
}

#[test]
fn a_name_given_by_the_server_leads_nowhere_on_the_device() {
    let server = FakeRomm::start();
    let name = "../../../escape\u{202e}abg.gba";
    server.has(7, name, &game_bytes(1));
    server.state().roms[0]["name"] = json!("\u{1b}[31mComet\nDrift");
    let folder = tempfile::tempdir().unwrap();
    let inside = folder.path().join("a/b/c/library");
    let library = Library::open(&inside).unwrap();
    let romm = romm(&server);
    library.refresh(&*romm).unwrap();
    let game = only(&library);
    assert_eq!(game.title, "[31mCometDrift");
    library.download(romm, &game.key).wait().unwrap();
    let Place::OnDevice { file, .. } = only(&library).place else {
        panic!("it was downloaded");
    };
    assert_eq!(file.parent().unwrap(), inside.join("games"));
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
}

// The network, and servers that do not behave.

#[test]
fn without_network_the_error_is_offline_and_the_library_stays() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&*romm(&server)).unwrap();
    let before = library.games();

    // A port nobody listens to.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let nobody = format!("http://{port}");
    assert_eq!(Server::find(&nobody).unwrap_err(), Error::Offline);
    let kept = json!({ "address": nobody, "token": TOKEN, "device": DEVICE, "install": "a" });
    let vault: Arc<dyn Vault> = Arc::new(Memory::default());
    let secret = cartouche_library::Secret::new(kept.to_string());
    vault.write(&secret).unwrap();
    let nobody = Romm::open(&vault).unwrap().unwrap();
    assert_eq!(library.refresh(&nobody), Err(Error::Offline));
    assert_eq!(library.games(), before);
}

#[test]
fn a_server_that_answers_nonsense_changes_nothing() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    let romm = romm(&server);
    library.refresh(&*romm).unwrap();
    let before = library.games();
    let nonsense: [fn() -> Reply; 5] = [
        || Reply::new(200, "<html>Welcome to the hotel's network</html>"),
        || Reply::new(200, "{\"items\": 3}"),
        || Reply::new(200, "[{\"id\": \"one\", \"slug\": null}]"),
        || Reply::new(200, vec![0xFF; 1000]),
        || Reply::new(299, ""),
    ];
    for answer in nonsense {
        server.instead(move |_| Some(answer()));
        for error in [
            library.refresh(&*romm).unwrap_err(),
            Server::find(&server.address).unwrap_err(),
        ] {
            assert!(matches!(error, Error::Nonsense(_)), "{error:?}");
        }
    }
    server.instead(|_| Some(Reply::detail(503, "Down")));
    assert_eq!(library.refresh(&*romm), Err(Error::Unavailable));
    assert_eq!(library.games(), before);
}

#[test]
fn a_list_without_an_end_is_not_listened_to() {
    let server = FakeRomm::start();
    let page: Vec<Value> = (0..500).map(|id| rom(id, 1, "Again.gba", 10)).collect();
    let page = json!({ "items": page }).to_string();
    server.instead(move |request| {
        let is_list = request.path.starts_with("/api/roms");
        is_list.then(|| Reply::new(200, page.clone()))
    });
    let endless = romm(&server).list();
    assert_eq!(endless, Err(Error::Nonsense("a list without an end")));
}

#[test]
fn what_does_not_even_speak_http_is_nonsense() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 1024]);
        let _ = stream.write_all(b"220 mail.example ready\r\n\r\n");
    });
    let error = Server::find(&address).unwrap_err();
    assert!(matches!(error, Error::Nonsense(_)), "{error:?}");
}

#[test]
fn the_token_never_follows_to_another_host() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let other = FakeRomm::start();
    let to = other.address.clone();
    server.instead(move |request| {
        let to = format!("{to}{}", request.path);
        Some(Reply::new(307, "").with("Location", &to))
    });
    let save = NewSave {
        id: id(1),
        bytes: b"made up",
        made: UNIX_EPOCH,
    };
    assert_eq!(romm.list(), Err(Error::Moved));
    assert_eq!(romm.game(&game, 0).unwrap_err(), Error::Moved);
    assert_eq!(romm.cover(&game), Err(Error::Moved));
    assert_eq!(romm.send_save(&game, &save), Err(Error::Moved));
    assert_eq!(Server::find(&server.address).unwrap_err(), Error::Moved);
    assert!(other.state().requests.is_empty());
}

#[test]
fn the_api_says_whether_the_address_is_encrypted() {
    let server = FakeRomm::start();
    let found = Server::find(&server.address).unwrap();
    assert!(!found.is_encrypted());
    assert_eq!(found.address(), server.address);
    assert!(!romm(&server).is_encrypted());
}

// The saves.

#[test]
fn the_saves_are_listed_and_fetched() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    server.has_save(3, 7, "Comet Drift.srm", b"first");
    server.has_save(4, 7, "Comet Drift 2.srm", b"other");
    server.has_save(5, 8, "Another game.srm", b"not it");
    let game = romm(&server).list().unwrap().games[0].key;
    // After a launch: only the key of the game is known.
    let romm = romm(&server);
    let saves = romm.saves(&game).unwrap();
    assert_eq!(saves.len(), 2);
    let save = &saves[0];
    assert_eq!(save.made, UNIX_EPOCH + Duration::from_secs(1_767_323_045));
    assert_eq!((save.size, &*save.file_name), (5, "Comet Drift.srm"));
    assert_eq!(save.origin.as_deref(), Some("A handheld"));
    assert_eq!(save.emulator.as_deref(), Some("mgba"));
    assert_eq!(romm.save(&game, &save.key).unwrap(), b"first");
}

#[test]
fn a_save_changed_on_the_server_is_another_save() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    server.has_save(3, 7, "Comet Drift.srm", b"first");
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let before = romm.saves(&game).unwrap()[0].key;
    server.state().saves.clear();
    server.has_save(3, 7, "Comet Drift.srm", b"later");
    // Same place, same size, other bytes: never given as the first one.
    assert_eq!(romm.save(&game, &before), Err(Error::WrongFile));
    assert_ne!(romm.saves(&game).unwrap()[0].key, before);
}

#[test]
fn a_save_sent_never_replaces_another() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    server.has_save(3, 7, "Comet Drift.sav", b"theirs");
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let made = UNIX_EPOCH + Duration::from_secs(1_750_000_000);
    // Two of the same second, as two devices that played apart may send.
    for bytes in [b"mine", b"your"] {
        let id = id(bytes[0]);
        let sent = romm.send_save(&game, &NewSave { id, bytes, made });
        let sent = sent.unwrap();
        assert_eq!(sent.id, Some(id));
        assert_eq!(sent.made, made, "when it was made, not when it arrived");
        assert_eq!(sent.origin.as_deref(), Some("This one"));
        assert_eq!(romm.save(&game, &sent.key).unwrap(), bytes);
    }
    let state = server.state();
    let kept: Vec<&[u8]> = state.saves.iter().map(|(_, bytes)| &**bytes).collect();
    assert_eq!(kept, [&b"theirs"[..], b"mine", b"your"]);
}

fn id(n: u8) -> SaveId {
    format!("{n:032x}").parse().unwrap()
}

#[test]
fn a_save_of_ours_that_another_app_wrote_over_is_theirs_and_stays() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let made = UNIX_EPOCH + Duration::from_secs(1_750_000_000);
    let ours = NewSave {
        id: id(1),
        bytes: b"ours",
        made,
    };
    romm.send_save(&game, &ours).unwrap();
    // Same line on the server, same name, other bytes.
    let name = {
        let mut state = server.state();
        let name = state.saves[0].0["file_name"].as_str().unwrap().to_owned();
        state.saves.clear();
        name
    };
    assert!(
        name.len() <= 255 && name.contains(&id(1).to_string()),
        "{name}"
    );
    server.has_save(500, 7, &name, b"theirs");
    let theirs = &romm.saves(&game).unwrap()[0];
    assert_eq!(theirs.id, None);
    assert_ne!(
        theirs.made, made,
        "the time of the bytes that are no longer there"
    );
    // Tried again, as after a cut: neither replaces the other.
    assert_eq!(romm.send_save(&game, &ours).unwrap().id, Some(id(1)));
    let state = server.state();
    let kept: Vec<&[u8]> = state.saves.iter().map(|(_, bytes)| &**bytes).collect();
    assert_eq!(kept, [&b"theirs"[..], b"ours"]);
}

#[test]
fn the_name_of_a_save_fits_on_any_disk() {
    let server = FakeRomm::start();
    server.has(
        7,
        &format!("{}.gba", "\u{1F3AE}".repeat(60)),
        &game_bytes(1),
    );
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    send(&romm, &game, b"a", 1_750_000_000);
    let state = server.state();
    let name = state.saves[0].0["file_name"].as_str().unwrap();
    assert!(name.len() <= 255, "{}", name.len());
}

/// Sends these bytes, made at this second, and gives the second the save there says.
fn send(romm: &Romm, game: &Key, bytes: &[u8], seconds: u64) -> u64 {
    let made = UNIX_EPOCH + Duration::from_secs(seconds);
    let id = id(seconds as u8);
    let sent = romm.send_save(game, &NewSave { id, bytes, made }).unwrap();
    sent.made.duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[test]
fn a_save_sent_again_after_going_back_is_a_new_save() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    assert_eq!(send(&romm, &game, b"a", 100), 100);
    assert_eq!(send(&romm, &game, b"b", 200), 200);
    assert_eq!(send(&romm, &game, b"a", 300), 300);
    let saves = romm.saves(&game).unwrap();
    assert_eq!(saves.len(), 3);
    let newest = saves.iter().max_by_key(|save| save.made).unwrap();
    assert_eq!(romm.save(&game, &newest.key).unwrap(), b"a");
}

#[test]
fn the_same_save_sent_twice_is_one_save() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    // The newest there already holds these bytes.
    assert_eq!(send(&romm, &game, b"a", 100), 100);
    assert_eq!(send(&romm, &game, b"a", 150), 100);
    // Tried again after a cut, while another one arrived.
    assert_eq!(send(&romm, &game, b"b", 200), 200);
    assert_eq!(send(&romm, &game, b"a", 100), 100);
    assert_eq!(server.state().saves.len(), 2);
}

#[test]
fn a_server_that_refuses_a_save_or_has_a_newer_one_says_so() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.gba", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let save = NewSave {
        id: id(1),
        bytes: b"mine",
        made: UNIX_EPOCH,
    };
    for (status, error) in [
        (403, Error::Refused),
        (409, Error::Conflict),
        (413, Error::TooLarge),
        (500, Error::Unavailable),
    ] {
        server.instead(move |request| {
            (request.method == "POST").then(|| Reply::detail(status, "no"))
        });
        assert_eq!(romm.send_save(&game, &save), Err(error));
    }
    assert!(server.state().saves.is_empty());
}

fn moment(n: u8, bytes: &[u8]) -> NewMoment<'_> {
    NewMoment {
        id: id(n),
        bytes,
        made: UNIX_EPOCH + Duration::from_secs(u64::from(n)),
        emulator: ("melonDS DS", "1.4.0"),
    }
}

#[test]
fn a_moment_is_sent_once_and_replaces_nothing() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.nds", &game_bytes(1));
    server.has_state(3, 7, "Comet Drift.state", b"of another app");
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    let sent = romm.send_moment(&game, &moment(1, b"PK one")).unwrap();
    assert_eq!((sent.id, sent.size), (Some(id(1)), 6));
    // The same bytes at another moment are another one.
    romm.send_moment(&game, &moment(2, b"PK one")).unwrap();
    // The answer was lost: it is found there.
    server.state().loses_next_answer = true;
    let lost = romm.send_moment(&game, &moment(3, b"PK three"));
    assert!(lost.is_err(), "{lost:?}");
    let again = romm.send_moment(&game, &moment(3, b"PK three")).unwrap();
    assert_eq!(again.id, Some(id(3)));

    let state = server.state();
    assert_eq!(state.states.len(), 4);
    assert_eq!(state.states[0].1, b"of another app");
    assert_eq!(state.states[1].0["emulator"], "cartouche");
    assert_eq!(state.states[1].0["core"], "melonDS DS");
    let posts = state.requests.iter().filter(|r| r.method == "POST");
    let posts: Vec<_> = posts.collect();
    assert_eq!(posts.len(), 3);
    assert_eq!(posts[0].query("core_version"), Some("1.4.0"));
    assert_eq!(posts[0].query("device_id"), Some(fake::DEVICE));
    assert!(posts[0].query("emulator_version").is_some());
    // Reading marks nothing as read there, and nothing is ever taken away.
    assert!(
        state
            .requests
            .iter()
            .all(|r| r.method == "GET" || r.method == "POST")
    );
}

#[test]
fn the_moments_say_when_they_were_made_and_where() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.nds", &game_bytes(1));
    server.has_state(3, 7, "Comet Drift.state", b"of another app");
    server.state().states[0].0["core"] = json!("DeSmuME");
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    romm.send_moment(&game, &moment(9, b"PK ours")).unwrap();

    let moments = romm.moments(&game).unwrap();
    assert_eq!(moments.len(), 2);
    assert_eq!(moments[0].id, None);
    assert_eq!(moments[0].origin.as_deref(), Some("A handheld"));
    assert_eq!(moments[0].emulator.as_deref(), Some("melonds"));
    assert_eq!(moments[0].core.as_deref(), Some("DeSmuME"));
    let bytes = romm.moment(&game, &moments[0].key).unwrap();
    assert_eq!(bytes, b"of another app");
    assert_eq!(moments[1].id, Some(id(9)));
    assert_eq!(moments[1].made, UNIX_EPOCH + Duration::from_secs(9));
    assert_eq!(moments[1].origin.as_deref(), Some("This one"));
    assert_eq!(moments[1].emulator, None);
    assert_eq!(romm.moment(&game, &moments[1].key).unwrap(), b"PK ours");
    // The saves are others.
    assert!(romm.saves(&game).unwrap().is_empty());

    // The names of the devices are a nicety.
    server.instead(|request| {
        request
            .path
            .contains("/devices")
            .then(|| Reply::detail(403, "no"))
    });
    let romm = self::romm(&server);
    let moments = romm.moments(&game).unwrap();
    assert_eq!(moments[0].origin, None);
    assert_eq!(moments[1].emulator.as_deref(), Some("Cartouche"));
}

#[test]
fn a_server_that_refuses_a_moment_says_so() {
    let server = FakeRomm::start();
    server.has(7, "Comet Drift.nds", &game_bytes(1));
    let romm = romm(&server);
    let game = romm.list().unwrap().games[0].key;
    for (status, error) in [(403, Error::Refused), (413, Error::TooLarge)] {
        server.instead(move |request| {
            (request.method == "POST").then(|| Reply::detail(status, "no"))
        });
        assert_eq!(romm.send_moment(&game, &moment(1, b"PK")), Err(error));
    }
}

// What must stay inside.

#[test]
fn neither_the_token_nor_anything_of_the_server_shows() {
    let server = FakeRomm::start();
    server.state().player = Player::Accepts;
    server.has(777_001, "Comet Drift.gba", &game_bytes(1));
    server.has_save(888_001, 777_001, "Comet Drift.srm", b"first");
    let vault = Arc::new(Memory::default());
    let found = Server::find(&server.address).unwrap();
    let mut sign_in = found.sign_in(&PHONE, vault.clone()).unwrap();
    let mut shown = format!("{found:?} {sign_in:?} {:?}", vault.read());
    let Answer::SignedIn(romm) = sign_in.check().unwrap() else {
        panic!("the player accepted");
    };
    let romm: Arc<Romm> = Arc::from(romm);
    let folder = tempfile::tempdir().unwrap();
    let library = Library::open(folder.path()).unwrap();
    library.refresh(&*romm).unwrap();
    let key = only(&library).key;
    library.download(romm.clone(), &key).wait().unwrap();
    let saves = romm.saves(&key).unwrap();
    shown += &format!("{romm:?} {:?} {:?} {saves:?}", vault.read(), romm.list());
    server.state().token_is_good = false;
    shown += &format!("{:?} {}", romm.list(), romm.list().unwrap_err());
    for file in files_under(folder.path()) {
        shown += &String::from_utf8_lossy(&file);
    }
    let host = server.address.strip_prefix("http://").unwrap();
    for secret in [
        TOKEN,
        DEVICE,
        host,
        "777001",
        "778001",
        "888001",
        "/assets/romm",
    ] {
        assert!(!shown.contains(secret), "{secret} shows");
    }
}
