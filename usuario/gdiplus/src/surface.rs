//! The ways of storing a pixel, and how a color is blended with the one already there.
//!
//! Here a color is always `0xAARRGGBB`, not multiplied by its opacity.

/// `PixelFormat`: in the second byte, the bits of each pixel.
pub const BIT_1: i32 = 0x3_0101;
pub const BIT_4: i32 = 0x3_0402;
pub const BIT_8: i32 = 0x3_0803;
pub const RGB_555: i32 = 0x2_1005;
pub const RGB_565: i32 = 0x2_1006;
pub const ARGB_1555: i32 = 0x6_1007;
pub const RGB_24: i32 = 0x2_1808;
pub const RGB_32: i32 = 0x2_2009;
pub const ARGB: i32 = 0x26_200A;
/// With the colors already multiplied by the opacity.
pub const PREMULTIPLIED: i32 = 0xE_200B;

const FORMATS: [i32; 10] = [
    BIT_1,
    BIT_4,
    BIT_8,
    RGB_555,
    RGB_565,
    ARGB_1555,
    RGB_24,
    RGB_32,
    ARGB,
    PREMULTIPLIED,
];

const INDEXED: i32 = 0x1_0000;
const HAS_ALPHA: i32 = 0x4_0000;

pub fn is_known(format: i32) -> bool {
    FORMATS.contains(&format)
}

pub const fn bits(format: i32) -> i32 {
    format >> 8 & 0xFF
}

pub const fn is_indexed(format: i32) -> bool {
    format & INDEXED != 0
}

pub const fn has_alpha(format: i32) -> bool {
    format & HAS_ALPHA != 0
}

/// Bytes of a row, which ends at a multiple of four.
pub const fn stride(width: i32, format: i32) -> i32 {
    ((width as i64 * bits(format) as i64 + 31) / 32 * 4) as i32
}

const OPAQUE: u32 = 0xFF00_0000;

/// `value · by / 255`, redondeado.
pub const fn part(value: u32, by: u32) -> u32 {
    (value * by + 127) / 255
}

pub fn multiply(color: u32) -> u32 {
    let alpha = color >> 24;
    match alpha {
        0 => 0,
        255 => color,
        _ => {
            let channel = |shift: u32| part(color >> shift & 0xFF, alpha) << shift;
            alpha << 24 | channel(16) | channel(8) | channel(0)
        }
    }
}

pub fn divide(color: u32) -> u32 {
    let alpha = color >> 24;
    match alpha {
        0 => 0,
        255 => color,
        _ => {
            let channel = |shift: u32| {
                (((color >> shift & 0xFF) * 255 + alpha / 2) / alpha).min(255) << shift
            };
            alpha << 24 | channel(16) | channel(8) | channel(0)
        }
    }
}

/// A value of a few bits, from 0 to 255.
fn widen(value: u32, bits: u32) -> u32 {
    let value = value & ((1 << bits) - 1);
    value << (8 - bits) | value >> (2 * bits - 8)
}

/// The color of a pixel. `row` is the start of its row.
pub unsafe fn read(format: i32, palette: &[u32], row: *const u8, x: usize) -> u32 {
    let entry = |index: u8| palette.get(index as usize).copied().unwrap_or(OPAQUE);
    unsafe {
        let half = || row.cast::<u16>().add(x).read_unaligned() as u32;
        let word = || row.cast::<u32>().add(x).read_unaligned();
        match format {
            ARGB => word(),
            RGB_32 => word() | OPAQUE,
            PREMULTIPLIED => divide(word()),
            RGB_24 => {
                let [b, g, r] = row.add(x * 3).cast::<[u8; 3]>().read();
                u32::from_be_bytes([255, r, g, b])
            }
            BIT_1 | BIT_4 | BIT_8 => entry(read_index(format, row, x)),
            RGB_565 => {
                let value = half();
                let (r, g, b) = (widen(value >> 11, 5), widen(value >> 5, 6), widen(value, 5));
                OPAQUE | r << 16 | g << 8 | b
            }
            _ => {
                let value = half();
                let is_clear = format == ARGB_1555 && value & 0x8000 == 0;
                let alpha = if is_clear { 0 } else { OPAQUE };
                let channel = |shift: u32| widen(value >> shift, 5);
                alpha | channel(10) << 16 | channel(5) << 8 | channel(0)
            }
        }
    }
}

/// The number of the color of a pixel, for those that have a palette.
pub unsafe fn read_index(format: i32, row: *const u8, x: usize) -> u8 {
    unsafe {
        match format {
            BIT_4 => *row.add(x / 2) >> (4 - x % 2 * 4) & 15,
            BIT_1 => *row.add(x / 8) >> (7 - x % 8) & 1,
            _ => *row.add(x),
        }
    }
}

/// Changes a pixel. In those that have a palette, it sets the color in it that is most similar.
pub unsafe fn write(format: i32, palette: &[u32], row: *mut u8, x: usize, color: u32) {
    let nearest = || {
        // GDI+ only looks at the first four bits of each part.
        let color = (color >> 4 & 0x0F0F_0F0F) * 0x11;
        let away = |entry: &u32| {
            let of = |shift: u32| (entry >> shift & 0xFF).abs_diff(color >> shift & 0xFF);
            of(16) * of(16) + of(8) * of(8) + of(0) * of(0)
        };
        let entries = palette.iter().enumerate();
        let best = entries.min_by_key(|(_, entry)| away(entry));
        best.map_or(0, |(index, _)| index as u8)
    };
    let [_, r, g, b] = color.to_be_bytes().map(u32::from);
    unsafe {
        let put = |value: u32| row.cast::<u32>().add(x).write_unaligned(value);
        let put_half = |value: u32| row.cast::<u16>().add(x).write_unaligned(value as u16);
        match format {
            ARGB => put(color),
            RGB_32 => put(color | OPAQUE),
            PREMULTIPLIED => put(multiply(color)),
            RGB_24 => row
                .add(x * 3)
                .cast::<[u8; 3]>()
                .write([b as u8, g as u8, r as u8]),
            BIT_1 | BIT_4 | BIT_8 => write_index(format, row, x, nearest()),
            RGB_565 => put_half(r >> 3 << 11 | g >> 2 << 5 | b >> 3),
            _ => {
                let alpha = (format == ARGB_1555 && color >> 31 != 0) as u32;
                put_half(alpha << 15 | r >> 3 << 10 | g >> 3 << 5 | b >> 3);
            }
        }
    }
}

/// Changes a pixel of those that have a palette, with the number of the color.
pub unsafe fn write_index(format: i32, row: *mut u8, x: usize, index: u8) {
    let change = |at: usize, shift: usize, mask: u8| {
        let byte = unsafe { &mut *row.add(at) };
        *byte = *byte & !(mask << shift) | (index & mask) << shift;
    };
    match format {
        BIT_4 => change(x / 2, 4 - x % 2 * 4, 15),
        BIT_1 => change(x / 8, 7 - x % 8, 1),
        _ => change(x, 0, 0xFF),
    }
}

/// `CompositingModeSourceCopy`: the new replaces what was there, even if it is transparent.
pub const COPY: i32 = 1;
/// `CompositingModeSourceOver`.
pub const OVER: i32 = 0;

/// The color that results from putting `new` over `old`, covering from 0 to 255.
fn mix(old: u32, new: u32, covered: u32, mode: i32) -> u32 {
    let (weight, rest) = match mode {
        COPY => (part(new >> 24, covered), 255 - covered),
        _ => {
            let weight = part(new >> 24, covered);
            (weight, 255 - weight)
        }
    };
    let kept = part(old >> 24, rest);
    let alpha = weight + kept;
    if alpha == 0 {
        return 0;
    }
    let channel = |shift: u32| {
        let sum = (new >> shift & 0xFF) * weight + (old >> shift & 0xFF) * kept;
        ((sum + alpha / 2) / alpha).min(255) << shift
    };
    alpha << 24 | channel(16) | channel(8) | channel(0)
}

/// A piece of memory that is drawn on.
pub struct Surface {
    /// The pixel at the corner `(left, top)`.
    pub data: *mut u8,
    pub stride: isize,
    pub format: i32,
    /// Of the image, if it has one.
    pub palette: *const [u32],
    pub left: i32,
    pub top: i32,
}

impl Surface {
    /// Paints the pixels of a row from `x` on, each one with its color and how much is covered. The
    /// caller has checked that they fit.
    pub unsafe fn paint(
        &self,
        x: i32,
        y: i32,
        mask: &[u8],
        mode: i32,
        color: impl Fn(usize) -> u32,
    ) {
        unsafe {
            let row = self.data.offset((y - self.top) as isize * self.stride);
            let palette = &*self.palette;
            let first = (x - self.left) as usize;
            for (index, &covered) in mask.iter().enumerate() {
                if covered == 0 {
                    continue;
                }
                let new = color(index);
                let at = first + index;
                if covered == 255 && (mode == COPY || new >> 24 == 255) {
                    write(self.format, palette, row, at, new);
                } else if mode == COPY || new >> 24 != 0 {
                    let old = read(self.format, palette, row, at);
                    let color = mix(old, new, covered as u32, mode);
                    write(self.format, palette, row, at, color);
                }
            }
        }
    }
}

/// A color on top of another that is not transparent.
pub fn over(below: u32, color: u32) -> u32 {
    mix(below, color, 255, 0)
}
