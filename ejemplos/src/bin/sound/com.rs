//! What is needed to call COM objects.

use crate::Result;
use std::ffi::c_void;

pub type Object = *mut c_void;

#[repr(C)]
pub struct Guid(u32, u16, u16, [u8; 8]);

pub const fn guid(number: u128) -> Guid {
    Guid(
        (number >> 96) as u32,
        (number >> 80) as u16,
        (number >> 64) as u16,
        (number as u64).to_be_bytes(),
    )
}

/// Calls function number `$index` of an object, with those types.
macro_rules! call {
    ($object:expr, $index:literal $(, $argument:expr => $kind:ty)*) => {{
        let table = *$object.cast::<*const *const std::ffi::c_void>();
        let function: unsafe extern "system" fn($crate::com::Object $(, $kind)*) -> i32 =
            std::mem::transmute(*table.add($index));
        function($object $(, $argument)*)
    }};
}
pub(crate) use call;

pub fn check(what: &str, status: i32) -> Result {
    match status {
        0.. => Ok(()),
        status => Err(format!("{what} da el error {status:#x}").into()),
    }
}
