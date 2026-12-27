//! `tools/fetch-cores.sh`, on a repository made up for the test: nothing comes from the network.
#![cfg(unix)]

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output};

/// sha256 of `LIBRARY`.
const SHA256: &str = "31f109ab38348582abdc9e1c9942f74505c719e98c6d0ab6fbcfdccfd8c9935b";
const LIBRARY: &[u8] = b"a library";

struct Repository(tempfile::TempDir);

impl Repository {
    fn new(sha256: &str) -> Repository {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("tools")).unwrap();
        fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/fetch-cores.sh"),
            folder.path().join("tools/fetch-cores.sh"),
        )
        .unwrap();
        let zip = folder.path().join("core.zip");
        let pins = format!(
            "# a comment\ncore mgba 1 MPL-2.0 nowhere\nfile linux-x86_64 mgba {sha256} file://{}\n",
            zip.display()
        );
        fs::write(folder.path().join("tools/cores.txt"), pins).unwrap();
        let mut zip = zip::ZipWriter::new(File::create(zip).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, bytes) in [("cores/a.so", LIBRARY), ("cores/a.info", b"about it")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        Repository(folder)
    }

    fn fetch(&self) -> Output {
        Command::new("bash")
            .arg(self.0.path().join("tools/fetch-cores.sh"))
            .arg("linux-x86_64")
            .output()
            .unwrap()
    }

    fn library(&self) -> PathBuf {
        self.0.path().join("cores/linux-x86_64/libmgba_libretro.so")
    }
}

#[test]
fn a_wrong_sha256_is_refused() {
    let pinned = "0".repeat(64);
    let repository = Repository::new(&pinned);
    let output = repository.fetch();
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    for part in ["mgba for linux-x86_64", "core.zip", &pinned, SHA256] {
        assert!(said.contains(part), "{part}\n{said}");
    }
    assert!(!repository.library().exists());
}

#[test]
fn the_pinned_core_is_fetched_once() {
    let repository = Repository::new(SHA256);
    let output = repository.fetch();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read(repository.library()).unwrap(), LIBRARY);

    // Its address is gone: what is there is enough. Once damaged, it is not, and the failure says
    // which core is missing.
    fs::remove_file(repository.0.path().join("core.zip")).unwrap();
    assert!(repository.fetch().status.success());
    fs::write(repository.library(), b"damaged").unwrap();
    let output = repository.fetch();
    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("mgba for linux-x86_64"), "{said}");
}
