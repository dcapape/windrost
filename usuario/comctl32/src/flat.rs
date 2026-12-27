//! Las barras de desplazamiento planas. En la versión 6 ya lo son todas: estas funciones
//! manejan las corrientes, y lo que tenían de más no se puede poner.

use crate::native::{GetScrollInfo, ScrollInfo, SetScrollInfo};
use crate::{Bool, FALSE};

#[link(name = "user32")]
unsafe extern "system" {
    fn EnableScrollBar(window: u64, bar: u32, arrows: u32) -> Bool;
    fn GetScrollPos(window: u64, bar: i32) -> i32;
    fn GetScrollRange(window: u64, bar: i32, minimum: *mut i32, maximum: *mut i32) -> Bool;
    fn SetScrollPos(window: u64, bar: i32, position: i32, redraw: Bool) -> i32;
    fn SetScrollRange(window: u64, bar: i32, minimum: i32, maximum: i32, redraw: Bool) -> Bool;
    fn ShowScrollBar(window: u64, bar: i32, show: Bool) -> Bool;
}

#[unsafe(no_mangle)]
pub extern "system" fn InitializeFlatSB(_window: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn UninitializeFlatSB(_window: u64) -> i32 {
    const S_FALSE: i32 = 1;
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_GetScrollProp(_window: u64, _what: i32, _target: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_SetScrollProp(_: u64, _what: u32, _value: u64, _: Bool) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_EnableScrollBar(window: u64, bar: i32, arrows: u32) -> Bool {
    // SAFETY: no tiene requisitos.
    unsafe { EnableScrollBar(window, bar as u32, arrows) }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_ShowScrollBar(window: u64, bar: i32, show: Bool) -> Bool {
    // SAFETY: no tiene requisitos.
    unsafe { ShowScrollBar(window, bar, show) }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_GetScrollPos(window: u64, bar: i32) -> i32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetScrollPos(window, bar) }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_SetScrollPos(
    window: u64,
    bar: i32,
    position: i32,
    redraw: Bool,
) -> i32 {
    // SAFETY: no tiene requisitos.
    unsafe { SetScrollPos(window, bar, position, redraw) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlatSB_GetScrollRange(
    window: u64,
    bar: i32,
    minimum: *mut i32,
    maximum: *mut i32,
) -> Bool {
    unsafe { GetScrollRange(window, bar, minimum, maximum) }
}

/// Devuelve dónde estaba, y no si lo ha hecho.
#[unsafe(no_mangle)]
pub extern "system" fn FlatSB_SetScrollRange(
    window: u64,
    bar: i32,
    minimum: i32,
    maximum: i32,
    redraw: Bool,
) -> i32 {
    // SAFETY: no tienen requisitos.
    unsafe {
        let position = GetScrollPos(window, bar);
        SetScrollRange(window, bar, minimum, maximum, redraw);
        position
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlatSB_GetScrollInfo(
    window: u64,
    bar: i32,
    info: *mut ScrollInfo,
) -> Bool {
    unsafe { GetScrollInfo(window, bar, info) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlatSB_SetScrollInfo(
    window: u64,
    bar: i32,
    info: *const ScrollInfo,
    redraw: Bool,
) -> i32 {
    unsafe { SetScrollInfo(window, bar, info, redraw) }
}
