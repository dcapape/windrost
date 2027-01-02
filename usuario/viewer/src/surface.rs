//! A picture in memory where the window is drawn whole before showing it, so that it does not flicker.

use crate::native::{BitmapHeader, CreateDIBSection, Rect};
use crate::paint::{Canvas, Color};
use std::ptr::null_mut;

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

pub struct Surface {
    canvas: Canvas,
    bitmap: usize,
    old: usize,
    bits: *mut u32,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let (width, height) = (width.max(1), height.max(1));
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

    pub fn pixels(&mut self) -> &mut [u32] {
        let count = self.width as usize * self.height as usize;
        // SAFETY: that is its size, and Windows finishes what it had pending.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, count)
        }
    }

    pub fn fill(&mut self, area: Rect, color: u32) {
        let (left, right) = (area.left.max(0), area.right.min(self.width));
        let (top, bottom) = (area.top.max(0), area.bottom.min(self.height));
        if left >= right {
            return;
        }
        let width = self.width as usize;
        let pixels = self.pixels();
        for y in top..bottom {
            pixels[y as usize * width..][left as usize..right as usize].fill(color);
        }
    }

    pub fn text(&self, text: &str, area: Rect, font: usize, color: u32, how: u32) {
        let swapped = (color & 0xFF_FFFF).swap_bytes() >> 8;
        self.canvas
            .text(text, area, font, Color::fixed(swapped), how);
    }

    pub fn show(&self, canvas: &Canvas) {
        const COPY: u32 = 0x00CC_0020;
        let (width, height) = (self.width, self.height);
        // SAFETY: both contexts are valid during the call.
        unsafe { BitBlt(canvas.0, 0, 0, width, height, self.canvas.0, 0, 0, COPY) };
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: they are from here, and nobody uses them any more.
        unsafe {
            SelectObject(self.canvas.0, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.canvas.0);
        }
    }
}
