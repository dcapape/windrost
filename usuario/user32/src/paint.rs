//! Device contexts of the windows and repainting.

use crate::class::style as class_style;
use crate::message::send;
use crate::native::*;
use crate::window::{DESKTOP, Window, screen, with};
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateBitmap(width: i32, height: i32, planes: u32, depth: u32, bits: *const u8) -> u64;
    fn GetRgnBox(region: u64, area: *mut Rect) -> i32;
    fn SetRectRgn(region: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
}

/// Part of the bitmap in which a context draws.
fn area_of(window: &Window, whole: bool) -> Rect {
    match whole {
        true => Rect::new(0, 0, window.size.0, window.size.1),
        false => window.client,
    }
}

/// Requests where to draw a window with another size, or gives what it has if it is the same.
/// `None` if it does not fit in memory. It is for `resize` or `give_up`.
pub fn prepare(window: u64, size: (i32, i32)) -> Option<u64> {
    let (old, old_size) = with(window, |window| (window.bitmap, window.size)).unwrap_or_default();
    match size {
        _ if size == old_size => Some(old),
        (0, _) | (_, 0) => Some(0),
        (width, height) => {
            let new = unsafe { CreateBitmap(width, height, 1, 32, core::ptr::null()) };
            Some(new).filter(|&new| new != 0)
        }
    }
}

/// Frees what `prepare` gave, if the size is not going to change.
pub fn give_up(window: u64, new: u64) {
    if new != 0 && with(window, |window| window.bitmap) != Some(new) {
        unsafe { DeleteObject(new) };
    }
}

/// Draws the window from now on in what `prepare` gave, keeping what is drawn.
pub fn resize(window: u64, new: u64, size: (i32, i32), client: &Rect) {
    let Some((old, old_size)) = with(window, |window| (window.bitmap, window.size)) else {
        give_up(window, new);
        return;
    };
    if new != old && old != 0 && new != 0 {
        let (width, height) = (size.0.min(old_size.0), size.1.min(old_size.1));
        unsafe {
            let area = Rect::new(0, 0, width, height);
            let none = core::ptr::null();
            let target = CreateCompatibleDC(0);
            SelectObject(target, new);
            let source = MiosCreateWindowDC(0, old, &area, none, FALSE);
            BitBlt(target, 0, 0, width, height, source, 0, 0, SRCCOPY);
            DeleteDC(source);
            DeleteDC(target);
        }
    }
    with(window, |window| {
        window.bitmap = new;
        window.size = size;
        window.client = *client;
        let own = Some((window.own_context, false)).filter(|own| own.0 != 0);
        for &(context, whole) in window.contexts.iter().chain(&own) {
            let area = area_of(window, whole);
            unsafe { MiosUpdateWindowDC(context, new, &area) };
        }
    });
    if new != old && old != 0 {
        unsafe { DeleteObject(old) };
    }
}

/// Frees what a destroyed window used.
pub fn discard(window: &Window) {
    let own = Some((window.own_context, false)).filter(|own| own.0 != 0);
    for &(context, _) in window.contexts.iter().chain(&own) {
        unsafe { DeleteDC(context) };
    }
    if window.bitmap != 0 {
        unsafe { DeleteObject(window.bitmap) };
    }
}

fn context(window: u64, whole: bool, limit: Option<&Rect>) -> u64 {
    if matches!(window, 0 | DESKTOP) {
        let screen = screen();
        return unsafe { MiosCreateScreenDC(screen.right, screen.bottom) };
    }
    with(window, |found| {
        let own = !whole && found.class.style & class_style::OWN_CONTEXT != 0;
        if own && found.own_context != 0 {
            return found.own_context;
        }
        let limit = match limit {
            Some(limit) if !own => &raw const *limit,
            _ => core::ptr::null(),
        };
        let area = area_of(found, whole);
        let context = unsafe { MiosCreateWindowDC(window, found.bitmap, &area, limit, TRUE) };
        match own {
            true => found.own_context = context,
            false => found.contexts.push((context, whole)),
        }
        context
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDC(window: u64) -> u64 {
    context(window, false, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowDC(window: u64) -> u64 {
    context(window, true, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDCEx(window: u64, _: u64, flags: u32) -> u64 {
    const WINDOW: u32 = 1;
    context(window, flags & WINDOW != 0, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseDC(_: u64, context: u64) -> i32 {
    let window = unsafe { MiosWindowOf(context) };
    if window != 0 {
        let is_own = with(window, |window| {
            window.contexts.retain(|&(other, _)| other != context);
            window.own_context == context
        });
        if is_own == Some(true) {
            unsafe { MiosPresent(context) };
            return 1;
        }
    }
    unsafe { DeleteDC(context) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromDC(context: u64) -> u64 {
    unsafe { MiosWindowOf(context) }
}

/// `PAINTSTRUCT`.
#[repr(C)]
pub struct Paint {
    context: u64,
    erase: Bool,
    area: Rect,
    reserved: [u32; 10],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginPaint(window: u64, paint: *mut Paint) -> u64 {
    let Some(info) = info(window) else {
        return 0;
    };
    let update = info.update;
    crate::system::cover_caret(window, true);
    let _ = request(operation::VALIDATE, window, [0; 4]);
    let context = context(window, false, Some(&update));
    let mut erase = info.erase != 0;
    if erase && !update.is_empty() {
        erase = send(window, wm::ERASE_BACKGROUND, context, 0) == 0;
    }
    unsafe {
        *paint = Paint {
            context,
            erase: erase as Bool,
            area: update,
            reserved: [0; 10],
        }
    };
    context
}

/// Erases now the background of what is still to be drawn, without waiting for `WM_PAINT`.
pub fn erase(window: u64) {
    let Some(info) = info(window) else {
        return;
    };
    let update = info.update;
    if info.erase == 0 || update.is_empty() {
        return;
    }
    let context = context(window, false, Some(&update));
    let erased = send(window, wm::ERASE_BACKGROUND, context, 0) != 0;
    ReleaseDC(window, context);
    // It is still to be drawn, but no longer to be erased.
    if erased && request(operation::VALIDATE, window, [0; 4]).is_ok() {
        invalidate(window, Some(&update), false);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EndPaint(window: u64, paint: *const Paint) -> Bool {
    ReleaseDC(window, unsafe { (*paint).context });
    crate::system::cover_caret(window, false);
    TRUE
}

/// What a window that draws nothing does with `WM_PAINT`.
pub fn default(window: u64) {
    let mut paint = core::mem::MaybeUninit::uninit();
    unsafe {
        BeginPaint(window, paint.as_mut_ptr());
        EndPaint(window, paint.as_ptr());
    }
}

pub fn invalidate(window: u64, area: Option<&Rect>, erase: bool) -> bool {
    let area = area.map_or(0, |area| &raw const *area as u64);
    request(operation::INVALIDATE, window, [area, erase as u64, 0, 0]).is_ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InvalidateRect(window: u64, area: *const Rect, erase: Bool) -> Bool {
    if window == 0 {
        // All those of the program.
        for window in children(0) {
            if with(window, |_| ()).is_some() {
                invalidate(window, None, true);
            }
        }
        return TRUE;
    }
    invalidate(window, unsafe { area.as_ref() }, erase != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ValidateRect(window: u64, area: *const Rect) -> Bool {
    request(operation::VALIDATE, window, [area as u64, 0, 0, 0]).is_ok() as Bool
}

/// The smallest rectangle that contains a region, or nothing if none is given.
fn bounds(region: u64) -> Option<Rect> {
    let mut area = Rect::default();
    (region != 0).then(|| {
        unsafe { GetRgnBox(region, &mut area) };
        area
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn InvalidateRgn(window: u64, region: u64, erase: Bool) -> Bool {
    invalidate(window, bounds(region).as_ref(), erase != 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ValidateRgn(window: u64, region: u64) -> Bool {
    let area = bounds(region);
    let area = area
        .as_ref()
        .map_or(core::ptr::null(), |area| &raw const *area);
    unsafe { ValidateRect(window, area) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUpdateRect(window: u64, area: *mut Rect, erase: Bool) -> Bool {
    let Some(info) = info(window) else {
        return FALSE;
    };
    if !area.is_null() {
        unsafe { *area = info.update };
    }
    if erase != 0 {
        self::erase(window);
    }
    !info.update.is_empty() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUpdateRgn(window: u64, region: u64, erase: Bool) -> i32 {
    const NULL_REGION: i32 = 1;
    const SIMPLE_REGION: i32 = 2;
    let mut area = Rect::default();
    let any = unsafe { GetUpdateRect(window, &mut area, erase) };
    unsafe { SetRectRgn(region, area.left, area.top, area.right, area.bottom) };
    if any != 0 { SIMPLE_REGION } else { NULL_REGION }
}

#[unsafe(no_mangle)]
pub extern "system" fn UpdateWindow(window: u64) -> Bool {
    let Some(info) = info(window) else {
        return FALSE;
    };
    if info.visible != 0 && !info.update.is_empty() {
        send(window, wm::PAINT, 0, 0);
    }
    for child in children(window) {
        UpdateWindow(child);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RedrawWindow(
    window: u64,
    area: *const Rect,
    region: u64,
    flags: u32,
) -> Bool {
    const INVALIDATE: u32 = 1;
    /// A `WM_PAINT` even if nothing remains to be drawn.
    const INTERNAL_PAINT: u32 = 2;
    const ERASE: u32 = 4;
    const VALIDATE: u32 = 8;
    const ALL_CHILDREN: u32 = 0x80;
    const UPDATE_NOW: u32 = 0x100;
    const FRAME: u32 = 0x400;
    let area = unsafe { area.as_ref() }.copied().or(bounds(region));
    if flags & INVALIDATE != 0 {
        if !invalidate(window, area.as_ref(), flags & ERASE != 0) {
            return FALSE;
        }
        if flags & ALL_CHILDREN != 0 {
            for child in children(window) {
                let none = core::ptr::null();
                unsafe { RedrawWindow(child, none, 0, flags & !UPDATE_NOW) };
            }
        }
    } else if flags & VALIDATE != 0 {
        let area = area
            .as_ref()
            .map_or(core::ptr::null(), |area| &raw const *area);
        unsafe { ValidateRect(window, area) };
    }
    if flags & FRAME != 0 {
        crate::frame::refresh(window);
    }
    match flags & (INTERNAL_PAINT | UPDATE_NOW) {
        INTERNAL_PAINT => return request(operation::REPAINT, window, [0; 4]).is_ok() as Bool,
        UPDATE_NOW => drop(UpdateWindow(window)),
        0 => {}
        // Both things: now, whether it still has something to draw or not.
        _ => {
            if info(window).is_some_and(|info| info.visible != 0) {
                send(window, wm::PAINT, 0, 0);
            }
        }
    }
    TRUE
}

/// Scrolls what is drawn and records what is uncovered.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollWindowEx(
    window: u64,
    dx: i32,
    dy: i32,
    area: *const Rect,
    clip: *const Rect,
    region: u64,
    exposed: *mut Rect,
    flags: u32,
) -> i32 {
    const SCROLL_CHILDREN: u32 = 1;
    const INVALIDATE: u32 = 2;
    const ERASE: u32 = 4;
    const SIMPLE_REGION: i32 = 2;
    let Some(info) = info(window) else {
        return 0;
    };
    let client = Rect::new(0, 0, info.client.width(), info.client.height());
    let whole = unsafe { area.as_ref() }.map_or(client, |area| area.intersect(&client));
    let limit = unsafe { clip.as_ref() }.map_or(client, |clip| clip.intersect(&client));
    let target = whole.offset(dx, dy).intersect(&limit);
    if !target.is_empty() {
        crate::system::cover_caret(window, true);
        let context = GetDC(window);
        let (width, height) = (target.width(), target.height());
        let (x, y) = (target.left - dx, target.top - dy);
        unsafe {
            BitBlt(
                context,
                target.left,
                target.top,
                width,
                height,
                context,
                x,
                y,
                SRCCOPY,
            )
        };
        ReleaseDC(window, context);
        crate::system::cover_caret(window, false);
    }
    if flags & SCROLL_CHILDREN != 0 {
        let inside: Vec<u64> = children(window);
        for child in inside {
            if let Some(info) = self::info(child) {
                let at = crate::window::relative_frame(&info).offset(dx, dy);
                crate::window::SetWindowPos(child, 0, at.left, at.top, 0, 0, 0x15);
            }
        }
    }
    let area = whole.intersect(&limit);
    // At most two bands remain; everything is joined in one rectangle.
    let mut left = Rect::default();
    if dx != 0 {
        let band = match dx > 0 {
            true => Rect::new(area.left, area.top, area.left + dx, area.bottom),
            false => Rect::new(area.right + dx, area.top, area.right, area.bottom),
        };
        left = left.union(&band.intersect(&area));
    }
    if dy != 0 {
        let band = match dy > 0 {
            true => Rect::new(area.left, area.top, area.right, area.top + dy),
            false => Rect::new(area.left, area.bottom + dy, area.right, area.bottom),
        };
        left = left.union(&band.intersect(&area));
    }
    if flags & INVALIDATE != 0 {
        // What was still to be drawn has also moved.
        let pending = info.update.offset(dx, dy).intersect(&area);
        for area in [left, pending] {
            if !area.is_empty() {
                invalidate(window, Some(&area), flags & ERASE != 0);
            }
        }
    }
    if let Some(exposed) = unsafe { exposed.as_mut() } {
        *exposed = left;
    }
    if region != 0 {
        unsafe { SetRectRgn(region, left.left, left.top, left.right, left.bottom) };
    }
    SIMPLE_REGION
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollWindow(
    window: u64,
    dx: i32,
    dy: i32,
    area: *const Rect,
    clip: *const Rect,
) -> Bool {
    const ALL: u32 = 7;
    let none = core::ptr::null_mut();
    unsafe { ScrollWindowEx(window, dx, dy, area, clip, 0, none, ALL) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LockWindowUpdate(_: u64) -> Bool {
    TRUE
}

/// Draws another window of the program in a context.
#[unsafe(no_mangle)]
pub extern "system" fn PrintWindow(window: u64, target: u64, flags: u32) -> Bool {
    const ONLY_CLIENT: u32 = 1;
    let whole = flags & ONLY_CLIENT == 0;
    let Some(area) = with(window, |window| area_of(window, whole)) else {
        return FALSE;
    };
    let source = context(window, whole, None);
    let (width, height) = (area.width(), area.height());
    unsafe { BitBlt(target, 0, 0, width, height, source, 0, 0, SRCCOPY) };
    ReleaseDC(window, source);
    TRUE
}
