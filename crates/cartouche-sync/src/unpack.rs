//! The save in what a source gives: the bytes themselves, or a zip that holds them.

use std::io::{Cursor, Read};

use zip::ZipArchive;

/// More than any save: a zip announces any size it likes.
const LARGEST: u64 = (8 << 20) + 1024;

/// The timeline says whether the bytes have the size of a save. This only says why there are none.
pub fn unpack(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    // Not from the name: some servers change it. No game begins its save with this.
    if !bytes.starts_with(b"PK\x03\x04") {
        return Ok(bytes);
    }
    let damaged = |_| "the zip cannot be read".to_owned();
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
    // DeSmuME writes the same save under both names.
    let is_sav = |name: &String| name.to_lowercase().ends_with(".sav");
    if names.iter().any(is_sav) {
        names.retain(|name| !name.to_lowercase().ends_with(".dsv"));
    }
    let [name] = &names[..] else {
        return Err(if names.is_empty() {
            "the zip holds no save".into()
        } else {
            "the zip holds several saves".into()
        });
    };
    // Its name chose it, and is used for nothing else.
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
