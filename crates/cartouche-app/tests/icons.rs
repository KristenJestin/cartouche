//! The icon of each system. The files are made by `tools/icons.py` from one drawing and committed:
//! these tests read them, and what names them.

const MANIFEST: &str = include_str!("../android/AndroidManifest.xml");

fn file(path: &str) -> Vec<u8> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    std::fs::read(format!("{root}/{path}")).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn text(path: &str) -> String {
    String::from_utf8(file(path)).unwrap()
}

fn res(path: &str) -> String {
    text(&format!("crates/cartouche-app/android/res/{path}"))
}

fn number(bytes: &[u8], at: usize, length: usize) -> usize {
    let digits = &bytes[at..at + length];
    digits.iter().rev().fold(0, |n, &b| n << 8 | usize::from(b))
}

#[test]
fn the_apk_declares_its_icon() {
    assert!(
        MANIFEST.contains("android:icon=\"@mipmap/ic_launcher\""),
        "the APK declares no icon"
    );
    let icon = res("mipmap-anydpi-v26/ic_launcher.xml");
    for layer in [
        "<background android:drawable=\"@color/icon_ground\"",
        "<foreground android:drawable=\"@drawable/ic_launcher_foreground\"",
        "<monochrome android:drawable=\"@drawable/ic_launcher_monochrome\"",
    ] {
        assert!(icon.contains(layer), "no {layer}");
    }
    assert!(res("values/colors.xml").contains("\"icon_ground\">#4a35c9<"));
    let single = res("drawable/ic_launcher_monochrome.xml");
    assert_eq!(single.matches("<path").count(), 1);
    assert!(
        single.contains("android:fillType=\"evenOdd\""),
        "no holes for the eyes"
    );
}

/// Android only keeps the shape of a notification's icon, in one colour.
#[test]
fn a_notification_shows_the_cartridge_in_one_colour() {
    let icon = res("drawable/ic_notification.xml");
    assert_eq!(icon.matches("<path").count(), 1);
    assert!(icon.contains("android:fillType=\"evenOdd\""));
    assert!(icon.contains("android:width=\"24dp\""));
}

#[test]
fn android_shows_the_same_cartridge_while_the_app_starts() {
    assert!(MANIFEST.contains("android:theme=\"@style/Cartouche\""));
    let since_12 = res("values-v31/styles.xml");
    assert!(since_12.contains("windowSplashScreenBackground\">@color/icon_ground<"));
    assert!(
        since_12.contains("windowSplashScreenAnimatedIcon\">@drawable/ic_launcher_foreground<")
    );
    assert!(res("values/styles.xml").contains("windowBackground\">@drawable/splash<"));
    let before = res("drawable/splash.xml");
    assert!(before.contains("@color/icon_ground"));
    assert!(before.contains("@drawable/ic_launcher_foreground"));
}

#[test]
fn the_windows_program_carries_its_icon() {
    let ico = file("assets/icon/cartouche.ico");
    assert_eq!(number(&ico, 2, 2), 1, "not an icon");
    let sizes: Vec<_> = (0..number(&ico, 4, 2))
        .map(|i| match ico[6 + 16 * i] {
            0 => 256,
            width => u32::from(width),
        })
        .collect();
    assert_eq!(sizes, [16, 24, 32, 48, 64, 128, 256]);
    // The compiled resource the linker takes: one group of icons (type 14) over its images (3).
    let compiled = file("assets/icon/cartouche.res");
    let (mut at, mut kinds) = (0, Vec::new());
    while at < compiled.len() {
        let (data, header) = (number(&compiled, at, 4), number(&compiled, at + 4, 4));
        kinds.push(number(&compiled, at + 10, 2));
        at = (at + header + data).next_multiple_of(4);
    }
    assert_eq!(kinds, [0, 3, 3, 3, 3, 3, 3, 3, 14]);
    assert!(text("crates/cartouche-app/build.rs").contains("assets/icon/cartouche.res"));
}

#[test]
fn macos_has_its_icon_beside_the_program() {
    let icns = file("assets/icon/cartouche.icns");
    assert_eq!(&icns[..4], b"icns");
    assert_eq!(
        u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize,
        icns.len()
    );
    assert!(text("tools/desktop-archive.sh").contains("assets/icon/cartouche.icns"));
}

/// A dock finds the icon by the window's app id.
#[test]
fn linux_finds_the_icon_from_the_window() {
    let entry = text("assets/linux/org.cartouche.app.desktop");
    for line in ["Icon=org.cartouche.app", "StartupWMClass=org.cartouche.app"] {
        assert!(entry.lines().any(|l| l == line), "no {line}");
    }
    let icon = text("assets/linux/org.cartouche.app.svg");
    assert!(icon.contains("#4a35c9") && icon.contains("#8f7bff"));
}
