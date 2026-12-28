//! Registry functions that Windows keeps for old programs.

use super::RegEnumKeyExW;
use crate::error;
use core::ptr::{null, null_mut};

/// Like `RegEnumKeyExW`, without saying how long the name is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyW(
    key: u64,
    index: u32,
    name: *mut u16,
    mut size: u32,
) -> u32 {
    let (class, class_size) = (null_mut(), null_mut());
    unsafe {
        RegEnumKeyExW(
            key,
            index,
            name,
            &mut size,
            null(),
            class,
            class_size,
            null_mut(),
        )
    }
}

/// Here permissions cannot be saved.
#[unsafe(no_mangle)]
pub extern "system" fn RegSetKeySecurity(_key: u64, _what: u32, _descriptor: u64) -> u32 {
    error::NOT_SUPPORTED
}
