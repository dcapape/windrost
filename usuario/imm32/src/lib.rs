//! `imm32.dll` de mi-os. En Windows une los programas con el editor de entrada, el que
//! compone los caracteres del chino, el japonés o el coreano. Aquí no hay ninguno: una
//! ventana no tiene contexto de entrada, y lo que se pida sobre uno contesta lo mismo
//! que Windows a un contexto nulo. Las letras llegan igual, por `WM_CHAR`.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

type Bool = i32;
const FALSE: Bool = 0;
const TRUE: Bool = 1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn IsWindow(window: u64) -> Bool;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_imm32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// El contexto que se da no puede ser de aquí.
fn no_context() -> Bool {
    const INVALID_HANDLE: u32 = 6;
    // SAFETY: no tiene requisitos.
    unsafe { SetLastError(INVALID_HANDLE) };
    FALSE
}

/// Funciones que cambian un contexto.
macro_rules! no_context {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> Bool {
            no_context()
        }
    )* };
}

no_context! {
    ImmSetCompositionStringW(u64, u32, u64, u32, u64, u32);
    ImmSetCompositionWindow(u64, u64);
    ImmSetCompositionFontW(u64, u64);
    ImmSetCandidateWindow(u64, u64);
    ImmSetOpenStatus(u64, Bool);
    ImmSetConversionStatus(u64, u32, u32);
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmGetContext(_window: u64) -> u64 {
    0
}

/// Acierta siempre, también en Windows.
#[unsafe(no_mangle)]
pub extern "system" fn ImmReleaseContext(_window: u64, _context: u64) -> Bool {
    TRUE
}

/// Devuelve el contexto que tenía la ventana.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContext(_window: u64, _context: u64) -> u64 {
    0
}

/// Quitarle el contexto a una ventana es dejarla como está. No hay ninguno que ponerle,
/// tampoco el que Windows le da al crearla.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContextEx(window: u64, context: u64, flags: u32) -> Bool {
    const DEFAULT: u32 = 0x10;
    // SAFETY: no tiene requisitos.
    (context == 0 && flags & DEFAULT == 0 && unsafe { IsWindow(window) } != 0) as Bool
}

/// Cuántos bytes ocupa lo que se está componiendo.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetCompositionStringW(
    _context: u64,
    _what: u32,
    _target: u64,
    _size: u32,
) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmNotifyIME(_context: u64, _action: u32, _index: u32, _: u32) -> Bool {
    FALSE
}

/// No hay modo que contar, y los dos destinos se quedan como estaban.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetConversionStatus(_context: u64, _mode: u64, _sentence: u64) -> Bool {
    FALSE
}

/// El editor de entrada está cerrado.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetOpenStatus(_context: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmEscapeW(_layout: u64, _context: u64, _escape: u32, _data: u64) -> i64 {
    no_context() as i64
}

/// Lo que pide ya es así.
#[unsafe(no_mangle)]
pub extern "system" fn ImmDisableIME(_thread: u32) -> Bool {
    TRUE
}
