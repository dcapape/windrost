//! What is asked without a theme, which is answered with what an ordinary window has: colors,
//! metrics and fonts of the system.

use crate::{E_HANDLE, E_INVALIDARG, IsWindow, NOT_FOUND, S_OK};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetPropW(window: u64, name: *const u16) -> u64;
    fn GetSysColor(index: i32) -> u32;
    fn GetSysColorBrush(index: i32) -> u64;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(what: u32, number: u32, data: *mut u8, flags: u32) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysColor(_theme: u64, index: i32) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetSysColor(index) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysColorBrush(_theme: u64, index: i32) -> u64 {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateSolidBrush(color: u32) -> u64;
    }
    // Whoever requests it deletes it, so it cannot be the system one. SAFETY: they have no
    // requirements.
    unsafe {
        match GetSysColorBrush(index) {
            0 => 0,
            _ => CreateSolidBrush(GetSysColor(index)),
        }
    }
}

/// The same ones `GetSystemMetrics` gives.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysSize(_theme: u64, index: i32) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { GetSystemMetrics(index) }
}

/// It only asks whether menus are flat.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysBool(_theme: u64, what: i32) -> i32 {
    const FLAT_MENUS: i32 = 1001;
    const GET_FLAT_MENU: u32 = 0x1022;
    let mut flat = 0i32;
    if what == FLAT_MENUS {
        // SAFETY: it writes a number.
        unsafe { SystemParametersInfoW(GET_FLAT_MENU, 0, (&raw mut flat).cast(), 0) };
    }
    flat
}

/// `LOGFONTW`.
type LogFont = [u8; 92];

/// `NONCLIENTMETRICSW`.
#[repr(C)]
struct Metrics {
    size: u32,
    border: i32,
    scroll: [i32; 2],
    caption: [i32; 2],
    caption_font: LogFont,
    small_caption: [i32; 2],
    small_font: LogFont,
    menu: [i32; 2],
    menu_font: LogFont,
    status_font: LogFont,
    message_font: LogFont,
    padding: i32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThemeSysFont(_theme: u64, what: i32, target: *mut u8) -> i32 {
    const GET_METRICS: u32 = 0x29;
    const GET_ICON_FONT: u32 = 0x1F;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: it is all numbers, and the caller guarantees where the font goes.
    unsafe {
        let mut metrics: Metrics = core::mem::zeroed();
        metrics.size = size_of::<Metrics>() as u32;
        let data = (&raw mut metrics).cast();
        SystemParametersInfoW(GET_METRICS, metrics.size, data, 0);
        let font = match what {
            801 => metrics.caption_font,
            802 => metrics.small_font,
            803 => metrics.menu_font,
            804 => metrics.status_font,
            805 => metrics.message_font,
            806 => {
                let mut font: LogFont = [0; 92];
                SystemParametersInfoW(GET_ICON_FONT, 92, font.as_mut_ptr(), 0);
                font
            }
            _ => return E_INVALIDARG,
        };
        target.cast::<LogFont>().write_unaligned(font);
    }
    S_OK
}

/// There is none set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentThemeName(
    file: *mut u16,
    file_size: i32,
    color: *mut u16,
    color_size: i32,
    size: *mut u16,
    size_size: i32,
) -> i32 {
    for (target, room) in [(file, file_size), (color, color_size), (size, size_size)] {
        if !target.is_null() && room > 0 {
            // SAFETY: at least the null fits.
            unsafe { *target = 0 };
        }
    }
    NOT_FOUND as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThemeDocumentationProperty(
    _file: *const u16,
    _property: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    if !target.is_null() && size > 0 {
        // SAFETY: at least the null fits.
        unsafe { *target = 0 };
    }
    NOT_FOUND as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTheme(_window: u64) -> u64 {
    0
}

/// Which parts of the program would be themed, if there were a theme: all of them unless it says
/// otherwise.
static PARTS: AtomicU32 = AtomicU32::new(7);

#[unsafe(no_mangle)]
pub extern "system" fn GetThemeAppProperties() -> u32 {
    PARTS.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThemeAppProperties(parts: u32) {
    PARTS.store(parts, Relaxed);
}

/// They are already turned off. They cannot be turned on.
#[unsafe(no_mangle)]
pub extern "system" fn EnableTheming(enable: i32) -> i32 {
    match enable {
        0 => S_OK,
        _ => NOT_FOUND as i32,
    }
}

/// Removing the title or the icon from the glass frame, which does not exist here.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowThemeAttribute(
    window: u64,
    kind: u32,
    _attribute: u64,
    size: u32,
) -> i32 {
    const NOT_CLIENT: u32 = 1;
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    // SAFETY: it has no requirements.
    match unsafe { IsWindow(window) } {
        0 => E_HANDLE,
        _ if kind != NOT_CLIENT || size != 8 => E_INVALIDARG,
        _ => E_NOTIMPL,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThemeDialogTextureEnabled(window: u64) -> i32 {
    let name: Vec<u16> = crate::page_name();
    // SAFETY: the name ends in a null.
    (unsafe { GetPropW(window, name.as_ptr()) } != 0) as i32
}

/// The bounce of the window on reaching the end with a finger. There are no fingers.
#[unsafe(no_mangle)]
pub extern "system" fn BeginPanningFeedback(_window: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn UpdatePanningFeedback(_: u64, _: i32, _: i32, _: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn EndPanningFeedback(_window: u64, _animate: i32) -> i32 {
    0
}
