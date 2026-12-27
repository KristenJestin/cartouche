const MANIFEST: &str = include_str!("../android/AndroidManifest.xml");

/// The value of an attribute the manifest holds once.
fn attribute(name: &str) -> &'static str {
    let start = format!("{name}=\"");
    let mut values = MANIFEST.split(start.as_str()).skip(1);
    let value = values.next().unwrap_or_else(|| panic!("no {name}"));
    assert_eq!(values.next(), None, "{name} is there twice");
    value.split('"').next().unwrap_or_default()
}

#[test]
fn the_android_app_has_its_id_and_starts_at_android_9() {
    assert_eq!(attribute(" package"), "org.cartouche.app");
    assert_eq!(attribute("android:minSdkVersion"), "28");
}

#[test]
fn the_android_app_follows_the_rotation_without_restarting() {
    assert!(
        !MANIFEST.contains("android:screenOrientation"),
        "an orientation is locked"
    );
    // Android restarts the activity for a change that is not in this list, and a rotation is
    // these four together.
    let handled: Vec<_> = attribute("android:configChanges").split('|').collect();
    for change in [
        "orientation",
        "screenSize",
        "smallestScreenSize",
        "screenLayout",
    ] {
        assert!(handled.contains(&change), "{change} restarts the app");
    }
}
