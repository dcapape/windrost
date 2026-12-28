//! Drawing for old programs: disabled texts and images, and texts in columns.

use crate::graphics::{self, GetSysColor, draw_text, measure};
use crate::icon::{DrawIconEx, size_of_bitmap};
use crate::native::*;
use crate::text::{units, wide};
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleBitmap(context: u64, width: i32, height: i32) -> u64;
    fn GetCurrentObject(context: u64, kind: u32) -> u64;
    fn GetObjectW(object: u64, size: i32, target: *mut u8) -> i32;
    fn SetViewportOrgEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
}

/// Where to draw an image, and in which color if it does not use its own.
fn stamp(context: u64, area: &Rect, color: Option<u32>, draw: impl Fn(u64)) {
    let (width, height) = (area.width(), area.height());
    if width <= 0 || height <= 0 {
        return;
    }
    // SAFETY: the objects are our own and are removed when finished.
    unsafe {
        let Some(color) = color else {
            let mut old = Point::default();
            SaveDC(context);
            SetViewportOrgEx(context, 0, 0, &mut old);
            SetViewportOrgEx(context, old.x + area.left, old.y + area.top, &mut old);
            draw(context);
            RestoreDC(context, -1);
            return;
        };
        let memory = CreateCompatibleDC(context);
        let bitmap = CreateCompatibleBitmap(context, width, height);
        let old = SelectObject(memory, bitmap);
        SelectObject(memory, GetCurrentObject(context, 6));
        PatBlt(memory, 0, 0, width, height, 0xFF_0062); // WHITENESS
        draw(memory);
        // The dark part is the drawing, and the light part, the background.
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            let [red, green, blue, _] = GetPixel(memory, x, y).to_le_bytes();
            let light = (red as u32 * 30 + green as u32 * 59 + blue as u32 * 11) / 100;
            if light < 0xC0 {
                SetPixelV(context, area.left + x, area.top + y, color);
            }
        }
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }
}

type StateProcedure = unsafe extern "system" fn(u64, u64, u64, i32, i32) -> Bool;

/// The color of a solid brush.
fn color_of(brush: u64) -> u32 {
    let mut data = [0u32; 4];
    // SAFETY: the sixteen bytes of a `LOGBRUSH` fit.
    unsafe { GetObjectW(brush, 16, data.as_mut_ptr().cast()) };
    data[1]
}

unsafe fn draw_state(
    context: u64,
    brush: u64,
    procedure: Option<StateProcedure>,
    (data, extra): (u64, u64),
    [x, y, width, height]: [i32; 4],
    flags: u32,
    text: &[u16],
) -> Bool {
    const DISABLED: u32 = 0x20;
    const MONO: u32 = 0x80;
    const HIDE_PREFIX: u32 = 0x200;
    const NO_PREFIX: u32 = 0x800;
    const ONE_LINE: u32 = 0x20;
    const HIDDEN_PREFIX: u32 = 0x10_0000;
    let color = match flags & (DISABLED | MONO) {
        0 => None,
        state if state & DISABLED != 0 => Some(GetSysColor(graphics::GRAY_TEXT)),
        _ if brush != 0 => Some(color_of(brush)),
        _ => Some(0),
    };
    let sized = |natural: Point| {
        let width = if width == 0 { natural.x } else { width };
        let height = if height == 0 { natural.y } else { height };
        Rect::sized(x, y, width, height)
    };
    match flags & 0xF {
        kind @ (1 | 2) => {
            let mut options = ONE_LINE;
            options |= if kind == 1 { NO_PREFIX } else { 0 };
            options |= if flags & HIDE_PREFIX != 0 {
                HIDDEN_PREFIX
            } else {
                0
            };
            let area = sized(measure(context, text));
            // SAFETY: it only changes the color and restores it.
            unsafe {
                let old = color.map(|color| SetTextColor(context, color));
                let mode = SetBkMode(context, 1);
                draw_text(context, text, &area, options);
                SetBkMode(context, mode);
                if let Some(old) = old {
                    SetTextColor(context, old);
                }
            }
        }
        3 => {
            let area = sized(Point { x: 32, y: 32 });
            let (width, height) = (area.width(), area.height());
            stamp(context, &area, color, |target| {
                const NORMAL: u32 = 3;
                unsafe { DrawIconEx(target, 0, 0, data, width, height, 0, 0, NORMAL) };
            });
        }
        4 => {
            let Some((natural_width, natural_height)) = size_of_bitmap(data) else {
                return FALSE;
            };
            let area = sized(Point {
                x: natural_width,
                y: natural_height,
            });
            let (width, height) = (area.width(), area.height());
            // SAFETY: the context is our own.
            stamp(context, &area, color, |target| unsafe {
                let source = CreateCompatibleDC(target);
                let old = SelectObject(source, data);
                BitBlt(target, 0, 0, width, height, source, 0, 0, SRCCOPY);
                SelectObject(source, old);
                DeleteDC(source);
            });
        }
        _ => {
            let Some(procedure) = procedure else {
                return FALSE;
            };
            let area = Rect::sized(x, y, width, height);
            stamp(context, &area, color, |target| {
                // SAFETY: it is the program's function for drawing it.
                unsafe { procedure(target, data, extra, width, height) };
            });
        }
    }
    TRUE
}

fn is_text(flags: u32) -> bool {
    matches!(flags & 0xF, 1 | 2)
}

/// A text with its length, or up to the null if not given.
unsafe fn text_of<'a>(data: u64, count: u64) -> &'a [u16] {
    // SAFETY: the caller guarantees it.
    unsafe {
        match count as i32 {
            ..=0 => units(data as *const u16),
            count => core::slice::from_raw_parts(data as *const u16, count as usize),
        }
    }
}

unsafe fn narrow_text(data: *const u8, count: i32) -> Vec<u16> {
    // SAFETY: the caller guarantees it.
    unsafe {
        if count <= 0 {
            let mut text = wide(data);
            text.pop();
            return text;
        }
        let bytes = core::slice::from_raw_parts(data, count as usize);
        let text = alloc::string::String::from_utf8_lossy(bytes);
        text.encode_utf16().collect()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawStateW(
    context: u64,
    brush: u64,
    procedure: Option<StateProcedure>,
    data: u64,
    extra: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> Bool {
    unsafe {
        let text = match is_text(flags) {
            true => text_of(data, extra),
            false => &[],
        };
        let place = [x, y, width, height];
        draw_state(context, brush, procedure, (data, extra), place, flags, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawStateA(
    context: u64,
    brush: u64,
    procedure: Option<StateProcedure>,
    data: u64,
    extra: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> Bool {
    unsafe {
        let text = match is_text(flags) {
            true => narrow_text(data as *const u8, extra as i32),
            false => Vec::new(),
        };
        let place = [x, y, width, height];
        draw_state(
            context,
            brush,
            procedure,
            (data, extra),
            place,
            flags,
            &text,
        )
    }
}

type GrayProcedure = unsafe extern "system" fn(u64, u64, i32) -> Bool;

unsafe fn gray(
    context: u64,
    brush: u64,
    procedure: Option<GrayProcedure>,
    data: u64,
    count: i32,
    [x, y, width, height]: [i32; 4],
    text: &[u16],
) -> Bool {
    let natural = measure(context, text);
    let width = if width == 0 { natural.x } else { width };
    let height = if height == 0 { natural.y } else { height };
    let color = match brush {
        0 => GetSysColor(graphics::GRAY_TEXT),
        _ => color_of(brush),
    };
    let area = Rect::sized(x, y, width, height);
    stamp(context, &area, Some(color), |target| {
        let count = if count == 0 { text.len() as i32 } else { count };
        // SAFETY: it is the program's function, with what it expects.
        unsafe {
            match procedure {
                Some(procedure) => procedure(target, data, count),
                None => TextOutW(target, 0, 0, text.as_ptr(), text.len() as i32),
            }
        };
    });
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GrayStringW(
    context: u64,
    brush: u64,
    procedure: Option<GrayProcedure>,
    data: u64,
    count: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Bool {
    unsafe {
        // With its own function the data is its business, and the size must be given.
        let text = match procedure {
            None => text_of(data, count as u64),
            Some(_) => &[],
        };
        let place = [x, y, width, height];
        gray(context, brush, procedure, data, count, place, text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GrayStringA(
    context: u64,
    brush: u64,
    procedure: Option<GrayProcedure>,
    data: u64,
    count: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Bool {
    unsafe {
        let text = match procedure {
            None => narrow_text(data as *const u8, count),
            Some(_) => Vec::new(),
        };
        let place = [x, y, width, height];
        gray(context, brush, procedure, data, count, place, &text)
    }
}

/// Lays out a text in columns and draws it if told where. Returns the space it takes up.
unsafe fn tabbed(context: u64, text: &[u16], tabs: &[i32], origin: i32, at: Option<Point>) -> u32 {
    let start = at.map_or(0, |at| at.x);
    // Without columns, one every eight characters.
    let usual = 8 * measure(context, &[b'x' as u16]).x.max(1);
    let stop = |x: i32| {
        let from = x - origin;
        let every = |step: i32| origin + (from / step.max(1) + 1) * step.max(1);
        match tabs {
            [] => every(usual),
            [step] => every(*step),
            _ => tabs
                .iter()
                .find(|&&tab| tab.abs() > from)
                .map_or_else(|| every(usual), |tab| origin + tab.abs()),
        }
    };
    let mut x = start;
    let mut height = measure(context, &[b'X' as u16]).y;
    for (index, part) in text.split(|&unit| unit == b'\t' as u16).enumerate() {
        if index > 0 {
            x = stop(x);
        }
        let size = measure(context, part);
        if let Some(at) = at {
            // SAFETY: the text has the given length.
            unsafe { TextOutW(context, x, at.y, part.as_ptr(), part.len() as i32) };
        }
        x += size.x;
        height = height.max(size.y);
    }
    (height as u32) << 16 | (x - start) as u32 & 0xFFFF
}

unsafe fn stops<'a>(count: i32, tabs: *const i32) -> &'a [i32] {
    match tabs.is_null() || count <= 0 {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { core::slice::from_raw_parts(tabs, count as usize) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TabbedTextOutW(
    context: u64,
    x: i32,
    y: i32,
    text: *const u16,
    count: i32,
    tab_count: i32,
    tabs: *const i32,
    origin: i32,
) -> u32 {
    unsafe {
        let text = text_of(text as u64, count as u64);
        let at = Some(Point { x, y });
        tabbed(context, text, stops(tab_count, tabs), origin, at)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TabbedTextOutA(
    context: u64,
    x: i32,
    y: i32,
    text: *const u8,
    count: i32,
    tab_count: i32,
    tabs: *const i32,
    origin: i32,
) -> u32 {
    unsafe {
        let text = narrow_text(text, count);
        let at = Some(Point { x, y });
        tabbed(context, &text, stops(tab_count, tabs), origin, at)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTabbedTextExtentW(
    context: u64,
    text: *const u16,
    count: i32,
    tab_count: i32,
    tabs: *const i32,
) -> u32 {
    unsafe {
        let text = text_of(text as u64, count as u64);
        tabbed(context, text, stops(tab_count, tabs), 0, None)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTabbedTextExtentA(
    context: u64,
    text: *const u8,
    count: i32,
    tab_count: i32,
    tabs: *const i32,
) -> u32 {
    unsafe {
        let text = narrow_text(text, count);
        tabbed(context, &text, stops(tab_count, tabs), 0, None)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextExA(
    context: u64,
    text: *const u8,
    count: i32,
    area: *mut Rect,
    options: u32,
    _: u64,
) -> i32 {
    unsafe { graphics::DrawTextA(context, text, count, area, options) }
}

/// Scrolls what is drawn in a context, regardless of its window.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollDC(
    context: u64,
    dx: i32,
    dy: i32,
    area: *const Rect,
    clip: *const Rect,
    region: u64,
    exposed: *mut Rect,
) -> Bool {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn SetRectRgn(region: u64, left: i32, top: i32, right: i32, bottom: i32) -> Bool;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut whole = Rect::default();
        GetClipBox(context, &mut whole);
        let limit = clip.as_ref().map_or(whole, |clip| clip.intersect(&whole));
        let from = area.as_ref().map_or(limit, |area| area.intersect(&whole));
        let to = from.offset(dx, dy).intersect(&limit);
        if !to.is_empty() {
            let (x, y) = (to.left - dx, to.top - dy);
            let (width, height) = (to.width(), to.height());
            BitBlt(
                context, to.left, to.top, width, height, context, x, y, SRCCOPY,
            );
        }
        // What has moved and has not been covered is left exposed.
        let from = from.intersect(&limit);
        let mut left = from;
        if dx == 0 || dy == 0 {
            let covered = to.intersect(&from);
            if !covered.is_empty() {
                match (dx, dy) {
                    (0, 0) => left = Rect::default(),
                    (1.., _) => left.right = covered.left,
                    (..0, _) => left.left = covered.right,
                    (_, 1..) => left.bottom = covered.top,
                    _ => left.top = covered.bottom,
                }
            }
        }
        if let Some(exposed) = exposed.as_mut() {
            *exposed = left;
        }
        if region != 0 {
            SetRectRgn(region, left.left, left.top, left.right, left.bottom);
        }
    }
    TRUE
}

/// Without animation, as with the effects turned off.
#[unsafe(no_mangle)]
pub extern "system" fn DrawAnimatedRects(_: u64, _: i32, _: *const Rect, _: *const Rect) -> Bool {
    TRUE
}

/// Appears or disappears at once, as with the effects turned off.
#[unsafe(no_mangle)]
pub extern "system" fn AnimateWindow(window: u64, _ms: u32, flags: u32) -> Bool {
    const HIDE: u32 = 0x1_0000;
    const ACTIVATE: u32 = 0x2_0000;
    if info(window).is_none() {
        return FALSE;
    }
    let command = match flags {
        flags if flags & HIDE != 0 => 0,
        flags if flags & ACTIVATE != 0 => 5,
        _ => 8,
    };
    crate::window::ShowWindow(window, command);
    TRUE
}

/// The desktop background, which is a single color.
#[unsafe(no_mangle)]
pub extern "system" fn PaintDesktop(context: u64) -> Bool {
    let mut area = Rect::default();
    // SAFETY: the rectangle is our own.
    unsafe { GetClipBox(context, &mut area) };
    graphics::fill(context, &area, GetSysColor(1));
    TRUE
}
