//! Palettes, changing the format of a bitmap and counting its colors.

use crate::bitmap::{Image, Palette};
use crate::surface::{BIT_1, bits, is_indexed, multiply};
use crate::{Failure, Result, api, at, put};
use alloc::collections::BTreeSet;
use alloc::vec::Vec;

/// `PaletteType`.
const CUSTOM: i32 = 0;
const OPTIMAL: i32 = 1;
const BLACK_WHITE: i32 = 2;
const HALFTONE_8: i32 = 3;
const HALFTONE_256: i32 = 9;
const NAMED: i32 = 10;

/// The values of red, green and blue of those that have all their mixtures.
fn steps(kind: i32) -> Option<[usize; 3]> {
    Some(match kind {
        HALFTONE_8 => [2; 3],
        4 => [3; 3],
        5 => [4; 3],
        6 => [5; 3],
        7 => [6; 3],
        8 => [6, 7, 6],
        HALFTONE_256 => [8, 8, 4],
        _ => return None,
    })
}

/// One of the values, out of `count`.
fn level(at: usize, count: usize) -> u32 {
    match (at, count) {
        // In Windows the last of the eight stays one short.
        (7, 8) => 254,
        _ => (at * 255 / (count - 1)) as u32,
    }
}

const OPAQUE: u32 = 0xFF00_0000;

/// The colors of a kind of palette that does not depend on the image.
fn fixed(kind: i32) -> Option<Vec<u32>> {
    /// Those that are added to the mixtures.
    const OLD: [u32; 8] = [
        0xC0_C0C0, 0x80_8080, 0x80_0000, 0x00_8000, 0x00_0080, 0x80_8000, 0x80_0080, 0x00_8080,
    ];
    const NAMES: [u32; 16] = [
        0x00_0000, 0xFF_FFFF, 0xC0_C0C0, 0x80_8080, 0x80_0000, 0xFF_0000, 0x00_8000, 0x00_FF00,
        0x00_0080, 0x00_00FF, 0x80_8000, 0xFF_FF00, 0x80_0080, 0xFF_00FF, 0x00_8080, 0x00_FFFF,
    ];
    let mut colors: Vec<u32> = match kind {
        BLACK_WHITE => [0, 0xFF_FFFF].to_vec(),
        NAMED => NAMES.to_vec(),
        _ => {
            let [reds, greens, blues] = steps(kind)?;
            let mut colors = Vec::with_capacity(256);
            for red in 0..reds {
                for green in 0..greens {
                    for blue in 0..blues {
                        let [red, green] = [level(red, reds), level(green, greens)];
                        colors.push(red << 16 | green << 8 | level(blue, blues));
                    }
                }
            }
            if colors.len() < 252 {
                colors.extend_from_slice(&OLD);
            }
            colors
        }
    };
    colors.iter_mut().for_each(|color| *color |= OPAQUE);
    Some(colors)
}

/// The colors that best represent the image: the box with the widest range is split in two, until
/// there are enough of them.
fn optimal(image: &Image, count: usize) -> Vec<u32> {
    let channel = |color: u32, at: usize| (color >> (16 - at * 8) & 0xFF) as u8;
    // They are counted with five bits per channel.
    let mut found = alloc::vec![(0u32, [0u64; 3]); 1 << 15];
    for y in 0..image.height {
        for color in image.row(y).filter(|color| color >> 24 != 0) {
            let place = (0..3).fold(0, |place, at| place << 5 | channel(color, at) as usize >> 3);
            found[place].0 += 1;
            for (at, sum) in found[place].1.iter_mut().enumerate() {
                *sum += channel(color, at) as u64;
            }
        }
    }
    /// How many there are, and their average.
    type Group = (u32, [f32; 3]);
    let groups = found.iter().filter(|(count, _)| *count != 0);
    let groups: Vec<Group> = groups
        .map(|&(count, sums)| (count, sums.map(|sum| sum as f32 / count as f32)))
        .collect();
    if groups.is_empty() {
        return Vec::new();
    }
    let widest = |groups: &[Group]| {
        let range = |at: usize| {
            let values = groups.iter().map(|group| group.1[at]);
            let edges = values.fold((f32::MAX, 0.0f32), |(low, high), value| {
                (low.min(value), high.max(value))
            });
            edges.1 - edges.0
        };
        let ranges = [range(0), range(1), range(2)];
        let at = (0..3).fold(
            0,
            |best, at| if ranges[at] > ranges[best] { at } else { best },
        );
        (at, ranges[at])
    };
    let mut boxes = alloc::vec![groups];
    while boxes.len() < count {
        let ranges = boxes.iter().map(|groups| widest(groups));
        let best = ranges
            .enumerate()
            .max_by(|(_, (_, one)), (_, (_, other))| one.total_cmp(other));
        let Some((which, (at, range))) = best else {
            break;
        };
        if range == 0.0 {
            break;
        }
        let groups = &mut boxes[which];
        groups.sort_unstable_by(|one, other| one.1[at].total_cmp(&other.1[at]));
        let middle = (groups[0].1[at] + groups[groups.len() - 1].1[at]) / 2.0;
        let split = groups.partition_point(|group| group.1[at] <= middle);
        let rest = groups.split_off(split.clamp(1, groups.len() - 1));
        boxes.push(rest);
    }
    let average = |groups: &Vec<Group>| {
        let total: f32 = groups.iter().map(|group| group.0 as f32).sum();
        (0..3).fold(OPAQUE, |color, at| {
            let sum: f32 = groups
                .iter()
                .map(|group| group.1[at] * group.0 as f32)
                .sum();
            color | ((sum / total + 0.5) as u32) << (16 - at * 8)
        })
    };
    boxes.iter().map(average).collect()
}

/// `DitherType`.
const NONE: i32 = 0;
const SOLID: i32 = 1;
const DIFFUSED: i32 = 9;

/// How much a color has to exceed a value to take the next one, and out of how many. The patterns
/// that come out in Windows.
fn threshold(kind: i32, x: usize, y: usize) -> Option<(u32, u32)> {
    const SPIRAL_4: [[u8; 4]; 4] = [
        [16, 5, 9, 13],
        [12, 1, 2, 6],
        [8, 4, 3, 10],
        [15, 11, 7, 14],
    ];
    const SPIRAL_8: [[u8; 8]; 8] = [
        [62, 58, 46, 34, 29, 41, 53, 61],
        [54, 50, 28, 21, 17, 25, 49, 57],
        [42, 38, 16, 5, 9, 13, 37, 45],
        [32, 20, 12, 1, 2, 6, 22, 33],
        [35, 24, 8, 4, 3, 10, 18, 30],
        [47, 39, 15, 11, 7, 14, 40, 44],
        [59, 51, 27, 19, 23, 26, 52, 56],
        [63, 55, 43, 31, 36, 48, 60, 64],
    ];
    const DOUBLE_4: [[u8; 4]; 2] = [[1, 2, 6, 7], [4, 3, 5, 8]];
    const DOUBLE_8: [[u8; 8]; 4] = [
        [16, 5, 9, 13, 20, 24, 28, 17],
        [12, 1, 2, 6, 27, 32, 29, 21],
        [8, 4, 3, 10, 23, 31, 30, 25],
        [15, 11, 7, 14, 19, 29, 22, 18],
    ];
    // Each size is made of four copies of the previous one.
    let ordered = |size: usize| {
        let (mut value, mut by, mut side) = (0, 1, size / 2);
        let mut rest = 1;
        while side > 0 {
            let part = match ((x / rest) & 1, (y / rest) & 1) {
                (0, 0) => 0,
                (1, 1) => 1,
                (1, 0) => 2,
                _ => 3,
            };
            value = value * 4 + part;
            (by, side, rest) = (by * 4, side / 2, rest * 2);
        }
        (value + 1, by)
    };
    Some(match kind {
        2 => ordered(4),
        3 => ordered(8),
        4 => ordered(16),
        5 => (SPIRAL_4[y % 4][x % 4] as u32, 16),
        6 => (SPIRAL_8[y % 8][x % 8] as u32, 64),
        7 => (DOUBLE_4[y % 2][(x + y / 2 % 2 * 2) % 4] as u32, 8),
        8 => (DOUBLE_8[y % 4][(x + y / 4 % 2 * 4) % 8] as u32, 32),
        _ => return None,
    })
}

/// The place in the palette of the most similar color.
fn nearest(palette: &[u32], color: [i32; 3]) -> usize {
    let away = |entry: u32| -> i32 {
        let [_, red, green, blue] = entry.to_be_bytes().map(i32::from);
        let parts = [red, green, blue].into_iter().zip(color);
        parts
            .map(|(one, other)| (one - other) * (one - other))
            .sum()
    };
    let entries = palette.iter().enumerate();
    let solid = entries.filter(|(_, entry)| **entry >> 24 != 0);
    // Of two that are just as close, the last one.
    let best = solid.rev().min_by_key(|(_, entry)| away(**entry));
    best.map_or(0, |(at, _)| at)
}

fn parts(color: u32) -> [i32; 3] {
    let [_, red, green, blue] = color.to_be_bytes().map(i32::from);
    [red, green, blue]
}

/// The place of the colors already looked for, which are usually repeated.
struct Found(Vec<(u32, u8)>);

impl Found {
    const COUNT: usize = 1 << 12;

    fn new() -> Self {
        // No color is stored with something in the high byte.
        Self(alloc::vec![(u32::MAX, 0); Self::COUNT])
    }

    fn place(&mut self, palette: &[u32], color: [i32; 3]) -> usize {
        let whole = (color[0] << 16 | color[1] << 8 | color[2]) as u32;
        let slot = &mut self.0[(whole.wrapping_mul(0x9E37_79B1) >> 20) as usize % Self::COUNT];
        if slot.0 != whole {
            *slot = (whole, nearest(palette, color) as u8);
        }
        slot.1 as usize
    }
}

/// The image with a palette of its own: black and white, or the colors it has if they fit, or those
/// that best represent it. As in Windows, the opacity is lost.
pub fn reduce(image: &Image, format: i32) -> Result<Image> {
    if format == BIT_1 {
        let palette = [OPAQUE, 0xFFFF_FFFF];
        return with_palette(image, format, &palette, SOLID, CUSTOM, 0.0);
    }
    let count = 1 << bits(format);
    let mut own = BTreeSet::new();
    for y in 0..image.height {
        for color in image.row(y) {
            if own.len() <= count {
                own.insert(color | OPAQUE);
            }
        }
    }
    let (palette, dither): (Vec<u32>, _) = if own.len() <= count {
        (own.into_iter().collect(), SOLID)
    } else {
        (optimal(image, count), DIFFUSED)
    };
    with_palette(image, format, &palette, dither, CUSTOM, 0.0)
}

/// What the image looks like with the colors of a palette. Those that are less opaque than
/// `threshold`, up to 100, get the transparent one if there is one.
fn with_palette(
    image: &Image,
    format: i32,
    palette: &[u32],
    dither: i32,
    kind: i32,
    clear_below: f32,
) -> Result<Image> {
    let steps = steps(kind);
    let is_ordered = threshold(dither, 0, 0).is_some();
    if !(is_ordered && steps.is_some() || matches!(dither, SOLID | DIFFUSED)) {
        return Err(Failure::InvalidParameter);
    }
    let clear = palette.iter().position(|color| color >> 24 == 0);
    let clear = clear.filter(|_| clear_below > 0.0);
    let mut result = Image::new(image.width, image.height, format)?;
    let width = image.width as usize;
    // What is owed to the points of this row and the next, in sixteenths.
    let mut owed = alloc::vec![[0i32; 3]; width + 2];
    let mut next = owed.clone();
    let mut last = None;
    let mut found = Found::new();
    for y in 0..image.height {
        for (x, color) in image.row(y).enumerate() {
            let alpha = (color >> 24) as f32 * 100.0 / 255.0;
            if let Some(clear) = clear.filter(|_| alpha < clear_below) {
                result.set_index(x as i32, y, clear as u8);
                continue;
            }
            let place = if let (true, Some(steps)) = (is_ordered, steps) {
                let Some((least, most)) = threshold(dither, x, y as usize) else {
                    return Err(Failure::InvalidParameter);
                };
                let mut place = 0;
                for (part, count) in parts(color).into_iter().zip(steps) {
                    let value = part as u32 * (count as u32 - 1);
                    let (low, rest) = (value / 255, value % 255);
                    let is_next = rest * most >= least * 255;
                    place = place * count + low as usize + is_next as usize;
                }
                place
            } else if dither == DIFFUSED {
                let own = parts(color);
                let wanted: [i32; 3] =
                    core::array::from_fn(|at| (own[at] + (owed[x + 1][at] >> 4)).clamp(0, 255));
                let place = found.place(palette, wanted);
                let given = parts(palette[place]);
                for at in 0..3 {
                    let error = wanted[at] - given[at];
                    owed[x + 2.min(width + 1 - x)][at] += error * 7;
                    next[x][at] += error * 3;
                    next[x + 1][at] += error * 5;
                    next[x + 2.min(width + 1 - x)][at] += error;
                }
                place
            } else {
                match last {
                    Some((before, place)) if before == color => place,
                    _ => {
                        let place = found.place(palette, parts(color));
                        last = Some((color, place));
                        place
                    }
                }
            };
            result.set_index(x as i32, y, place as u8);
        }
        core::mem::swap(&mut owed, &mut next);
        next.fill([0; 3]);
    }
    result.palette = palette.to_vec();
    Ok(result)
}

/// Counts the values of some channels, each one in its list.
fn count(image: &Image, channels: &[fn(u32) -> u8], lists: [*mut u32; 4]) {
    let mut totals = [[0u32; 256]; 4];
    for y in 0..image.height {
        for color in image.row(y) {
            for (channel, total) in channels.iter().zip(&mut totals) {
                total[channel(color) as usize] += 1;
            }
        }
    }
    for (total, list) in totals.iter().zip(lists).take(channels.len()) {
        // SAFETY: the program guarantees that each list has 256 numbers.
        unsafe { list.copy_from(total.as_ptr(), total.len()) };
    }
}

/// What takes one of its parts from a color.
type Channel = fn(u32) -> u8;

/// `HistogramFormat`: what is counted.
fn channels(format: i32) -> Result<&'static [Channel]> {
    const ALPHA: Channel = |color| (color >> 24) as u8;
    const RED: Channel = |color| (color >> 16) as u8;
    const GREEN: Channel = |color| (color >> 8) as u8;
    const BLUE: Channel = |color| color as u8;
    const GRAY: Channel = |color| {
        let [red, green, blue] = parts(color);
        ((red * 2126 + green * 7152 + blue * 722 + 5000) / 10_000) as u8
    };
    Ok(match format {
        0 => &[ALPHA, RED, GREEN, BLUE],
        1 => &[
            ALPHA,
            |color| RED(multiply(color)),
            |color| GREEN(multiply(color)),
            |color| BLUE(multiply(color)),
        ],
        2 => &[RED, GREEN, BLUE],
        3 => &[GRAY],
        4 => &[BLUE],
        5 => &[GREEN],
        6 => &[RED],
        7 => &[ALPHA],
        _ => return Err(Failure::InvalidParameter),
    })
}

api! {
    fn GdipInitializePalette(
        palette: *mut Palette, kind: i32, count: i32, has_clear: i32, image: *mut Image,
    ) {
        let palette = at(palette)?;
        let mut colors = match kind {
            // It is the program that fills it in.
            CUSTOM => return Ok(()),
            OPTIMAL => {
                let room = palette.count.min(256) as i32;
                if !(1..=room).contains(&count) {
                    return Err(Failure::InvalidParameter);
                }
                optimal(at(image)?, count as usize - (has_clear != 0) as usize)
            }
            _ => fixed(kind).ok_or(Failure::InvalidParameter)?,
        };
        if has_clear != 0 {
            colors.truncate(255);
            colors.push(0);
        }
        if !palette.fill(kind as u32, &colors) {
            return Err(Failure::Generic);
        }
    }

    fn GdipBitmapConvertFormat(
        image: *mut Image, format: i32, dither: i32, kind: i32, palette: *mut Palette,
        clear_below: f32,
    ) {
        let image = at(image)?;
        if !(NONE..=DIFFUSED).contains(&dither) || !(CUSTOM..=NAMED).contains(&kind) {
            return Err(Failure::InvalidParameter);
        }
        let converted = if is_indexed(format) {
            let colors = at(palette)?.colors_mut();
            if colors.is_empty() || colors.len() > 1 << bits(format) {
                return Err(Failure::InvalidParameter);
            }
            with_palette(image, format, colors, dither, kind, clear_below)?
        } else {
            let mut converted = Image::new(image.width, image.height, format)?;
            for y in 0..image.height {
                for (x, color) in image.row(y).enumerate() {
                    converted.set(x as i32, y, color);
                }
            }
            converted
        };
        image.take_pixels(converted);
    }

    fn GdipBitmapGetHistogramSize(format: i32, target: *mut u32) {
        // Windows does not look at which one it is.
        let _ = format;
        put(target, 256)?;
    }

    fn GdipBitmapGetHistogram(
        image: *mut Image, format: i32, size: u32, first: *mut u32, second: *mut u32,
        third: *mut u32, fourth: *mut u32,
    ) {
        let (image, channels) = (at(image)?, channels(format)?);
        let lists = [first, second, third, fourth];
        let is_right = |(at, list): (usize, &*mut u32)| list.is_null() == (at >= channels.len());
        if size < 256 || !lists.iter().enumerate().all(is_right) {
            return Err(Failure::InvalidParameter);
        }
        count(image, channels, lists);
    }
}
