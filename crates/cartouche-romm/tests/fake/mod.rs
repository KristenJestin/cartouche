//! A RomM made for the tests, on this machine only. It does what the source of RomM 5.5.2 does for
//! the few pages this crate asks for, its bad habits included: a save sent under the name of
//! another takes its place, and the saves of a game that is gone are an empty list.
#![allow(dead_code, reason = "each program of tests uses a part of it")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use cartouche_library::{Error, Secret, Vault};
use serde_json::{Value, json};
use sha1::Digest;

pub const TOKEN: &str = "rmm_made_up_token_0123456789";
pub const DEVICE: &str = "7c1e0a52-0000-4000-8000-00000000d0d0";
const DEVICE_CODE: &str = "made-up-device-code";
pub const COVER: &[u8] = b"\x89PNG\r\n\x1a\nmade up";

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn query(&self, name: &str) -> Option<&str> {
        let (_, query) = self.path.split_once('?')?;
        let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        pairs.find(|(key, _)| *key == name).map(|(_, value)| value)
    }
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The connection stops after this many bytes of the body.
    pub cut_after: Option<usize>,
}

impl Answer {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Answer {
            status,
            headers: Vec::new(),
            body: body.into(),
            cut_after: None,
        }
    }

    pub fn json(status: u16, body: &Value) -> Self {
        Self::new(status, body.to_string())
    }

    pub fn detail(status: u16, detail: &str) -> Self {
        Self::json(status, &json!({ "detail": detail }))
    }

    pub fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// What the player did on the server's page.
#[derive(Clone, Copy, PartialEq)]
pub enum Player {
    Thinks,
    Accepts,
    Denies,
    Forgets,
}

type Instead = Box<dyn Fn(&Request) -> Option<Answer> + Send>;

pub struct State {
    pub player: Player,
    pub token_is_good: bool,
    /// The player who is signed in: of the first of this server, unless a test says another.
    pub user: Value,
    /// What the server calls the device that signs in.
    pub device: String,
    /// Whether the token may ask who the player is.
    pub may_ask_who: bool,
    pub roms: Vec<Value>,
    pub files: HashMap<u64, Vec<u8>>,
    pub saves: Vec<(Value, Vec<u8>)>,
    /// The snapshots, which RomM calls states.
    pub states: Vec<(Value, Vec<u8>)>,
    pub cut_next_file: Option<usize>,
    /// The next save sent is kept, and the answer that says so never arrives.
    pub loses_next_answer: bool,
    /// How many saves were ever sent.
    pub uploads: u64,
    pub requests: Vec<Request>,
    /// Answers first, when it has something to say.
    pub instead: Option<Instead>,
}

pub struct FakeRomm {
    pub address: String,
    state: Arc<Mutex<State>>,
}

impl FakeRomm {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State {
            player: Player::Thinks,
            token_is_good: true,
            user: user(1, SERVERS.fetch_add(1, Ordering::Relaxed)),
            device: DEVICE.to_owned(),
            may_ask_who: true,
            roms: Vec::new(),
            files: HashMap::new(),
            saves: Vec::new(),
            states: Vec::new(),
            cut_next_file: None,
            loses_next_answer: false,
            uploads: 0,
            requests: Vec::new(),
            instead: None,
        }));
        let shared = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = shared.clone();
                thread::spawn(move || serve(stream, &shared));
            }
        });
        Self { address, state }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn instead(&self, answer: impl Fn(&Request) -> Option<Answer> + Send + 'static) {
        self.state().instead = Some(Box::new(answer));
    }

    /// A vault that already holds a sign-in to this server, from before the app asked who the
    /// player is.
    pub fn signed_in(&self) -> Arc<dyn Vault> {
        let kept = json!({
            "address": self.address, "token": TOKEN, "device": DEVICE, "install": "made-up",
        });
        Arc::new(Memory(Mutex::new(Some(Secret::new(kept.to_string())))))
    }

    /// Puts a game on the server, as its scan writes it.
    pub fn has(&self, id: u64, name: &str, bytes: &[u8]) {
        let mut state = self.state();
        let platform = if name.ends_with(".nds") { 2 } else { 1 };
        let mut rom = rom(id, platform, name, bytes.len());
        rom["files"][0]["sha1_hash"] = json!(sha1_of(bytes));
        state.roms.push(rom);
        state.files.insert(id + 1000, bytes.to_vec());
    }

    /// The game was removed, then found again by a scan: it is a new one, and its saves without a
    /// slot are gone.
    pub fn scans_again(&self, old: u64, new: u64) {
        let mut state = self.state();
        for rom in state.roms.iter_mut().filter(|rom| rom["id"] == old) {
            rom["id"] = json!(new);
        }
        state.saves.retain(|(save, _)| save["rom_id"] != old);
    }

    /// The server's own time of a save, in seconds since 1970, of less than an hour.
    pub fn dates(&self, id: u64, seconds: u64) {
        let time = format!(
            "1970-01-01T00:{:02}:{:02}+00:00",
            seconds / 60,
            seconds % 60
        );
        let mut state = self.state();
        let save = state.saves.iter_mut().find(|(save, _)| save["id"] == id);
        save.unwrap().0["updated_at"] = json!(time);
    }

    pub fn has_save(&self, id: u64, rom: u64, name: &str, bytes: &[u8]) {
        let save = save(id, rom, name, bytes, Some("other-device"));
        self.state().saves.push((save, bytes.to_vec()));
    }

    /// One that another app sent.
    pub fn has_state(&self, id: u64, rom: u64, name: &str, bytes: &[u8]) {
        let state = state(id, rom, name, bytes, Some("other-device"));
        self.state().states.push((state, bytes.to_vec()));
    }
}

/// How many servers there were: no two were set up at the same time.
static SERVERS: AtomicU64 = AtomicU64::new(0);

/// A player who came to the server this many seconds after a day long ago. They all have the same
/// name.
pub fn user(id: u64, after: u64) -> Value {
    let (minutes, seconds) = (after / 60, after % 60);
    json!({
        "id": id, "username": "player", "role": "viewer", "last_active": null,
        "created_at": format!("2025-01-02T03:{minutes:02}:{seconds:02}.123456+00:00"),
    })
}

pub fn rom(id: u64, platform: u64, name: &str, size: usize) -> Value {
    let stem = name.rsplit_once('.').unwrap().0;
    json!({
        "id": id, "platform_id": platform, "name": stem, "fs_name": name, "fs_name_no_ext": stem,
        "path_cover_large": format!("/assets/romm/resources/roms/{platform}/{id}/cover/big.png?ts=2026-01-02 03:04:05+00:00"),
        "url_cover": "https://elsewhere.example/cover.png",
        "missing_from_fs": false, "is_physical": false,
        "files": [{
            "id": id + 1000, "rom_id": id, "file_name": name,
            "full_path": format!("roms/{platform}/{name}"),
            "file_size_bytes": size, "sha1_hash": null, "archive_members": null,
            "category": null, "missing_from_fs": false,
        }],
    })
}

fn save(id: u64, rom: u64, name: &str, bytes: &[u8], origin: Option<&str>) -> Value {
    json!({
        "id": id, "rom_id": rom, "file_name": name, "file_size_bytes": bytes.len(),
        "updated_at": "2026-01-02T03:04:05.123456+00:00", "missing_from_fs": false,
        "content_hash": hexadecimal(&md5::Md5::digest(bytes)), "emulator": "mgba",
        "origin_device_id": origin,
        "device_syncs": [
            { "device_id": DEVICE, "device_name": "This one" },
            { "device_id": "other-device", "device_name": "A handheld" },
        ],
    })
}

/// It names no device, and gives no version of the emulator.
fn state(id: u64, rom: u64, name: &str, bytes: &[u8], origin: Option<&str>) -> Value {
    // Of a zip RomM hashes what it holds.
    let of_a_zip = if bytes.starts_with(b"PK") { "of " } else { "" };
    let hashed = [of_a_zip.as_bytes(), bytes].concat();
    json!({
        "id": id, "rom_id": rom, "file_name": name, "file_size_bytes": bytes.len(),
        "updated_at": "2026-01-02T03:04:05.123456+00:00", "missing_from_fs": false,
        "content_hash": hexadecimal(&md5::Md5::digest(hashed)),
        "emulator": "melonds", "core": null, "origin_device_id": origin, "screenshot": null,
    })
}

pub fn sha1_of(bytes: &[u8]) -> String {
    hexadecimal(&sha1::Sha1::digest(bytes))
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn serve(stream: TcpStream, state: &Mutex<State>) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let (method, path) = (words.next()?.to_owned(), words.next()?.to_owned());
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        headers.insert(name.to_lowercase(), value.trim().to_owned());
    }
    let length = headers.get("content-length").and_then(|l| l.parse().ok());
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body).ok()?;
    let request = Request {
        method,
        path,
        headers,
        body,
    };
    let answer = {
        let mut state = state.lock().unwrap();
        state.requests.push(request.clone());
        let instead = state.instead.as_ref().and_then(|instead| instead(&request));
        instead.unwrap_or_else(|| answer(&request, &mut state))
    };
    write(stream, &answer)
}

fn write(mut stream: TcpStream, answer: &Answer) -> Option<()> {
    let mut head = format!(
        "HTTP/1.1 {} Made up\r\nContent-Length: {}\r\nConnection: close\r\n",
        answer.status,
        answer.body.len()
    );
    for (name, value) in &answer.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).ok()?;
    let sent = answer.cut_after.unwrap_or(answer.body.len());
    stream.write_all(&answer.body[..sent]).ok()?;
    stream.flush().ok()
}

fn answer(request: &Request, state: &mut State) -> Answer {
    let path = request.path.split('?').next().unwrap();
    // The pages anyone may ask for.
    match path {
        "/api/heartbeat" => {
            return Answer::json(200, &json!({ "SYSTEM": { "VERSION": "5.5.2" } }));
        }
        "/api/auth/device/init" => {
            let started = json!({
                "device_code": DEVICE_CODE, "user_code": "K7QX2MPA",
                "verification_path": "/pair/device",
                "verification_path_complete": "/pair/device?user_code=K7QX2MPA",
                "expires_in": 600, "interval": 5,
            });
            return Answer::json(201, &started);
        }
        "/api/auth/device/token" => return token(request, state),
        path if path.starts_with("/assets/romm/resources/") => return Answer::new(200, COVER),
        _ => {}
    }
    let bearer = format!("Bearer {TOKEN}");
    if !state.token_is_good || request.headers.get("authorization") != Some(&bearer) {
        return Answer::detail(401, "Not authenticated");
    }
    let parts: Vec<&str> = path.split('/').skip(2).collect();
    match (&*request.method, &*parts) {
        ("GET", ["platforms"]) => Answer::json(
            200,
            &json!([{ "id": 1, "slug": "gba" }, { "id": 2, "slug": "nds" }, { "id": 3, "slug": "snes" }]),
        ),
        ("GET", ["users", "me"]) if state.may_ask_who => Answer::json(200, &state.user),
        ("GET", ["users", "me"]) => Answer::detail(403, "Forbidden"),
        ("GET", ["roms"]) => {
            let number = |name| request.query(name).unwrap().parse::<usize>().unwrap();
            let platform = number("platform_ids");
            let on_it = state
                .roms
                .iter()
                .filter(|rom| rom["platform_id"] == platform);
            let page: Vec<&Value> = on_it.skip(number("offset")).take(number("limit")).collect();
            Answer::json(200, &json!({ "items": page, "total": null }))
        }
        ("GET", ["roms", id]) => {
            let found = state
                .roms
                .iter()
                .find(|rom| rom["id"].as_u64() == id.parse().ok());
            found.map_or_else(
                || Answer::detail(404, "Rom not found"),
                |rom| Answer::json(200, rom),
            )
        }
        ("GET", ["roms", file, "files", "content", _]) => file_content(request, state, file),
        ("GET", ["saves"]) => {
            let rom = request.query("rom_id").unwrap().parse().ok();
            let of_it = |save: &&Value| Some(save["rom_id"].as_u64().unwrap()) == rom;
            let saves: Vec<&Value> = state.saves.iter().map(|(s, _)| s).filter(of_it).collect();
            Answer::json(200, &json!(saves))
        }
        ("GET", ["saves", id, "content"]) => {
            let id: Option<u64> = id.parse().ok();
            let found = state.saves.iter().find(|(s, _)| s["id"].as_u64() == id);
            found.map_or_else(
                || Answer::detail(404, "Not found"),
                |(_, bytes)| Answer::new(200, bytes.clone()),
            )
        }
        ("POST", ["saves"]) => add_save(request, state),
        ("GET", ["states"]) => {
            let rom = request.query("rom_id").unwrap().parse().ok();
            let of_it = |one: &&Value| Some(one["rom_id"].as_u64().unwrap()) == rom;
            let states: Vec<&Value> = state.states.iter().map(|(s, _)| s).filter(of_it).collect();
            Answer::json(200, &json!(states))
        }
        ("GET", ["states", id, "content"]) => {
            let id: Option<u64> = id.parse().ok();
            let found = state.states.iter().find(|(s, _)| s["id"].as_u64() == id);
            found.map_or_else(
                || Answer::detail(404, "Not found"),
                |(_, bytes)| Answer::new(200, bytes.clone()),
            )
        }
        ("POST", ["states"]) => add_state(request, state),
        ("GET", ["devices"]) => Answer::json(
            200,
            &json!([
                { "id": DEVICE, "name": "This one", "platform": "Linux" },
                { "id": "other-device", "name": "A handheld", "platform": null },
            ]),
        ),
        _ => Answer::detail(404, "Not Found"),
    }
}

fn token(request: &Request, state: &State) -> Answer {
    let sent: Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(sent["device_code"], DEVICE_CODE);
    let who = if state.may_ask_who {
        "me.read"
    } else {
        "roms.read"
    };
    match state.player {
        Player::Thinks => Answer::detail(400, "authorization_pending"),
        Player::Denies => Answer::detail(400, "access_denied"),
        Player::Forgets => Answer::detail(400, "expired_token"),
        Player::Accepts => Answer::json(
            200,
            &json!({ "id": 9, "access_token": TOKEN, "device_id": state.device, "scopes": ["assets.read", who], "expires_at": null }),
        ),
    }
}

fn file_content(request: &Request, state: &mut State, file: &str) -> Answer {
    let Some(bytes) = state.files.get(&file.parse().unwrap()) else {
        return Answer::detail(404, "File not found");
    };
    let from = request.headers.get("range").map(|range| {
        let range = range.strip_prefix("bytes=").unwrap();
        range.strip_suffix('-').unwrap().parse::<usize>().unwrap()
    });
    let mut answer = match from {
        None => Answer::new(200, bytes.clone()),
        Some(from) if from >= bytes.len() => Answer::new(416, ""),
        Some(from) => {
            let range = format!("bytes {from}-{}/{}", bytes.len() - 1, bytes.len());
            Answer::new(206, &bytes[from..]).with("Content-Range", &range)
        }
    };
    answer.cut_after = state.cut_next_file.take();
    answer
}

fn add_save(request: &Request, state: &mut State) -> Answer {
    // What `overwrite` and `slot` do on a real server is what this app must never ask for.
    assert_eq!(
        (request.query("overwrite"), request.query("slot")),
        (None, None)
    );
    let rom: u64 = request.query("rom_id").unwrap().parse().unwrap();
    let (name, bytes) = file_sent(request, "saveFile");
    if !state.roms.iter().any(|known| known["id"] == rom) {
        return Answer::detail(404, "Rom not found");
    }
    state.uploads += 1;
    let id = 500 + state.uploads;
    let mut save = save(id, rom, &name, &bytes, request.query("device_id"));
    save["updated_at"] = json!(format!(
        "2026-01-02T04:{:02}:{:02}+00:00",
        state.uploads / 60,
        state.uploads % 60
    ));
    let is_it = |old: &Value| old["file_name"] == save["file_name"] && old["rom_id"] == rom;
    match state.saves.iter_mut().find(|(old, _)| is_it(old)) {
        // The same line, with other bytes.
        Some((old, there)) => {
            save["id"] = old["id"].clone();
            (*old, *there) = (save.clone(), bytes);
        }
        None => state.saves.push((save.clone(), bytes)),
    }
    let mut answer = Answer::json(200, &save);
    if std::mem::take(&mut state.loses_next_answer) {
        answer.cut_after = Some(1);
    }
    answer
}

/// As a save: under the name of another it takes its place, whatever emulator each is of.
fn add_state(request: &Request, state: &mut State) -> Answer {
    let rom: u64 = request.query("rom_id").unwrap().parse().unwrap();
    let (name, bytes) = file_sent(request, "stateFile");
    if !state.roms.iter().any(|known| known["id"] == rom) {
        return Answer::detail(404, "Rom not found");
    }
    state.uploads += 1;
    let id = 500 + state.uploads;
    let mut sent = self::state(id, rom, &name, &bytes, request.query("device_id"));
    sent["emulator"] = json!(request.query("emulator"));
    sent["core"] = json!(request.query("core").map(|core| core.replace("%20", " ")));
    let is_it = |old: &Value| old["file_name"] == sent["file_name"] && old["rom_id"] == rom;
    match state.states.iter_mut().find(|(old, _)| is_it(old)) {
        Some((old, there)) => {
            sent["id"] = old["id"].clone();
            (*old, *there) = (sent.clone(), bytes);
        }
        None => state.states.push((sent.clone(), bytes)),
    }
    let mut answer = Answer::json(200, &sent);
    if std::mem::take(&mut state.loses_next_answer) {
        answer.cut_after = Some(1);
    }
    answer
}

/// The name and the bytes of the one file of a form.
fn file_sent(request: &Request, field: &str) -> (String, Vec<u8>) {
    let kind = &request.headers["content-type"];
    let edge = kind.split_once("boundary=").unwrap().1;
    let body = &request.body;
    let start = body
        .windows(4)
        .position(|four| four == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8(body[..start].to_vec()).unwrap();
    assert!(head.contains(&format!("name=\"{field}\"")), "{head}");
    let name = head.split_once("filename=\"").unwrap().1;
    let name = name.split_once('"').unwrap().0;
    let end = body.len() - format!("\r\n--{edge}--\r\n").len();
    (name.to_owned(), body[start + 4..end].to_vec())
}

/// The system's secure storage, in memory.
#[derive(Default)]
pub struct Memory(pub Mutex<Option<Secret>>);

impl Vault for Memory {
    fn read(&self) -> Result<Option<Secret>, Error> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn write(&self, secret: &Secret) -> Result<(), Error> {
        *self.0.lock().unwrap() = Some(secret.clone());
        Ok(())
    }

    fn forget(&self) -> Result<(), Error> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}
