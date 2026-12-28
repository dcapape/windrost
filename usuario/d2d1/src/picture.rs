//! A piece of an image with floating-point colors, which is how effects work, and the calculations
//! for putting it over another.

use alloc::vec::Vec;
use tiny_skia::Pixmap;

/// Red, green, blue and opacity, with the colors already multiplied.
pub type Pixel = [f32; 4];

pub const CLEAR: Pixel = [0.0; 4];

/// A rectangle of pixels, which can start before zero.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cells {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Cells {
    pub const NOTHING: Self = Self::new(0, 0, 0, 0);

    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> usize {
        (self.right - self.left).max(0) as usize
    }

    pub fn height(&self) -> usize {
        (self.bottom - self.top).max(0) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn within(&self, other: &Self) -> Self {
        let both = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        if both.is_empty() { Self::NOTHING } else { both }
    }

    pub fn grown(&self, x: i32, y: i32) -> Self {
        Self {
            left: self.left.saturating_sub(x),
            top: self.top.saturating_sub(y),
            right: self.right.saturating_add(x),
            bottom: self.bottom.saturating_add(y),
        }
    }

    pub fn moved(&self, x: i32, y: i32) -> Self {
        Self {
            left: self.left.saturating_add(x),
            top: self.top.saturating_add(y),
            right: self.right.saturating_add(x),
            bottom: self.bottom.saturating_add(y),
        }
    }

    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

pub struct Picture {
    pub area: Cells,
    pub data: Vec<Pixel>,
}

impl Picture {
    pub fn new(area: Cells) -> Self {
        let count = area.width() * area.height();
        Self {
            area,
            data: alloc::vec![CLEAR; count],
        }
    }

    /// With whatever a function says for each pixel.
    pub fn made(area: Cells, mut make: impl FnMut(i32, i32) -> Pixel) -> Self {
        let mut data = Vec::with_capacity(area.width() * area.height());
        for y in area.top..area.bottom {
            data.extend((area.left..area.right).map(|x| make(x, y)));
        }
        Self { area, data }
    }

    /// A pixel. Outside there is nothing.
    pub fn at(&self, x: i32, y: i32) -> Pixel {
        match self.area.has(x, y) {
            true => {
                let row = (y - self.area.top) as usize * self.area.width();
                self.data[row + (x - self.area.left) as usize]
            }
            false => CLEAR,
        }
    }

    pub fn from_pixmap(pixmap: &Pixmap, area: Cells) -> Self {
        let own = Cells::new(0, 0, pixmap.width() as i32, pixmap.height() as i32);
        let pixels = pixmap.data().as_chunks::<4>().0;
        Self::made(area, |x, y| match own.has(x, y) {
            true => load(&pixels[(y * own.right + x) as usize]),
            false => CLEAR,
        })
    }

    pub fn to_pixmap(&self) -> Option<Pixmap> {
        let (width, height) = (self.area.width() as u32, self.area.height() as u32);
        let mut pixmap = Pixmap::new(width, height)?;
        let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
        for (target, pixel) in pixels.iter_mut().zip(&self.data) {
            *target = store(pixel);
        }
        Some(pixmap)
    }
}

/// From the bytes of an image, which have blue first.
pub fn load(&[blue, green, red, alpha]: &[u8; 4]) -> Pixel {
    [red, green, blue, alpha].map(|part| part as f32 / 255.0)
}

/// And the other way round. No color can exceed its opacity.
pub fn store(pixel: &Pixel) -> [u8; 4] {
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let [red, green, blue, alpha] = pixel.map(byte);
    [blue.min(alpha), green.min(alpha), red.min(alpha), alpha]
}

pub fn mix(a: Pixel, b: Pixel, share: f32) -> Pixel {
    core::array::from_fn(|part| a[part] + (b[part] - a[part]) * share)
}

pub fn scaled(pixel: Pixel, by: f32) -> Pixel {
    pixel.map(|part| part * by)
}

/// `D2D1_COMPOSITE_MODE`.
pub const OVER: u32 = 0;
/// What is outside the image is not touched.
pub const BOUNDED_COPY: u32 = 11;
/// Drawing twice leaves what was there. The opacity is not touched.
const INVERTED: u32 = 12;
const LAST_MODE: u32 = INVERTED;

pub fn is_mode(mode: u32) -> bool {
    mode <= LAST_MODE
}

/// Puts one pixel over another.
pub fn composite(mode: u32, source: Pixel, target: Pixel) -> Pixel {
    let (over, under) = (source[3], target[3]);
    let each = |own: f32, before: f32| match mode {
        0 => own + before * (1.0 - over),
        1 => before + own * (1.0 - under),
        2 => own * under,
        3 => before * over,
        4 => own * (1.0 - under),
        5 => before * (1.0 - over),
        6 => own * under + before * (1.0 - over),
        7 => before * over + own * (1.0 - under),
        8 => own * (1.0 - under) + before * (1.0 - over),
        9 => own + before,
        INVERTED => own * (1.0 - before) + before * (1.0 - over),
        _ => own,
    };
    let mut made = core::array::from_fn(|part| each(source[part], target[part]));
    if mode == INVERTED {
        made[3] = under;
    }
    made
}
