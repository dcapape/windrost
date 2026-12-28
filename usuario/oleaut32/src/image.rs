//! Reading of bitmaps, JPEG and GIF, for `OleLoadPicture`.

use alloc::vec::Vec;
use weezl::BitOrder;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// The longest side allowed.
const LARGEST: usize = 0x7FFF;

pub struct Image {
    pub width: usize,
    pub height: usize,
    /// From top to bottom, with the opacity in the high byte: either full or none.
    pub colors: Vec<u32>,
    pub palette: Option<Palette>,
}

/// Those that have their colors in a list.
pub struct Palette {
    /// Those needed to name one: 1, 4 or 8.
    pub bits: u16,
    pub colors: Vec<u32>,
    /// Which one each pixel is, from top to bottom.
    pub indexes: Vec<u8>,
}

fn new(width: usize, height: usize) -> Option<Image> {
    const MOST: usize = 1 << 27;
    let sides = 1..=LARGEST;
    let count = width.checked_mul(height).filter(|&count| count <= MOST)?;
    if !sides.contains(&width) || !sides.contains(&height) {
        return None;
    }
    let mut colors = Vec::new();
    colors.try_reserve_exact(count).ok()?;
    colors.resize(count, 0);
    Some(Image {
        width,
        height,
        colors,
        palette: None,
    })
}

impl Image {
    /// Paints it with the colors of a list.
    fn paint(&mut self, bits: usize, colors: Vec<u32>, indexes: Vec<u8>) {
        for (target, index) in self.colors.iter_mut().zip(&indexes) {
            *target = colors.get(*index as usize).copied().unwrap_or(0xFF00_0000);
        }
        self.palette = Some(Palette {
            bits: bits as u16,
            colors,
            indexes,
        });
    }
}

/// `None` if it is not one of those types or is malformed.
pub fn decode(data: &[u8]) -> Option<Image> {
    match data {
        [b'B', b'M', ..] => read_bitmap(data),
        [0xFF, 0xD8, ..] => read_jpeg(data),
        [b'G', b'I', b'F', b'8', ..] => read_gif(data),
        _ => None,
    }
}

fn read_jpeg(data: &[u8]) -> Option<Image> {
    let options = DecoderOptions::default()
        .set_max_width(LARGEST)
        .set_max_height(LARGEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let bytes = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    let mut image = new(width, height)?;
    let channels = bytes.len() / (width * height);
    if !matches!(channels, 1 | 3) {
        return None;
    }
    for (target, color) in image.colors.iter_mut().zip(bytes.chunks_exact(channels)) {
        let [r, g, b] = [color[0], color[channels / 2], color[channels - 1]];
        *target = u32::from_be_bytes([255, r, g, b]);
    }
    Some(image)
}

// --- Bitmaps ---

fn half(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn read_bitmap(data: &[u8]) -> Option<Image> {
    const FILE_HEADER: usize = 14;
    const OLD_HEADER: usize = 12;
    const RUNS_8: u32 = 1;
    const RUNS_4: u32 = 2;
    const MASKS: u32 = 3;
    let info = data.get(FILE_HEADER..)?;
    let (start, size) = (word(data, 10)? as usize, word(info, 0)? as usize);
    let is_old = size == OLD_HEADER;
    let (width, height, bits, compression, used) = match is_old {
        true => (
            half(info, 4)? as i32,
            half(info, 6)? as i32,
            half(info, 10)?,
            0,
            0,
        ),
        false if size >= 40 => (
            word(info, 4)? as i32,
            word(info, 8)? as i32,
            half(info, 14)?,
            word(info, 16)?,
            word(info, 32)? as usize,
        ),
        false => return None,
    };
    let mut masks = match bits {
        16 => [0x7C00, 0x3E0, 0x1F],
        _ => [0xFF_0000, 0xFF00, 0xFF],
    };
    match (compression, bits) {
        (0, 1 | 4 | 8 | 16 | 24 | 32) | (RUNS_8, 8) | (RUNS_4, 4) => {}
        (MASKS, 16 | 32) => {
            for (index, mask) in masks.iter_mut().enumerate() {
                *mask = word(info, 40 + index * 4)?;
            }
        }
        _ => return None,
    }
    let mut palette = Vec::new();
    if bits <= 8 {
        let most = 1 << bits;
        let count = if used == 0 { most } else { used.min(most) };
        let entry = if is_old { 3 } else { 4 };
        for index in 0..count {
            let color = info.get(size + index * entry..)?.first_chunk::<3>()?;
            palette.push(u32::from_le_bytes([color[0], color[1], color[2], 255]));
        }
    }
    let wide = usize::try_from(width).ok()?;
    let mut image = new(wide, height.unsigned_abs() as usize)?;
    let high = image.height;
    let body = data.get(start..)?;
    if matches!(compression, RUNS_8 | RUNS_4) {
        let indexes = unpacked(body, bits, wide, high);
        image.paint(bits, palette, indexes);
        return Some(image);
    }
    let channel = |value: u32, mask: u32| match mask {
        0 => 0,
        _ => {
            let shift = mask.trailing_zeros();
            (((value & mask) >> shift) as u64 * 255 / (mask >> shift) as u64) as u32
        }
    };
    let stride = (wide * bits).div_ceil(32) * 4;
    let mut indexes = alloc::vec![0; if bits <= 8 { image.colors.len() } else { 0 }];
    for (index, row) in body.chunks(stride).take(high).enumerate() {
        let y = if height > 0 { high - 1 - index } else { index };
        // The last one may come truncated.
        let byte = |at: usize| row.get(at).copied().unwrap_or(0) as u32;
        for x in 0..wide {
            let place = y * wide + x;
            if bits <= 8 {
                let bit = x * bits;
                let shift = 8 - bits - bit % 8;
                indexes[place] = (byte(bit / 8) >> shift) as u8 & ((1_u32 << bits) - 1) as u8;
            } else {
                let step = bits / 8;
                let value = (0..step)
                    .rev()
                    .fold(0, |sum, at| sum << 8 | byte(x * step + at));
                let [r, g, b] = masks.map(|mask| channel(value, mask));
                image.colors[place] = 0xFF00_0000 | r << 16 | g << 8 | b;
            }
        }
    }
    if bits <= 8 {
        image.paint(bits, palette, indexes);
    }
    Some(image)
}

/// Undoes run-length compression: the color of each pixel, from top to bottom.
fn unpacked(data: &[u8], bits: usize, width: usize, height: usize) -> Vec<u8> {
    const END_OF_ROW: u8 = 0;
    const END: u8 = 1;
    const MOVE: u8 = 2;
    let mut indexes = alloc::vec![0; width * height];
    let (mut x, mut row) = (0, 0);
    let mut rest = data.iter().copied();
    let mut run = || -> Option<()> {
        loop {
            let (count, value) = (rest.next()?, rest.next()?);
            let mut put = |x: &mut usize, row: usize, index: u8| {
                if *x < width && row < height {
                    indexes[(height - 1 - row) * width + *x] = index;
                }
                *x += 1;
            };
            // With four bits, each byte has two pixels.
            let pick = |byte: u8, at: usize| match (bits, at % 2) {
                (8, _) => byte,
                (_, 0) => byte >> 4,
                _ => byte & 15,
            };
            match (count, value) {
                (0, END_OF_ROW) => (x, row) = (0, row + 1),
                (0, END) => return None,
                (0, MOVE) => {
                    x += rest.next()? as usize;
                    row += rest.next()? as usize;
                }
                (0, count) => {
                    let count = count as usize;
                    let bytes = (count * bits).div_ceil(8);
                    let mut byte = 0;
                    for at in 0..count {
                        if bits == 8 || at % 2 == 0 {
                            byte = rest.next()?;
                        }
                        put(&mut x, row, pick(byte, at));
                    }
                    if bytes % 2 == 1 {
                        rest.next()?;
                    }
                }
                (count, value) => {
                    (0..count as usize).for_each(|at| put(&mut x, row, pick(value, at)));
                }
            }
        }
    };
    // What comes truncated is left with whatever there is.
    let _ = run();
    indexes
}

// --- GIF ---

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn half(&mut self) -> Option<usize> {
        half(self.take(2)?, 0)
    }

    /// A list of colors, if the bits say there is one.
    fn colors(&mut self, flags: u8) -> Option<&'a [[u8; 3]]> {
        if flags & 0x80 == 0 {
            return Some(&[]);
        }
        Some(self.take(3 << ((flags & 7) + 1))?.as_chunks().0)
    }

    /// What is in some consecutive chunks, up to an empty one.
    fn blocks(&mut self) -> Vec<u8> {
        let mut data = Vec::new();
        while let Some(size @ 1..) = self.byte() {
            let size = (size as usize).min(self.0.len());
            data.extend(self.take(size).into_iter().flatten());
        }
        data
    }
}

/// Only the first frame: these images do not move.
fn read_gif(data: &[u8]) -> Option<Image> {
    const EXTENSION: u8 = 0x21;
    const IMAGE: u8 = 0x2C;
    const CONTROL: u8 = 0xF9;
    let mut reader = Reader(data);
    reader.take(6)?;
    let mut image = new(reader.half()?, reader.half()?)?;
    let flags = reader.byte()?;
    reader.take(2)?;
    let shared = reader.colors(flags)?;
    let mut transparent = None;
    loop {
        match reader.byte()? {
            EXTENSION => {
                let kind = reader.byte()?;
                let body = reader.blocks();
                if let (CONTROL, [flags, _, _, index, ..]) = (kind, &body[..]) {
                    transparent = (flags & 1 != 0).then_some(*index);
                }
            }
            IMAGE => break,
            _ => return None,
        }
    }
    let (left, top) = (reader.half()?, reader.half()?);
    let (width, height) = (reader.half()?, reader.half()?);
    let flags = reader.byte()?;
    let own = reader.colors(flags)?;
    let colors = if own.is_empty() { shared } else { own };
    let code_size = reader.byte().filter(|size| (1..=11).contains(size))?;
    let mut indexes = Vec::new();
    let mut decoder = weezl::decode::Decoder::new(BitOrder::Lsb, code_size);
    // What could be read is valid, even if it ends badly.
    let _ = decoder
        .into_vec(&mut indexes)
        .decode_all(&reader.blocks())
        .status;
    // If interlaced, one row out of every eight comes first.
    let passes: &[(usize, usize)] = match flags & 0x40 {
        0 => &[(0, 1)],
        _ => &[(0, 8), (4, 8), (2, 4), (1, 2)],
    };
    let bits = match colors.len() {
        0..=2 => 1,
        3..=16 => 4,
        _ => 8,
    };
    let mut own = alloc::vec![0; image.colors.len()];
    // What is visible: neither the transparent part nor what falls outside the frame.
    let mut seen = alloc::vec![false; image.colors.len()];
    let order = passes
        .iter()
        .flat_map(|&(first, step)| (first..height).step_by(step));
    for (row, line) in order.zip(indexes.chunks(width.max(1))) {
        for (column, &index) in line.iter().enumerate() {
            let (x, y) = (left + column, top + row);
            if x < image.width && y < image.height {
                own[y * image.width + x] = index;
                seen[y * image.width + x] = transparent != Some(index);
            }
        }
    }
    let color = |&[r, g, b]: &[u8; 3]| u32::from_be_bytes([255, r, g, b]);
    image.paint(bits, colors.iter().map(color).collect(), own);
    for (color, _) in image.colors.iter_mut().zip(seen).filter(|one| !one.1) {
        *color &= 0xFF_FFFF;
    }
    Some(image)
}
