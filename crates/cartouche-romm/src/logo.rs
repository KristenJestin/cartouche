//! Which of the pictures RomM's providers found is the logo of a game, and how it is fetched: from
//! the server itself, or from where a provider keeps it.

use std::time::Duration;

use cartouche_library::Error;

use crate::address::Address;
use crate::http::{Http, read};
use crate::wire;

/// The largest logo seen is a few MB.
const LARGEST: u64 = 16 << 20;
/// The covers and saves of the others wait meanwhile.
const LONGEST: Duration = Duration::from_secs(60);
/// Where the server serves the files it keeps.
const RESOURCES: &str = "/assets/romm/resources";
/// The type LaunchBox gives to a title drawn on a transparent ground.
const KIND: &str = "Clear Logo";

/// A path on the server, or a whole address on another one. `plain` lets that one go without
/// encryption: only the tests do.
pub(crate) fn pick(rom: &wire::Rom, plain: bool) -> Option<String> {
    let images = rom
        .launchbox_metadata
        .iter()
        .flat_map(|found| &found.images);
    let logos = images.flatten().filter_map(|image| {
        let url = image.url.as_deref()?;
        // "file:" and its like are files of the server's own disk.
        let is_reached = url.starts_with("https://") || plain && url.starts_with("http://");
        let is_logo = image.kind.as_deref() == Some(KIND);
        (is_logo && is_reached).then(|| (rank(&rom.regions, image.region.as_deref()), url))
    });
    let best = logos.min_by_key(|(rank, _)| *rank);
    best.map(|(_, url)| url.to_owned()).or_else(|| kept(rom))
}

/// ScreenScraper's, which the server keeps itself when it was told to.
fn kept(rom: &wire::Rom) -> Option<String> {
    let path = rom.ss_metadata.as_ref()?.logo_path.as_deref()?;
    // The path stays when the file changes: the date of the game is in the address, as RomM's own
    // page has it.
    let changed = rom.updated_at.as_deref().unwrap_or_default();
    (!path.is_empty()).then(|| format!("{RESOURCES}/{path}?ts={changed}"))
}

/// The lower the better: the game's own regions in their order, then the world, then any.
fn rank(regions: &[String], region: Option<&str>) -> usize {
    // LaunchBox does not write all of them as RomM does.
    let region = region.unwrap_or_default().to_ascii_lowercase();
    let region = match &*region {
        "north america" | "united states" => "usa",
        "united kingdom" => "england",
        "the netherlands" => "netherlands",
        other => other,
    };
    let own = regions
        .iter()
        .position(|own| own.eq_ignore_ascii_case(region));
    own.unwrap_or(if region == "world" {
        regions.len()
    } else {
        regions.len() + 1
    })
}

/// The bytes at what [`pick`] gave. The token goes to neither: RomM serves its files to anyone.
pub(crate) fn fetch(server: &Http, logo: &str) -> Result<Vec<u8>, Error> {
    if logo.starts_with('/') {
        return read(server.anonymous().within(LONGEST).get(logo)?, LARGEST);
    }
    let start = logo.find("://").ok_or(Error::NotFound)? + 3;
    let path = start + logo[start..].find('/').ok_or(Error::NotFound)?;
    // No token was ever given to it, and it follows no redirection, to a private address or other.
    let other = Http::new(Address::parse(&logo[..path])?, None).within(LONGEST);
    let answer = other.get(&logo[path..]).map_err(|error| match error {
        // Another server's refusal says nothing of the sign-in.
        Error::SignedOut => Error::Refused,
        other => other,
    })?;
    read(answer, LARGEST)
}
