//! Functions of other DLLs that are loaded the first time they are used. That way, a console
//! program that only wants to know a folder does not also load the windows.
//!
//! `combase`, `shell32` and the test `explorador.exe` use it.

use core::ffi::c_char;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: u64, name: *const c_char) -> u64;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

/// Address of a function, which is remembered in `known`.
pub fn find(known: &AtomicU64, library: &core::ffi::CStr, name: &core::ffi::CStr) -> u64 {
    let mut address = known.load(Relaxed);
    if address == 0 {
        // SAFETY: both texts end in a null.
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
