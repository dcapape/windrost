//! Rectangle functions.

use crate::native::{Point, Rect};
use crate::{Bool, FALSE, TRUE};

/// Without a place to write there is no result, as on Windows. Zoom asks to copy nothing.
unsafe fn put(target: *mut Rect, area: Rect) -> Bool {
    let Some(target) = (unsafe { target.as_mut() }) else {
        return FALSE;
    };
    *target = area;
    TRUE
}

/// Writes the result and says whether it is not empty.
unsafe fn store(target: *mut Rect, area: Rect) -> Bool {
    (unsafe { put(target, area) } != FALSE && !area.is_empty()) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRect(
    area: *mut Rect,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Bool {
    unsafe { put(area, Rect::new(left, top, right, bottom)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRectEmpty(area: *mut Rect) -> Bool {
    unsafe { put(area, Rect::default()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyRect(target: *mut Rect, source: *const Rect) -> Bool {
    match unsafe { source.as_ref() } {
        Some(source) => unsafe { put(target, *source) },
        None => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InflateRect(area: *mut Rect, x: i32, y: i32) -> Bool {
    let Some(area) = (unsafe { area.as_mut() }) else {
        return FALSE;
    };
    *area = Rect::new(area.left - x, area.top - y, area.right + x, area.bottom + y);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OffsetRect(area: *mut Rect, x: i32, y: i32) -> Bool {
    let Some(area) = (unsafe { area.as_mut() }) else {
        return FALSE;
    };
    *area = area.offset(x, y);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IntersectRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    match unsafe { (first.as_ref(), second.as_ref()) } {
        (Some(first), Some(second)) => unsafe { store(target, first.intersect(second)) },
        _ => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnionRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    let (Some(first), Some(second)) = (unsafe { (first.as_ref(), second.as_ref()) }) else {
        return FALSE;
    };
    let all = first.union(second);
    let all = if all.is_empty() { Rect::default() } else { all };
    unsafe { store(target, all) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubtractRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    let (Some(&first), Some(&hole)) = (unsafe { (first.as_ref(), second.as_ref()) }) else {
        return FALSE;
    };
    let mut area = first;
    let common = area.intersect(&hole);
    if !common.is_empty() {
        // Only if what remains is a rectangle.
        if common == area {
            area = Rect::default();
        } else if (common.top, common.bottom) == (area.top, area.bottom) {
            if common.left == area.left {
                area.left = common.right;
            } else if common.right == area.right {
                area.right = common.left;
            }
        } else if (common.left, common.right) == (area.left, area.right) {
            if common.top == area.top {
                area.top = common.bottom;
            } else if common.bottom == area.bottom {
                area.bottom = common.top;
            }
        }
    }
    unsafe { store(target, area) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsRectEmpty(area: *const Rect) -> Bool {
    unsafe { area.as_ref() }.is_none_or(Rect::is_empty) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualRect(first: *const Rect, second: *const Rect) -> Bool {
    match unsafe { (first.as_ref(), second.as_ref()) } {
        (Some(first), Some(second)) => (first == second) as Bool,
        _ => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PtInRect(area: *const Rect, point: Point) -> Bool {
    match unsafe { area.as_ref() } {
        Some(area) => area.contains(point.x, point.y) as Bool,
        None => FALSE,
    }
}
