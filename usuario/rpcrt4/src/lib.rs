//! `rpcrt4.dll` of windrost: unique identifiers (UUID), the addresses of remote services and calling
//! them. No service of this kind exists in windrost, so every call ends as when the server is off, and
//! none can be offered.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

comun::runtime!();

mod binding;
mod calls;
mod proxies;
mod uuid;

use alloc::string::String;
use alloc::vec::Vec;
use comun::user::process_heap;
use core::slice;

/// The codes of `rpcnterr.h` (`RPC_S_*` and `EPT_S_*`).
mod error {
    pub const OK: i32 = 0;
    pub const ACCESS_DENIED: i32 = 5;
    pub const OUT_OF_MEMORY: i32 = 14;
    pub const INVALID_ARGUMENT: i32 = 87;
    pub const INVALID_STRING_BINDING: i32 = 1700;
    pub const INVALID_BINDING: i32 = 1702;
    pub const PROTSEQ_NOT_SUPPORTED: i32 = 1703;
    pub const INVALID_STRING_UUID: i32 = 1705;
    pub const NO_PROTSEQS_REGISTERED: i32 = 1714;
    pub const NOT_LISTENING: i32 = 1715;
    pub const NO_BINDINGS: i32 = 1718;
    pub const SERVER_UNAVAILABLE: i32 = 1722;
    pub const NO_CALL_ACTIVE: i32 = 1725;
    pub const NOT_REGISTERED: i32 = 1753;
    pub const CANNOT_SUPPORT: i32 = 1764;
    pub const UUID_LOCAL_ONLY: i32 = 1824;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
}

/// The two kinds of characters in which programs give and ask for texts.
trait Letter: Copy + Default + PartialEq {
    fn read(text: &[Self]) -> String;
    fn write(text: &str) -> Vec<Self>;
}

impl Letter for u16 {
    fn read(text: &[Self]) -> String {
        String::from_utf16_lossy(text)
    }

    fn write(text: &str) -> Vec<Self> {
        text.encode_utf16().collect()
    }
}

/// Everything written here is ASCII.
impl Letter for u8 {
    fn read(text: &[Self]) -> String {
        String::from_utf8_lossy(text).into_owned()
    }

    fn write(text: &str) -> Vec<Self> {
        text.as_bytes().to_vec()
    }
}

/// A null counts as empty.
unsafe fn read<T: Letter>(text: *const T) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..)
            .take_while(|&at| *text.add(at) != T::default())
            .count();
        T::read(slice::from_raw_parts(text, length))
    }
}

/// A text that the program releases with `RpcStringFree`.
fn give<T: Letter>(text: &str) -> *mut T {
    let mut units = T::write(text);
    units.push(T::default());
    // SAFETY: the block has room for all of them.
    unsafe {
        let block = HeapAlloc(process_heap(), 0, size_of_val(&units[..])).cast::<T>();
        if !block.is_null() {
            block.copy_from_nonoverlapping(units.as_ptr(), units.len());
        }
        block
    }
}

unsafe fn free_text<T>(text: *mut *mut T) -> i32 {
    // SAFETY: the caller guarantees that it is from `give`, or null.
    unsafe {
        if text.is_null() {
            return error::INVALID_ARGUMENT;
        }
        if !(*text).is_null() {
            HeapFree(process_heap(), 0, (*text).cast());
            *text = core::ptr::null_mut();
        }
    }
    error::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcStringFreeW(text: *mut *mut u16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { free_text(text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcStringFreeA(text: *mut *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { free_text(text) }
}

#[unsafe(no_mangle)]
pub extern "system" fn I_RpcAllocate(size: u32) -> *mut u8 {
    // SAFETY: it has no requirements.
    unsafe { HeapAlloc(process_heap(), 0, size as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcFree(block: *mut u8) {
    if !block.is_null() {
        // SAFETY: the caller guarantees that it is from `I_RpcAllocate`.
        unsafe { HeapFree(process_heap(), 0, block) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_rpcrt4(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// Forgets what a server kept for a client. Since no call arrives, there is nothing behind it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcSsDestroyClientContext(context: *mut u64) {
    if !context.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *context = 0 };
    }
}
