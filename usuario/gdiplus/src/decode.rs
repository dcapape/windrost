//! From a file to an image: which format it is and what it has inside.

use crate::bitmap::{self, Image};
use crate::codec::{Kind, room};
use crate::properties::{ASCII, BYTE, LONG, Property, RATIO, SHORT};
use crate::surface::{ARGB, BIT_1, BIT_4, BIT_8, RGB_24, RGB_32, has_alpha};
use crate::{Failure, Result, gif, jpeg, png, properties, tiff};
use alloc::vec::Vec;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// The format of a file, by its first bytes.
pub fn kind(data: &[u8]) -> Option<Kind> {
    Some(match data {
        [b'B', b'M', ..] => Kind::Bmp,
        [0xFF, 0xD8, ..] => Kind::Jpeg,
        [0, 0, 1, 0, ..] => Kind::Icon,
        [b'G', b'I', b'F', b'8', ..] => Kind::Gif,
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => Kind::Tiff,
        _ if data.starts_with(&png::SIGNATURE) => Kind::Png,
        _ => return None,
    })
}

/// How many images it has.
pub fn count(kind: Kind, data: &[u8]) -> u32 {
    match kind {
        Kind::Gif => gif::File::new(data).map_or(0, |file| file.count()),
        Kind::Tiff => tiff::File::new(data).map_or(0, |file| file.count()),
        _ => 1,
    }
}

pub fn decode(kind: Kind, data: &[u8], index: u32) -> Result<Image> {
    let broken = Failure::InvalidParameter;
    match kind {
        Kind::Gif => gif::File::new(data).ok_or(broken)?.decode(index),
        Kind::Tiff => tiff::File::new(data).ok_or(broken)?.decode(index),
        _ if index != 0 => Err(Failure::Win32),
        Kind::Bmp => read_bmp(data),
        Kind::Jpeg => read_jpeg(data),
        Kind::Icon => read_icon(data),
        Kind::Png => read_png(data).ok_or(broken),
        // They are not pixels.
        Kind::Emf | Kind::Wmf => Err(Failure::InvalidParameter),
    }
}

/// The longest side allowed.
const LARGEST: usize = 1 << 16;

/// `ImageFlagsHasAlpha`.
pub const ALPHA: u32 = 2;

/// `ImageFlags` of what comes from a file.
pub fn flags(image: &Image, is_gray: bool, has_density: bool) -> u32 {
    const RGB: u32 = 0x10;
    const GRAY: u32 = 0x40;
    const REAL_DENSITY: u32 = 0x1000;
    const REAL_SIZE: u32 = 0x2000;
    const READ_ONLY: u32 = 0x1_0000;
    let has_alpha = has_alpha(image.format) || image.palette.iter().any(|color| color >> 24 != 255);
    let color = if is_gray { GRAY } else { RGB };
    let mut flags = READ_ONLY | REAL_SIZE | color;
    if has_alpha {
        flags |= ALPHA;
    }
    if has_density {
        flags |= REAL_DENSITY;
    }
    flags
}

/// A chunk of a PNG: what it is, where its data starts and what it carries.
type Chunk<'a> = (&'a [u8; 4], usize, &'a [u8]);

fn chunks(data: &[u8]) -> impl Iterator<Item = Chunk<'_>> {
    let mut at = png::SIGNATURE.len();
    // Size, type, data and a checksum, one after another.
    core::iter::from_fn(move || {
        let (size, after) = data.get(at..)?.split_first_chunk()?;
        let size = u32::from_be_bytes(*size) as usize;
        let (kind, body) = after.split_first_chunk::<4>()?;
        let start = at + 8;
        at = start.checked_add(size)?.checked_add(4)?;
        Some((kind, start, body.get(..size)?))
    })
}

/// The names of the texts of a PNG, and the number each one has here.
pub const TEXTS: [(&[u8], u32); 8] = [
    (b"Title", 0x320),
    (b"Author", 0x13B),
    (b"Description", 0x10E),
    (b"Copyright", 0x8298),
    (b"Software", 0x131),
    (b"Source", 0x110),
    (b"Comment", 0x9286),
    (CREATED, 0x9003),
];
const CREATED: &[u8] = b"Creation Time";
/// Year, month, day and time, with two points: the only way in which it is known.
const DATE_LENGTH: usize = 19;

/// What a PNG says of itself.
fn read_text(kind: &[u8; 4], body: &[u8]) -> Option<Property> {
    if let (b"gAMA", Some(&gamma)) = (kind, body.first_chunk()) {
        const GAMMA: u32 = 0x301;
        let whole = 100_000u32.to_le_bytes();
        let value = u32::from_be_bytes(gamma).to_le_bytes();
        return Some(Property {
            id: GAMMA,
            kind: RATIO,
            value: [whole, value].concat(),
        });
    }
    let end = body.iter().position(|&byte| byte == 0)?;
    let (name, text) = (&body[..end], &body[end + 1..]);
    let is_right = kind == b"tEXt" && (name != CREATED || text.len() == DATE_LENGTH);
    let &(_, id) = TEXTS.iter().find(|(known, _)| *known == name)?;
    is_right.then(|| Property {
        id,
        kind: ASCII,
        value: [text, &[0]].concat(),
    })
}

fn read_png(data: &[u8]) -> Option<Image> {
    const GRAY: u8 = 0;
    const RGB: u8 = 2;
    const INDEXED: u8 = 3;
    let [mut density, mut palette, mut clear] = [None; 3];
    let mut header = None;
    let mut texts = Vec::new();
    for (kind, start, body) in chunks(data) {
        match kind {
            b"IHDR" => header = Some(body),
            b"PLTE" => palette = Some((start, body)),
            b"tRNS" => clear = Some((start, body)),
            b"pHYs" => density = Some((start, body)),
            b"IDAT" => break,
            _ => texts.extend(read_text(kind, body)),
        }
    }
    let &[_, _, _, _, _, _, _, _, depth, kind, ..] = header? else {
        return None;
    };
    let is_opaque = clear.is_none();
    let format = match (kind, depth) {
        (INDEXED, 1) | (GRAY, 1) if is_opaque => BIT_1,
        (INDEXED, 4) if is_opaque => BIT_4,
        (INDEXED, 8) if is_opaque => BIT_8,
        (RGB, 8) if is_opaque => RGB_24,
        _ => ARGB,
    };
    let mut image = match palette {
        Some((start, colors)) if format != ARGB && kind == INDEXED => {
            // Each color is replaced by its number, and so that is what comes out.
            let mut numbered = data.to_vec();
            let (places, _) = numbered[start..start + colors.len()].as_chunks_mut::<3>();
            for (index, place) in places.iter_mut().enumerate() {
                *place = [0, 0, index as u8];
            }
            let (width, height, indexes) = png::decode(&numbered, LARGEST)?;
            let mut image = Image::new(width as i32, height as i32, format).ok()?;
            for (y, row) in indexes.chunks_exact(width).enumerate() {
                for (x, &index) in row.iter().enumerate() {
                    image.set_index(x as i32, y as i32, index as u8);
                }
            }
            let colors = colors.as_chunks::<3>().0.iter();
            image.palette = colors
                .map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b]))
                .collect();
            image
        }
        _ => {
            let (width, height, colors) = png::decode(data, LARGEST)?;
            let mut image = Image::new(width as i32, height as i32, format).ok()?;
            if format == BIT_1 {
                image.palette = [0xFF00_0000, 0xFFFF_FFFF].to_vec();
            }
            for (y, row) in colors.chunks_exact(width).enumerate() {
                image.set_row(0, y as i32, row);
            }
            image
        }
    };
    // How many points there are in each unit, and if it is the meter.
    let (mut across, mut down, mut unit) = (0, 0, 1);
    if let Some((_, &[a, b, c, d, e, f, g, h, own])) = density {
        across = u32::from_be_bytes([a, b, c, d]);
        down = u32::from_be_bytes([e, f, g, h]);
        unit = own;
    }
    let is_real = unit == 1 && across > 0 && down > 0;
    if is_real {
        /// Meters in an inch.
        const INCH: f32 = 0.0254;
        image.density = (across as f32 * INCH, down as f32 * INCH);
    }
    /// `PropertyTagPixelUnit` and the two that follow.
    const PIXEL_UNIT: u32 = 0x5110;
    let numbers = [(PIXEL_UNIT + 1, across), (PIXEL_UNIT + 2, down)];
    image.properties = texts;
    image.properties.push(Property {
        id: PIXEL_UNIT,
        kind: BYTE,
        value: [unit].to_vec(),
    });
    let numbers = numbers.map(|(id, value)| Property {
        id,
        kind: LONG,
        value: value.to_le_bytes().to_vec(),
    });
    image.properties.extend(numbers);
    let is_gray = kind == GRAY && depth != 1 && is_opaque;
    image.flags = Some(flags(&image, is_gray, is_real));
    Some(image)
}

/// The segments of a JPEG that go before the image: what they are and what they carry.
fn segments(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    const SCAN: u8 = 0xDA;
    let mut rest = data.get(2..).unwrap_or_default();
    core::iter::from_fn(move || {
        while let [0xFF, 0xFF, ..] = rest {
            rest = &rest[1..];
        }
        let &[0xFF, kind, high, low, ..] = rest else {
            return None;
        };
        let size = u16::from_be_bytes([high, low]) as usize;
        let body = rest.get(4..size + 2).filter(|_| kind != SCAN)?;
        rest = &rest[size + 2..];
        Some((kind, body))
    })
}

/// The size of the image, how many channels it has and all its points. Those with four come out
/// with three.
pub fn unpack_jpeg(data: &[u8]) -> Result<(usize, usize, usize, Vec<u8>)> {
    let options = DecoderOptions::default()
        .set_max_width(LARGEST)
        .set_max_height(LARGEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let mut bytes = decoder.decode().map_err(|_| Failure::InvalidParameter)?;
    let (width, height) = decoder.dimensions().ok_or(Failure::InvalidParameter)?;
    let mut channels = bytes.len() / (width * height).max(1);
    if channels == 3 && decoder.input_colorspace() == Some(ColorSpace::Luma) {
        // It repeats the only one there is.
        bytes = bytes.iter().step_by(3).copied().collect();
        channels = 1;
    }
    match channels {
        1 | 3 => Ok((width, height, channels, bytes)),
        _ => Err(Failure::InvalidParameter),
    }
}

/// By how much each frequency is divided, as the program sees them.
fn read_divisors(body: &[u8], tables: &mut [Option<Vec<u8>>; 2]) {
    let mut rest = body;
    while let Some((&kind, after)) = rest.split_first() {
        let size = if kind >> 4 == 0 { 1 } else { 2 };
        let Some((values, after)) = after.split_at_checked(64 * size) else {
            return;
        };
        rest = after;
        let Some(table) = tables.get_mut((kind & 15) as usize) else {
            continue;
        };
        let mut ordered = [0u16; 64];
        for (value, &at) in values.chunks_exact(size).zip(&jpeg::ZIGZAG) {
            ordered[at as usize] = value.iter().fold(0, |sum, &byte| sum << 8 | byte as u16);
        }
        *table = Some(
            ordered
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        );
    }
}

fn read_jpeg(data: &[u8]) -> Result<Image> {
    let (width, height, channels, bytes) = unpack_jpeg(data)?;
    let format = if channels == 1 { BIT_8 } else { RGB_24 };
    let mut image = Image::new(width as i32, height as i32, format)?;
    if channels == 1 {
        image.palette = (0..256)
            .map(|gray| 0xFF00_0000 | (gray * 0x1_0101))
            .collect();
    }
    for (y, line) in bytes.chunks_exact(width * channels).enumerate() {
        let y = y as i32;
        match channels {
            1 => {
                for (x, &gray) in line.iter().enumerate() {
                    image.set_index(x as i32, y, gray);
                }
            }
            _ => {
                for (x, &[r, g, b]) in line.as_chunks::<3>().0.iter().enumerate() {
                    image.set(x as i32, y, u32::from_be_bytes([255, r, g, b]));
                }
            }
        }
    }
    let mut has_density = false;
    let mut tables = [None, None];
    for (kind, body) in segments(data) {
        match (kind, body) {
            // The number of dots, if it says per what: 1, per inch; 2, per centimeter.
            (
                0xE0,
                &[
                    b'J',
                    b'F',
                    b'I',
                    b'F',
                    0,
                    _,
                    _,
                    unit @ (1 | 2),
                    a,
                    b,
                    c,
                    d,
                    ..,
                ],
            ) => {
                let per_inch = if unit == 2 { 2.54 } else { 1.0 };
                let across = u16::from_be_bytes([a, b]) as f32 * per_inch;
                let down = u16::from_be_bytes([c, d]) as f32 * per_inch;
                if across > 0.0 && down > 0.0 {
                    image.density = (across, down);
                    has_density = true;
                }
            }
            (0xDB, body) => read_divisors(body, &mut tables),
            (0xE1, body) => {
                let Some(file) = body.strip_prefix(b"Exif\0\0").and_then(tiff::File::new) else {
                    continue;
                };
                if let Some(directory) = file.first() {
                    if let Some(density) = directory.density() {
                        (image.density, has_density) = (density, true);
                    }
                    image.properties = properties::read(&file, &directory);
                }
            }
            _ => {}
        }
    }
    /// `PropertyTagLuminanceTable`; that of the chrominance is the next one, and it goes first.
    const TABLES: u32 = 0x5090;
    let [luminance, chrominance] = tables;
    for (id, table) in [(TABLES + 1, chrominance), (TABLES, luminance)] {
        image.properties.extend(table.map(|value| Property {
            id,
            kind: SHORT,
            value,
        }));
    }
    image.flags = Some(flags(&image, channels == 1, has_density));
    Ok(image)
}

fn read_bmp(data: &[u8]) -> Result<Image> {
    let broken = Failure::InvalidParameter;
    let word = |at: usize| -> Result<u32> {
        let bytes = data
            .get(at..)
            .and_then(|rest| rest.first_chunk())
            .ok_or(broken)?;
        Ok(u32::from_le_bytes(*bytes))
    };
    let (start, size) = (word(10)? as usize, word(14)? as usize);
    let (width, height) = (word(18)? as i32, word(22)? as i32);
    let (planes_bits, compression) = (word(26)?, word(30)?);
    let bits = planes_bits >> 16;
    let used = word(46)? as usize;
    let is_deep = matches!(bits, 1 | 4 | 8 | 16 | 24 | 32);
    let is_packed = matches!((compression, bits), (1, 8) | (2, 4));
    let is_known = compression == 0 || compression == 3 || is_packed;
    if size < 40 || width <= 0 || height == 0 || height == i32::MIN || !is_deep || !is_known {
        return Err(broken);
    }
    // Which bits belong to each color, if it says so.
    let mut masks = match bits {
        16 => [0x7C00, 0x3E0, 0x1F, 0],
        _ => [0xFF_0000, 0xFF00, 0xFF, 0],
    };
    if compression == 3 {
        for (index, mask) in masks
            .iter_mut()
            .enumerate()
            .take(if size >= 56 { 4 } else { 3 })
        {
            *mask = word(54 + index * 4)?;
        }
    }
    let palette: Vec<u32> = match bits {
        ..=8 => {
            let most = 1 << bits;
            let count = if used == 0 { most } else { used.min(most) };
            let color = |at: usize| Ok(word(14 + size + at * 4)? | 0xFF00_0000);
            (0..count).map(color).collect::<Result<_>>()?
        }
        _ => Vec::new(),
    };
    let high = height.unsigned_abs() as usize;
    let stride = (width as usize * bits as usize).div_ceil(32) * 4;
    let rows = data.get(start..).ok_or(broken)?;
    let channel = |value: u32, mask: u32| match mask {
        0 => 0,
        _ => {
            let most = (mask >> mask.trailing_zeros()) as u64;
            (((value & mask) >> mask.trailing_zeros()) as u64 * 255 / most) as u32
        }
    };
    let format = if masks[3] != 0 {
        ARGB
    } else {
        bitmap::format_of(bits as u16)?
    };
    let own: Vec<u8>;
    let mut rows = rows;
    let mut format = format;
    if is_packed {
        // It comes out without a palette, as in Windows.
        own = unpack_bmp(rows, bits, (width as usize, high), stride)?;
        rows = &own;
        format = RGB_32;
    }
    let mut image = Image::new(width, high as i32, format)?;
    if !is_packed {
        image.palette = palette.clone();
    }
    for (index, row) in rows.chunks(stride).take(high).enumerate() {
        let y = if height > 0 { high - 1 - index } else { index };
        // The last one may come truncated.
        let byte = |at: usize| row.get(at).copied().unwrap_or(0) as u32;
        for x in 0..width as usize {
            let color = match bits {
                ..=8 => {
                    let bit = x * bits as usize;
                    let shift = 8 - bits as usize - bit % 8;
                    let entry = byte(bit / 8) >> shift & ((1 << bits) - 1);
                    if !is_packed {
                        image.set_index(x as i32, y as i32, entry as u8);
                        continue;
                    }
                    palette.get(entry as usize).copied().unwrap_or(0xFF00_0000)
                }
                24 => {
                    let at = x * 3;
                    0xFF00_0000 | byte(at + 2) << 16 | byte(at + 1) << 8 | byte(at)
                }
                _ => {
                    let step = bits as usize / 8;
                    let value = (0..step)
                        .rev()
                        .fold(0, |sum, at| sum << 8 | byte(x * step + at));
                    let [r, g, b, a] = masks.map(|mask| channel(value, mask));
                    let alpha = if masks[3] == 0 { 255 } else { a };
                    alpha << 24 | r << 16 | g << 8 | b
                }
            };
            image.set(x as i32, y as i32, color);
        }
    }
    let per_inch = |at: usize| word(at).map(|value| value as f32 * 0.0254);
    let density = (per_inch(38)?, per_inch(42)?);
    let is_real = density.0 > 0.0 && density.1 > 0.0;
    if is_real {
        image.density = density;
    }
    image.flags = Some(flags(&image, false, is_real));
    Ok(image)
}

/// `BI_RLE8` and `BI_RLE4`: runs of a color, or of two that alternate, and pieces as they are. The
/// points that are skipped get the first color.
fn unpack_bmp(
    data: &[u8],
    bits: u32,
    (width, height): (usize, usize),
    stride: usize,
) -> Result<Vec<u8>> {
    let mut rows = room(stride / 4 * height)?
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect::<Vec<u8>>();
    let mut put = |x: usize, y: usize, value: u8| {
        if x < width && y < height {
            match bits {
                8 => rows[y * stride + x] = value,
                _ => rows[y * stride + x / 2] |= value << (4 - x % 2 * 4),
            }
        }
    };
    // The one that goes in a place, from the byte it comes in.
    let part = |byte: u8, at: usize| match bits {
        8 => byte,
        _ => byte >> (4 - at % 2 * 4) & 15,
    };
    let (mut x, mut y) = (0usize, 0usize);
    let mut rest = data;
    while let [count, value, after @ ..] = rest {
        rest = after;
        match (*count, *value) {
            (0, 0) => (x, y) = (0, y + 1),
            (0, 1) => break,
            (0, 2) => {
                let [right, up, after @ ..] = rest else {
                    break;
                };
                (x, y) = (x + *right as usize, y + *up as usize);
                rest = after;
            }
            (0, count) => {
                let count = count as usize;
                let size = (count * bits as usize).div_ceil(8);
                let Some(piece) = rest.get(..size) else {
                    break;
                };
                for at in 0..count {
                    put(x + at, y, part(piece[at * bits as usize / 8], at));
                }
                x += count;
                rest = rest.get(size.next_multiple_of(2)..).unwrap_or_default();
            }
            (count, value) => {
                for at in 0..count as usize {
                    put(x + at, y, part(value, at));
                }
                x += count as usize;
            }
        }
        if y >= height {
            break;
        }
    }
    Ok(rows)
}

/// A file with icons: the largest one, and of those, the one with most colors.
fn read_icon(data: &[u8]) -> Result<Image> {
    const ENTRY: usize = 16;
    let broken = Failure::InvalidParameter;
    let entries = data.get(6..).ok_or(broken)?.as_chunks::<ENTRY>().0;
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let key = |entry: &&[u8; ENTRY]| {
        // A 0 is 256.
        let side = |side: u8| (side as u32).wrapping_sub(1) & 0xFF;
        (
            side(entry[0]),
            side(entry[1]),
            u16::from_le_bytes([entry[6], entry[7]]),
        )
    };
    let best = entries.iter().take(count).max_by_key(key).ok_or(broken)?;
    let word = |at: usize| {
        u32::from_le_bytes([best[at], best[at + 1], best[at + 2], best[at + 3]]) as usize
    };
    let end = word(12).checked_add(word(8)).ok_or(broken)?;
    let body = data.get(word(12)..end).ok_or(broken)?;
    let mut image = match body.starts_with(&png::SIGNATURE) {
        true => {
            let (width, height, colors) = png::decode(body, LARGEST).ok_or(broken)?;
            Image::from_colors(width as i32, height as i32, ARGB, &colors)?
        }
        false => bitmap::from_icon(body)?,
    };
    image.flags = Some(flags(&image, false, false));
    Ok(image)
}
