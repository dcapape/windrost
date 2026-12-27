//! El dibujo con la tarjeta gráfica, que mi-os no tiene: `opengl32`, `d2d1` y `dwrite`.
//!
//! OpenGL lo pone quien quiera con su `opengl32.dll`, como la de Mesa, que dibuja con la
//! CPU. Como en Windows, el formato de los píxeles y el cambio de imagen se piden aquí, y
//! se le pasan a ella. Si no está, todo contesta que no se puede, para que el programa
//! dibuje de otra manera.

use crate::{Bool, FALSE};
use core::ffi::{CStr, c_char};
use core::mem::transmute;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const c_char) -> u64;
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
}

/// Una función de `opengl32.dll`, que se carga la primera vez que hace falta.
struct Function {
    name: &'static CStr,
    address: AtomicU64,
}

impl Function {
    const fn new(name: &'static CStr) -> Self {
        let address = AtomicU64::new(0);
        Self { name, address }
    }

    /// Si no está no se anota: el programa puede cargar la suya más tarde.
    fn find(&self) -> Option<u64> {
        let mut address = self.address.load(Relaxed);
        if address == 0 {
            // SAFETY: los textos acaban en nulo.
            address = unsafe {
                match LoadLibraryA(c"opengl32.dll".as_ptr()) {
                    0 => 0,
                    module => GetProcAddress(module, self.name.as_ptr()),
                }
            };
            self.address.store(address, Relaxed);
        }
        (address != 0).then_some(address)
    }
}

/// Pasa cada función a la de `opengl32.dll` que la hace, o da cero.
macro_rules! forward {
    ($($name:ident => $real:literal ($($value:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($value: $kind),*) -> i32 {
            static REAL: Function = Function::new($real);
            match REAL.find() {
                // SAFETY: tiene los mismos parámetros, y responde de ellos quien llama.
                Some(address) => unsafe {
                    transmute::<u64, unsafe extern "system" fn($($kind),*) -> i32>(address)(
                        $($value),*
                    )
                },
                None => 0,
            }
        }
    )* };
}

forward! {
    ChoosePixelFormat => c"wglChoosePixelFormat" (context: u64, wanted: *const u8);
    DescribePixelFormat => c"wglDescribePixelFormat"
        (context: u64, format: i32, size: u32, target: *mut u8);
    GetPixelFormat => c"wglGetPixelFormat" (context: u64);
    SetPixelFormat => c"wglSetPixelFormat" (context: u64, format: i32, description: *const u8);
    SwapBuffers => c"wglSwapBuffers" (context: u64);
}

/// Lo que piden a `opengl32.dll` los programas que arrancan sin que esté.
macro_rules! no_opengl {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            FALSE
        }
    )* };
}

no_opengl! { wglMakeCurrent wglDeleteContext wglShareLists }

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

/// El contorno o el dibujo de una letra suelta. Todavía no se da, y es `GDI_ERROR`.
#[unsafe(no_mangle)]
pub extern "system" fn GetGlyphOutlineA(
    _context: u64,
    _letter: u32,
    _format: u32,
    _metrics: u64,
    _size: u32,
    _buffer: u64,
    _transform: u64,
) -> u32 {
    u32::MAX
}
