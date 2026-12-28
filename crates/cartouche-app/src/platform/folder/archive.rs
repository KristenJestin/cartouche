//! The archive of a version (`tools/desktop-archive.sh`): a zip for Windows, a tar for the others.
//! All of it is in one folder, which is not kept.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;

/// Far more than a version, and too little to fill a disk.
const LARGEST: u64 = 1 << 30;

type After<'a> = &'a dyn Fn() -> io::Result<()>;

/// Unpacks `archive` in the folder `into`. `program` is the name of the file to make executable.
pub(super) fn unpack(
    archive: &Path,
    into: &Path,
    program: &str,
    after: After<'_>,
) -> io::Result<()> {
    let mut out = Out {
        into,
        program,
        room: LARGEST,
        after,
    };
    let file = BufReader::new(File::open(archive)?);
    if archive.extension().is_some_and(|end| end == "zip") {
        let mut zip = zip::ZipArchive::new(file)?;
        for at in 0..zip.len() {
            let mut entry = zip.by_index(at)?;
            let name = PathBuf::from(&*entry.name()?);
            let kind = if entry.is_dir() {
                Kind::Folder
            } else if entry.is_symlink() {
                Kind::Other
            } else {
                Kind::File(entry.size())
            };
            out.put(&name, kind, &mut entry)?;
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(file));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.into_owned();
            let kind = match entry.header().entry_type() {
                tar::EntryType::Directory => Kind::Folder,
                tar::EntryType::Regular => Kind::File(entry.size()),
                _ => Kind::Other,
            };
            out.put(&name, kind, &mut entry)?;
        }
    }
    Ok(())
}

enum Kind {
    Folder,
    /// With the size the archive announces.
    File(u64),
    /// A link or a device: a version has none, and one could lead out of the folder.
    Other,
}

struct Out<'a> {
    into: &'a Path,
    program: &'a str,
    room: u64,
    after: After<'a>,
}

impl Out<'_> {
    fn put(&mut self, name: &Path, kind: Kind, bytes: &mut impl Read) -> io::Result<()> {
        let refused = |why: &str| {
            let error = format!("{} {why}", name.display());
            io::Error::new(io::ErrorKind::InvalidData, error)
        };
        let is_inside = name.components().all(|part| match part {
            // Windows reads these as another folder or another stream, wherever the archive is from.
            Component::Normal(part) => !part.to_string_lossy().contains([':', '\\']),
            _ => false,
        });
        if !is_inside {
            return Err(refused("leaves the folder"));
        }
        let kept: PathBuf = name.components().skip(1).collect();
        let path = self.into.join(&kept);
        let size = match kind {
            Kind::Folder => return fs::create_dir_all(path),
            Kind::Other => return Err(refused("is not a file")),
            Kind::File(_) if kept.as_os_str().is_empty() => return Err(refused("is not a folder")),
            Kind::File(size) => size,
        };
        self.room = self
            .room
            .checked_sub(size)
            .ok_or_else(|| refused("is too large"))?;
        let folder = path.parent().unwrap_or(self.into);
        fs::create_dir_all(folder)?;
        let mut file = File::create_new(&path)?;
        // One byte more is enough to know that the size announced is not the true one.
        if io::copy(&mut bytes.take(size + 1), &mut file)? != size {
            return Err(refused("has not the size announced"));
        }
        #[cfg(unix)]
        if kept == Path::new(self.program) {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.sync_all()?;
        super::sync_folder(folder)?;
        (self.after)()
    }
}
