//! What hardly anyone asks for: information contexts, the bounds of what is drawn and other ways of
//! copying images.

use crate::bitmap::InfoHeader;
use crate::context::CreateDCW;
use crate::objects::{CreatePatternBrush, Object, table};
use crate::text::ExtTextOutW;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};
use comun::window::Rect;

const FAILED: i32 = -1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICW(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCA(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICA(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

/// It only changes something on a printer.
#[unsafe(no_mangle)]
pub extern "system" fn ResetDCW(_: u64, _: u64) -> u64 {
    fail(INVALID_HANDLE) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetDCA(_: u64, _: u64) -> u64 {
    fail(INVALID_HANDLE) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelDC(context: u64) -> Bool {
    match table().context(context) {
        Some(_) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn StartDocA(context: u64, _document: u64) -> i32 {
    if table().context(context).is_none() {
        fail(INVALID_HANDLE);
    }
    FAILED
}

/// It is only useful while printing.
#[unsafe(no_mangle)]
pub extern "system" fn SetAbortProc(_: u64, _: u64) -> i32 {
    FAILED
}

/// Requests to the driver. Zero means it does not know the request, and it knows none.
#[unsafe(no_mangle)]
pub extern "system" fn ExtEscape(_: u64, _: i32, _: i32, _: u64, _: i32, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn Escape(_: u64, _: i32, _: i32, _: u64, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawEscape(_: u64, _: i32, _: i32, _: u64) -> i32 {
    0
}

const DCB_RESET: u32 = 1;
const DCB_ACCUMULATE: u32 = 2;
const DCB_ENABLE: u32 = 4;
const DCB_DISABLE: u32 = 8;

/// Where it has been drawn on since the last time.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBoundsRect(context: u64, target: *mut Rect, flags: u32) -> u32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE) as u32;
    };
    let bounds = context.bounds;
    if !target.is_null() {
        let (x, y) = (context.area.left, context.area.top);
        // SAFETY: the caller guarantees it.
        unsafe { target.write_unaligned(context.back(&bounds.offset(x, y))) };
    }
    if flags & DCB_RESET != 0 {
        context.bounds = Rect::default();
    }
    if bounds.is_empty() {
        DCB_RESET
    } else {
        DCB_RESET | DCB_ACCUMULATE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBoundsRect(context: u64, area: *const Rect, flags: u32) -> u32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE) as u32;
    };
    let empty = context.bounds.is_empty();
    let before = if context.counts_bounds {
        DCB_ENABLE
    } else {
        DCB_DISABLE
    } | if empty {
        DCB_RESET
    } else {
        DCB_RESET | DCB_ACCUMULATE
    };
    if flags & DCB_RESET != 0 {
        context.bounds = Rect::default();
    }
    if flags & DCB_ACCUMULATE != 0 && !area.is_null() {
        // SAFETY: the caller guarantees it.
        let area = context.place_area(unsafe { &*area });
        let area = area.offset(-context.area.left, -context.area.top);
        context.bounds = context.bounds.union(&area);
    }
    if flags & DCB_ENABLE != 0 {
        context.counts_bounds = true;
    }
    if flags & DCB_DISABLE != 0 {
        context.counts_bounds = false;
    }
    before
}

/// What is distributed among the spaces of a line.
#[unsafe(no_mangle)]
pub extern "system" fn SetTextJustification(context: u64, extra: i32, breaks: i32) -> Bool {
    crate::record::point(
        context,
        crate::record::SET_TEXT_JUSTIFICATION,
        extra,
        breaks,
    );
    match table().context(context) {
        Some(context) => {
            context.state.justified = (extra, breaks);
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

/// Which bitmap fonts are valid. There are none, so it is only stored.
#[unsafe(no_mangle)]
pub extern "system" fn SetMapperFlags(context: u64, flags: u32) -> u32 {
    crate::record::number(context, crate::record::SET_MAPPER_FLAGS, flags);
    match table().context(context) {
        Some(context) => core::mem::replace(&mut context.state.mapper, flags),
        None => {
            fail(INVALID_HANDLE);
            u32::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAspectRatioFilterEx(context: u64, target: *mut Point) -> Bool {
    if table().context(context).is_none() || target.is_null() {
        return fail(INVALID_HANDLE);
    }
    // SAFETY: the caller guarantees it.
    unsafe { target.write_unaligned(Point::default()) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBitmapDimensionEx(
    bitmap: u64,
    x: i32,
    y: i32,
    old: *mut Point,
) -> Bool {
    let mut table = table();
    let Some(Object::Bitmap(bitmap)) = table.get_mut(bitmap) else {
        return fail(INVALID_HANDLE);
    };
    let before = core::mem::replace(&mut bitmap.dimension, Point { x, y });
    if !old.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { old.write_unaligned(before) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBitmapDimensionEx(bitmap: u64, target: *mut Point) -> Bool {
    match table().bitmap(bitmap) {
        Some(bitmap) if !target.is_null() => {
            // SAFETY: the caller guarantees it.
            unsafe { target.write_unaligned(bitmap.dimension) };
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

/// A brush with the image of a DIB: the header, the colors and the pixels are contiguous.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBPatternBrushPt(info: *const InfoHeader, usage: u32) -> u64 {
    const FROM_PALETTE: u32 = 1;
    if info.is_null() || usage == FROM_PALETTE {
        return fail(INVALID_PARAMETER) as u64;
    }
    let bitmap = unsafe {
        let bits = info.cast::<u8>().add(crate::bitmap::bits_offset(info));
        crate::bitmap::bitmap_of(info, bits)
    };
    if bitmap == 0 {
        return fail(INVALID_PARAMETER) as u64;
    }
    let brush = CreatePatternBrush(bitmap);
    crate::objects::DeleteObject(bitmap);
    brush
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(block: u64) -> *const u8;
    fn GlobalUnlock(block: u64) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBPatternBrush(block: u64, usage: u32) -> u64 {
    // SAFETY: if it is not a block it gives null, and that is checked.
    unsafe {
        let info = GlobalLock(block);
        let brush = CreateDIBPatternBrushPt(info.cast(), usage);
        if !info.is_null() {
            GlobalUnlock(block);
        }
        brush
    }
}

/// `POLYTEXTW`.
#[repr(C)]
pub struct PolyText {
    x: i32,
    y: i32,
    count: u32,
    text: *const u16,
    flags: u32,
    area: Rect,
    spacing: *const i32,
}

impl PolyText {
    /// One with the text in bytes, which is in the same place.
    ///
    /// # Safety
    ///
    /// The text must have that length.
    pub unsafe fn narrow(&self) -> (&Self, &[u8]) {
        let bytes = match self.text.is_null() {
            true => &[][..],
            // SAFETY: the caller guarantees it.
            false => unsafe { core::slice::from_raw_parts(self.text.cast(), self.count as usize) },
        };
        (self, bytes)
    }

    /// The same one with another text, which must last as long as it is used.
    pub fn with(&self, text: &[u16], has_spacing: bool) -> Self {
        Self {
            count: text.len() as u32,
            text: text.as_ptr(),
            area: Rect { ..self.area },
            spacing: if has_spacing {
                self.spacing
            } else {
                core::ptr::null()
            },
            ..*self
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutW(context: u64, all: *const PolyText, count: i32) -> Bool {
    for index in 0..count.max(0) as usize {
        // SAFETY: the caller guarantees that there are `count`.
        let done = unsafe {
            let one = &*all.add(index);
            ExtTextOutW(
                context,
                one.x,
                one.y,
                one.flags,
                &one.area,
                one.text,
                one.count,
                one.spacing,
            )
        };
        if done == FALSE {
            return FALSE;
        }
    }
    TRUE
}

/// Fills from a point whatever has that color, or until reaching it.
#[unsafe(no_mangle)]
pub extern "system" fn ExtFloodFill(context: u64, x: i32, y: i32, color: u32, kind: u32) -> Bool {
    const SURFACE: u32 = 1;
    crate::record::flood(context, x, y, color, kind);
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let start = target.place(Point { x, y });
    let visible = crate::region::Region(target.visible());
    let (bounds, bitmap) = (visible.bounds(), target.bitmap);
    let wanted = crate::colors::pixel(color) & 0xFF_FFFF;
    let Some(surface) = table.bitmap(bitmap) else {
        return FALSE;
    };
    let inside = |x: i32, y: i32| {
        let is_same = surface.read(x, y) & 0xFF_FFFF == wanted;
        visible.contains(x, y) && is_same == (kind == SURFACE)
    };
    if !visible.contains(start.x, start.y) || !inside(start.x, start.y) {
        return FALSE;
    }
    // By rows: for each run, the one above and the one below are looked at.
    let width = bounds.width() as usize;
    let mut done = alloc::vec![false; width * bounds.height() as usize];
    let at = |x: i32, y: i32| (y - bounds.top) as usize * width + (x - bounds.left) as usize;
    let mut areas = alloc::vec::Vec::new();
    let mut pending = alloc::vec![(start.x, start.y)];
    while let Some((x, y)) = pending.pop() {
        if done[at(x, y)] {
            continue;
        }
        let mut left = x;
        while left > bounds.left && inside(left - 1, y) && !done[at(left - 1, y)] {
            left -= 1;
        }
        let mut right = x + 1;
        while right < bounds.right && inside(right, y) && !done[at(right, y)] {
            right += 1;
        }
        done[at(left, y)..at(left, y) + (right - left) as usize].fill(true);
        areas.push(Rect::new(left, y, right, y + 1));
        for y in [y - 1, y + 1] {
            if !(bounds.top..bounds.bottom).contains(&y) {
                continue;
            }
            let mut before = false;
            for x in left..right {
                let here = !done[at(x, y)] && inside(x, y);
                if here && !before {
                    pending.push((x, y));
                }
                before = here;
            }
        }
    }
    const PATCOPY: u8 = 0xF0;
    crate::draw::fill(&mut table, context, &areas, PATCOPY)
}

#[unsafe(no_mangle)]
pub extern "system" fn FloodFill(context: u64, x: i32, y: i32, color: u32) -> Bool {
    ExtFloodFill(context, x, y, color, 0)
}

/// Program data in a metafile. In any other context there is nowhere to put it.
#[unsafe(no_mangle)]
pub extern "system" fn GdiComment(context: u64, size: u32, data: *const u8) -> Bool {
    if data.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees the size.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    match crate::record::comment(context, data) {
        true => TRUE,
        false => fail(INVALID_HANDLE),
    }
}

/// That nobody draws on an occluded screen: that does not happen here.
#[unsafe(no_mangle)]
pub extern "system" fn D3DKMTCheckOcclusion(_: u64) -> u32 {
    0
}
