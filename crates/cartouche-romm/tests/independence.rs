//! RomM will be replaced: nothing of it may be needed anywhere else.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn sources(folder: &Path, into: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|end| end == "rs") {
            into.push(path);
        }
    }
}

/// The names between the braces, or the only one, of each `pub use <module>::...;`.
fn exported(lib: &str) -> BTreeSet<String> {
    lib.lines()
        .filter_map(|line| line.strip_prefix("pub use ")?.strip_suffix(';'))
        .flat_map(|used| {
            let names = used.rsplit("::").next().unwrap();
            let names = names.trim_matches(['{', '}']).split(", ");
            names.map(str::to_owned).collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn what_leaves_the_crate_is_known() {
    let lib = fs::read_to_string(crates().join("cartouche-romm/src/lib.rs")).unwrap();
    let known = ["Answer", "Device", "Romm", "Server", "SignIn"];
    assert_eq!(exported(&lib), known.map(str::to_owned).into());
    // Rust itself refuses a public function that shows a type of a private module: this one.
    assert!(!lib.contains("pub mod"), "every module is private");
}

#[test]
fn no_romm_type_is_visible_outside_its_crate() {
    let mut files = Vec::new();
    for name in [
        "cartouche-core",
        "cartouche-emu",
        "cartouche-library",
        "cartouche-sync",
    ] {
        sources(&crates().join(name), &mut files);
    }
    assert!(files.len() > 10, "the sources are found");
    for file in files {
        let text = fs::read_to_string(&file).unwrap().to_lowercase();
        assert!(!text.contains("romm"), "{} speaks of RomM", file.display());
    }
}

#[test]
fn only_the_app_may_depend_on_it() {
    let lock = fs::read_to_string(crates().join("../Cargo.lock")).unwrap();
    let packages = lock.split("[[package]]").skip(1);
    let users: Vec<&str> = packages
        .filter(|package| package.contains("\n \"cartouche-romm\""))
        .map(|package| package.split('"').nth(1).unwrap())
        .filter(|name| *name != "cartouche-app")
        .collect();
    assert!(lock.contains("name = \"cartouche-romm\""));
    assert_eq!(users, Vec::<&str>::new());
}

#[test]
fn neither_crate_knows_the_interface() {
    for name in ["cartouche-library", "cartouche-romm", "cartouche-sync"] {
        let manifest = fs::read_to_string(crates().join(name).join("Cargo.toml")).unwrap();
        assert!(!manifest.contains("rune") && !manifest.contains("cartouche-app"));
    }
}
