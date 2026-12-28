// The wave of a curtain, over the screen that is above. Behind it that screen is seen, and before
// it nothing is: what is under shows through.
//
// params[0]: how far it went, from 0 to 1, then the pixels to a dot.
// params[1]: where it starts, in pixels: left, top, width, height.
// params[2], params[3]: its colours, in sRGB: at its front, then at its back.

// How wide the wave is, and each of its two edges, next to the way from its start to the sides.
const WIDE: f32 = 0.8;
const SOFT: f32 = 0.3;
// Already on what was pressed at the first image.
const FIRST: f32 = 0.12;

// The same matrix as `bayer` in pixel.rs.
fn bayer(dot: vec2<u32>) -> f32 {
    var value = 0u;
    for (var bit = 0u; bit < 3u; bit++) {
        let x = (dot.x >> bit) & 1u;
        let y = (dot.y >> bit) & 1u;
        value = value * 4u + (2u * (x ^ y) + y);
    }
    return (f32(value) + 0.5) / 64.0;
}

// How far a dot is on one axis: 0 in what was pressed, 1 at the side of the window.
fn far(at: f32, start: f32, long: f32, whole: f32) -> f32 {
    if (at < start) {
        return (start - at) / start;
    }
    let end = start + long;
    if (at > end) {
        return (at - end) / (whole - end);
    }
    return 0.0;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4<f32> {
    let gone = u_rune.params[0].x;
    let dot = u_rune.params[0].y;
    let start = u_rune.params[1];
    let cell = floor(in.uv * u_rune.pixel_size / dot);
    let at = (cell + 0.5) * dot;
    let size = u_rune.pixel_size;
    let away = clamp(
        max(far(at.x, start.x, start.z, size.x), far(at.y, start.y, start.w, size.y)),
        0.0,
        1.0,
    );
    let front = FIRST + gone * 2.0;
    let least = bayer(vec2<u32>(cell));
    if ((front - WIDE - away) / SOFT > least) {
        return rune_sample(in.uv);
    }
    if ((front - away) / SOFT > least) {
        let is_back = (front - away) / WIDE + least * 0.6 > 1.0;
        let colour = select(u_rune.params[2], u_rune.params[3], is_back);
        return rune_from_srgb(vec4<f32>(colour.rgb, 1.0));
    }
    return vec4<f32>(0.0);
}
