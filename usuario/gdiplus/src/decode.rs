//! De un archivo a una imagen: qué formato es y lo que tiene dentro.

use crate::bitmap::{self, Image};
use crate::codec::Kind;
use crate::surface::{ARGB, RGB_24};
use crate::{Failure, Result, gif, png, properties, tiff};
use alloc::vec::Vec;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

/// El formato de un archivo, por sus primeros bytes.
pub fn kind(data: &[u8]) -> Option<Kind> {
    Some(match data {
        [b'B', b'M', ..] => Kind::Bmp,
        [0xFF, 0xD8, ..] => Kind::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => Kind::Gif,
        [b'I', b'I', b'*', 0, ..] | [b'M', b'M', 0, b'*', ..] => Kind::Tiff,
        _ if data.starts_with(&png::SIGNATURE) => Kind::Png,
        _ => return None,
    })
}

/// Cuántas imágenes tiene.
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
        Kind::Png => read_png(data).ok_or(broken),
    }
}

/// El lado más largo que se admite.
const LARGEST: usize = 1 << 16;

fn read_png(data: &[u8]) -> Option<Image> {
    const RGB_ALPHA: u8 = 6;
    const GRAY_ALPHA: u8 = 4;
    let (width, height, colors) = png::decode(data, LARGEST)?;
    let (mut has_alpha, mut density) = (false, None);
    // Tamaño, tipo, datos y una suma de comprobación, uno detrás de otro.
    let mut rest = data.get(png::SIGNATURE.len()..)?;
    while let Some((size, after)) = rest.split_first_chunk() {
        let size = u32::from_be_bytes(*size) as usize;
        let Some((chunk, body)) = after.split_first_chunk::<4>() else {
            break;
        };
        let body = body.get(..size).unwrap_or_default();
        match (chunk, body) {
            (b"IHDR", body) => {
                has_alpha = matches!(body.get(9), Some(&(RGB_ALPHA | GRAY_ALPHA)));
            }
            (b"tRNS", _) => has_alpha = true,
            (b"pHYs", &[a, b, c, d, e, f, g, h, 1]) => {
                /// Metros en una pulgada.
                const INCH: f32 = 0.0254;
                let per_inch = |bytes: [u8; 4]| u32::from_be_bytes(bytes) as f32 * INCH;
                density = Some((per_inch([a, b, c, d]), per_inch([e, f, g, h])));
            }
            (b"IDAT", _) => break,
            _ => {}
        }
        rest = after.get(size + 8..).unwrap_or_default();
    }
    let format = if has_alpha { ARGB } else { RGB_24 };
    let mut image = Image::from_colors(width as i32, height as i32, format, &colors).ok()?;
    image.density = density
        .filter(|&(a, b)| a > 0.0 && b > 0.0)
        .unwrap_or(image.density);
    Some(image)
}

/// Los trozos de un JPEG que van delante de la imagen: qué son y qué llevan.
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

fn read_jpeg(data: &[u8]) -> Result<Image> {
    let options = DecoderOptions::default()
        .set_max_width(LARGEST)
        .set_max_height(LARGEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let bytes = decoder.decode().map_err(|_| Failure::InvalidParameter)?;
    let (width, height) = decoder.dimensions().ok_or(Failure::InvalidParameter)?;
    let mut image = Image::new(width as i32, height as i32, RGB_24)?;
    let channels = bytes.len() / (width * height).max(1);
    if !matches!(channels, 1 | 3) {
        return Err(Failure::InvalidParameter);
    }
    for (row, line) in bytes.chunks_exact(width * channels).enumerate() {
        for (x, color) in line.chunks_exact(channels).enumerate() {
            let [r, g, b] = [color[0], color[channels / 2], color[channels - 1]];
            image.set(x as i32, row as i32, u32::from_be_bytes([255, r, g, b]));
        }
    }
    for (kind, body) in segments(data) {
        match (kind, body) {
            // El número de puntos, si dice en qué: 1, por pulgada; 2, por centímetro.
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
                }
            }
            (0xE1, body) => {
                let Some(file) = body.strip_prefix(b"Exif\0\0").and_then(tiff::File::new) else {
                    continue;
                };
                if let Some(directory) = file.first() {
                    image.density = directory.density().unwrap_or(image.density);
                    image.properties = properties::read(&file, &directory);
                }
            }
            _ => {}
        }
    }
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
    let is_known = compression == 0 || compression == 3;
    if size < 40 || width <= 0 || height == 0 || height == i32::MIN || !is_deep || !is_known {
        return Err(broken);
    }
    // Qué bits son de cada color, si lo dice.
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
    let mut image = Image::new(width, high as i32, format)?;
    image.palette = palette.clone();
    for (index, row) in rows.chunks(stride).take(high).enumerate() {
        let y = if height > 0 { high - 1 - index } else { index };
        // La última puede venir cortada.
        let byte = |at: usize| row.get(at).copied().unwrap_or(0) as u32;
        for x in 0..width as usize {
            let color = match bits {
                ..=8 => {
                    let bit = x * bits as usize;
                    let shift = 8 - bits as usize - bit % 8;
                    let entry = byte(bit / 8) >> shift & ((1 << bits) - 1);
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
    if density.0 > 0.0 && density.1 > 0.0 {
        image.density = density;
    }
    Ok(image)
}
