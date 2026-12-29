#!/usr/bin/env python3
"""Makes every icon file from assets/icon/cartouche.svg. The files are committed, so that a build
needs none of this: run it only when the drawing changes. Needs rsvg-convert and ImageMagick.

    tools/icons.py                 writes the files
    tools/icons.py --sheet out.png also draws the sheet to look at: masks, one colour, sizes
"""

import struct
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICON = ROOT / "assets/icon"
RES = ROOT / "crates/cartouche-app/android/res"
APP_ID = "org.cartouche.app"
MADE = "<!-- Made by tools/icons.py from assets/icon/cartouche.svg: change it there. -->\n"

# At 16, 24 and 32 pixels the four teeth are a blur: three wider ones, on whole pixels at 16 and 32,
# and less ground around.
SMALL_TEETH = "".join(f"M{x} 83H{x + 14}V104H{x}Z" for x in (29, 57, 85))
SMALL_VIEW = (8, 13, 112, 26)  # left, top, side, corner
# The cartridge in Android's 108 dp: half size, its middle (64, 69) in the middle. Its farthest
# corner is then 31.4 dp away, inside the 33 dp that every mask shows.
SCALE, MOVE_X, MOVE_Y = 0.5, 22, 19.5

source = ElementTree.parse(ICON / "cartouche.svg").getroot()
parts = {part.get("id"): part for part in source if part.get("id")}
ground = parts["ground"].get("fill")
FACE = ("body", "screen", "cross", "button", "teeth")
full = tuple(float(parts["ground"].get(k)) for k in ("x", "y", "width", "rx"))


def path(name, d=None, fill=None):
    return f'<path fill="{fill or parts[name].get("fill")}" d="{d or parts[name].get("d")}"/>'


def svg(view=full, small=False, corner=None, margin=0.0):
    """The icon on its ground. `margin` is the clear space around it, as a part of the whole."""
    left, top, side, rx = view
    rx = rx if corner is None else corner
    pad = side * margin / (1 - 2 * margin)
    face = "".join(path(n, SMALL_TEETH if small and n == "teeth" else None) for n in FACE)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" '
        f'viewBox="{left - pad:g} {top - pad:g} {side + 2 * pad:g} {side + 2 * pad:g}">'
        f'<rect x="{left:g}" y="{top:g}" width="{side:g}" height="{side:g}" rx="{rx:g}" fill="{ground}"/>'
        f"{face}</svg>\n"
    )


def render(drawing, size):
    return subprocess.run(
        ["rsvg-convert", "-w", str(size), "-h", str(size)],
        input=drawing.encode(), capture_output=True, check=True,
    ).stdout


def picture(size, margin=0.0):
    """The PNG of one size: the simpler drawing at the small ones, without a margin."""
    if size <= 32:
        return render(svg(SMALL_VIEW, small=True), size)
    return render(svg(margin=margin), size)


def bitmap(png, size):
    """An icon's own bitmap: BGRA from the bottom row, then the unused one-bit mask."""
    rgba = subprocess.run(
        ["magick", "png:-", "-depth", "8", "rgba:-"], input=png, capture_output=True, check=True
    ).stdout
    rows = [rgba[y * size * 4 : (y + 1) * size * 4] for y in reversed(range(size))]
    bgra = bytearray(b"".join(rows))
    bgra[0::4], bgra[2::4] = bgra[2::4], bgra[0::4]
    mask = bytes((size + 31) // 32 * 4 * size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    return header + bytes(bgra) + mask


def windows():
    sizes = (16, 24, 32, 48, 64, 128, 256)
    # Windows reads the largest as a PNG, the others as bitmaps.
    images = [picture(s) if s == 256 else bitmap(picture(s), s) for s in sizes]
    entries = [
        struct.pack("<BBBBHHI", s % 256, s % 256, 0, 0, 1, 32, len(data))
        for s, data in zip(sizes, images)
    ]
    head = struct.pack("<HHH", 0, 1, len(sizes))
    offset = len(head) + 16 * len(sizes)
    ico = head
    for entry, data in zip(entries, images):
        ico += entry + struct.pack("<I", offset)
        offset += len(data)
    (ICON / "cartouche.ico").write_bytes(ico + b"".join(images))

    # The same as a compiled resource, which MSVC's linker takes as it is: no resource compiler.
    def resource(kind, name, data):
        header = struct.pack("<IIHHHHIHHII", len(data), 32, 0xFFFF, kind, 0xFFFF, name, 0, 0x1030, 0x409, 0, 0)
        return header + data + bytes(-len(data) % 4)

    res = struct.pack("<IIHHHHIHHII", 0, 32, 0xFFFF, 0, 0xFFFF, 0, 0, 0, 0, 0, 0)
    for n, data in enumerate(images, 1):
        res += resource(3, n, data)
    group = head + b"".join(e + struct.pack("<H", n) for n, e in enumerate(entries, 1))
    res += resource(14, 1, group)
    (ICON / "cartouche.res").write_bytes(res)


def macos():
    # Apple's grid: the shape takes 824 of 1024, the rest is clear.
    margin = 100 / 1024
    sizes = {
        "icp4": 16, "icp5": 32, "ic11": 32, "ic12": 64, "ic07": 128,
        "ic13": 256, "ic08": 256, "ic14": 512, "ic09": 512, "ic10": 1024,
    }
    chunks = b""
    for kind, size in sizes.items():
        # ic11 is 16 points on a dense screen: 32 pixels, but it has the margin of the others.
        data = render(svg(margin=margin), size) if kind == "ic11" else picture(size, margin)
        chunks += kind.encode() + struct.pack(">I", len(data) + 8) + data
    (ICON / "cartouche.icns").write_bytes(b"icns" + struct.pack(">I", len(chunks) + 8) + chunks)


def vector(body, side=108, scale=SCALE, move_x=MOVE_X, move_y=MOVE_Y):
    return (
        '<?xml version="1.0" encoding="utf-8"?>\n' + MADE
        + '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        f'    android:width="{side}dp"\n    android:height="{side}dp"\n'
        f'    android:viewportWidth="{side}"\n    android:viewportHeight="{side}">\n'
        f'    <group android:scaleX="{scale}" android:scaleY="{scale}" '
        f'android:translateX="{move_x}" android:translateY="{move_y}">\n{body}    </group>\n</vector>\n'
    )


def resources(body):
    return '<?xml version="1.0" encoding="utf-8"?>\n' + MADE + body


def android():
    colour = "".join(
        f'        <path android:fillColor="{parts[n].get("fill")}"\n'
        f'            android:pathData="{parts[n].get("d")}" />\n'
        for n in FACE
    )
    # One colour, which the launcher chooses: the eyes and the teeth are holes in the cartridge.
    holes = " ".join(parts[n].get("d") for n in ("body", "cross", "button", "teeth"))
    single = (
        '        <path android:fillColor="#ffffff" android:fillType="evenOdd"\n'
        f'            android:pathData="{holes}" />\n'
    )
    theme = (
        '<resources>\n    <style name="Cartouche" parent="@android:style/Theme.DeviceDefault.NoActionBar">\n'
        '        <item name="android:windowBackground">@drawable/splash</item>\n{}    </style>\n</resources>\n'
    )
    files = {
        "drawable/ic_launcher_foreground.xml": vector(colour),
        "drawable/ic_launcher_monochrome.xml": vector(single),
        # Small, and nearly as wide as the 24 dp Android gives it.
        "drawable/ic_notification.xml": vector(
            single.replace(parts["teeth"].get("d"), SMALL_TEETH), 24, 0.2, -0.8, -1.8
        ),
        "mipmap-anydpi-v26/ic_launcher.xml": resources(
            '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
            '    <background android:drawable="@color/icon_ground" />\n'
            '    <foreground android:drawable="@drawable/ic_launcher_foreground" />\n'
            '    <monochrome android:drawable="@drawable/ic_launcher_monochrome" />\n'
            "</adaptive-icon>\n"
        ),
        "values/colors.xml": resources(
            f'<resources>\n    <color name="icon_ground">{ground}</color>\n</resources>\n'
        ),
        # Before Android 12 the launch shows the window's background: the same cartridge, at the
        # size Android 12 gives it. It is the one in pixels that then moves: splash_logo.xml comes
        # from src/logo, whose test says when it is not the same any more.
        "drawable/splash.xml": resources(
            '<layer-list xmlns:android="http://schemas.android.com/apk/res/android">\n'
            '    <item android:drawable="@color/icon_ground" />\n'
            '    <item android:drawable="@drawable/splash_logo"\n'
            '        android:width="288dp" android:height="288dp" android:gravity="center" />\n'
            "</layer-list>\n"
        ),
        "values/styles.xml": resources(theme.format("")),
        "values-v31/styles.xml": resources(theme.format(
            '        <item name="android:windowSplashScreenBackground">@color/icon_ground</item>\n'
            '        <item name="android:windowSplashScreenAnimatedIcon">@drawable/splash_logo</item>\n'
        )),
    }
    for name, content in files.items():
        (RES / name).parent.mkdir(parents=True, exist_ok=True)
        (RES / name).write_text(content)


def sheet(out):
    """The adaptive icon under its masks, in one colour, and the desktop's sizes, enlarged too."""
    face = "".join(path(n) for n in FACE)
    layer = f'<g transform="translate({MOVE_X} {MOVE_Y}) scale({SCALE})">'
    holes = " ".join(parts[n].get("d") for n in ("body", "cross", "button", "teeth"))
    # A launcher shows the middle 72 dp of the 108.
    def masked(mask, ground_colour, drawing):
        return (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="18 18 72 72">'
            f'<clipPath id="m">{mask}</clipPath><g clip-path="url(#m)">'
            f'<rect width="108" height="108" fill="{ground_colour}"/>{layer}{drawing}</g></g></svg>'
        )

    circle = '<circle cx="54" cy="54" r="36"/>'
    square = '<rect x="18" y="18" width="72" height="72" rx="8"/>'
    one = f'<path fill="#1b4d3e" fill-rule="evenodd" d="{holes}"/>'
    with tempfile.TemporaryDirectory() as folder:
        def save(name, data):
            (Path(folder) / name).write_bytes(data)
            return str(Path(folder) / name)

        top = [
            save("round.png", render(masked(circle, ground, face), 256)),
            save("square.png", render(masked(square, ground, face), 256)),
            save("single.png", render(masked(circle, "#cde8da", one), 256)),
            save("256.png", picture(256)),
        ]
        sizes = []
        for s in (16, 32, 48):
            small = save(f"{s}.png", picture(s))
            big = str(Path(folder) / f"{s}-big.png")
            subprocess.run(["magick", small, "-scale", "256x256", big], check=True)
            sizes += [small, big]
        rows = [str(Path(folder) / "top.png"), str(Path(folder) / "sizes.png")]
        framed = ["-bordercolor", "#808080", "-border", "12"]
        for row, images in zip(rows, (top, sizes)):
            subprocess.run(
                ["magick", *images, "-background", "#808080", "-gravity", "center", *framed,
                 "+append", row], check=True)
        subprocess.run(
            ["magick", *rows, "-background", "#808080", "-gravity", "west", "-append", *framed, out],
            check=True)


ICON.mkdir(parents=True, exist_ok=True)
(ROOT / f"assets/linux/{APP_ID}.svg").write_text(MADE + svg())
(ICON / "cartouche-256.png").write_bytes(picture(256))
windows()
macos()
android()
if "--sheet" in sys.argv:
    sheet(sys.argv[sys.argv.index("--sheet") + 1])
