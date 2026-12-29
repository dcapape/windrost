//! The pixel formats (`DXGI_FORMAT`) the program gives or wants. Inside, all images are the same:
//! 32 bits, with blue first and already multiplied.

use crate::blocks;
use crate::picture::{self, Pixel};
use crate::types::Format;

/// The bytes of each pixel, if the format is supported.
pub fn size_of(kind: u32) -> Option<usize> {
    Some(match kind {
        Format::RGBA_32F => 16,
        Format::RGBA_16F | Format::RGBA_16 => 8,
        Format::RGB_10
        | Format::RGBA
        | Format::RGBA_SRGB
        | Format::BGRA
        | Format::BGRX
        | Format::BGRA_SRGB => 4,
        Format::RED_GREEN => 2,
        Format::RED | Format::ALPHA_ONLY => 1,
        _ => return None,
    })
}

/// Can there be an image like that? Some cannot be drawn on.
pub fn is_usable(format: Format, is_target: bool) -> bool {
    match format.kind {
        Format::BGRX | Format::RED | Format::RED_GREEN => {
            format.alpha == Format::IGNORED && !is_target
        }
        Format::ALPHA_ONLY => matches!(format.alpha, 1..=3),
        Format::RGB_10 => matches!(format.alpha, 1 | 3) && !is_target,
        kind if blocks::size_of(kind).is_some() => matches!(format.alpha, 1 | 3) && !is_target,
        kind => size_of(kind).is_some() && matches!(format.alpha, 1 | 3),
    }
}

fn half(bits: u16) -> f32 {
    let (sign, power, rest) = (bits >> 15, (bits >> 10) & 31, bits & 0x3FF);
    let value = match power {
        0 => rest as f32 / 16_777_216.0,
        31 if rest == 0 => f32::INFINITY,
        31 => f32::NAN,
        _ => f32::from_bits((power as u32 + 112) << 23 | (rest as u32) << 13),
    };
    if sign == 1 { -value } else { value }
}

fn to_half(value: f32) -> u16 {
    let sign = if value < 0.0 { 0x8000 } else { 0 };
    let value = value.abs();
    let bits = value.to_bits();
    sign | match value {
        value if value >= 65520.0 => 0x7C00,
        value if value < 6.103_515_6e-5 => (value * 16_777_216.0 + 0.5) as u16,
        _ => (((bits >> 13) - (112 << 10)) + (bits >> 12 & 1)) as u16,
    }
}

/// A pixel of those that are not like the inside ones, exactly as it comes.
pub fn read(kind: u32, bytes: &[u8]) -> Pixel {
    let short = |at: usize| u16::from_le_bytes([bytes[at * 2], bytes[at * 2 + 1]]);
    let long =
        |at: usize| u32::from_le_bytes(bytes[at * 4..at * 4 + 4].try_into().unwrap_or([0; 4]));
    let byte = |at: usize| bytes[at] as f32 / 255.0;
    match kind {
        Format::RGBA_32F => core::array::from_fn(|at| f32::from_bits(long(at))),
        Format::RGBA_16F => core::array::from_fn(|at| half(short(at))),
        Format::RGBA_16 => core::array::from_fn(|at| short(at) as f32 / 65535.0),
        Format::RGB_10 => {
            let all = long(0);
            let part = |shift: u32| (all >> shift & 1023) as f32 / 1023.0;
            [part(0), part(10), part(20), (all >> 30) as f32 / 3.0]
        }
        Format::RED => [byte(0), 0.0, 0.0, 1.0],
        Format::RED_GREEN => [byte(0), byte(1), 0.0, 1.0],
        Format::RGBA | Format::RGBA_SRGB => core::array::from_fn(byte),
        _ => [0.0, 0.0, 0.0, byte(0)],
    }
}

fn write(kind: u32, pixel: &Pixel, bytes: &mut [u8]) {
    let level = |value: f32, most: f32| (value.clamp(0.0, 1.0) * most + 0.5) as u32;
    match kind {
        Format::RGBA_32F => {
            for (target, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(pixel) {
                *target = part.to_le_bytes();
            }
        }
        Format::RGBA_16F | Format::RGBA_16 => {
            for (target, part) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(pixel) {
                *target = match kind {
                    Format::RGBA_16F => to_half(*part),
                    _ => level(*part, 65535.0) as u16,
                }
                .to_le_bytes();
            }
        }
        Format::RGB_10 => {
            let [red, green, blue, alpha] = *pixel;
            let [red, green, blue] = [red, green, blue].map(|part| level(part, 1023.0));
            let all = red | green << 10 | blue << 20 | level(alpha, 3.0) << 30;
            bytes.copy_from_slice(&all.to_le_bytes());
        }
        Format::ALPHA_ONLY => bytes[0] = level(pixel[3], 255.0) as u8,
        _ => {
            for (target, part) in bytes.iter_mut().zip(pixel) {
                *target = level(*part, 255.0) as u8;
            }
        }
    }
}

fn is_red_first(kind: u32) -> bool {
    matches!(kind, Format::RGBA | Format::RGBA_SRGB)
}

/// A row from the program, like the inside ones.
pub fn load(format: Format, source: &[u8], target: &mut [u8]) {
    let each = size_of(format.kind).unwrap_or(4);
    let pixels = target.as_chunks_mut::<4>().0;
    for (pixel, source) in pixels.iter_mut().zip(source.chunks_exact(each)) {
        if each == 4 && format.kind != Format::RGB_10 {
            pixel.copy_from_slice(source);
            if is_red_first(format.kind) {
                pixel.swap(0, 2);
            }
        } else {
            *pixel = picture::store(&read(format.kind, source));
        }
        settle(pixel, format);
    }
}

/// A color greater than its opacity is not possible, and `tiny-skia` relies on that.
pub fn settle(pixel: &mut [u8; 4], format: Format) {
    if format.alpha == Format::IGNORED {
        pixel[3] = 255;
    }
    for part in 0..3 {
        pixel[part] = pixel[part].min(pixel[3]);
    }
}

/// And the other way round.
pub fn store(format: Format, source: &[u8], target: &mut [u8]) {
    let each = size_of(format.kind).unwrap_or(4);
    let pixels = source.as_chunks::<4>().0;
    for (pixel, target) in pixels.iter().zip(target.chunks_exact_mut(each)) {
        if each == 4 && format.kind != Format::RGB_10 {
            target.copy_from_slice(pixel);
            if is_red_first(format.kind) {
                target.swap(0, 2);
            }
        } else {
            write(format.kind, &picture::load(pixel), target);
        }
    }
}
