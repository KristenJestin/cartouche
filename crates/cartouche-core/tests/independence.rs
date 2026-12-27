use std::collections::{BTreeMap, BTreeSet};

/// Every package of the lock file, with the packages it depends on. The lock file is read, rather
/// than `cargo tree` run, because it holds the dependencies of every system and needs no network.
fn locked_packages() -> BTreeMap<String, Vec<String>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock");
    let lock = std::fs::read_to_string(path).expect("the workspace has a Cargo.lock");
    let mut packages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current = String::new();
    for line in lock.lines() {
        if let Some(name) = line.strip_prefix("name = ") {
            current = name.trim_matches('"').to_owned();
            packages.entry(current.clone()).or_default();
        } else if let Some(entry) = line.strip_prefix(" \"") {
            // "name", or "name version" when the lock file holds several versions.
            let name = entry.split(['"', ' ']).next().unwrap_or_default();
            packages
                .get_mut(&current)
                .expect("a dependency follows its package")
                .push(name.to_owned());
        }
    }
    packages
}

fn everything_under(root: &str) -> BTreeSet<String> {
    let packages = locked_packages();
    let mut seen = BTreeSet::new();
    let mut left = packages[root].clone();
    while let Some(name) = left.pop() {
        if seen.insert(name.clone()) {
            left.extend(packages[&name].iter().cloned());
        }
    }
    seen
}

fn rune_under(root: &str) -> Vec<String> {
    everything_under(root)
        .into_iter()
        .filter(|name| name == "rune" || name.starts_with("rune-"))
        .collect()
}

#[test]
fn the_core_does_not_depend_on_the_interface() {
    assert!(
        !rune_under("cartouche-app").is_empty(),
        "the app draws with Rune: not seeing it means this test reads the lock file wrong"
    );
    for core in ["cartouche-core", "cartouche-emu", "cartouche-sync"] {
        assert_eq!(rune_under(core), Vec::<String>::new(), "{core}");
    }
}
