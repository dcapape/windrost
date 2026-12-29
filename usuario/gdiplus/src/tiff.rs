//! Reading TIFF images: uncompressed, with LZW, Deflate or PackBits, faxes and those that carry a
//! JPEG inside. `pages` writes them.

use crate::bitmap::Image;
use crate::codec::room;
use crate::properties::{self, Property};
use crate::surface::{ARGB, BIT_1, BIT_4, BIT_8, RGB_24};
use crate::{Failure, Result, decode, fax};
use alloc::vec::Vec;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use weezl::BitOrder;

pub struct File<'a> {
    data: &'a [u8],
    is_big: bool,
}

struct Entry {
    tag: u16,
    kind: u16,
    /// Its bytes, with the numbers already in the order of the machine.
    value: Vec<u8>,
}

/// What is said about one of the images.
pub struct Directory(Vec<Entry>);

/// Bytes of each value, and of the numbers that make it up.
fn sizes(kind: u16) -> Option<(usize, usize)> {
    Some(match kind {
        1 | 2 | 6 | 7 => (1, 1),
        3 | 8 => (2, 2),
        4 | 9 | 11 => (4, 4),
        5 | 10 => (8, 4),
        12 => (8, 8),
        _ => return None,
    })
}

const WIDTH: u16 = 256;
const HEIGHT: u16 = 257;
const DEPTH: u16 = 258;
const COMPRESSION: u16 = 259;
const PHOTOMETRIC: u16 = 262;
const FILL_ORDER: u16 = 266;
const STRIPS: u16 = 273;
const CHANNELS: u16 = 277;
const STRIP_ROWS: u16 = 278;
const STRIP_SIZES: u16 = 279;
const ACROSS: u16 = 282;
const DOWN: u16 = 283;
const PLANES: u16 = 284;
const T4_OPTIONS: u16 = 292;
const UNIT: u16 = 296;
const PREDICTOR: u16 = 317;
const COLORS: u16 = 320;
const TILE_WIDTH: u16 = 322;
const TILE_HEIGHT: u16 = 323;
const TILES: u16 = 324;
const TILE_SIZES: u16 = 325;
const EXTRA: u16 = 338;
const JPEG_TABLES: u16 = 347;

impl Directory {
    fn numbers(&self, tag: u16) -> Vec<u32> {
        let Some(entry) = self.0.iter().find(|entry| entry.tag == tag) else {
            return Vec::new();
        };
        let value = &entry.value;
        match entry.kind {
            3 => value
                .as_chunks()
                .0
                .iter()
                .map(|&b| u16::from_ne_bytes(b) as u32)
                .collect(),
            4 => value
                .as_chunks()
                .0
                .iter()
                .map(|&b| u32::from_ne_bytes(b))
                .collect(),
            1 => value.iter().map(|&byte| byte as u32).collect(),
            _ => Vec::new(),
        }
    }

    fn bytes(&self, tag: u16) -> &[u8] {
        let found = self.0.iter().find(|entry| entry.tag == tag);
        found.map_or(&[], |entry| &entry.value)
    }

    pub fn number(&self, tag: u16) -> Option<u32> {
        self.numbers(tag).first().copied()
    }

    fn ratio(&self, tag: u16) -> Option<f32> {
        let entry = self
            .0
            .iter()
            .find(|entry| entry.tag == tag && entry.kind == 5)?;
        let half = |at: usize| Some(u32::from_ne_bytes(*entry.value.get(at..)?.first_chunk()?));
        let (over, under) = (half(0)?, half(4)?);
        (over > 0 && under > 0).then_some(over as f32 / under as f32)
    }

    /// Dots per inch.
    pub fn density(&self) -> Option<(f32, f32)> {
        const CENTIMETERS: u32 = 3;
        let unit = if self.number(UNIT) == Some(CENTIMETERS) {
            2.54
        } else {
            1.0
        };
        Some((self.ratio(ACROSS)? * unit, self.ratio(DOWN)? * unit))
    }
}

impl<'a> File<'a> {
    pub fn new(data: &'a [u8]) -> Option<Self> {
        let is_big = match data.first_chunk()? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        Some(Self { data, is_big })
    }

    fn half(&self, at: usize) -> Option<u16> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.is_big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    fn word(&self, at: usize) -> Option<u32> {
        let bytes = *self.data.get(at..)?.first_chunk()?;
        Some(if self.is_big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }

    /// The one at that place, and where the next one is.
    pub fn directory(&self, at: usize) -> Option<(Directory, usize)> {
        let count = self.half(at)? as usize;
        let mut entries = Vec::new();
        for index in 0..count {
            let at = at + 2 + index * 12;
            let (tag, kind) = (self.half(at)?, self.half(at + 2)?);
            let amount = self.word(at + 4)? as usize;
            let Some((size, part)) = sizes(kind) else {
                continue;
            };
            let Some(length) = amount.checked_mul(size) else {
                continue;
            };
            // What fits in four bytes is right there.
            let place = if length <= 4 {
                at + 8
            } else {
                self.word(at + 8)? as usize
            };
            let end = place.checked_add(length);
            let Some(bytes) = end.and_then(|end| self.data.get(place..end)) else {
                continue;
            };
            let mut value = bytes.to_vec();
            if self.is_big != cfg!(target_endian = "big") {
                value.chunks_exact_mut(part).for_each(<[u8]>::reverse);
            }
            entries.push(Entry { tag, kind, value });
        }
        let next = self.word(at + 2 + count * 12).unwrap_or(0);
        Some((Directory(entries), next as usize))
    }

    pub fn first(&self) -> Option<Directory> {
        Some(self.directory(self.word(4)? as usize)?.0)
    }

    fn all(&self) -> Vec<Directory> {
        /// In case one leads to another already seen.
        const MOST: usize = 4096;
        let mut found = Vec::new();
        let mut at = self.word(4).unwrap_or(0) as usize;
        while at != 0 && found.len() < MOST {
            let Some((directory, next)) = self.directory(at) else {
                break;
            };
            found.push(directory);
            at = next;
        }
        found
    }

    pub fn count(&self) -> u32 {
        self.all().len() as u32
    }

    pub fn properties(&self, directory: &Directory) -> Vec<Property> {
        let entries = directory.0.iter();
        let property = |entry: &Entry| Property {
            id: entry.tag as u32,
            kind: entry.kind,
            value: entry.value.clone(),
        };
        entries.map(property).collect()
    }

    pub fn decode(&self, index: u32) -> Result<Image> {
        let all = self.all();
        let directory = all.get(index as usize).ok_or(Failure::Win32)?;
        let layout = Layout::new(directory).ok_or(Failure::InvalidParameter)?;
        let colors = self.pixels(directory, &layout)?;
        let (width, height) = (layout.width as i32, layout.height as i32);
        let mut image = match layout.palette() {
            Some((format, palette)) => {
                let mut image = Image::new(width, height, format)?;
                for (y, row) in colors.chunks_exact(layout.width).enumerate() {
                    for (x, &index) in row.iter().enumerate() {
                        image.set_index(x as i32, y as i32, index as u8);
                    }
                }
                image.palette = palette;
                image
            }
            None => Image::from_colors(width, height, layout.format(), &colors)?,
        };
        let density = directory.density();
        image.density = density.unwrap_or(image.density);
        let is_gray = layout.is_gray() && layout.depth != 1;
        image.flags = Some(decode::flags(&image, is_gray, density.is_some()));
        image.properties = properties::read(self, directory);
        Ok(image)
    }

    /// The image comes in pieces: full-width strips, or tiles.
    fn pixels(&self, directory: &Directory, layout: &Layout) -> Result<Vec<u32>> {
        let &Layout { width, height, .. } = layout;
        let mut pixels = room(width * height)?;
        let whole = |tag: u16, other: usize| directory.number(tag).map_or(other, |n| n as usize);
        let is_tiled = directory.number(TILE_WIDTH).is_some();
        let (wide, high, places, sizes) = match is_tiled {
            true => (
                whole(TILE_WIDTH, 0),
                whole(TILE_HEIGHT, 0),
                TILES,
                TILE_SIZES,
            ),
            false => (
                width,
                whole(STRIP_ROWS, height).min(height),
                STRIPS,
                STRIP_SIZES,
            ),
        };
        let is_right = (1..=1 << 16).contains(&wide) && (1..=1 << 16).contains(&high);
        if !is_right {
            return Err(Failure::InvalidParameter);
        }
        let (places, sizes) = (directory.numbers(places), directory.numbers(sizes));
        let packing = Packing {
            kind: directory.number(COMPRESSION).unwrap_or(1),
            options: directory.number(T4_OPTIONS).unwrap_or(0),
            is_reversed: directory.number(FILL_ORDER) == Some(2),
            tables: directory.bytes(JPEG_TABLES),
            photometric: layout.photometric,
            channels: layout.channels,
        };
        let is_predicted = directory.number(PREDICTOR) == Some(2);
        let columns = width.div_ceil(wide);
        let stride = layout.stride(wide);
        for (index, &place) in places.iter().enumerate() {
            let (left, top) = (index % columns * wide, index / columns * high);
            if top >= height {
                break;
            }
            let rows = if is_tiled {
                high
            } else {
                high.min(height - top)
            };
            let rest = self.data.get(place as usize..).unwrap_or_default();
            let size = sizes.get(index).map_or(rest.len(), |&size| size as usize);
            let packed = &rest[..size.min(rest.len())];
            let mut raw = packing.unpack(packed, (wide, rows), stride * rows)?;
            // If something is missing, it comes out black.
            raw.resize(stride * rows, 0);
            for (row, line) in raw.chunks_exact_mut(stride).take(height - top).enumerate() {
                if is_predicted {
                    self.add_up(line, layout);
                }
                let start = (top + row) * width + left;
                let count = wide.min(width - left);
                for (x, pixel) in pixels[start..start + count].iter_mut().enumerate() {
                    *pixel = layout.pixel(line, x, self.is_big);
                }
            }
        }
        Ok(pixels)
    }

    /// Each value is stored as what changes with respect to the point on its left.
    fn add_up(&self, line: &mut [u8], layout: &Layout) {
        let channels = layout.channels;
        match layout.depth {
            8 => {
                for at in channels..line.len() {
                    line[at] = line[at].wrapping_add(line[at - channels]);
                }
            }
            16 => {
                type Read = fn([u8; 2]) -> u16;
                type Write = fn(u16) -> [u8; 2];
                let (read, write): (Read, Write) = match self.is_big {
                    true => (u16::from_be_bytes, u16::to_be_bytes),
                    false => (u16::from_le_bytes, u16::to_le_bytes),
                };
                let (values, _) = line.as_chunks_mut::<2>();
                for at in channels..values.len() {
                    let sum = read(values[at]).wrapping_add(read(values[at - channels]));
                    values[at] = write(sum);
                }
            }
            _ => {}
        }
    }
}

/// How the data is compressed.
struct Packing<'a> {
    kind: u32,
    /// Those of faxes.
    options: u32,
    /// The first point of a byte is the lowest bit.
    is_reversed: bool,
    /// What all the JPEG pieces share.
    tables: &'a [u8],
    photometric: u32,
    channels: usize,
}

impl Packing<'_> {
    /// Undoes it. A piece of `wide` by `high` points is expected, of at most `size` bytes.
    fn unpack(&self, data: &[u8], (wide, high): (usize, usize), size: usize) -> Result<Vec<u8>> {
        const JPEG: u32 = 7;
        let reversed: Vec<u8>;
        let data = match self.is_reversed {
            true => {
                reversed = data.iter().map(|byte| byte.reverse_bits()).collect();
                &reversed
            }
            false => data,
        };
        match self.kind {
            fax::ROWS | fax::GROUP_3 | fax::GROUP_4 => {
                Ok(fax::unpack(data, self.kind, self.options, wide, high))
            }
            JPEG => self.unpack_jpeg(data, wide, high),
            kind => unpack(data, kind, size),
        }
    }

    fn unpack_jpeg(&self, data: &[u8], wide: usize, high: usize) -> Result<Vec<u8>> {
        /// It says that the colors are as they are, and not as luminance and chrominance.
        const AS_THEY_ARE: &[u8] = b"\xFF\xEE\0\x0EAdobe\0\x64\0\0\0\0\0";
        let end = data.len().min(2);
        let mut file = data[..end].to_vec();
        if self.photometric == RGB {
            file.extend_from_slice(AS_THEY_ARE);
        }
        // The tables come as another JPEG with nothing else.
        if let [0xFF, 0xD8, tables @ .., 0xFF, 0xD9] = self.tables {
            file.extend_from_slice(tables);
        }
        file.extend_from_slice(&data[end..]);
        let (width, _, own, bytes) = decode::unpack_jpeg(&file)?;
        if own != self.channels {
            return Err(Failure::InvalidParameter);
        }
        let mut result = Vec::with_capacity(wide * high * own);
        for row in bytes.chunks_exact(width * own).take(high) {
            let start = result.len();
            result.extend_from_slice(&row[..row.len().min(wide * own)]);
            result.resize(start + wide * own, 0);
        }
        Ok(result)
    }
}

/// Undoes the compression. At most `size` bytes are expected.
fn unpack(data: &[u8], compression: u32, size: usize) -> Result<Vec<u8>> {
    const NONE: u32 = 1;
    const LZW: u32 = 5;
    const DEFLATE: u32 = 8;
    const OLD_DEFLATE: u32 = 32946;
    const PACK_BITS: u32 = 32773;
    match compression {
        NONE => Ok(data[..data.len().min(size)].to_vec()),
        LZW => {
            let mut result = Vec::new();
            let mut decoder = weezl::decode::Decoder::with_tiff_size_switch(BitOrder::Msb, 8);
            // What could be read is valid, even if it ends badly.
            let _ = decoder.into_vec(&mut result).decode_all(data).status;
            result.truncate(size);
            Ok(result)
        }
        DEFLATE | OLD_DEFLATE => match decompress_to_vec_zlib_with_limit(data, size) {
            Ok(result) => Ok(result),
            Err(broken) => Ok(broken.output),
        },
        PACK_BITS => {
            let mut result = Vec::with_capacity(size);
            let mut rest = data;
            while let (Some((&count, after)), true) = (rest.split_first(), result.len() < size) {
                rest = after;
                match count as i8 {
                    -128 => {}
                    count @ 0.. => {
                        let (part, after) = rest.split_at(rest.len().min(count as usize + 1));
                        result.extend_from_slice(part);
                        rest = after;
                    }
                    count => {
                        let Some((&byte, after)) = rest.split_first() else {
                            break;
                        };
                        result.extend(core::iter::repeat_n(byte, 1 - count as i32 as usize));
                        rest = after;
                    }
                }
            }
            Ok(result)
        }
        _ => Err(Failure::NotImplemented),
    }
}

/// How the points are stored.
struct Layout {
    width: usize,
    height: usize,
    depth: usize,
    channels: usize,
    photometric: u32,
    colors: Vec<u32>,
    has_alpha: bool,
    /// The colors come already multiplied by the opacity.
    is_premultiplied: bool,
    /// The number of the color of each point is kept.
    has_numbers: bool,
}

const WHITE_IS_ZERO: u32 = 0;
const BLACK_IS_ZERO: u32 = 1;
const RGB: u32 = 2;
const PALETTE: u32 = 3;
const CMYK: u32 = 5;
/// Luminance and chrominance. Only inside a JPEG, which already gives the colors.
const YCBCR: u32 = 6;

impl Layout {
    fn new(directory: &Directory) -> Option<Self> {
        let depth = directory.number(DEPTH).unwrap_or(1) as usize;
        let channels = directory.number(CHANNELS).unwrap_or(1) as usize;
        let photometric = directory.number(PHOTOMETRIC)?;
        let own = match photometric {
            WHITE_IS_ZERO | BLACK_IS_ZERO | PALETTE => 1,
            RGB => 3,
            YCBCR if directory.number(COMPRESSION) == Some(7) => 3,
            CMYK => 4,
            _ => return None,
        };
        let is_together = channels == 1 || directory.number(PLANES).unwrap_or(1) == 1;
        let is_right = matches!(depth, 1 | 2 | 4 | 8 | 16) && (own..=8).contains(&channels);
        if !is_right || !is_together {
            return None;
        }
        // First all the reds, then the greens and then the blues, 16 bits each.
        let values = directory.numbers(COLORS);
        let count = values.len() / 3;
        // Some old programs stored them from 0 to 255.
        let by = if values.iter().any(|&value| value > 255) {
            257
        } else {
            1
        };
        let part = |at: usize| values[at] / by;
        let color =
            |at: usize| 0xFF00_0000 | part(at) << 16 | part(at + count) << 8 | part(at + count * 2);
        let extra = directory
            .number(EXTRA)
            .filter(|_| channels > own && photometric != CMYK);
        let mut layout = Self {
            width: directory.number(WIDTH)? as usize,
            height: directory.number(HEIGHT)? as usize,
            depth,
            channels,
            photometric,
            colors: (0..count).map(color).collect(),
            has_alpha: matches!(extra, Some(1 | 2)),
            is_premultiplied: extra == Some(1),
            has_numbers: false,
        };
        layout.has_numbers = layout.palette().is_some();
        Some(layout)
    }

    fn is_gray(&self) -> bool {
        self.channels == 1 && matches!(self.photometric, WHITE_IS_ZERO | BLACK_IS_ZERO)
    }

    /// The format and the colors, if what is stored are their numbers.
    fn palette(&self) -> Option<(i32, Vec<u32>)> {
        if self.channels != 1 {
            return None;
        }
        let format = match (self.depth, self.is_gray()) {
            (1, _) => BIT_1,
            (4, false) => BIT_4,
            (8, _) => BIT_8,
            _ => return None,
        };
        if !self.is_gray() {
            return Some((format, self.colors.clone()));
        }
        let most = (1u32 << self.depth) - 1;
        let gray = |at: u32| {
            let at = if self.photometric == WHITE_IS_ZERO {
                most - at
            } else {
                at
            };
            0xFF00_0000 | (at * 255 / most * 0x1_0101)
        };
        Some((format, (0..=most).map(gray).collect()))
    }

    /// That of those that have no palette.
    fn format(&self) -> i32 {
        if self.has_alpha || self.is_gray() || self.photometric == PALETTE || self.depth == 16 {
            ARGB
        } else {
            RGB_24
        }
    }

    fn stride(&self, width: usize) -> usize {
        (width * self.channels * self.depth).div_ceil(8)
    }

    fn sample(&self, line: &[u8], index: usize, is_big: bool) -> u32 {
        match self.depth {
            8 => line[index] as u32,
            16 => {
                let bytes = [line[index * 2], line[index * 2 + 1]];
                let value = if is_big {
                    u16::from_be_bytes(bytes)
                } else {
                    u16::from_le_bytes(bytes)
                };
                (value as u32 * 255 + 32767) / 65535
            }
            depth => {
                let bit = index * depth;
                (line[bit / 8] >> (8 - depth - bit % 8)) as u32 & ((1 << depth) - 1)
            }
        }
    }

    fn pixel(&self, line: &[u8], x: usize, is_big: bool) -> u32 {
        let raw = |channel: usize| self.sample(line, x * self.channels + channel, is_big);
        if self.has_numbers {
            return raw(0);
        }
        let level = |channel: usize| match self.depth {
            depth @ ..8 => raw(channel) * 255 / ((1 << depth) - 1),
            _ => raw(channel),
        };
        let (own, color) = match self.photometric {
            PALETTE => {
                let color = self.colors.get(raw(0) as usize);
                (1, color.map_or(0, |color| color & 0xFF_FFFF))
            }
            RGB | YCBCR => (3, level(0) << 16 | level(1) << 8 | level(2)),
            CMYK => {
                let black = 255 - level(3);
                let part = |channel: usize| (255 - level(channel)) * black / 255;
                (4, part(0) << 16 | part(1) << 8 | part(2))
            }
            kind => {
                let gray = if kind == WHITE_IS_ZERO {
                    255 - level(0)
                } else {
                    level(0)
                };
                (1, gray * 0x1_0101)
            }
        };
        match self.has_alpha {
            false => 0xFF00_0000 | color,
            true => {
                let color = level(own) << 24 | color;
                if self.is_premultiplied {
                    crate::surface::divide(color)
                } else {
                    color
                }
            }
        }
    }
}
