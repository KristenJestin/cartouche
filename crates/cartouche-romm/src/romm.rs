use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cartouche_library::{
    Body, Console, Error, Format, Key, Listed, Listing, NewMoment, NewSave, Refused, Save, SaveId,
    SaveKey, Secret, Sha1, Source, Vault, plain_text,
};
use md5::{Digest, Md5};
use ureq::http::header::CONTENT_RANGE;
use ureq::http::{HeaderValue, Method, StatusCode};

use crate::address::Address;
use crate::http::{Http, Send, read, read_json, status};
use crate::kept::{Kept, Who};
use crate::{logo, time, wire};

/// How many games are asked for at once: RomM gives a thousand at most.
const PAGE: usize = 500;
/// More pages than any library has: a server that never ends its list is not listened to.
const PAGES: usize = 200;
const LARGEST_COVER: u64 = 16 << 20;
/// A DS save is 8 MB at most, and a zip may hold a few files.
const LARGEST_SAVE: u64 = 64 << 20;
/// The saves made meanwhile wait: what a snapshot takes is counted, however slow the network is.
const LONGEST_LIST: Duration = Duration::from_secs(15);
/// Enough for the 20 MB another app sends at 3 Mbit/s.
const LONGEST_MOMENT: Duration = Duration::from_secs(60);
/// What this app says it is, where the server asks for an emulator.
const OURS: &str = "cartouche";
/// What marks the name of a save or of a snapshot this app sent.
const MARK: &str = "[cartouche ";
/// In characters, of up to 4 bytes each: a file's name holds 255 bytes on the server's disk.
const LONGEST_STEM: usize = 36;

/// A RomM server the player signed in to.
pub struct Romm {
    http: Http,
    device: String,
    who: Mutex<Who>,
    /// What the keys given outside stand for. A key that is not there makes the server be asked
    /// again: after a launch, or once its ids changed.
    games: Mutex<HashMap<Key, Vec<Place>>>,
    saves: Mutex<HashMap<SaveKey, Stored>>,
    moments: Mutex<HashMap<SaveKey, Stored>>,
    /// What the player calls each device.
    devices: Mutex<HashMap<String, String>>,
    /// Lets the tests, whose servers speak without encryption, lead to another one. Never set
    /// otherwise.
    pub(crate) plain_elsewhere: bool,
}

/// Where a game is on the server. The same one may be there several times.
#[derive(Clone)]
struct Place {
    rom: u64,
    file: u64,
    /// The name of its file, without its end.
    stem: String,
    size: u64,
    cover: Option<String>,
    logo: Option<String>,
}

type Found = Vec<(Save, Stored)>;

#[derive(Clone)]
struct Stored {
    id: u64,
    size: u64,
    md5: Option<String>,
}

impl Romm {
    /// The server of the last sign-in. `None` when there was none. It asks nothing of the network:
    /// a token that is no longer good shows as [`Error::SignedOut`] at the first call.
    pub fn open(vault: &Arc<dyn Vault>) -> Result<Option<Romm>, Error> {
        Kept::read(vault)?.map(Romm::new).transpose()
    }

    /// Forgets the token on this device. The server keeps its own side: the player removes the
    /// device there if they want to.
    pub fn sign_out(self, vault: &Arc<dyn Vault>) -> Result<(), Error> {
        vault.forget()
    }

    /// To show it to the player, or to sign in again with [`crate::Server::find`].
    pub fn address(&self) -> String {
        self.http.address().as_text()
    }

    /// Names the player on their server, the same by any address and from any install, and tells
    /// nothing of either: what was shared with one of them is kept apart from what was with another.
    /// `None` while the server did not say who they are: see [`Romm::ask_account`].
    ///
    /// A sign-in that may not ask is named after its device: it never passes for another player, but
    /// is only known again by the same device.
    pub fn account(&self) -> Option<String> {
        match &*lock(&self.who) {
            Who::Untold => Some(self.device_account()),
            Who::ToAsk => None,
            Who::Told(account) => Some(account.clone()),
        }
    }

    /// Another name of the same player, there before [`Romm::account`] is known: what goes by it is
    /// theirs too.
    pub fn device_account(&self) -> String {
        // The server draws the id of a device at random, for one player.
        Key::of_place(&["device", &self.device]).to_string()
    }

    /// Asks the server who the player is, if that is not known yet.
    pub fn ask_account(&self) -> Result<(), Error> {
        if *lock(&self.who) != Who::ToAsk {
            return Ok(());
        }
        let user: wire::User = self.http.json("/api/users/me")?;
        let since = time::parse(&user.created_at);
        let since = since.ok_or(Error::Nonsense("a player without a date"))?;
        // Every server has a player 1: the date is what tells them apart.
        let since = seconds(since).to_string();
        let account = Key::of_place(&["player", &user.id.to_string(), &since]);
        *lock(&self.who) = Who::Told(account.to_string());
        Ok(())
    }

    /// Keeps what [`Romm::ask_account`] learned for the next launches, unless another sign-in took
    /// the place of this one. Nobody else writes in the vault meanwhile.
    pub fn keep_account(&self, vault: &Arc<dyn Vault>) -> Result<(), Error> {
        match Kept::read(vault)? {
            Some(mut kept) if kept.device == self.device => {
                kept.who = lock(&self.who).clone();
                kept.write(vault)
            }
            _ => Ok(()),
        }
    }

    /// Whether the connection is encrypted.
    pub fn is_encrypted(&self) -> bool {
        self.http.address().is_encrypted()
    }

    pub(crate) fn new(kept: Kept) -> Result<Romm, Error> {
        let address = Address::parse(&kept.address)?;
        Ok(Romm {
            http: Http::new(address, Some(Secret::new(kept.token))),
            device: kept.device,
            who: Mutex::new(kept.who),
            games: Mutex::default(),
            saves: Mutex::default(),
            moments: Mutex::default(),
            devices: Mutex::default(),
            plain_elsewhere: false,
        })
    }

    fn read_list(&self) -> Result<(Listing, HashMap<Key, Vec<Place>>), Error> {
        let platforms: Vec<wire::Platform> = self.http.json("/api/platforms")?;
        let mut listing = Listing::default();
        let mut places: HashMap<Key, Vec<Place>> = HashMap::new();
        for platform in platforms {
            let console = match &*platform.slug {
                "gba" => Console::Gba,
                "nds" => Console::Ds,
                _ => continue,
            };
            for rom in self.read_roms(platform.id)? {
                if rom.missing_from_fs || rom.is_physical {
                    continue;
                }
                let name = plain_text(&rom.fs_name);
                match listed(&rom, console, self.plain_elsewhere) {
                    Ok((game, place)) => match places.entry(game.key) {
                        // The same game twice: one to show, two places to look for its saves.
                        Entry::Occupied(mut known) => known.get_mut().push(place),
                        Entry::Vacant(new) => {
                            new.insert(vec![place]);
                            listing.games.push(game);
                        }
                    },
                    Err(why) => listing.refused.push(Refused { name, why }),
                }
            }
        }
        Ok((listing, places))
    }

    fn read_roms(&self, platform: u64) -> Result<Vec<wire::Rom>, Error> {
        // Oldest first: a game added meanwhile does not move the others from a page to the next. One
        // that moved all the same is taken once.
        let mut roms: HashMap<u64, wire::Rom> = HashMap::new();
        let mut order = Vec::new();
        for page in 0..PAGES {
            let offset = page * PAGE;
            let page: wire::Page = self.http.json(&format!(
                "/api/roms?platform_ids={platform}&limit={PAGE}&offset={offset}\
                 &order_by=created_at&order_dir=asc&with_files=true&with_total=false\
                 &with_char_index=false&with_rom_id_index=false&with_provider_metadata=true"
            ))?;
            let count = page.items.len();
            for rom in page.items {
                if let Entry::Vacant(new) = roms.entry(rom.id) {
                    order.push(rom.id);
                    new.insert(rom);
                }
            }
            if count < PAGE {
                return Ok(order.iter().filter_map(|id| roms.remove(id)).collect());
            }
        }
        Err(Error::Nonsense("a list without an end"))
    }

    fn places(&self, game: &Key) -> Result<Vec<Place>, Error> {
        if let Some(places) = lock(&self.games).get(game) {
            return Ok(places.clone());
        }
        self.list()?;
        lock(&self.games).get(game).cloned().ok_or(Error::NotFound)
    }

    fn place(&self, game: &Key) -> Result<Place, Error> {
        self.places(game)?.into_iter().next().ok_or(Error::NotFound)
    }

    /// The server's ids change when it reads its files again: the next call asks for the new ones.
    fn forget_if_gone(&self, error: Error) -> Error {
        if error == Error::NotFound {
            lock(&self.games).clear();
        }
        error
    }

    /// Where the game is, and the saves there.
    fn places_and_saves(&self, game: &Key) -> Result<(Vec<Place>, Found), Error> {
        let places = self.places(game)?;
        match self.read_saves(&places) {
            // The ids kept since the last list are old.
            Err(error @ Error::NotFound) => {
                self.forget_if_gone(error);
                let places = self.places(game)?;
                let saves = self.read_saves(&places)?;
                Ok((places, saves))
            }
            saves => Ok((places, saves?)),
        }
    }

    fn read_saves(&self, places: &[Place]) -> Result<Found, Error> {
        let mut saves = Vec::new();
        for place in places {
            let path = format!("/api/saves?rom_id={}&device_id={}", place.rom, self.device);
            let found: Vec<wire::Save> = self.http.json(&path)?;
            if found.is_empty() {
                // The saves of a game that is gone are an empty list too.
                let rom: wire::Known = self.http.json(&format!("/api/roms/{}", place.rom))?;
                if rom.missing_from_fs {
                    return Err(Error::NotFound);
                }
            }
            for save in found.into_iter().filter(|save| !save.missing_from_fs) {
                saves.push(read_save(save)?);
            }
        }
        Ok(saves)
    }

    /// The bytes of a save or of a snapshot, as it was in the last list.
    fn fetch(http: &Http, path: &str, stored: &Stored) -> Result<Vec<u8>, Error> {
        if stored.size > LARGEST_SAVE {
            return Err(Error::TooLarge);
        }
        let answer = http.get(path)?;
        let bytes = read(answer, LARGEST_SAVE)?;
        // Another device may have written in its place since the list.
        let is_it = stored.md5.as_ref().is_none_or(|md5| *md5 == md5_of(&bytes));
        if bytes.len() as u64 != stored.size || !(is_it || bytes.starts_with(b"PK")) {
            return Err(Error::WrongFile);
        }
        Ok(bytes)
    }

    /// The snapshots there, of every emulator.
    fn read_moments(&self, places: &[Place]) -> Result<Found, Error> {
        let http = self.http.within(LONGEST_LIST);
        let mut moments = Vec::new();
        for place in places {
            let path = format!("/api/states?rom_id={}", place.rom);
            let found: Vec<wire::Save> = http.json(&path)?;
            moments.extend(found.into_iter().filter(|moment| !moment.missing_from_fs));
        }
        self.know_devices(&moments);
        let devices = lock(&self.devices);
        let moments = moments.into_iter();
        moments
            .map(|moment| read_moment(moment, &devices))
            .collect()
    }

    /// A snapshot only says the id of its device. The names are asked for when one is not known;
    /// without them the app it comes from is said alone.
    fn know_devices(&self, moments: &[wire::Save]) {
        let mut origins = moments.iter().filter_map(|m| m.origin_device_id.as_ref());
        let is_known = {
            let devices = lock(&self.devices);
            origins.all(|origin| devices.contains_key(origin))
        };
        if is_known {
            return;
        }
        let http = self.http.within(LONGEST_LIST);
        if let Ok(found) = http.json::<Vec<wire::Device>>("/api/devices") {
            let named = |device: wire::Device| Some((device.id, plain_text(&device.name?)));
            *lock(&self.devices) = found.into_iter().filter_map(named).collect();
        }
    }
}

impl Source for Romm {
    fn list(&self) -> Result<Listing, Error> {
        let (listing, places) = self.read_list()?;
        *lock(&self.games) = places;
        Ok(listing)
    }

    fn game(&self, game: &Key, from: u64) -> Result<Body, Error> {
        let place = self.place(game)?;
        // RomM takes the name of the file from its own records, whatever is asked here.
        let path = format!("/api/roms/{}/files/content/game", place.file);
        let ask = |from| self.http.ask(Method::GET, &path, Send::Rest(from));
        let mut answer = ask(from)?;
        // The file there is now shorter than what is here.
        if answer.status() == StatusCode::RANGE_NOT_SATISFIABLE {
            answer = ask(0)?;
        }
        let answer = status(answer).map_err(|error| self.forget_if_gone(error))?;
        let from = if answer.status() == StatusCode::PARTIAL_CONTENT {
            let range = answer.headers().get(CONTENT_RANGE);
            first_byte(range).ok_or(Error::Nonsense("a part that does not say which"))?
        } else {
            0
        };
        // The library stops at the size listed; this is one byte more, for it to see the excess.
        let most = place.size.saturating_sub(from) + 1;
        let bytes = answer.into_body().into_reader().take(most);
        Ok(Body {
            from,
            bytes: Box::new(bytes),
        })
    }

    fn cover(&self, game: &Key) -> Result<Vec<u8>, Error> {
        let cover = self.place(game)?.cover.ok_or(Error::NotFound)?;
        // RomM serves its covers to anyone: the token has nothing to do there.
        read(self.http.anonymous().get(&cover)?, LARGEST_COVER)
    }

    fn logo(&self, game: &Key) -> Result<Vec<u8>, Error> {
        let logo = self.place(game)?.logo.ok_or(Error::NotFound)?;
        logo::fetch(&self.http, &logo)
    }

    fn saves(&self, game: &Key) -> Result<Vec<Save>, Error> {
        let (_, saves) = self.places_and_saves(game)?;
        let mut known = lock(&self.saves);
        let keep = |(save, stored): (Save, Stored)| {
            known.insert(save.key, stored);
            save
        };
        Ok(saves.into_iter().map(keep).collect())
    }

    fn save(&self, game: &Key, save: &SaveKey) -> Result<Vec<u8>, Error> {
        let known = |romm: &Romm| lock(&romm.saves).get(save).cloned();
        let stored = match known(self) {
            Some(stored) => stored,
            None => {
                self.saves(game)?;
                known(self).ok_or(Error::NotFound)?
            }
        };
        // Without our device in the request, reading changes nothing on the server.
        let path = format!("/api/saves/{}/content", stored.id);
        Romm::fetch(&self.http, &path, &stored)
    }

    fn send_save(&self, game: &Key, save: &NewSave) -> Result<Save, Error> {
        if save.bytes.len() as u64 > LARGEST_SAVE {
            return Err(Error::TooLarge);
        }
        let md5 = md5_of(save.bytes);
        let made = seconds(save.made);
        let (places, there) = self.places_and_saves(game)?;
        let newest = there.iter().map(|(there, _)| seconds(there.made)).max();
        // Two of the newest second, one with other bytes: which is the last is not known, and one
        // save too many is better than one lost.
        let is_last = there
            .iter()
            .filter(|(there, _)| Some(seconds(there.made)) == newest)
            .all(|(_, stored)| stored.md5.as_ref() == Some(&md5));
        let is_it = |(there, stored): &(Save, Stored)| {
            let at = seconds(there.made);
            stored.md5.as_ref() == Some(&md5) && (at == made || is_last && Some(at) == newest)
        };
        if let Some((there, _)) = there.iter().find(|there| is_it(there)) {
            return Ok(there.clone());
        }
        let place = places.first().ok_or(Error::NotFound)?;
        // Without a "slot": RomM throws away the oldest saves of a slot. The name holds the hash,
        // so that only the same save could take its place.
        let stem: String = place.stem.chars().take(LONGEST_STEM).collect();
        let mark = format!("{MARK}{made} {md5} {}", save.id);
        // Another app may have written its own save under the name of ours, and RomM would replace
        // it with this one.
        let taken = there.iter().filter(|(s, _)| s.file_name.contains(&mark));
        let again = match taken.count() {
            0 => String::new(),
            n => format!(" {}", n + 1),
        };
        let name = format!("{stem} {mark}{again}].sav");
        let (kind, bytes) = form("saveFile", &name, save.bytes);
        let path = format!("/api/saves?rom_id={}&device_id={}", place.rom, self.device);
        let send = Send::Form { kind: &kind, bytes };
        let answer = status(self.http.ask(Method::POST, &path, send)?);
        let answer = answer.map_err(|error| self.forget_if_gone(error))?;
        let (sent, stored) = read_save(read_json(answer)?)?;
        if stored.size != save.bytes.len() as u64 {
            return Err(Error::Nonsense("it kept another save than the one sent"));
        }
        lock(&self.saves).insert(sent.key, stored);
        Ok(sent)
    }

    fn moments(&self, game: &Key) -> Result<Vec<Save>, Error> {
        let moments = self.read_moments(&self.places(game)?)?;
        let mut known = lock(&self.moments);
        let keep = |(moment, stored): (Save, Stored)| {
            known.insert(moment.key, stored);
            moment
        };
        Ok(moments.into_iter().map(keep).collect())
    }

    fn moment(&self, game: &Key, moment: &SaveKey) -> Result<Vec<u8>, Error> {
        let known = |romm: &Romm| lock(&romm.moments).get(moment).cloned();
        let stored = match known(self) {
            Some(stored) => stored,
            None => {
                self.moments(game)?;
                known(self).ok_or(Error::NotFound)?
            }
        };
        let path = format!("/api/states/{}/content", stored.id);
        Romm::fetch(&self.http.within(LONGEST_MOMENT), &path, &stored)
    }

    fn send_moment(&self, game: &Key, moment: &NewMoment) -> Result<Save, Error> {
        if moment.bytes.len() as u64 > LARGEST_SAVE {
            return Err(Error::TooLarge);
        }
        let places = self.places(game)?;
        let there = self.read_moments(&places)?;
        let is_it = |(there, _): &(Save, Stored)| there.id == Some(moment.id);
        if let Some((there, _)) = there.into_iter().find(is_it) {
            return Ok(there);
        }
        let place = places.first().ok_or(Error::NotFound)?;
        // RomM puts a snapshot in the place of the one that has the same name, whatever made it: the
        // id is in the name, so that none has it.
        let stem: String = place.stem.chars().take(LONGEST_STEM).collect();
        let made = seconds(moment.made);
        let name = format!("{stem} {MARK}{made} {}].zip", moment.id);
        let (kind, bytes) = form("stateFile", &name, moment.bytes);
        let (core, version) = moment.emulator;
        let path = format!(
            "/api/states?rom_id={}&device_id={}&emulator={OURS}&emulator_version={}\
             &core={}&core_version={}",
            place.rom,
            self.device,
            in_a_query(env!("CARGO_PKG_VERSION")),
            in_a_query(core),
            in_a_query(version),
        );
        let send = Send::Form { kind: &kind, bytes };
        let http = self.http.within(LONGEST_MOMENT);
        let answer = status(http.ask(Method::POST, &path, send)?);
        let answer = answer.map_err(|error| self.forget_if_gone(error))?;
        let sent: wire::Save = read_json(answer)?;
        let (sent, stored) = read_moment(sent, &lock(&self.devices))?;
        if stored.size != moment.bytes.len() as u64 || sent.id != Some(moment.id) {
            return Err(Error::Nonsense("it kept another moment than the one sent"));
        }
        lock(&self.moments).insert(sent.key, stored);
        Ok(sent)
    }
}

impl fmt::Debug for Romm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Romm")
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Of `bytes 100-199/200`.
fn first_byte(range: Option<&HeaderValue>) -> Option<u64> {
    let range = range?.to_str().ok()?.strip_prefix("bytes ")?;
    range.split_once('-')?.0.parse().ok()
}

/// The one file of a rom that is a game, and what the library needs to know of it.
fn listed(rom: &wire::Rom, console: Console, plain: bool) -> Result<(Listed, Place), Error> {
    let is_game = |file: &&wire::File| {
        let category = file.category.as_deref();
        !file.missing_from_fs
            && Format::of(&file.file_name).is_some()
            && category.is_none_or(|category| category == "game")
    };
    let mut games = rom.files.iter().filter(is_game);
    let file = games.next().ok_or(Error::NotAGame(
        "the server has no .gba, .nds or .zip file of it",
    ))?;
    if games.next().is_some() {
        return Err(Error::NotAGame("it is made of several games"));
    }
    let format = Format::of(&file.file_name).ok_or(Error::NotFound)?;
    if file.file_size_bytes > format.largest() {
        return Err(Error::NotAGame("it is larger than any DS card"));
    }
    let sha1 = match format {
        Format::Gba | Format::Nds => file.sha1_hash.as_deref(),
        // RomM hashes everything a zip holds together: only the game in it is worth comparing.
        Format::Zip => member(file)?,
    };
    let sha1: Option<Sha1> = sha1.and_then(|sha1| sha1.parse().ok());
    let key = match &sha1 {
        Some(sha1) => Key::of_content(sha1),
        None => Key::of_place(&[&file.full_path, &file.file_size_bytes.to_string()]),
    };
    let name = rom.name.as_deref().map(plain_text).unwrap_or_default();
    let stem = plain_text(&rom.fs_name_no_ext);
    let cover = rom.path_cover_large.clone().filter(|path| !path.is_empty());
    let logo = logo::pick(rom, plain);
    let game = Listed {
        key,
        title: if name.is_empty() { stem.clone() } else { name },
        console: format.console().unwrap_or(console),
        format,
        size: file.file_size_bytes,
        sha1,
        // Its path says when it was last changed.
        cover: cover.as_deref().map(|path| Key::of_place(&["cover", path])),
        logo: logo.as_deref().map(|url| Key::of_place(&["logo", url])),
    };
    let place = Place {
        rom: rom.id,
        file: file.id,
        stem,
        size: file.file_size_bytes,
        cover,
        logo,
    };
    Ok((game, place))
}

fn member(zip: &wire::File) -> Result<Option<&str>, Error> {
    let Some(members) = &zip.archive_members else {
        return Ok(None);
    };
    let is_game = |member: &&wire::Member| {
        let name = member.name.rsplit(['/', '\\']).next().unwrap_or_default();
        !name.starts_with('.') && matches!(Format::of(name), Some(Format::Gba | Format::Nds))
    };
    let mut games = members.iter().filter(is_game);
    let game = games
        .next()
        .ok_or(Error::NotAGame("the zip holds no .gba or .nds file"))?;
    if games.next().is_some() {
        return Err(Error::NotAGame("the zip holds several games"));
    }
    Ok(game.sha1_hash.as_deref())
}

fn read_save(save: wire::Save) -> Result<(Save, Stored), Error> {
    let updated = time::parse(&save.updated_at).ok_or(Error::Nonsense("a save without a time"))?;
    let content = save.content_hash.as_ref().unwrap_or(&save.updated_at);
    let key = SaveKey::of(&[&save.id.to_string(), content]);
    let is_origin =
        |device: &&wire::DeviceSync| Some(&device.device_id) == save.origin_device_id.as_ref();
    let origin = save.device_syncs.iter().find(is_origin);
    let origin = origin.and_then(|device| device.device_name.as_deref());
    let (made, id) = match as_named(&save) {
        Some((made, id)) => (made, id),
        None => (updated, None),
    };
    let shown = Save {
        key,
        id,
        made,
        size: save.file_size_bytes,
        origin: origin.map(plain_text),
        emulator: save.emulator.as_deref().map(plain_text),
        core: save.core.as_deref().map(plain_text),
        file_name: plain_text(&save.file_name).replace(['/', '\\'], "_"),
    };
    let stored = Stored {
        id: save.id,
        size: save.file_size_bytes,
        md5: save.content_hash,
    };
    Ok((shown, stored))
}

fn read_moment(
    moment: wire::Save,
    devices: &HashMap<String, String>,
) -> Result<(Save, Stored), Error> {
    let origin = moment.origin_device_id.as_ref();
    let origin = origin.and_then(|id| devices.get(id)).cloned();
    // What RomM says of the bytes of a zip is not their md5: whoever reads them finds out whether they
    // are what the name says.
    let named = moment.file_name.rsplit_once(MARK).and_then(|(_, mark)| {
        let (made, id) = mark.split_once(' ')?;
        let id: SaveId = id.split_once(']')?.0.parse().ok()?;
        let made = Duration::from_secs(made.parse().ok()?);
        Some((UNIX_EPOCH.checked_add(made)?, id))
    });
    let (mut shown, stored) = read_save(moment)?;
    if let Some((made, id)) = named {
        (shown.made, shown.id) = (made, Some(id));
        // The device says it all, when it has a name.
        shown.emulator = origin.is_none().then(|| "Cartouche".to_owned());
    }
    shown.origin = origin;
    Ok((shown, stored))
}

/// When a save of this app was made, and its id: the server only knows when it arrived, which may be
/// days later without network. `None` when the bytes are not those the name was given for: another
/// app wrote in its place.
fn as_named(save: &wire::Save) -> Option<(SystemTime, Option<SaveId>)> {
    let (_, mark) = save.file_name.rsplit_once(MARK)?;
    let mut words = mark.split([' ', ']']);
    let made = words.next()?.parse().ok()?;
    if words.next() != save.content_hash.as_deref() {
        return None;
    }
    let id = words.next().and_then(|id| id.parse().ok());
    Some((UNIX_EPOCH.checked_add(Duration::from_secs(made))?, id))
}

/// Since 1970: as precise as the name of a save is.
fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A name as a value of the address.
fn in_a_query(text: &str) -> String {
    let byte = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(byte).collect()
}

fn md5_of(bytes: &[u8]) -> String {
    let hash = Md5::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A form with one file, and the kind to announce it with.
fn form(field: &str, file_name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    // Whatever would end the name before its end, or that RomM itself takes out of a name.
    let is_safe = |c: char| !c.is_control() && !"\"\\/:|*?<>%".contains(c);
    let file_name: String = file_name.chars().filter(|c| is_safe(*c)).collect();
    // Made of the save's own hash: no save holds it.
    let edge = format!("cartouche-{}", md5_of(bytes));
    let mut form = format!(
        "--{edge}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{file_name}\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    form.extend_from_slice(bytes);
    form.extend_from_slice(format!("\r\n--{edge}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={edge}"), form)
}
