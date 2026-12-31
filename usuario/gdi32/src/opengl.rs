//! Drawing with the graphics card, which windrost does not have: `opengl32`.
//!
//! OpenGL is provided by whoever wants it with their own `opengl32.dll`, such as the one from Mesa,
//! which draws with the CPU. As in Windows, the pixel format and the buffer swap are requested
//! here, and passed on to it. If it is not there, everything answers that it is not possible, so
//! that the program draws some other way.

use crate::{Bool, FALSE};
use core::ffi::{CStr, c_char};
use core::mem::transmute;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const c_char) -> u64;
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
}

/// A function of `opengl32.dll`, which is loaded the first time it is needed.
struct Function {
    name: &'static CStr,
    address: AtomicU64,
}

impl Function {
    const fn new(name: &'static CStr) -> Self {
        let address = AtomicU64::new(0);
        Self { name, address }
    }

    /// If it is missing, that is not recorded: the program may load its own later.
    fn find(&self) -> Option<u64> {
        let mut address = self.address.load(Relaxed);
        if address == 0 {
            // SAFETY: the texts end in a null.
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

/// Passes each function to the one in `opengl32.dll` that does it, or gives zero.
macro_rules! forward {
    ($($name:ident => $real:literal ($($value:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($value: $kind),*) -> i32 {
            static REAL: Function = Function::new($real);
            match REAL.find() {
                // SAFETY: it has the same parameters, and the caller is responsible for them.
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

/// What programs that start without it ask of `opengl32.dll`.
macro_rules! no_opengl {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            FALSE
        }
    )* };
}

no_opengl! { wglMakeCurrent wglDeleteContext wglShareLists }

/// Those that return a handle or a function.
macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            0
        }
    )* };
}

nothing! { wglCreateContext wglGetCurrentContext wglGetCurrentDC wglGetProcAddress }
