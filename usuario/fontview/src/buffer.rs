//! A picture in memory where a window is drawn whole before showing it, so that it does not flicker.
//! Windows writes the texts of the program in it, and `tiny-skia` the samples of the fonts.

use crate::font::{Font, Run};
use crate::native::{BitmapHeader, CreateDIBSection, Rect, Window};
use crate::paint::{self, Canvas};
use std::ptr::null_mut;
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, PixmapMut, Transform};

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: usize) -> usize;
    fn SelectObject(context: usize, object: usize) -> usize;
    fn DeleteObject(object: usize) -> i32;
    fn DeleteDC(context: usize) -> i32;
    fn GdiFlush() -> i32;
    fn BitBlt(
        context: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: usize,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
}

/// Colors, as `RRGGBB`.
pub mod color {
    pub const WHITE: u32 = 0xFF_FFFF;
    pub const PANEL: u32 = 0xF5_F6F8;
    pub const LINE: u32 = 0xDD_E0E5;
    pub const TEXT: u32 = 0x1B_1D21;
    pub const GRAY: u32 = 0x63_6A75;
    pub const ACCENT: u32 = 0x00_5FB8;
    pub const CHOSEN: u32 = 0xD9_E8F8;
    pub const HOT: u32 = 0xEA_EDF1;
}

pub struct Buffer {
    canvas: Canvas,
    bitmap: usize,
    old: usize,
    bits: *mut u32,
    pub width: i32,
    pub height: i32,
}

/// Windows has them the other way round.
fn swapped(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16
}

pub fn area(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

impl Buffer {
    fn new(width: i32, height: i32) -> Option<Self> {
        let header = BitmapHeader::new(width, height);
        let mut bits = null_mut();
        // SAFETY: the header is valid during the call, and all of it is released in `drop`.
        unsafe {
            let context = CreateCompatibleDC(0);
            let bitmap = CreateDIBSection(context, &header, 0, &mut bits, 0, 0);
            if bits.is_null() {
                DeleteDC(context);
                return None;
            }
            let old = SelectObject(context, bitmap);
            Some(Self {
                canvas: Canvas(context),
                bitmap,
                old,
                bits,
                width,
                height,
            })
        }
    }

    fn fill_path(&mut self, path: Option<Path>, color: u32) {
        let Some(path) = path else {
            return;
        };
        let size = 4 * self.width as usize * self.height as usize;
        // SAFETY: Windows finishes what it had pending, and does not touch it until the next text.
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits.cast(), size)
        };
        let Some(mut picture) =
            PixmapMut::from_bytes(pixels, self.width as u32, self.height as u32)
        else {
            return;
        };
        let mut paint = Paint::default();
        // The bytes go blue first.
        let [_, red, green, blue] = color.to_be_bytes();
        paint.set_color(Color::from_rgba8(blue, green, red, 255));
        paint.anti_alias = true;
        let whole = Transform::identity();
        picture.fill_path(&path, &paint, FillRule::Winding, whole, None);
    }

    pub fn fill(&mut self, area: Rect, color: u32) {
        let (left, right) = (area.left.max(0), area.right.min(self.width));
        let (top, bottom) = (area.top.max(0), area.bottom.min(self.height));
        if left >= right {
            return;
        }
        // SAFETY: the rows and columns are within the picture, and Windows has finished.
        unsafe {
            GdiFlush();
            for y in top..bottom {
                let row = self.bits.add((y * self.width + left) as usize);
                std::slice::from_raw_parts_mut(row, (right - left) as usize).fill(color);
            }
        }
    }

    /// With the corners rounded.
    pub fn fill_round(&mut self, area: Rect, radius: f32, color: u32) {
        /// How far the controls of a curve go so that it looks like a circle.
        const ROUND: f32 = 0.448;
        let (left, top) = (area.left as f32, area.top as f32);
        let (right, bottom) = (area.right as f32, area.bottom as f32);
        let (r, c) = (radius, radius * ROUND);
        let mut path = PathBuilder::new();
        path.move_to(left + r, top);
        path.line_to(right - r, top);
        path.cubic_to(right - c, top, right, top + c, right, top + r);
        path.line_to(right, bottom - r);
        path.cubic_to(right, bottom - c, right - c, bottom, right - r, bottom);
        path.line_to(left + r, bottom);
        path.cubic_to(left + c, bottom, left, bottom - c, left, bottom - r);
        path.line_to(left, top + r);
        path.cubic_to(left, top + c, left + c, top, left + r, top);
        path.close();
        self.fill_path(path.finish(), color);
    }

    /// With a border of one pixel.
    pub fn frame_round(&mut self, area: Rect, radius: f32, border: u32, inside: u32) {
        self.fill_round(area, radius, border);
        let inner = Rect {
            left: area.left + 1,
            top: area.top + 1,
            right: area.right - 1,
            bottom: area.bottom - 1,
        };
        self.fill_round(inner, radius - 1.0, inside);
    }

    /// One of the texts of the program. Returns how high it is.
    pub fn text(&self, text: &str, area: Rect, font: usize, color: u32, how: u32) -> i32 {
        let color = paint::Color::fixed(swapped(color));
        self.canvas.text(text, area, font, color, how)
    }

    /// A sample of a font, from `x` to `right`. `y` is where the letters stand.
    pub fn sample(
        &mut self,
        font: &Font,
        run: &Run,
        at: (f32, f32),
        size: f32,
        right: f32,
        color: u32,
    ) {
        let mut path = PathBuilder::new();
        font.outline(run, &mut path, at, size, right.min(self.width as f32));
        self.fill_path(path.finish(), color);
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: they are from here, and nobody uses them any more.
        unsafe {
            SelectObject(self.canvas.0, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.canvas.0);
        }
    }
}

/// How high something is, for that width: what `draw` says.
pub fn measure(width: i32, draw: impl FnOnce(&mut Buffer) -> i32) -> i32 {
    Buffer::new(width.max(1), 1).map_or(0, |mut buffer| draw(&mut buffer))
}

/// Answers a `WM_PAINT`.
pub fn paint(window: Window, draw: impl FnOnce(&mut Buffer)) {
    const COPY: u32 = 0x00CC_0020;
    crate::paint::paint(window, |canvas| {
        let size = window.client();
        let Some(mut buffer) = Buffer::new(size.right.max(1), size.bottom.max(1)) else {
            return;
        };
        draw(&mut buffer);
        let (width, height) = (buffer.width, buffer.height);
        // SAFETY: both contexts are valid during the call.
        unsafe { BitBlt(canvas.0, 0, 0, width, height, buffer.canvas.0, 0, 0, COPY) };
    });
}
