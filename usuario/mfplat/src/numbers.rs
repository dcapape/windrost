//! Calculations with times, sizes and strides, without any object.

use crate::common::*;

/// The system time, which is only useful for measuring.
#[unsafe(no_mangle)]
pub extern "system" fn MFGetSystemTime() -> i64 {
    system_time()
}

/// How long each image lasts, in units of 100 ns.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFFrameRateToAverageTimePerFrame(
    numerator: u32,
    denominator: u32,
    target: *mut u64,
) -> HRESULT {
    /// The most common ones are rounded by hand: images per second, in thousandths.
    const COMMON: [(u64, u64); 8] = [
        (59_940, 166_833),
        (29_970, 333_667),
        (23_976, 417_188),
        (60_000, 166_667),
        (30_000, 333_333),
        (50_000, 200_000),
        (25_000, 400_000),
        (24_000, 416_667),
    ];
    if target.is_null() {
        return E_INVALIDARG;
    }
    let duration = match (numerator as u64, denominator as u64) {
        (0, _) | (_, 0) => 0,
        (numerator, denominator) => {
            // The television ones are divided by 1001.
            let rate = numerator * 1000 / denominator;
            let known = COMMON.iter().find(|(known, _)| *known == rate);
            let rounded = (SECOND as u64 * denominator + numerator / 2) / numerator;
            known.map_or(rounded, |&(_, duration)| duration)
        }
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = duration };
    HRESULT(0)
}

/// The bits of each pixel of an image format, not counting those that go in separate planes.
fn bits(format: u32) -> Option<(u32, bool)> {
    const fn letters(name: &[u8; 4]) -> u32 {
        u32::from_le_bytes(*name)
    }
    const NV12: u32 = letters(b"NV12");
    const YV12: u32 = letters(b"YV12");
    const I420: u32 = letters(b"I420");
    const IYUV: u32 = letters(b"IYUV");
    const YUY2: u32 = letters(b"YUY2");
    const UYVY: u32 = letters(b"UYVY");
    const AYUV: u32 = letters(b"AYUV");
    const P010: u32 = letters(b"P010");
    const P016: u32 = letters(b"P016");
    // The second says whether it also carries the color, with half the pixels.
    Some(match format {
        20 => (24, false),
        21 | 22 | 32 | 33 | 31 | 35 | AYUV => (32, false),
        23..=25 | YUY2 | UYVY => (16, false),
        41 | 50 => (8, false),
        113 => (64, false),
        NV12 | YV12 | I420 | IYUV => (8, true),
        P010 | P016 => (16, true),
        _ => return None,
    })
}

/// The bytes of a line. Those of Windows end on a multiple of four.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetStrideForBitmapInfoHeader(
    format: u32,
    width: u32,
    target: *mut i32,
) -> HRESULT {
    let Some((bits, has_color)) = bits(format) else {
        return MF_E_INVALIDMEDIATYPE;
    };
    let line = width as u64 * bits as u64 / 8;
    let is_plain = format < 0x100;
    let line = if has_color {
        line
    } else {
        line.next_multiple_of(4)
    } as i32;
    // SAFETY: the caller guarantees it. Those with ordinary colors go from bottom to top.
    unsafe { *target = if is_plain { -line } else { line } };
    HRESULT(0)
}

/// What an image takes up. The format is a GUID that starts with its number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCalculateImageSize(
    format: *const GUID,
    width: u32,
    height: u32,
    target: *mut u32,
) -> HRESULT {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some((bits, has_color)) = bits((*format).data1) else {
            *target = 0;
            return E_INVALIDARG;
        };
        let line = width as u64 * bits as u64 / 8;
        let size = match has_color {
            true => line * height as u64 * 3 / 2,
            false => line.next_multiple_of(4) * height as u64,
        };
        match u32::try_from(size) {
            Ok(size) => *target = size,
            Err(_) => return E_INVALIDARG,
        }
    }
    HRESULT(0)
}

/// Copies an image line by line.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCopyImage(
    target: *mut u8,
    target_stride: i32,
    source: *const u8,
    source_stride: i32,
    width: u32,
    lines: u32,
) -> HRESULT {
    for line in 0..lines as isize {
        // SAFETY: the caller guarantees it.
        unsafe {
            std::ptr::copy_nonoverlapping(
                source.offset(source_stride as isize * line),
                target.offset(target_stride as isize * line),
                width as usize,
            );
        }
    }
    HRESULT(0)
}

/// The other way around: images per second from what each one lasts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAverageTimePerFrameToFrameRate(
    time: u64,
    top: *mut u32,
    bottom: *mut u32,
) -> HRESULT {
    /// The usual ones, and what they last.
    const COMMON: [(u64, [u32; 2]); 8] = [
        (166_833, [60000, 1001]),
        (333_667, [30000, 1001]),
        (417_188, [24000, 1001]),
        (166_667, [60, 1]),
        (333_333, [30, 1]),
        (200_000, [50, 1]),
        (400_000, [25, 1]),
        (416_667, [24, 1]),
    ];
    let known = COMMON.iter().find(|known| known.0.abs_diff(time) <= 2);
    let [own_top, own_bottom] = match (known, time) {
        (Some(known), _) => known.1,
        (None, 0) => [0, 0],
        (None, time) => [SECOND as u32, time.min(u32::MAX as u64) as u32],
    };
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        put(top, own_top);
        put(bottom, own_bottom);
    }
    HRESULT(0)
}

/// `a * b + d`, divided by `c`, without losing anything in between.
#[unsafe(no_mangle)]
pub extern "system" fn MFllMulDiv(a: i64, b: i64, c: i64, d: i64) -> i64 {
    if c == 0 {
        return i64::MAX;
    }
    let value = (a as i128 * b as i128 + d as i128) / c as i128;
    value.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}
