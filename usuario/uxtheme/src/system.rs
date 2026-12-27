//! Lo que se pregunta sin un tema, que contesta con lo de la ventana corriente: colores,
//! medidas y letras del sistema.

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
    // SAFETY: no tiene requisitos.
    unsafe { GetSysColor(index) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysColorBrush(_theme: u64, index: i32) -> u64 {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateSolidBrush(color: u32) -> u64;
    }
    // Quien la pide la borra, así que no puede ser la del sistema.
    // SAFETY: no tienen requisitos.
    unsafe {
        match GetSysColorBrush(index) {
            0 => 0,
            _ => CreateSolidBrush(GetSysColor(index)),
        }
    }
}

/// Las mismas que da `GetSystemMetrics`.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysSize(_theme: u64, index: i32) -> i32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetSystemMetrics(index) }
}

/// Solo pregunta si los menús son planos.
#[unsafe(no_mangle)]
pub extern "system" fn GetThemeSysBool(_theme: u64, what: i32) -> i32 {
    const FLAT_MENUS: i32 = 1001;
    const GET_FLAT_MENU: u32 = 0x1022;
    let mut flat = 0i32;
    if what == FLAT_MENUS {
        // SAFETY: escribe un número.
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
    // SAFETY: son todo números, y quien llama garantiza dónde va la letra.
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

/// No hay ninguno puesto.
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
            // SAFETY: cabe por lo menos el nulo.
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
        // SAFETY: cabe por lo menos el nulo.
        unsafe { *target = 0 };
    }
    NOT_FOUND as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTheme(_window: u64) -> u64 {
    0
}

/// Qué partes del programa irían con tema, si lo hubiera: todas mientras no diga otra cosa.
static PARTS: AtomicU32 = AtomicU32::new(7);

#[unsafe(no_mangle)]
pub extern "system" fn GetThemeAppProperties() -> u32 {
    PARTS.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThemeAppProperties(parts: u32) {
    PARTS.store(parts, Relaxed);
}

/// Apagarlos ya lo están. Encenderlos no se puede.
#[unsafe(no_mangle)]
pub extern "system" fn EnableTheming(enable: i32) -> i32 {
    match enable {
        0 => S_OK,
        _ => NOT_FOUND as i32,
    }
}

/// Quitar el título o el icono del marco con cristal, que aquí no lo hay.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowThemeAttribute(
    window: u64,
    kind: u32,
    _attribute: u64,
    size: u32,
) -> i32 {
    const NOT_CLIENT: u32 = 1;
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    // SAFETY: no tiene requisitos.
    match unsafe { IsWindow(window) } {
        0 => E_HANDLE,
        _ if kind != NOT_CLIENT || size != 8 => E_INVALIDARG,
        _ => E_NOTIMPL,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThemeDialogTextureEnabled(window: u64) -> i32 {
    let name: Vec<u16> = crate::page_name();
    // SAFETY: el nombre acaba en nulo.
    (unsafe { GetPropW(window, name.as_ptr()) } != 0) as i32
}

/// El rebote de la ventana al llegar al final con el dedo. No hay dedos.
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
