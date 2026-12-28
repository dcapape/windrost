//! Rectangle functions.

use crate::native::{Point, Rect};
use crate::{Bool, FALSE, TRUE};

/// Writes the result and says whether it is not empty.
unsafe fn store(target: *mut Rect, area: Rect) -> Bool {
    unsafe { *target = area };
    !area.is_empty() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRect(
    area: *mut Rect,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Bool {
    unsafe { *area = Rect::new(left, top, right, bottom) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetRectEmpty(area: *mut Rect) -> Bool {
    unsafe { *area = Rect::default() };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyRect(target: *mut Rect, source: *const Rect) -> Bool {
    unsafe { *target = *source };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InflateRect(area: *mut Rect, x: i32, y: i32) -> Bool {
    let area = unsafe { &mut *area };
    *area = Rect::new(area.left - x, area.top - y, area.right + x, area.bottom + y);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OffsetRect(area: *mut Rect, x: i32, y: i32) -> Bool {
    let area = unsafe { &mut *area };
    *area = area.offset(x, y);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IntersectRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    unsafe { store(target, (*first).intersect(&*second)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnionRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    let all = unsafe { (*first).union(&*second) };
    let all = if all.is_empty() { Rect::default() } else { all };
    unsafe { store(target, all) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SubtractRect(
    target: *mut Rect,
    first: *const Rect,
    second: *const Rect,
) -> Bool {
    let (mut area, hole) = unsafe { (*first, *second) };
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
    let same = unsafe { *first == *second };
    same as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PtInRect(area: *const Rect, point: Point) -> Bool {
    match unsafe { area.as_ref() } {
        Some(area) => area.contains(point.x, point.y) as Bool,
        None => FALSE,
    }
}
