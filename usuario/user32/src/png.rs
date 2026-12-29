//! Reading of PNG images, for the icons that carry them and for `gdiplus.dll`. `miniz_oxide` does
//! the decompression; here are the headers, the filters and the ways of storing the color.

use alloc::vec::Vec;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

pub const SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1A\n";

/// Where the points of each pass start and how far apart they are in an interlaced image: (x, y,
/// step in x, step in y).
const PASSES: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

/// How each point is stored.
struct Format {
    kind: u8,
    depth: usize,
    /// Palette colors, with their opacity.
    palette: Vec<u32>,
    /// The color taken as transparent, just as it is stored.
    transparent: Option<[u16; 3]>,
}

const GRAY: u8 = 0;
const RGB: u8 = 2;
const INDEXED: u8 = 3;
const GRAY_ALPHA: u8 = 4;
const RGB_ALPHA: u8 = 6;

fn argb(alpha: u8, red: u8, green: u8, blue: u8) -> u32 {
    u32::from_be_bytes([alpha, red, green, blue])
}

impl Format {
    fn channels(&self) -> usize {
        match self.kind {
            GRAY | INDEXED => 1,
            GRAY_ALPHA => 2,
            RGB => 3,
            _ => 4,
        }
    }

    fn is_known(&self) -> bool {
        match self.kind {
            GRAY => matches!(self.depth, 1 | 2 | 4 | 8 | 16),
            INDEXED => matches!(self.depth, 1 | 2 | 4 | 8),
            RGB | GRAY_ALPHA | RGB_ALPHA => matches!(self.depth, 8 | 16),
            _ => false,
        }
    }

    /// Bytes a row takes up, without that of its filter.
    fn stride(&self, width: usize) -> usize {
        (width * self.channels() * self.depth).div_ceil(8)
    }

    /// A value of a row, just as it is stored.
    fn sample(&self, row: &[u8], index: usize) -> u16 {
        match self.depth {
            8 => row[index] as u16,
            16 => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
            depth => {
                let bit = index * depth;
                (row[bit / 8] >> (8 - depth - bit % 8)) as u16 & ((1 << depth) - 1)
            }
        }
    }

    /// The same one, from 0 to 255.
    fn level(&self, value: u16) -> u8 {
        match self.depth {
            16 => (value >> 8) as u8,
            depth => (value as u32 * 255 / ((1 << depth) - 1)) as u8,
        }
    }

    fn pixel(&self, row: &[u8], x: usize) -> u32 {
        let raw = |channel: usize| self.sample(row, x * self.channels() + channel);
        let level = |channel: usize| self.level(raw(channel));
        let opaque = |color: [u16; 3]| {
            if self.transparent == Some(color) {
                0
            } else {
                255
            }
        };
        match self.kind {
            INDEXED => self
                .palette
                .get(raw(0) as usize)
                .copied()
                .unwrap_or(0xFF00_0000),
            GRAY => argb(opaque([raw(0); 3]), level(0), level(0), level(0)),
            GRAY_ALPHA => argb(level(1), level(0), level(0), level(0)),
            RGB => {
                let alpha = opaque([raw(0), raw(1), raw(2)]);
                argb(alpha, level(0), level(1), level(2))
            }
            _ => argb(level(3), level(0), level(1), level(2)),
        }
    }
}

/// Undoes the filter of a row, which relies on what is to the left and on the row above. `None` if
/// it is not an existing one.
fn unfilter(filter: u8, row: &mut [u8], above: &[u8], size: usize) -> Option<()> {
    for at in 0..row.len() {
        let left = if at >= size { row[at - size] } else { 0 };
        let corner = if at >= size { above[at - size] } else { 0 };
        let up = above[at];
        let guess = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => ((left as u16 + up as u16) / 2) as u8,
            4 => {
                let (a, b, c) = (left as i32, up as i32, corner as i32);
                let near = |value: i32| (a + b - c - value).abs();
                if near(a) <= near(b) && near(a) <= near(c) {
                    left
                } else if near(b) <= near(c) {
                    up
                } else {
                    corner
                }
            }
            _ => return None,
        };
        row[at] = row[at].wrapping_add(guess);
    }
    Some(())
}

/// Width, height and points, from top to bottom, with the opacity in the high byte. Sides longer
/// than `largest` are not accepted.
pub fn decode(data: &[u8], largest: usize) -> Option<(usize, usize, Vec<u32>)> {
    let mut rest = data.strip_prefix(&SIGNATURE)?;
    let word = |bytes: &[u8], at: usize| -> Option<usize> {
        Some(u32::from_be_bytes(*bytes.get(at..)?.first_chunk()?) as usize)
    };
    let mut header: Option<&[u8; 13]> = None;
    let mut palette = Vec::new();
    let mut transparency: &[u8] = &[];
    let mut compressed = Vec::new();
    // Each chunk: size, type, data and a checksum that is not verified.
    loop {
        let size = word(rest, 0)?;
        let kind = rest.get(4..8)?;
        let body = rest.get(8..8usize.checked_add(size)?)?;
        match kind {
            b"IHDR" => header = Some(body.first_chunk()?),
            b"PLTE" => {
                let colors = body.as_chunks::<3>().0;
                palette = colors.iter().map(|&[r, g, b]| argb(255, r, g, b)).collect();
            }
            b"tRNS" => transparency = body,
            b"IDAT" => compressed.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        rest = rest.get(size + 12..)?;
    }
    let header = header?;
    let (width, height) = (word(header, 0)?, word(header, 4)?);
    let [depth, kind, _, _, interlaced] = header[8..] else {
        return None;
    };
    let halves = transparency.as_chunks::<2>().0;
    let half = |at: usize| halves.get(at).map(|&pair| u16::from_be_bytes(pair));
    let transparent = match kind {
        GRAY => half(0).map(|gray| [gray; 3]),
        RGB => (|| Some([half(0)?, half(1)?, half(2)?]))(),
        _ => None,
    };
    if kind == INDEXED {
        for (color, &alpha) in palette.iter_mut().zip(transparency) {
            *color = *color & 0xFF_FFFF | (alpha as u32) << 24;
        }
    }
    let format = Format {
        kind,
        depth: depth as usize,
        palette,
        transparent,
    };
    let sides = 1..=largest;
    if !format.is_known() || !sides.contains(&width) || !sides.contains(&height) {
        return None;
    }

    let passes: &[_] = match interlaced {
        0 => &[(0, 0, 1, 1)],
        1 => &PASSES,
        _ => return None,
    };
    let most = (format.stride(width) + 1) * height * 2 + 4096;
    let raw = decompress_to_vec_zlib_with_limit(&compressed, most).ok()?;
    let mut raw = &raw[..];
    let mut pixels = alloc::vec![0; width * height];
    let pixel_size = (format.channels() * format.depth).div_ceil(8);
    for &(left, top, step_x, step_y) in passes {
        let columns = width.saturating_sub(left).div_ceil(step_x);
        if columns == 0 {
            continue;
        }
        let stride = format.stride(columns);
        let mut above = alloc::vec![0; stride];
        for y in (top..height).step_by(step_y) {
            let (line, next) = raw.split_at_checked(stride + 1)?;
            raw = next;
            let mut row = line[1..].to_vec();
            unfilter(line[0], &mut row, &above, pixel_size)?;
            for column in 0..columns {
                pixels[y * width + left + column * step_x] = format.pixel(&row, column);
            }
            above = row;
        }
    }
    Some((width, height, pixels))
}
