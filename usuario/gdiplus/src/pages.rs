//! Writing TIFF images, with as many pages as wanted, and what is told about an image, which JPEG
//! stores in the same form.

use crate::bitmap::Image;
use crate::properties::{LONG, Property, RATIO, SHORT};
use crate::surface::{ARGB, BIT_1, BIT_4, BIT_8, RGB_24, has_alpha};
use crate::{Failure, Result, convert, fax};
use alloc::vec::Vec;
use weezl::BitOrder;

struct Field {
    tag: u16,
    kind: u16,
    value: Vec<u8>,
}

fn half(tag: u16, values: &[u16]) -> Field {
    Field {
        tag,
        kind: SHORT,
        value: values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect(),
    }
}

fn word(tag: u16, value: u32) -> Field {
    Field {
        tag,
        kind: LONG,
        value: value.to_le_bytes().to_vec(),
    }
}

const EXIF: u16 = 0x8769;
const PLACE: u16 = 0x8825;

/// Adds the fields, in order. It returns where they are, and where it says what the next ones are.
fn write_fields(data: &mut Vec<u8>, mut fields: Vec<Field>) -> (u32, usize) {
    fields.sort_by_key(|field| field.tag);
    fields.dedup_by_key(|field| field.tag);
    data.resize(data.len().next_multiple_of(2), 0);
    let start = data.len();
    data.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    // The long values go after them all.
    let link = start + 2 + fields.len() * 12;
    let mut extra: Vec<u8> = Vec::new();
    for field in &fields {
        let size = match field.kind {
            SHORT => 2,
            LONG | 9 | 11 => 4,
            RATIO | 10 | 12 => 8,
            _ => 1,
        };
        data.extend_from_slice(&field.tag.to_le_bytes());
        data.extend_from_slice(&field.kind.to_le_bytes());
        data.extend_from_slice(&((field.value.len() / size) as u32).to_le_bytes());
        let mut value = field.value.clone();
        if value.len() > 4 {
            let place = (link + 4 + extra.len()) as u32;
            extra.append(&mut value);
            extra.resize(extra.len().next_multiple_of(2), 0);
            value = place.to_le_bytes().to_vec();
        }
        value.resize(4, 0);
        data.extend_from_slice(&value);
    }
    data.extend_from_slice(&[0; 4]);
    data.extend_from_slice(&extra);
    (start as u32, link)
}

/// Those that a program or a camera added, without those that say how the image is stored: the
/// general ones, those of the camera and those of the place.
fn added(properties: &[Property]) -> [Vec<Field>; 3] {
    let mut groups = [const { Vec::new() }; 3];
    for property in properties {
        let Ok(tag) = u16::try_from(property.id) else {
            continue;
        };
        let group = match tag {
            0..=0x1F => 2,
            0xFE..=0x10A
            | 0x111
            | 0x115..=0x11C
            | 0x128
            | 0x13D
            | 0x140..=0x145
            | 0x152..=0x15B
            | 0x200..=0x214
            | 0x5000..=0x5FFF
            | EXIF
            | PLACE
            | 0xA005 => continue,
            0x829A..=0xFFFF => 1,
            _ => 0,
        };
        groups[group].push(Field {
            tag,
            kind: property.kind,
            value: property.value.clone(),
        });
    }
    groups
}

/// Adds to the general fields the way to the others.
fn with_others(data: &mut Vec<u8>, [mut general, camera, place]: [Vec<Field>; 3]) -> Vec<Field> {
    for (tag, fields) in [(EXIF, camera), (PLACE, place)] {
        if !fields.is_empty() {
            let (start, _) = write_fields(data, fields);
            general.push(word(tag, start));
        }
    }
    general
}

const HEADER: [u8; 8] = *b"II*\0\0\0\0\0";
/// Where the header says what the first fields are.
const FIRST: usize = 4;

/// What was added to an image, the way JPEG carries it.
pub fn write_added(properties: &[Property]) -> Option<Vec<u8>> {
    let groups = added(properties);
    if groups.iter().all(Vec::is_empty) {
        return None;
    }
    let mut data = HEADER.to_vec();
    let fields = with_others(&mut data, groups);
    let (start, _) = write_fields(&mut data, fields);
    data[FIRST..FIRST + 4].copy_from_slice(&start.to_le_bytes());
    Some(data)
}

/// `EncoderValueCompression*`.
pub const LZW: u32 = 2;
pub const GROUP_3: u32 = 3;
pub const GROUP_4: u32 = 4;
pub const PACK_BITS: u32 = 5;
pub const NONE: u32 = 6;

/// A file to which pages are added.
pub struct Writer {
    data: Vec<u8>,
    link: usize,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            data: HEADER.to_vec(),
            link: FIRST,
        }
    }

    pub fn file(&self) -> &[u8] {
        &self.data
    }

    /// `depth` is how many bits each point takes up, if the program says so.
    pub fn add(&mut self, image: &Image, compression: u32, depth: Option<u32>) -> Result {
        let is_fax = matches!(compression, GROUP_3 | GROUP_4);
        let changed = match (is_fax, depth) {
            (true, _) => to_depth(image, 1)?,
            (_, Some(depth)) => to_depth(image, depth)?,
            _ if has_alpha(image.format) || image.format == crate::surface::RGB_32 => {
                to_depth(image, 32)?
            }
            _ if matches!(image.format, BIT_1 | BIT_4 | BIT_8 | RGB_24) => None,
            _ => to_depth(image, 24)?,
        };
        let image = changed.as_ref().unwrap_or(image);
        let (width, height) = (image.width as usize, image.height as usize);
        let (depth, channels) = match image.format {
            BIT_1 => (1u16, 1usize),
            BIT_4 => (4, 1),
            BIT_8 => (8, 1),
            RGB_24 => (8, 3),
            _ => (8, 4),
        };
        let mut rows = Vec::with_capacity((width * channels * depth as usize).div_ceil(8) * height);
        for y in 0..image.height {
            if channels == 1 {
                image.pack_indexes(y, &mut rows);
            } else {
                for color in image.row(y) {
                    let [a, r, g, b] = color.to_be_bytes();
                    rows.extend_from_slice(&[r, g, b, a][..channels]);
                }
            }
        }
        let is_predicted = compression == LZW && channels > 1;
        if is_predicted {
            for row in rows.chunks_exact_mut(width * channels) {
                for at in (channels..row.len()).rev() {
                    row[at] = row[at].wrapping_sub(row[at - channels]);
                }
            }
        }
        let (packed, number) = match compression {
            LZW => {
                let mut encoder = weezl::encode::Encoder::with_tiff_size_switch(BitOrder::Msb, 8);
                let packed = encoder.encode(&rows);
                (packed.map_err(|_| Failure::Generic)?, 5)
            }
            GROUP_3 | GROUP_4 => {
                // For a fax, the ones are the black points.
                rows.iter_mut().for_each(|byte| *byte = !*byte);
                (fax::pack(&rows, compression, width)?, compression as u16)
            }
            PACK_BITS => {
                let stride = rows.len() / height;
                let packed = rows.chunks_exact(stride).flat_map(pack_bits).collect();
                (packed, 32773)
            }
            _ => (rows, 1),
        };

        let is_gray = |colors: &[u32]| colors == [0xFF00_0000, 0xFFFF_FFFF];
        let kind = match channels {
            _ if is_fax => 0,
            1 if depth == 1 && is_gray(&image.palette) => 1,
            1 => 3,
            _ => 2,
        };
        let place = self.data.len() as u32;
        let size = packed.len() as u32;
        self.data.extend_from_slice(&packed);
        let mut fields = with_others(&mut self.data, added(&image.properties));
        let ratio = |tag: u16, value: f32| {
            let mut bytes = ((value * 10_000.0 + 0.5) as u32).to_le_bytes().to_vec();
            bytes.extend_from_slice(&10_000u32.to_le_bytes());
            Field {
                tag,
                kind: RATIO,
                value: bytes,
            }
        };
        fields.extend([
            word(254, 0),
            word(256, width as u32),
            word(257, height as u32),
            half(258, &[depth; 4][..channels]),
            half(259, &[number]),
            half(262, &[kind]),
            word(273, place),
            half(277, &[channels as u16]),
            word(278, height as u32),
            word(279, size),
            ratio(282, image.density.0),
            ratio(283, image.density.1),
            half(284, &[1]),
            half(296, &[2]),
        ]);
        if compression == LZW {
            fields.push(half(317, &[1 + is_predicted as u16]));
        }
        if kind == 3 {
            // First all the reds, then the greens and then the blues.
            let count = 1 << depth;
            let colors = |shift: u32| {
                let part = move |at: usize| {
                    let color = image.palette.get(at).copied().unwrap_or(0);
                    (color >> shift & 0xFF) as u16 * 257
                };
                (0..count).map(part)
            };
            let all: Vec<u16> = colors(16).chain(colors(8)).chain(colors(0)).collect();
            fields.push(half(320, &all));
        }
        if channels == 4 {
            fields.push(half(338, &[2]));
        }
        let (start, link) = write_fields(&mut self.data, fields);
        self.data[self.link..self.link + 4].copy_from_slice(&start.to_le_bytes());
        self.link = link;
        Ok(())
    }
}

/// The image with those bits per point, if it does not have them already.
fn to_depth(image: &Image, depth: u32) -> Result<Option<Image>> {
    let format = match depth {
        1 => BIT_1,
        4 => BIT_4,
        8 => BIT_8,
        24 => RGB_24,
        32 => ARGB,
        _ => return Err(Failure::InvalidParameter),
    };
    let black_and_white = [0xFF00_0000, 0xFFFF_FFFF];
    if image.format == format && (depth != 1 || image.palette == black_and_white) {
        return Ok(None);
    }
    if depth <= 8 {
        return convert::reduce(image, format).map(Some);
    }
    image.copy(image.whole(), format).map(Some)
}

/// `PackBits`: runs of the same byte, and pieces as they are.
fn pack_bits(row: &[u8]) -> Vec<u8> {
    const MOST: usize = 128;
    let mut packed = Vec::with_capacity(row.len());
    let mut at = 0;
    let same = |at: usize| {
        let rest = &row[at..];
        rest.iter()
            .take(MOST)
            .take_while(|&&byte| byte == rest[0])
            .count()
    };
    while at < row.len() {
        let count = same(at);
        if count > 1 {
            packed.extend_from_slice(&[(1 - count as i32) as i8 as u8, row[at]]);
            at += count;
            continue;
        }
        let start = at;
        while at < row.len() && at - start < MOST && same(at) < 3 {
            at += 1;
        }
        packed.push((at - start - 1) as u8);
        packed.extend_from_slice(&row[start..at]);
    }
    packed
}
