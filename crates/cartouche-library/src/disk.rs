use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The end of the name of a file that is not whole yet.
pub const PART: &str = "part";

/// `path` holds the old bytes or the new ones, never half of them.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".");
    part.push(PART);
    let part = PathBuf::from(part);
    let mut file = File::create(&part)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    rename(&part, path)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    // The new name itself must survive a power cut. Windows cannot open a folder this way, and
    // needs no such thing.
    if let Some(Ok(folder)) = to.parent().map(File::open) {
        folder.sync_all()?;
    }
    Ok(())
}

/// The files of a folder, with their names. One whose name is not text is not ours.
pub fn files_of(folder: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if let Ok(name) = entry.file_name().into_string() {
            files.push((entry.path(), name));
        }
    }
    Ok(files)
}
