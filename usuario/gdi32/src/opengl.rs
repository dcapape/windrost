//! El dibujo con la tarjeta gráfica, que mi-os no tiene: `opengl32`, `d2d1` y `dwrite`.
//! Todo contesta que no se puede, para que el programa dibuje de otra manera.

use crate::{Bool, FALSE};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

macro_rules! no_opengl {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            FALSE
        }
    )* };
}

no_opengl! {
    ChoosePixelFormat DescribePixelFormat SetPixelFormat SwapBuffers
    wglMakeCurrent wglDeleteContext wglShareLists
}

/// Las que devuelven un identificador o una función.
macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            0
        }
    )* };
}

nothing! { wglCreateContext wglGetCurrentContext wglGetCurrentDC wglGetProcAddress }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DWriteCreateFactory(
    _kind: u32,
    _interface: u64,
    target: *mut u64,
) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn D2D1CreateFactory(
    _kind: u32,
    _interface: u64,
    _options: u64,
    target: *mut u64,
) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}
