//! Funciones de otras DLL que se cargan la primera vez que se usan. Así, un programa de
//! consola que solo quiere saber una carpeta no carga también las ventanas.
//!
//! Lo usan `combase`, `shell32` y la prueba `explorador.exe`.

use core::ffi::c_char;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

/// Dirección de una función, que se recuerda en `known`.
pub fn find(known: &AtomicU64, library: &core::ffi::CStr, name: &core::ffi::CStr) -> u64 {
    let mut address = known.load(Relaxed);
    if address == 0 {
        // SAFETY: los dos textos acaban en nulo.
        address = unsafe { GetProcAddress(LoadLibraryA(library.as_ptr()), name.as_ptr()) };
        assert!(address != 0, "falta una función");
        known.store(address, Relaxed);
    }
    address
}

macro_rules! lazy {
    ($library:literal: $(fn $name:ident($($argument:ident: $kind:ty),*) $(-> $result:ty)?;)*) => { $(
        #[allow(clippy::too_many_arguments)]
        pub unsafe fn $name($($argument: $kind),*) $(-> $result)? {
            static KNOWN: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
            const NAME: &core::ffi::CStr =
                match core::ffi::CStr::from_bytes_with_nul(concat!(stringify!($name), "\0").as_bytes()) {
                    Ok(name) => name,
                    Err(_) => panic!(),
                };
            let address = $crate::lazy::find(&KNOWN, $library, NAME);
            unsafe {
                core::mem::transmute::<u64, unsafe extern "system" fn($($kind),*) $(-> $result)?>(address)(
                    $($argument),*
                )
            }
        }
    )* };
}
pub(crate) use lazy;
