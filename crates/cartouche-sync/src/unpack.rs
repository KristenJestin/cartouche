//! The save in what a source gives: the bytes themselves, or a zip that holds them.

use std::io::{Cursor, Read};

use cartouche_core::save_in_dsv;
use zip::ZipArchive;

/// More than any save: a zip announces any size it likes.
const LARGEST: u64 = (8 << 20) + 1024;

/// The timeline says whether the bytes have the size of a save. This only says why there are none.
pub fn unpack(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    // Not from the name: some servers change it. No game begins its save with this.
    if !bytes.starts_with(b"PK\x03\x04") {
        return Ok(bytes);
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    let names = zip.file_names().filter_map(|name| {
        let name = name.ok()?.to_string();
        let last = name.rsplit(['/', '\\']).next()?;
        // A folder, or what macOS adds beside each file.
        (!last.is_empty() && !last.starts_with('.')).then_some(name)
    });
    let mut names: Vec<String> = names.collect();
    if names.len() > 1 {
        names.retain(|name| {
            let end = name.rsplit_once('.').map(|(_, end)| end.to_lowercase());
            matches!(end.as_deref(), Some("sav" | "srm" | "dsv"))
        });
    }
    // Its name chooses it, and is used for nothing else.
    match &names[..] {
        [] => Err("the zip holds no save".into()),
        [name] => read(&mut zip, name),
        [one, two] => {
            let several = || "the zip holds several saves".to_owned();
            let (sav, dsv) = sav_and_dsv(one, two)
                .or_else(|| sav_and_dsv(two, one))
                .ok_or_else(several)?;
            let (save, dsv) = (read(&mut zip, sav)?, read(&mut zip, dsv)?);
            // The game may have gone on in one of them since the other was made.
            let is_same = save_in_dsv(&dsv) == Some(&save[..]);
            is_same.then_some(save).ok_or_else(several)
        }
        _ => Err("the zip holds several saves".into()),
    }
}

fn damaged(_: zip::result::ZipError) -> String {
    "the zip cannot be read".into()
}

/// The two names DeSmuME gives to one save.
fn sav_and_dsv<'a>(sav: &'a str, dsv: &'a str) -> Option<(&'a str, &'a str)> {
    let (stem, end) = sav.rsplit_once('.')?;
    let (other, other_end) = dsv.rsplit_once('.')?;
    let is_it = end.eq_ignore_ascii_case("sav") && other_end.eq_ignore_ascii_case("dsv");
    (is_it && stem == other).then_some((sav, dsv))
}

fn read(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<Vec<u8>, String> {
    let file = zip.by_name(name).map_err(damaged)?;
    let mut save = Vec::new();
    file.take(LARGEST + 1)
        .read_to_end(&mut save)
        .map_err(|_| "the zip is damaged")?;
    if save.len() as u64 > LARGEST {
        return Err("it is larger than any save".into());
    }
    Ok(save)
}
