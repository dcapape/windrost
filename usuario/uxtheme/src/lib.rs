//! `uxtheme.dll` de mi-os. En Windows dibuja los botones, las listas y demás con el tema
//! elegido. Aquí no hay temas, y contesta como un Windows con ellos apagados: ninguna
//! ventana tiene uno, y el programa dibuja al modo clásico.
//!
//! Tampoco hay animaciones: cuando no se puede empezar una, el programa pinta
//! directamente en la ventana.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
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

/// El tema de una clase de controles: ninguno. Se puede pedir sin ventana.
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

/// Elige con qué tema se dibujará una ventana. Sin temas no cambia nada, pero sigue
/// recibiendo el aviso, porque hay programas que se repintan con él.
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

/// Lo que lleva apuntado una ventana que va dentro de una pestaña.
fn page_name() -> Vec<u16> {
    let name = "mi-os: en una pestaña".encode_utf16().chain([0]);
    name.collect()
}

/// Un diálogo que va dentro de una pestaña tiene su mismo fondo: lo pinta `user32.dll`.
#[unsafe(no_mangle)]
pub extern "system" fn EnableThemeDialogTexture(window: u64, flags: u32) -> i32 {
    const DISABLE: u32 = 1;
    const LIKE_A_TAB: u32 = 4;
    let name = page_name();
    let is_page = flags & LIKE_A_TAB != 0 && flags & DISABLE == 0;
    // SAFETY: el nombre acaba en nulo.
    unsafe {
        if IsWindow(window) == 0 {
            return INVALID_WINDOW;
        }
        SetPropW(window, name.as_ptr(), is_page as u64);
    }
    S_OK
}

/// Funciones sobre un tema abierto. Como no se abre ninguno, el que se les da no vale.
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

/// La misma, con más opciones. Hay programas que la piden por su número.
pub extern "system" fn draw_background(_: u64, _: u64, _: i32, _: i32, _: u64, _: u64) -> i32 {
    E_HANDLE
}

comun::numbered! {
    DrawThemeBackgroundEx: draw_background = 47;
}

/// Ninguna parte está en un tema que no hay.
#[unsafe(no_mangle)]
pub extern "system" fn IsThemePartDefined(_theme: u64, _part: i32, _state: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThemeBackgroundPartiallyTransparent(_: u64, _: i32, _: i32) -> i32 {
    0
}

/// Hay programas que usan la duración sin mirar si ha fallado.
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

/// Pinta en un control lo que hay debajo de él. No depende de los temas: se lo pide a la
/// ventana que lo contiene, con el dibujo desplazado para que coincida.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawThemeParentBackground(
    window: u64,
    context: u64,
    area: *const Rect,
) -> i32 {
    const PARENT: u32 = 1;
    const ERASE_BACKGROUND: u32 = 0x14;
    const PRINT_CLIENT: u32 = 0x318;
    /// El contenido, sin el marco.
    const CLIENT: u64 = 4;
    // SAFETY: `area` la garantiza quien llama; lo demás no tiene requisitos.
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

/// No hay nada que preparar. Falla solo si no hay memoria, y hay programas que entonces
/// no siguen.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintInit() -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintUnInit() -> i32 {
    S_OK
}

/// Sin animación tampoco hay dónde dibujar el principio y el final.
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

/// Dice si ha pintado un paso de una animación en marcha. Si no, pinta el programa.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintRenderAnimation(_window: u64, _context: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintStopAllAnimations(_window: u64) -> i32 {
    S_OK
}

/// El fondo de los programas es opaco: no hay transparencias entre ventanas.
#[unsafe(no_mangle)]
pub extern "system" fn IsCompositionActive() -> i32 {
    0
}

/// Las opciones y la escala no cambian que no haya temas.
#[unsafe(no_mangle)]
pub extern "system" fn OpenThemeDataEx(window: u64, classes: *const u16, _flags: u32) -> u64 {
    OpenThemeData(window, classes)
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenThemeDataForDpi(window: u64, classes: *const u16, _dpi: u32) -> u64 {
    OpenThemeData(window, classes)
}
