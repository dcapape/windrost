//! `uxtheme.dll` of windrost. In Windows it draws the buttons, lists and so on with the chosen theme.
//! Here there are no themes, and it answers like a Windows with them turned off: no window has one,
//! and the program draws in the classic way.
//!
//! There are no animations either: when one cannot be started, the program paints directly in the
//! window.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod buffer;
mod system;

use alloc::vec::Vec;

comun::runtime!();
comun::numbers_above!(1000);

const S_OK: i32 = 0;
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_POINTER: u32 = 0x8000_4003;
/// `ERROR_INVALID_WINDOW_HANDLE`.
const INVALID_WINDOW: i32 = 0x8007_0578_u32 as i32;
/// `ERROR_NOT_FOUND`.
const NOT_FOUND: u32 = 0x8007_0490;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn IntersectClipRect(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn OffsetViewportOrgEx(context: u64, x: i32, y: i32, previous: u64) -> i32;
    fn RestoreDC(context: u64, saved: i32) -> i32;
    fn SaveDC(context: u64) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAncestor(window: u64, which: u32) -> u64;
    fn GetDesktopWindow() -> u64;
    fn IsWindow(window: u64) -> i32;
    fn MapWindowPoints(from: u64, to: u64, points: *mut [i32; 2], count: u32) -> i32;
    fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn SetPropW(window: u64, name: *const u16, value: u64) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_uxtheme(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThemeActive() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn IsAppThemed() -> i32 {
    0
}

/// The theme of a class of controls: none. It can be requested without a window.
#[unsafe(no_mangle)]
pub extern "system" fn OpenThemeData(window: u64, classes: *const u16) -> u64 {
    // SAFETY: no tienen requisitos.
    unsafe {
        SetLastError(match () {
            _ if classes.is_null() => E_POINTER,
            _ if window != 0 && IsWindow(window) == 0 => E_HANDLE as u32,
            _ => NOT_FOUND,
        });
    }
    0
}

/// Chooses which theme a window will be drawn with. Without themes it changes nothing, but it still
/// receives the message, because some programs repaint themselves with it.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowTheme(
    window: u64,
    _application: *const u16,
    _classes: *const u16,
) -> i32 {
    const THEME_CHANGED: u32 = 0x31A;
    // SAFETY: no tienen requisitos.
    unsafe {
        if IsWindow(window) == 0 {
            return E_HANDLE;
        }
        SendMessageW(window, THEME_CHANGED, 0, 0);
    }
    S_OK
}

/// What a window that goes inside a tab has recorded on it.
fn page_name() -> Vec<u16> {
    let name = "mi-os: en una pestaña".encode_utf16().chain([0]);
    name.collect()
}

/// A dialog that goes inside a tab has its same background: `user32.dll` paints it.
#[unsafe(no_mangle)]
pub extern "system" fn EnableThemeDialogTexture(window: u64, flags: u32) -> i32 {
    const DISABLE: u32 = 1;
    const LIKE_A_TAB: u32 = 4;
    let name = page_name();
    let is_page = flags & LIKE_A_TAB != 0 && flags & DISABLE == 0;
    // SAFETY: the name ends in a null.
    unsafe {
        if IsWindow(window) == 0 {
            return INVALID_WINDOW;
        }
        SetPropW(window, name.as_ptr(), is_page as u64);
    }
    S_OK
}

/// Functions on an open theme. As none is ever opened, the one they are given is not valid.
macro_rules! no_theme {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> i32 {
            E_HANDLE
        }
    )* };
}

no_theme! {
    CloseThemeData(u64);
    DrawThemeBackground(u64, u64, i32, i32, u64, u64);
    DrawThemeTextEx(u64, u64, i32, i32, u64, i32, u32, u64, u64);
    GetThemePartSize(u64, u64, i32, i32, u64, i32, u64);
    GetThemeFont(u64, u64, i32, i32, i32, u64);
    GetThemeBackgroundContentRect(u64, u64, i32, i32, u64, u64);
    GetThemeBackgroundExtent(u64, u64, i32, i32, u64, u64);
    GetThemeBackgroundRegion(u64, u64, i32, i32, u64, u64);
    HitTestThemeBackground(u64, u64, i32, i32, u32, u64, u64, u64, u64);
    DrawThemeText(u64, u64, i32, i32, u64, i32, u32, u32, u64);
    DrawThemeEdge(u64, u64, i32, i32, u64, u32, u32, u64);
    DrawThemeIcon(u64, u64, i32, i32, u64, u64, i32);
    GetThemeTextExtent(u64, u64, i32, i32, u64, i32, u32, u64, u64);
    GetThemeTextMetrics(u64, u64, i32, i32, u64);
    GetThemeColor(u64, i32, i32, i32, u64);
    GetThemeMetric(u64, u64, i32, i32, i32, u64);
    GetThemeString(u64, i32, i32, i32, u64, i32);
    GetThemeBool(u64, i32, i32, i32, u64);
    GetThemeInt(u64, i32, i32, i32, u64);
    GetThemeEnumValue(u64, i32, i32, i32, u64);
    GetThemePosition(u64, i32, i32, i32, u64);
    GetThemeRect(u64, i32, i32, i32, u64);
    GetThemeMargins(u64, u64, i32, i32, i32, u64, u64);
    GetThemeIntList(u64, i32, i32, i32, u64);
    GetThemePropertyOrigin(u64, i32, i32, i32, u64);
    GetThemeFilename(u64, i32, i32, i32, u64, i32);
    GetThemeSysString(u64, i32, u64, i32);
    GetThemeSysInt(u64, i32, u64);
    GetThemeBitmap(u64, i32, i32, i32, u32, u64);
    GetThemeStream(u64, i32, i32, i32, u64, u64, u64);
    GetThemeAnimationProperty(u64, i32, i32, i32, u64, u32, u64);
    GetThemeAnimationTransform(u64, i32, i32, u32, u64, u32, u64);
    GetThemeTimingFunction(u64, i32, u64, u32, u64);
}

/// The same one, with more options. Some programs request it by its number.
pub extern "system" fn draw_background(_: u64, _: u64, _: i32, _: i32, _: u64, _: u64) -> i32 {
    E_HANDLE
}

comun::numbered! {
    DrawThemeBackgroundEx: draw_background = 47;
}

/// No part is in a theme that does not exist.
#[unsafe(no_mangle)]
pub extern "system" fn IsThemePartDefined(_theme: u64, _part: i32, _state: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThemeBackgroundPartiallyTransparent(_: u64, _: i32, _: i32) -> i32 {
    0
}

/// Some programs use the duration without checking whether it has failed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThemeTransitionDuration(
    _theme: u64,
    _part: i32,
    _from: i32,
    _to: i32,
    _property: i32,
    duration: *mut u32,
) -> i32 {
    if !duration.is_null() {
        unsafe { *duration = 0 };
    }
    E_HANDLE
}

/// Paints in a control what is underneath it. It does not depend on themes: it asks the window that
/// contains it, with the drawing shifted so that it matches.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawThemeParentBackground(
    window: u64,
    context: u64,
    area: *const Rect,
) -> i32 {
    const PARENT: u32 = 1;
    const ERASE_BACKGROUND: u32 = 0x14;
    const PRINT_CLIENT: u32 = 0x318;
    /// The content, without the frame.
    const CLIENT: u64 = 4;
    // SAFETY: the caller guarantees `area`; the rest has no requirements.
    unsafe {
        if IsWindow(window) == 0 {
            return E_HANDLE;
        }
        let saved = SaveDC(context);
        if saved == 0 {
            return E_HANDLE;
        }
        let parent = GetAncestor(window, PARENT);
        if parent != 0 && parent != GetDesktopWindow() {
            if let Some(area) = area.as_ref() {
                IntersectClipRect(context, area.left, area.top, area.right, area.bottom);
            }
            let mut origin = [0, 0];
            MapWindowPoints(window, parent, &mut origin, 1);
            OffsetViewportOrgEx(context, -origin[0], -origin[1], 0);
            SendMessageW(parent, ERASE_BACKGROUND, context, 0);
            SendMessageW(parent, PRINT_CLIENT, context, CLIENT);
        }
        RestoreDC(context, saved);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawThemeParentBackgroundEx(
    window: u64,
    context: u64,
    _flags: u32,
    area: *const Rect,
) -> i32 {
    unsafe { DrawThemeParentBackground(window, context, area) }
}

// --- Animaciones ---

/// There is nothing to prepare. It fails only if there is no memory, and some programs do not go on
/// then.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintInit() -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintUnInit() -> i32 {
    S_OK
}

/// Without animation there is also nowhere to draw the start and the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginBufferedAnimation(
    _window: u64,
    _context: u64,
    _area: *const Rect,
    _format: u32,
    _paint: u64,
    _animation: u64,
    from: *mut u64,
    to: *mut u64,
) -> u64 {
    for target in [from, to] {
        if !target.is_null() {
            unsafe { *target = 0 };
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn EndBufferedAnimation(_animation: u64, _update: i32) -> i32 {
    E_INVALIDARG
}

/// Says whether it has painted a step of an animation in progress. If not, the program paints.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintRenderAnimation(_window: u64, _context: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintStopAllAnimations(_window: u64) -> i32 {
    S_OK
}

/// The background of programs is opaque: there are no transparencies between windows.
#[unsafe(no_mangle)]
pub extern "system" fn IsCompositionActive() -> i32 {
    0
}

/// The options and the scale do not change the fact that there are no themes.
#[unsafe(no_mangle)]
pub extern "system" fn OpenThemeDataEx(window: u64, classes: *const u16, _flags: u32) -> u64 {
    OpenThemeData(window, classes)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenThemeDataForDpi(window: u64, classes: *const u16, _dpi: u32) -> u64 {
    OpenThemeData(window, classes)
}
