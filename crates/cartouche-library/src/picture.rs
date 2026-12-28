//! The logo as it is kept: small enough for a screen, its transparency kept.
//!
//! The file is read a row at a time and reduced as it goes, so that a huge one never is whole in
//! memory. At worst this holds, beside the file itself, 16 bytes for each pixel kept (16 MB), the
//! reduced picture (4 MB), two rows of the file and the file being written.

use std::io::Cursor;

use crate::Error;

/// The widest and the tallest a logo is kept.
const KEPT: u32 = 1024;
/// Far above any logo seen: beyond, reading it takes too long on a phone.
const LONGEST_SIDE: u32 = 16_384;
const MOST_PIXELS: u64 = 40_000_000;

/// The columns (the rows) of the whole picture, each given its place in the reduced one.
struct Axis {
    places: Vec<usize>,
    /// How many of them share each place.
    counts: Vec<u32>,
}

impl Axis {
    fn new(whole: u32, kept: u32) -> Axis {
        let place = |at: u32| (u64::from(at) * u64::from(kept) / u64::from(whole)) as usize;
        let places: Vec<usize> = (0..whole).map(place).collect();
        let mut counts = vec![0; kept as usize];
        for place in &places {
            counts[*place] += 1;
        }
        Axis { places, counts }
    }
}

/// The same picture as an RGBA PNG of at most [`KEPT`] pixels each way.
pub(crate) fn reduce(file: &[u8]) -> Result<Vec<u8>, Error> {
    let wrong = |_| Error::Nonsense("the logo is not a picture");
    let mut decoder = png::Decoder::new(Cursor::new(file));
    decoder.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    // Before anything is set aside for the pixels.
    let header = decoder.read_header_info().map_err(wrong)?;
    let (width, height) = header.size();
    let is_interlaced = header.interlaced;
    if width.max(height) > LONGEST_SIDE || u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Err(Error::TooLarge);
    }
    let longest = width.max(height).max(KEPT);
    let kept = |side: u32| {
        let kept =
            (u64::from(side) * u64::from(KEPT) + u64::from(longest) / 2) / u64::from(longest);
        (kept as u32).max(1)
    };
    let (kept_width, kept_height) = (kept(width), kept(height));
    let (across, down) = (Axis::new(width, kept_width), Axis::new(height, kept_height));

    let mut reader = decoder.read_info().map_err(wrong)?;
    let channels = reader.output_color_type().0.samples();
    // Red, green and blue weighed by the alpha: a transparent pixel has no colour to give. The most
    // that share a place is 17 by 17, which fits.
    let mut sums = vec![[0_u32; 4]; kept_width as usize * kept_height as usize];
    for (first_x, first_y, step_x, step_y) in passes(is_interlaced) {
        if first_x >= width {
            continue;
        }
        for y in (first_y..height).step_by(step_y) {
            let row = reader.next_row().map_err(wrong)?;
            let row = row.ok_or(Error::Nonsense("the logo is not a picture"))?;
            let line = down.places[y as usize] * kept_width as usize;
            let columns = (first_x..width).step_by(step_x);
            for (x, pixel) in columns.zip(row.data().chunks_exact(channels)) {
                let (red, green, blue, alpha) = match *pixel {
                    [grey, alpha] => (grey, grey, grey, alpha),
                    [red, green, blue, alpha] => (red, green, blue, alpha),
                    _ => return Err(Error::Nonsense("the logo is not a picture")),
                };
                let sum = &mut sums[line + across.places[x as usize]];
                let alpha = u32::from(alpha);
                sum[0] += u32::from(red) * alpha;
                sum[1] += u32::from(green) * alpha;
                sum[2] += u32::from(blue) * alpha;
                sum[3] += alpha;
            }
        }
    }
    drop(reader);

    let mut pixels = Vec::with_capacity(sums.len() * 4);
    for (place, [red, green, blue, alpha]) in sums.into_iter().enumerate() {
        let (x, y) = (place % kept_width as usize, place / kept_width as usize);
        let count = across.counts[x] * down.counts[y];
        let colour = |sum: u32| (sum + alpha / 2).checked_div(alpha).unwrap_or(0) as u8;
        let alpha = (alpha + count / 2) / count;
        pixels.extend([colour(red), colour(green), colour(blue), alpha as u8]);
    }
    write(kept_width, kept_height, &pixels).map_err(|_| Error::Nonsense("the logo cannot be kept"))
}

/// Where each pass over the file starts, and what it skips: the whole picture at once, or the seven
/// passes of an interlaced one (Adam7).
fn passes(is_interlaced: bool) -> impl Iterator<Item = (u32, u32, usize, usize)> {
    let adam7: &[_] = &[
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let whole: &[_] = &[(0, 0, 1, 1)];
    if is_interlaced { adam7 } else { whole }.iter().copied()
}

fn write(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An interlaced PNG, which the encoder cannot write: its rows are given to a stored deflate
    /// stream by hand. Grey and alpha.
    fn interlaced(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 2]) -> Vec<u8> {
        let mut rows = Vec::new();
        for (first_x, first_y, step_x, step_y) in passes(true) {
            if first_x >= width {
                continue;
            }
            for y in (first_y..height).step_by(step_y) {
                rows.push(0);
                rows.extend((first_x..width).step_by(step_x).flat_map(|x| pixel(x, y)));
            }
        }
        // One stored block, then the Adler-32 of the rows.
        let length = u16::try_from(rows.len()).unwrap();
        let mut deflated = vec![0x78, 0x01, 0x01];
        deflated.extend(length.to_le_bytes());
        deflated.extend((!length).to_le_bytes());
        deflated.extend(&rows);
        let (a, b) = rows.iter().fold((1_u32, 0_u32), |(a, b), byte| {
            let a = (a + u32::from(*byte)) % 65_521;
            (a, (b + a) % 65_521)
        });
        deflated.extend((b << 16 | a).to_be_bytes());

        let mut header = Vec::new();
        header.extend(width.to_be_bytes());
        header.extend(height.to_be_bytes());
        header.extend([8, 4, 0, 0, 1]);
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        for (kind, data) in [
            (b"IHDR", header),
            (b"IDAT", deflated),
            (b"IEND", Vec::new()),
        ] {
            file.extend((data.len() as u32).to_be_bytes());
            let body = [&kind[..], &data].concat();
            file.extend(&body);
            file.extend(crc(&body).to_be_bytes());
        }
        file
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0_u32, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
            })
        })
    }

    #[test]
    fn an_interlaced_logo_comes_out_as_the_same_one() {
        for (width, height) in [(1, 1), (3, 5), (13, 11)] {
            let pixel = |x: u32, y: u32| [(x * 19 + y * 7) as u8, 255];
            let kept = reduce(&interlaced(width, height, pixel)).unwrap();
            let decoder = png::Decoder::new(Cursor::new(kept));
            let mut reader = decoder.read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut pixels).unwrap();
            let expected: Vec<u8> = (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let [grey, alpha] = pixel(x, y);
                    [grey, grey, grey, alpha]
                })
                .collect();
            assert_eq!(pixels, expected, "{width}x{height}");
        }
    }
}
