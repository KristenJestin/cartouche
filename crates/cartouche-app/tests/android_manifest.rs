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

#[test]
fn the_android_app_may_fetch_an_update_and_hand_it_to_the_system() {
    for permission in [
        "INTERNET",
        "REQUEST_INSTALL_PACKAGES",
        "UPDATE_PACKAGES_WITHOUT_USER_ACTION",
        "POST_NOTIFICATIONS",
    ] {
        let line = format!("<uses-permission android:name=\"android.permission.{permission}\" />");
        assert!(MANIFEST.contains(&line), "no {permission}");
    }
    // Our activity and not Rune's own: it is the one that starts the updates.
    assert!(MANIFEST.contains("android:name=\".CartoucheActivity\""));
}

#[test]
fn android_tells_the_new_version_that_it_is_in_place() {
    let (_, receiver) = MANIFEST.split_once("<receiver").expect("no receiver");
    let (receiver, _) = receiver.split_once("</receiver>").unwrap();
    assert!(receiver.contains("android:exported=\"false\""));
    assert!(receiver.contains("android.intent.action.MY_PACKAGE_REPLACED"));
}

/// What a build that is not published says: the app then looks for no update.
#[test]
fn the_committed_manifest_is_a_local_build() {
    assert_eq!(attribute("android:versionName"), "0.0.0-local");
    assert_eq!(attribute("android:versionCode"), "1");
}
