//! Image formats: which ones there are, opening files and saving them.

use crate::bitmap::Image;
use crate::metafile::{Metafile, flat};
use crate::properties::ASCII;
use crate::stream::{self, Stream};
use crate::surface::{PREMULTIPLIED, RGB_24, bits, is_indexed, multiply, stride};
use crate::{Failure, Result, api, at, decode, give, list, put};
use alloc::rc::Rc;
use alloc::vec::Vec;
use miniz_oxide::deflate::compress_to_vec_zlib;

type Guid = [u8; 16];

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Bmp,
    Jpeg,
    Gif,
    Tiff,
    Png,
    Icon,
    Emf,
    Wmf,
}

struct Codec {
    kind: Kind,
    /// What changes in its `CLSID`, and in that of its format.
    class: u8,
    format: u8,
    name: &'static str,
    description: &'static str,
    extensions: &'static str,
    mime: &'static str,
    can_write: bool,
    /// What its files start with.
    patterns: &'static [&'static [u8]],
}

/// The mark is not at the start, but after 40 bytes that are not looked at.
const EMF_PATTERN: &[u8] =
    b"\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0 EMF";

const CODECS: [Codec; 8] = [
    Codec {
        kind: Kind::Bmp,
        class: 0,
        format: 0xAB,
        name: "Built-in BMP Codec",
        description: "BMP",
        extensions: "*.BMP;*.DIB;*.RLE",
        mime: "image/bmp",
        can_write: true,
        patterns: &[b"BM"],
    },
    Codec {
        kind: Kind::Jpeg,
        class: 1,
        format: 0xAE,
        name: "Built-in JPEG Codec",
        description: "JPEG",
        extensions: "*.JPG;*.JPEG;*.JPE;*.JFIF",
        mime: "image/jpeg",
        can_write: true,
        patterns: &[&[0xFF, 0xD8]],
    },
    Codec {
        kind: Kind::Gif,
        class: 2,
        format: 0xB0,
        name: "Built-in GIF Codec",
        description: "GIF",
        extensions: "*.GIF",
        mime: "image/gif",
        can_write: true,
        patterns: &[b"GIF89a", b"GIF87a"],
    },
    Codec {
        kind: Kind::Emf,
        class: 3,
        format: 0xAC,
        name: "Built-in EMF Codec",
        description: "EMF",
        extensions: "*.EMF",
        mime: "image/x-emf",
        can_write: false,
        patterns: &[EMF_PATTERN],
    },
    Codec {
        kind: Kind::Wmf,
        class: 4,
        format: 0xAD,
        name: "Built-in WMF Codec",
        description: "WMF",
        extensions: "*.WMF",
        mime: "image/x-wmf",
        can_write: false,
        patterns: &[&[0xD7, 0xCD, 0xC6, 0x9A]],
    },
    Codec {
        kind: Kind::Tiff,
        class: 5,
        format: 0xB1,
        name: "Built-in TIFF Codec",
        description: "TIFF",
        extensions: "*.TIF;*.TIFF",
        mime: "image/tiff",
        can_write: true,
        patterns: &[b"II", b"MM"],
    },
    Codec {
        kind: Kind::Png,
        class: 6,
        format: 0xAF,
        name: "Built-in PNG Codec",
        description: "PNG",
        extensions: "*.PNG",
        mime: "image/png",
        can_write: true,
        patterns: &[b"\x89PNG\r\n\x1A\n"],
    },
    Codec {
        kind: Kind::Icon,
        class: 7,
        format: 0xB5,
        name: "Built-in ICO Codec",
        description: "ICO",
        extensions: "*.ICO",
        mime: "image/x-icon",
        can_write: false,
        patterns: &[&[0, 0, 1, 0]],
    },
];

/// Those of a family only differ in the first byte of the first four, which are reversed.
const fn guid(first: u32, second: u16, third: u16, rest: [u8; 8]) -> Guid {
    let [a, b, c, d] = first.to_le_bytes();
    let [e, f] = second.to_le_bytes();
    let [g, h] = third.to_le_bytes();
    let [i, j, k, l, m, n, o, p] = rest;
    [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p]
}

const TAIL: [u8; 6] = [0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E];

const fn class_id(number: u8) -> Guid {
    let [a, b, c, d, e, f] = TAIL;
    guid(
        0x557C_F400 + number as u32,
        0x1A04,
        0x11D3,
        [0x9A, 0x73, a, b, c, d, e, f],
    )
}

const fn format_id(number: u8) -> Guid {
    let [a, b, c, d, e, f] = TAIL;
    guid(
        0xB96B_3C00 + number as u32,
        0x0728,
        0x11D3,
        [0x9D, 0x7B, a, b, c, d, e, f],
    )
}

/// `ImageFormatMemoryBMP`: it does not come from any file.
const IN_MEMORY: u8 = 0xAA;

const TIME: Guid = guid(
    0x6AED_BD6D,
    0x3FB5,
    0x418A,
    [0x83, 0xA6, 0x7F, 0x45, 0x22, 0x9D, 0xC8, 0x72],
);
const PAGE: Guid = guid(
    0x7462_DC86,
    0x6180,
    0x4C7E,
    [0x8E, 0x3F, 0xEE, 0x73, 0x33, 0xA7, 0xA4, 0x83],
);

/// A file already read, to get other images out of it.
pub struct Source {
    kind: Kind,
    data: Vec<u8>,
    count: u32,
}

impl Source {
    /// Of an image that does not need its file.
    pub fn alone(kind: Kind) -> Self {
        Self {
            kind,
            data: Vec::new(),
            count: 1,
        }
    }

    pub fn is(&self, kind: Kind) -> bool {
        self.kind == kind
    }

    pub fn decode(&self, index: u32) -> Result<Image> {
        decode::decode(self.kind, &self.data, index)
    }

    /// How its images differ: in time, or in the page.
    fn dimension(&self) -> Guid {
        if self.kind == Kind::Gif { TIME } else { PAGE }
    }
}

/// Space for some numbers set to zero. If there is none, it fails instead of ending the program.
pub fn room(count: usize) -> Result<Vec<u32>> {
    /// Cuatro gigas.
    const MOST: usize = 1 << 30;
    let mut data = Vec::new();
    if count > MOST || data.try_reserve_exact(count).is_err() {
        return Err(Failure::OutOfMemory);
    }
    data.resize(count, 0);
    Ok(data)
}

pub fn open(data: Vec<u8>) -> Result<Image> {
    if let Some(metafile) = Metafile::open(&data) {
        return Ok(Image::of_metafile(metafile?));
    }
    let kind = decode::kind(&data).ok_or(Failure::InvalidParameter)?;
    let mut image = decode::decode(kind, &data, 0)?;
    let count = decode::count(kind, &data);
    // With a single image, the file is no longer needed.
    let data = if count > 1 { data } else { Vec::new() };
    image.source = Some(Rc::new(Source { kind, data, count }));
    Ok(image)
}

/// The PNG checksum.
fn crc(parts: [&[u8]; 2]) -> u32 {
    !parts.into_iter().fold(u32::MAX, sum)
}

/// The same, without what PNG does before and after.
pub fn sum(mut sum: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        sum ^= byte as u32;
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    sum
}

/// The format that a `CLSID` of those that write names.
pub fn writer(class: &Guid) -> Result<Kind> {
    let found = CODECS
        .iter()
        .find(|codec| codec.can_write && class_id(codec.class) == *class);
    Ok(found.ok_or(Failure::FileNotFound)?.kind)
}

pub fn write_png(image: &Image) -> Vec<u8> {
    // With a palette, what is stored is the numbers of the colors.
    let depth = if is_indexed(image.format) {
        bits(image.format) as usize
    } else {
        8
    };
    let is_plain = matches!(image.format, RGB_24);
    let channels = match (is_indexed(image.format), is_plain) {
        (true, _) => 1,
        (_, true) => 3,
        _ => 4,
    };
    let length = (image.width as usize * channels * depth).div_ceil(8);
    let mut raw = Vec::with_capacity((length + 1) * image.height as usize);
    let mut above = alloc::vec![0u8; length];
    for y in 0..image.height {
        let mut row = Vec::with_capacity(length);
        if channels == 1 {
            image.pack_indexes(y, &mut row);
        } else {
            for color in image.row(y) {
                let [a, r, g, b] = color.to_be_bytes();
                row.extend_from_slice(&[r, g, b, a][..channels]);
            }
        }
        // What changes with respect to the left or to the top is stored: whichever gives less.
        let left = |at: usize| if at < channels { 0 } else { row[at - channels] };
        let changes = |other: &dyn Fn(usize) -> u8| -> Vec<u8> {
            (0..length)
                .map(|at| row[at].wrapping_sub(other(at)))
                .collect()
        };
        let cost = |line: &[u8]| -> u64 {
            line.iter()
                .map(|&byte| (byte as i8).unsigned_abs() as u64)
                .sum()
        };
        let across = changes(&left);
        let down = changes(&|at| above[at]);
        let (filter, line) = match cost(&across) <= cost(&down) {
            true => (1, across),
            false => (2, down),
        };
        raw.push(filter);
        raw.extend_from_slice(&line);
        above = row;
    }
    let mut file = crate::png::SIGNATURE.to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        file.extend_from_slice(&(body.len() as u32).to_be_bytes());
        file.extend_from_slice(kind);
        file.extend_from_slice(body);
        file.extend_from_slice(&crc([kind, body]).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&image.width.to_be_bytes());
    header.extend_from_slice(&image.height.to_be_bytes());
    let kind = match channels {
        1 => 3,
        3 => 2,
        _ => 6,
    };
    header.extend_from_slice(&[depth as u8, kind, 0, 0, 0]);
    chunk(b"IHDR", &header);
    let per_meter = |density: f32| ((density / 0.0254 + 0.5) as u32).to_be_bytes();
    let mut density = Vec::new();
    density.extend_from_slice(&per_meter(image.density.0));
    density.extend_from_slice(&per_meter(image.density.1));
    density.push(1);
    chunk(b"pHYs", &density);
    if channels == 1 {
        let count = image.palette.len().clamp(1, 1 << depth);
        let color = |at: usize| image.palette.get(at).copied().unwrap_or(0xFF00_0000);
        let colors: Vec<u8> = (0..count)
            .flat_map(|at| {
                let [_, r, g, b] = color(at).to_be_bytes();
                [r, g, b]
            })
            .collect();
        chunk(b"PLTE", &colors);
        let clear: Vec<u8> = (0..count).map(|at| (color(at) >> 24) as u8).collect();
        if clear.iter().any(|&alpha| alpha < 255) {
            chunk(b"tRNS", &clear);
        }
    }
    for property in &image.properties {
        let text = decode::TEXTS.iter().find(|(_, id)| *id == property.id);
        if let Some((name, _)) = text.filter(|_| property.kind == ASCII) {
            let value = property.value.strip_suffix(&[0]).unwrap_or(&property.value);
            chunk(b"tEXt", &[name, &[0][..], value].concat());
        }
    }
    chunk(b"IDAT", &compress_to_vec_zlib(&raw, 6));
    chunk(b"IEND", &[]);
    file
}

pub fn write_bmp(image: &Image) -> Vec<u8> {
    /// Those of the file and of the image, without the palette.
    const HEADERS: u32 = 54;
    let is_indexed = is_indexed(image.format);
    let format = match image.format {
        RGB_24 | crate::surface::ARGB_1555 => RGB_24,
        format if is_indexed => format,
        _ => crate::surface::ARGB,
    };
    let bits = bits(format) as u16;
    let count = if is_indexed { 1u32 << bits } else { 0 };
    let start = HEADERS + count * 4;
    let stride = stride(image.width, format) as usize;
    let size = (stride * image.height as usize) as u32;
    let mut file = b"BM".to_vec();
    for value in [
        start + size,
        0,
        start,
        40,
        image.width as u32,
        image.height as u32,
    ] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&bits.to_le_bytes());
    let per_meter = |density: f32| (density / 0.0254 + 0.5) as u32;
    let (across, down) = (per_meter(image.density.0), per_meter(image.density.1));
    for value in [0, size, across, down, count, count] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    for at in 0..count as usize {
        let color = image.palette.get(at).copied().unwrap_or(0) & 0xFF_FFFF;
        file.extend_from_slice(&color.to_le_bytes());
    }
    for y in (0..image.height).rev() {
        let start = file.len();
        if is_indexed {
            image.pack_indexes(y, &mut file);
        } else {
            for color in image.row(y) {
                // Windows leaves these multiplied.
                let color = match image.format {
                    PREMULTIPLIED => multiply(color),
                    _ => color,
                };
                file.extend_from_slice(&color.to_le_bytes()[..bits as usize / 8]);
            }
        }
        file.resize(start + stride, 0);
    }
    file
}

/// `ImageCodecInfo`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information {
    class: Guid,
    format: Guid,
    name: *const u16,
    library: *const u16,
    description: *const u16,
    extensions: *const u16,
    mime: *const u16,
    flags: u32,
    version: u32,
    pattern_count: u32,
    pattern_size: u32,
    patterns: *const u8,
    masks: *const u8,
}

/// What goes after the list: the texts and the signatures of its files.
fn extras(codec: &Codec) -> ([Vec<u16>; 4], Vec<u8>) {
    let texts = [codec.name, codec.description, codec.extensions, codec.mime];
    let texts = texts.map(|text| text.encode_utf16().chain([0]).collect());
    (texts, codec.patterns.concat())
}

fn sizes(codecs: &[&Codec]) -> usize {
    let size = |codec: &&Codec| {
        let (texts, patterns) = extras(codec);
        let texts: usize = texts.iter().map(|text| text.len() * 2).sum();
        // After the signatures comes, just as long, the list of bits to look at. It is left at an
        // even number, for the texts of the next one.
        size_of::<Information>() + texts + (patterns.len() * 2).next_multiple_of(8)
    };
    codecs.iter().map(size).sum()
}

fn readers() -> Vec<&'static Codec> {
    const { &CODECS }.iter().collect()
}

fn writers() -> Vec<&'static Codec> {
    const { &CODECS }
        .iter()
        .filter(|codec| codec.can_write)
        .collect()
}

unsafe fn describe(codecs: &[&Codec], count: u32, size: u32, target: *mut Information) -> Result {
    /// `ImageCodecFlagsEncoder`, `Decoder`, `SupportBitmap` and `Builtin`.
    const WRITES: u32 = 1;
    const READS: u32 = 2;
    const BITMAP: u32 = 4;
    const BUILT_IN: u32 = 0x1_0000;
    if target.is_null() || count as usize != codecs.len() || (size as usize) < sizes(codecs) {
        return Err(Failure::InvalidParameter);
    }
    // SAFETY: it has just been checked that everything fits.
    unsafe {
        let mut next = target.add(codecs.len()).cast::<u8>();
        let mut add = |data: *const u8, length: usize| {
            let place = next;
            place.copy_from_nonoverlapping(data, length);
            next = next.add(length);
            place.cast_const()
        };
        for (index, codec) in codecs.iter().enumerate() {
            let (texts, patterns) = extras(codec);
            let [name, description, extensions, mime] =
                texts.map(|text| add(text.as_ptr().cast(), text.len() * 2).cast::<u16>());
            let bytes = patterns.len();
            let first = add(patterns.as_ptr(), bytes);
            let mut masks = alloc::vec![0xFF; bytes];
            if codec.kind == Kind::Emf {
                masks[..bytes - 4].fill(0);
            }
            masks.resize((bytes * 2).next_multiple_of(8) - bytes, 0);
            let information = Information {
                class: class_id(codec.class),
                format: format_id(codec.format),
                name,
                library: core::ptr::null(),
                description,
                extensions,
                mime,
                flags: BUILT_IN | BITMAP | READS | if codec.can_write { WRITES } else { 0 },
                version: 1,
                pattern_count: codec.patterns.len() as u32,
                pattern_size: codec.patterns[0].len() as u32,
                patterns: first,
                masks: add(masks.as_ptr(), masks.len()),
            };
            target.add(index).write(information);
        }
    }
    Ok(())
}

unsafe fn describe_size(codecs: &[&Codec], count: *mut u32, size: *mut u32) -> Result {
    unsafe {
        put(count, codecs.len() as u32)?;
        put(size, sizes(codecs) as u32)
    }
}

unsafe fn from_file(path: *const u16, target: *mut *mut Image) -> Result {
    unsafe { give(target, open(stream::read_file(path)?)?) }
}

/// The same, always with pixels.
unsafe fn flat_from_file(path: *const u16, target: *mut *mut Image) -> Result {
    unsafe { give(target, flat(open(stream::read_file(path)?)?)?) }
}

unsafe fn flat_from_stream(stream: *mut Stream, target: *mut *mut Image) -> Result {
    unsafe { give(target, flat(open(stream::read_stream(stream)?)?)?) }
}

unsafe fn from_stream(stream: *mut Stream, target: *mut *mut Image) -> Result {
    unsafe { give(target, open(stream::read_stream(stream)?)?) }
}

api! {
    fn GdipLoadImageFromFile(path: *const u16, target: *mut *mut Image) {
        from_file(path, target)?;
    }

    fn GdipLoadImageFromFileICM(path: *const u16, target: *mut *mut Image) {
        from_file(path, target)?;
    }

    fn GdipCreateBitmapFromFile(path: *const u16, target: *mut *mut Image) {
        flat_from_file(path, target)?;
    }

    fn GdipCreateBitmapFromFileICM(path: *const u16, target: *mut *mut Image) {
        flat_from_file(path, target)?;
    }

    fn GdipLoadImageFromStream(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipLoadImageFromStreamICM(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipCreateBitmapFromStream(stream: *mut Stream, target: *mut *mut Image) {
        flat_from_stream(stream, target)?;
    }

    fn GdipCreateBitmapFromStreamICM(stream: *mut Stream, target: *mut *mut Image) {
        flat_from_stream(stream, target)?;
    }

    fn GdipGetImageEncodersSize(count: *mut u32, size: *mut u32) {
        describe_size(&writers(), count, size)?;
    }

    fn GdipGetImageEncoders(count: u32, size: u32, target: *mut Information) {
        describe(&writers(), count, size, target)?;
    }

    fn GdipGetImageDecodersSize(count: *mut u32, size: *mut u32) {
        describe_size(&readers(), count, size)?;
    }

    fn GdipGetImageDecoders(count: u32, size: u32, target: *mut Information) {
        describe(&readers(), count, size, target)?;
    }

    fn GdipGetImageRawFormat(image: *mut Image, target: *mut Guid) {
        let image = at(image)?;
        if let Some(metafile) = &image.metafile {
            metafile.check()?;
        }
        let source = image.source.as_ref();
        let codec = source.and_then(|source| CODECS.iter().find(|codec| codec.kind == source.kind));
        put(target, format_id(codec.map_or(IN_MEMORY, |codec| codec.format)))?;
    }

    fn GdipImageGetFrameDimensionsCount(image: *mut Image, target: *mut u32) {
        at(image)?;
        put(target, 1)?;
    }

    fn GdipImageGetFrameDimensionsList(image: *mut Image, target: *mut Guid, count: u32) {
        if count == 0 {
            return Err(Failure::InvalidParameter);
        }
        let source = at(image)?.source.as_ref();
        put(target, source.map_or(PAGE, |source| source.dimension()))?;
    }

    fn GdipImageGetFrameCount(image: *mut Image, dimension: *const Guid, target: *mut u32) {
        let source = at(image)?.source.as_ref();
        // Without saying which, the one it has will do.
        if let [asked] = list(dimension, !dimension.is_null() as i32).unwrap_or_default() {
            let own = source.map_or(PAGE, |source| source.dimension());
            if *asked != own {
                return Err(Failure::Win32);
            }
        }
        put(target, source.map_or(1, |source| source.count))?;
    }

    fn GdipImageSelectActiveFrame(image: *mut Image, dimension: *const Guid, index: u32) {
        let image = at(image)?;
        let asked = dimension.as_ref().ok_or(Failure::InvalidParameter)?;
        let source = image.source.as_ref();
        if *asked != source.map_or(PAGE, |source| source.dimension()) {
            return Err(Failure::Win32);
        }
        match source {
            Some(source) if source.count > 1 => image.select(index)?,
            _ if index != 0 => return Err(Failure::Win32),
            _ => {}
        }
    }
}
