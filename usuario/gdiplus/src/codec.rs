//! Los formatos de imagen: cuáles hay, abrir archivos y guardarlos.

use crate::bitmap::Image;
use crate::stream::{self, Stream};
use crate::surface::{has_alpha, stride};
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
}

struct Codec {
    kind: Kind,
    /// Lo que cambia de su `CLSID`, y del de su formato.
    class: u8,
    format: u8,
    name: &'static str,
    description: &'static str,
    extensions: &'static str,
    mime: &'static str,
    can_write: bool,
    /// Con qué empiezan sus archivos.
    patterns: &'static [&'static [u8]],
}

const CODECS: [Codec; 5] = [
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
        can_write: false,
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
        can_write: false,
        patterns: &[b"GIF89a", b"GIF87a"],
    },
    Codec {
        kind: Kind::Tiff,
        class: 5,
        format: 0xB1,
        name: "Built-in TIFF Codec",
        description: "TIFF",
        extensions: "*.TIF;*.TIFF",
        mime: "image/tiff",
        can_write: false,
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
];

/// Los de una familia solo cambian en el primer byte de los cuatro primeros, que van al revés.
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

/// `ImageFormatMemoryBMP`: no viene de ningún archivo.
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

/// Un archivo ya leído, para sacar de él otras de sus imágenes.
pub struct Source {
    kind: Kind,
    data: Vec<u8>,
    count: u32,
}

impl Source {
    pub fn decode(&self, index: u32) -> Result<Image> {
        decode::decode(self.kind, &self.data, index)
    }

    /// En qué se diferencian sus imágenes: en el momento, o en la página.
    fn dimension(&self) -> Guid {
        if self.kind == Kind::Gif { TIME } else { PAGE }
    }
}

/// Sitio para unos números a cero. Si no lo hay, falla en vez de acabar con el programa.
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

fn open(data: Vec<u8>) -> Result<Image> {
    let kind = decode::kind(&data).ok_or(Failure::InvalidParameter)?;
    let mut image = decode::decode(kind, &data, 0)?;
    let count = decode::count(kind, &data);
    // Con una sola imagen, el archivo ya no hace falta.
    let data = if count > 1 { data } else { Vec::new() };
    image.source = Some(Rc::new(Source { kind, data, count }));
    Ok(image)
}

/// La suma de comprobación de PNG.
fn crc(parts: [&[u8]; 2]) -> u32 {
    let mut sum = u32::MAX;
    for &byte in parts.into_iter().flatten() {
        sum ^= byte as u32;
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 != 0 { 0xEDB8_8320 } else { 0 };
        }
    }
    !sum
}

fn write_png(image: &Image) -> Vec<u8> {
    let has_alpha = has_alpha(image.format);
    let channels = if has_alpha { 4 } else { 3 };
    let length = image.width as usize * channels;
    let mut raw = Vec::with_capacity((length + 1) * image.height as usize);
    let mut above = alloc::vec![0u8; length];
    for y in 0..image.height {
        let mut row = Vec::with_capacity(length);
        for color in image.row(y) {
            let [a, r, g, b] = color.to_be_bytes();
            row.extend_from_slice(&[r, g, b, a][..channels]);
        }
        // Se guarda lo que cambia respecto a la izquierda o a arriba: lo que dé menos.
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
    header.extend_from_slice(&[8, if has_alpha { 6 } else { 2 }, 0, 0, 0]);
    chunk(b"IHDR", &header);
    let per_meter = |density: f32| ((density / 0.0254 + 0.5) as u32).to_be_bytes();
    let mut density = Vec::new();
    density.extend_from_slice(&per_meter(image.density.0));
    density.extend_from_slice(&per_meter(image.density.1));
    density.push(1);
    chunk(b"pHYs", &density);
    chunk(b"IDAT", &compress_to_vec_zlib(&raw, 6));
    chunk(b"IEND", &[]);
    file
}

fn write_bmp(image: &Image) -> Vec<u8> {
    const HEADERS: u32 = 54;
    let (format, bits) = match has_alpha(image.format) {
        true => (crate::surface::ARGB, 32u16),
        false => (crate::surface::RGB_24, 24),
    };
    let stride = stride(image.width, format) as usize;
    let size = (stride * image.height as usize) as u32;
    let mut file = b"BM".to_vec();
    for value in [
        HEADERS + size,
        0,
        HEADERS,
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
    for value in [0, size, across, down, 0, 0] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    for y in (0..image.height).rev() {
        let start = file.len();
        for color in image.row(y) {
            file.extend_from_slice(&color.to_le_bytes()[..bits as usize / 8]);
        }
        file.resize(start + stride, 0);
    }
    file
}

/// La imagen en el formato que pide el programa.
unsafe fn encode(image: *mut Image, class: *const Guid) -> Result<Vec<u8>> {
    let image = unsafe { at(image) }?;
    let class = unsafe { class.as_ref() }.ok_or(Failure::InvalidParameter)?;
    let is_it = |codec: &&Codec| codec.can_write && class_id(codec.class) == *class;
    match CODECS.iter().find(is_it).ok_or(Failure::FileNotFound)?.kind {
        Kind::Png => Ok(write_png(image)),
        _ => Ok(write_bmp(image)),
    }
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

/// Lo que va detrás de la lista: los textos y las marcas de sus archivos.
fn extras(codec: &Codec) -> ([Vec<u16>; 4], Vec<u8>) {
    let texts = [codec.name, codec.description, codec.extensions, codec.mime];
    let texts = texts.map(|text| text.encode_utf16().chain([0]).collect());
    (texts, codec.patterns.concat())
}

fn sizes(codecs: &[&Codec]) -> usize {
    let size = |codec: &&Codec| {
        let (texts, patterns) = extras(codec);
        let texts: usize = texts.iter().map(|text| text.len() * 2).sum();
        // Tras las marcas va, igual de larga, la lista de los bits que hay que mirar. Se deja
        // en un número par, para los textos del siguiente.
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
    /// `ImageCodecFlagsEncoder`, `Decoder`, `SupportBitmap` y `Builtin`.
    const WRITES: u32 = 1;
    const READS: u32 = 2;
    const BITMAP: u32 = 4;
    const BUILT_IN: u32 = 0x1_0000;
    if target.is_null() || count as usize != codecs.len() || (size as usize) < sizes(codecs) {
        return Err(Failure::InvalidParameter);
    }
    // SAFETY: se acaba de comprobar que cabe todo.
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
        from_file(path, target)?;
    }

    fn GdipCreateBitmapFromFileICM(path: *const u16, target: *mut *mut Image) {
        from_file(path, target)?;
    }

    fn GdipLoadImageFromStream(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipLoadImageFromStreamICM(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipCreateBitmapFromStream(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipCreateBitmapFromStreamICM(stream: *mut Stream, target: *mut *mut Image) {
        from_stream(stream, target)?;
    }

    fn GdipSaveImageToFile(
        image: *mut Image, path: *const u16, class: *const Guid, _parameters: u64,
    ) {
        stream::write_file(path, &encode(image, class)?)?;
    }

    fn GdipSaveImageToStream(
        image: *mut Image, stream: *mut Stream, class: *const Guid, _parameters: u64,
    ) {
        stream::write_stream(stream, &encode(image, class)?)?;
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
        let source = at(image)?.source.as_ref();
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
        // Sin decir cuál, vale la que tenga.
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
