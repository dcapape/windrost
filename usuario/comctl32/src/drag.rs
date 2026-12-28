//! The image that accompanies the mouse when dragging. It is a small, transparent window that is
//! always in front.

use crate::base::{create, to_screen};
use crate::images::{self, ImageList_AddIcon, ImageList_Create, ImageList_GetIcon};
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use comun::user::Lock;

struct Drag {
    /// List with the image alone, the one given to whoever requests it.
    list: u64,
    /// From the corner of the image to the mouse.
    offset: Point,
    pixels: Vec<u32>,
    size: Point,
    window: u64,
    /// Window in whose coordinates the positions arrive.
    owner: u64,
    at: Point,
}

static DRAG: Lock<Option<Drag>> = Lock::new(None);

fn with<T>(action: impl FnOnce(&mut Drag) -> T) -> Option<T> {
    DRAG.lock().as_mut().map(action)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_BeginDrag(list: u64, at: i32, dx: i32, dy: i32) -> Bool {
    let Some((pixels, width, height)) = images::pixels(list, at) else {
        return FALSE;
    };
    if DRAG.lock().is_some() {
        return FALSE;
    }
    let single = ImageList_Create(width, height, 0x21, 1, 1);
    let icon = ImageList_GetIcon(list, at, 0);
    ImageList_AddIcon(single, icon);
    // SAFETY: the icon is from here.
    unsafe { DestroyIcon(icon) };
    *DRAG.lock() = Some(Drag {
        list: single,
        offset: Point { x: dx, y: dy },
        pixels,
        size: Point {
            x: width,
            y: height,
        },
        window: 0,
        owner: 0,
        at: Point::default(),
    });
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_EndDrag() {
    let drag = DRAG.lock().take();
    if let Some(drag) = drag {
        images::ImageList_Destroy(drag.list);
        if drag.window != 0 {
            // SAFETY: the window is from here.
            unsafe { DestroyWindow(drag.window) };
        }
    }
}

/// Sets the pixels, semi-transparent.
fn fill(window: u64, pixels: &[u32], size: Point) {
    const BY_ALPHA: u32 = 2;
    const OPACITY: u8 = 180;
    // SAFETY: the pixels measure what is stated, and what is created is deleted here.
    unsafe {
        let bitmap = CreateBitmap(size.x, size.y, 1, 32, pixels.as_ptr().cast());
        let source = CreateCompatibleDC(0);
        let old = SelectObject(source, bitmap);
        UpdateLayeredWindow(
            window,
            0,
            core::ptr::null(),
            &size,
            source,
            &Point::default(),
            0,
            &[0, 0, OPACITY, 1],
            BY_ALPHA,
        );
        SelectObject(source, old);
        DeleteDC(source);
        DeleteObject(bitmap);
    }
}

/// The positions count from the corner of the whole window, not from its interior.
fn on_screen(owner: u64, x: i32, y: i32) -> Point {
    if owner == 0 {
        return Point { x, y };
    }
    let mut area = Rect::default();
    // SAFETY: the pointer is valid.
    unsafe { GetWindowRect(owner, &mut area) };
    if area.is_empty() {
        return to_screen(owner, x, y);
    }
    Point {
        x: area.left + x,
        y: area.top + y,
    }
}

fn follow() {
    const KEEP: u32 = swp::NO_SIZE | swp::NO_ACTIVATE;
    const TOPMOST: u64 = u64::MAX;
    let Some((window, at)) = with(|drag| {
        let at = on_screen(drag.owner, drag.at.x, drag.at.y);
        let corner = (at.x - drag.offset.x, at.y - drag.offset.y);
        (drag.window, corner)
    }) else {
        return;
    };
    if window != 0 {
        // SAFETY: no lleva punteros.
        unsafe { SetWindowPos(window, TOPMOST, at.0, at.1, 0, 0, KEEP) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_DragEnter(owner: u64, x: i32, y: i32) -> Bool {
    const LAYERED: u32 = 0x8_0000;
    const EX_STYLE: u32 =
        LAYERED | ws::EX_TRANSPARENT | ws::EX_TOPMOST | ws::EX_TOOL | ws::EX_NO_ACTIVATE;
    let found = with(|drag| {
        (drag.owner, drag.at) = (owner, Point { x, y });
        (drag.window, drag.pixels.clone(), drag.size)
    });
    let Some((window, pixels, size)) = found else {
        return FALSE;
    };
    if window == 0 {
        let area = Rect::sized(-size.x, -size.y, size.x, size.y);
        let window = create("Static", &[], (EX_STYLE, ws::POPUP), area, 0, 0);
        fill(window, &pixels, size);
        with(|drag| drag.window = window);
    }
    follow();
    ImageList_DragShowNolock(TRUE)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_DragLeave(_: u64) -> Bool {
    ImageList_DragShowNolock(FALSE)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_DragMove(x: i32, y: i32) -> Bool {
    if with(|drag| drag.at = Point { x, y }).is_none() {
        return FALSE;
    }
    follow();
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_DragShowNolock(show: Bool) -> Bool {
    const HIDE: i32 = 0;
    const SHOW_NO_ACTIVATE: i32 = 8;
    let how = if show != 0 { SHOW_NO_ACTIVATE } else { HIDE };
    match with(|drag| drag.window) {
        Some(window) if window != 0 => {
            // SAFETY: no lleva punteros.
            unsafe { ShowWindow(window, how) };
            TRUE
        }
        _ => FALSE,
    }
}

/// Joins the image with that of a cursor. The cursor is already shown on its own.
#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetDragCursorImage(_: u64, _: i32, _: i32, _: i32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_GetDragImage(at: *mut Point, offset: *mut Point) -> u64 {
    with(|drag| unsafe {
        if !at.is_null() {
            *at = drag.at;
        }
        if !offset.is_null() {
            *offset = drag.offset;
        }
        drag.list
    })
    .unwrap_or(0)
}
