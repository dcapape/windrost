//! Painting separately and copying it at once, so that it does not flicker. It does not depend on
//! themes.

use crate::{E_INVALIDARG, Rect, S_OK};
use alloc::boxed::Box;
use core::ptr;

/// `BITMAPINFOHEADER`, without the colors, which do not exist with 32 bits.
#[repr(C)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    rest: [u32; 6],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn BitBlt(
        target: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        info: *const Header,
        usage: u32,
        bits: *mut *mut [u8; 4],
        section: u64,
        offset: u32,
    ) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn ExcludeClipRect(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn GdiAlphaBlend(
        target: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        function: u32,
    ) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn SetWindowOrgEx(context: u64, x: i32, y: i32, old: u64) -> i32;
}

/// `BP_PAINTPARAMS`.
#[repr(C)]
pub struct Parameters {
    size: u32,
    flags: u32,
    exclude: *const Rect,
    blend: *const u32,
}

struct Buffer {
    target: u64,
    context: u64,
    bitmap: u64,
    old: u64,
    bits: *mut [u8; 4],
    area: Rect,
    blend: Option<u32>,
}

impl Buffer {
    fn width(&self) -> i32 {
        self.area.right - self.area.left
    }

    fn height(&self) -> i32 {
        self.area.bottom - self.area.top
    }

    /// The pixels of an area, or of everything.
    unsafe fn pixels(&mut self, area: *const Rect, mut change: impl FnMut(&mut [u8; 4])) {
        let (width, height) = (self.width(), self.height());
        // SAFETY: the caller guarantees it.
        let (left, top, right, bottom) = match unsafe { area.as_ref() } {
            Some(area) => (
                (area.left - self.area.left).max(0),
                (area.top - self.area.top).max(0),
                (area.right - self.area.left).min(width),
                (area.bottom - self.area.top).min(height),
            ),
            None => (0, 0, width, height),
        };
        for y in top..bottom {
            for x in left..right {
                // SAFETY: it is inside the image.
                change(unsafe { &mut *self.bits.add((y * width + x) as usize) });
            }
        }
    }
}

unsafe fn of<'a>(buffer: u64) -> Option<&'a mut Buffer> {
    // SAFETY: the caller gives what `BeginBufferedPaint` returned, or nothing.
    unsafe { (buffer as *mut Buffer).as_mut() }
}

/// It is always a 32-bit image from top to bottom, which works for all formats.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginBufferedPaint(
    target: u64,
    area: *const Rect,
    _format: u32,
    parameters: *const Parameters,
    context: *mut u64,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !context.is_null() {
            *context = 0;
        }
        let Some(area) = area.as_ref().filter(|_| target != 0 && !context.is_null()) else {
            return 0;
        };
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        if width <= 0 || height <= 0 {
            return 0;
        }
        let header = Header {
            size: size_of::<Header>() as u32,
            width,
            height: -height,
            planes: 1,
            depth: 32,
            rest: [0; 6],
        };
        let mut bits = ptr::null_mut();
        let memory = CreateCompatibleDC(target);
        let bitmap = CreateDIBSection(memory, &header, 0, &mut bits, 0, 0);
        if bitmap == 0 {
            DeleteDC(memory);
            return 0;
        }
        let old = SelectObject(memory, bitmap);
        // The program draws with the same coordinates as in its window.
        SetWindowOrgEx(memory, area.left, area.top, 0);
        let mut blend = None;
        if let Some(parameters) = parameters.as_ref() {
            blend = parameters.blend.as_ref().copied();
            if let Some(hole) = parameters.exclude.as_ref() {
                ExcludeClipRect(memory, hole.left, hole.top, hole.right, hole.bottom);
                ExcludeClipRect(target, hole.left, hole.top, hole.right, hole.bottom);
            }
        }
        *context = memory;
        Box::into_raw(Box::new(Buffer {
            target,
            context: memory,
            bitmap,
            old,
            bits,
            area: Rect { ..*area },
            blend,
        })) as u64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EndBufferedPaint(buffer: u64, update: i32) -> i32 {
    const COPY: u32 = 0x00CC_0020;
    if buffer == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: `BeginBufferedPaint` made it, and it is not used again.
    unsafe {
        let buffer = Box::from_raw(buffer as *mut Buffer);
        let (x, y) = (buffer.area.left, buffer.area.top);
        let (width, height) = (buffer.width(), buffer.height());
        if update != 0 {
            match buffer.blend {
                None => BitBlt(
                    buffer.target,
                    x,
                    y,
                    width,
                    height,
                    buffer.context,
                    x,
                    y,
                    COPY,
                ),
                Some(blend) => GdiAlphaBlend(
                    buffer.target,
                    x,
                    y,
                    width,
                    height,
                    buffer.context,
                    x,
                    y,
                    width,
                    height,
                    blend,
                ),
            };
        }
        SelectObject(buffer.context, buffer.old);
        DeleteObject(buffer.bitmap);
        DeleteDC(buffer.context);
    }
    S_OK
}

/// The length of a row is in pixels.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintBits(
    buffer: u64,
    bits: *mut *mut [u8; 4],
    row: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(buffer) = of(buffer) else {
            return E_INVALIDARG;
        };
        (*bits, *row) = (buffer.bits, buffer.width());
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintDC(buffer: u64) -> u64 {
    unsafe { of(buffer) }.map_or(0, |buffer| buffer.context)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintTargetDC(buffer: u64) -> u64 {
    unsafe { of(buffer) }.map_or(0, |buffer| buffer.target)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintTargetRect(buffer: u64, area: *mut Rect) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(buffer) = of(buffer) else {
            return E_INVALIDARG;
        };
        *area = Rect { ..buffer.area };
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BufferedPaintClear(buffer: u64, area: *const Rect) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(buffer) = of(buffer) else {
            return E_INVALIDARG;
        };
        buffer.pixels(area, |pixel| *pixel = [0; 4]);
    }
    S_OK
}

/// How much each pixel covers. The colors are multiplied by it, as GDI wants them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BufferedPaintSetAlpha(
    buffer: u64,
    area: *const Rect,
    alpha: u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(buffer) = of(buffer) else {
            return E_INVALIDARG;
        };
        buffer.pixels(area, |pixel| pixel[3] = alpha);
    }
    S_OK
}
