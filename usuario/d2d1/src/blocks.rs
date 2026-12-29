//! Compressed images (BC1, BC2 and BC3): each block has sixteen pixels, with two colors and what
//! share of each one there is in every pixel.

/// The side of a block, in pixels.
pub const SIDE: usize = 4;

const BC1: u32 = 71;
const BC2: u32 = 74;
const BC3: u32 = 77;

/// The bytes of each block, if the format is one of these.
pub fn size_of(kind: u32) -> Option<usize> {
    match kind {
        BC1 => Some(8),
        BC2 | BC3 => Some(16),
        _ => None,
    }
}

/// The three colors, blue first, of a number with 5, 6 and 5 bits.
fn color(bits: u16) -> [u32; 3] {
    let (red, green, blue) = (bits >> 11, bits >> 5 & 63, bits & 31);
    let [red, blue] = [red, blue].map(|part| (part << 3 | part >> 2) as u32);
    [blue, (green << 2 | green >> 4) as u32, red]
}

/// The sixteen pixels of a block, by rows and with blue first.
pub fn open(kind: u32, block: &[u8]) -> [[u8; 4]; 16] {
    let colors = &block[block.len() - 8..];
    let short = |at: usize| u16::from_le_bytes([colors[at], colors[at + 1]]);
    let (first, second) = (short(0), short(2));
    let (a, b) = (color(first), color(second));
    let blend = |one: u32, other: u32, all: u32| {
        let [blue, green, red] =
            core::array::from_fn(|at| ((a[at] * one + b[at] * other + all / 2) / all) as u8);
        [blue, green, red, 255]
    };
    // Only the first format has holes, and it says so with the order of the colors.
    let (third, fourth) = match kind != BC1 || first > second {
        true => (blend(2, 1, 3), blend(1, 2, 3)),
        false => (blend(1, 1, 2), [0; 4]),
    };
    let palette = [blend(1, 0, 1), blend(0, 1, 1), third, fourth];
    let picks = u32::from_le_bytes([colors[4], colors[5], colors[6], colors[7]]);
    let mut pixels = core::array::from_fn(|at| palette[(picks >> (2 * at) & 3) as usize]);
    if kind == BC1 {
        return pixels;
    }
    let bits = block[..8].iter().rev();
    let bits = bits.fold(0_u64, |all, byte| all << 8 | *byte as u64);
    for (at, pixel) in pixels.iter_mut().enumerate() {
        pixel[3] = match kind {
            BC2 => (bits >> (4 * at) & 15) as u8 * 17,
            _ => level(
                block[0] as u32,
                block[1] as u32,
                (bits >> (16 + 3 * at) & 7) as u32,
            ),
        };
    }
    pixels
}

/// One of the eight opacities between two, or between two and the extremes.
fn level(first: u32, second: u32, pick: u32) -> u8 {
    let steps = if first > second { 7 } else { 5 };
    let value = match pick {
        0 => first,
        1 => second,
        6 if steps == 5 => 0,
        7 if steps == 5 => 255,
        pick => ((steps + 1 - pick) * first + (pick - 1) * second + steps / 2) / steps,
    };
    value as u8
}
