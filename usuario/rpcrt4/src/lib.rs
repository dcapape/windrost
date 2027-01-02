//! `rpcrt4.dll` of windrost: remote procedure calls, to other programs and to other computers, and
//! unique identifiers (UUID). What does not depend on the system is in the crate `rpc`.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

comun::runtime!();

mod access;
mod binding;
mod calls;
mod client;
mod endpoint;
mod identity;
mod interpret;
mod later;
mod management;
mod objects;
mod proxies;
mod server;
mod system;
mod transport;
mod uuid;

use alloc::string::String;
use alloc::vec::Vec;
use comun::user::process_heap;
use core::slice;

/// The codes of `rpcnterr.h` (`RPC_S_*` and `EPT_S_*`).
mod error {
    pub const OK: i32 = 0;
    pub const ACCESS_DENIED: i32 = 5;
    pub const CONTEXT_MISMATCH: i32 = 6;
    pub const OUT_OF_MEMORY: i32 = 14;
    pub const INVALID_ARGUMENT: i32 = 87;
    pub const OUT_OF_THREADS: i32 = 164;
    pub const ASYNC_PENDING: i32 = 997;
    pub const INVALID_STRING_BINDING: i32 = 1700;
    pub const WRONG_KIND_OF_BINDING: i32 = 1701;
    pub const INVALID_BINDING: i32 = 1702;
    pub const PROTSEQ_NOT_SUPPORTED: i32 = 1703;
    pub const INVALID_STRING_UUID: i32 = 1705;
    pub const INVALID_ENDPOINT: i32 = 1706;
    pub const ALREADY_REGISTERED: i32 = 1711;
    pub const TYPE_ALREADY_REGISTERED: i32 = 1712;
    pub const ALREADY_LISTENING: i32 = 1713;
    pub const NO_PROTSEQS_REGISTERED: i32 = 1714;
    pub const NOT_LISTENING: i32 = 1715;
    pub const UNKNOWN_INTERFACE: i32 = 1717;
    pub const NO_BINDINGS: i32 = 1718;
    pub const CANT_CREATE_ENDPOINT: i32 = 1720;
    pub const OUT_OF_RESOURCES: i32 = 1721;
    pub const SERVER_UNAVAILABLE: i32 = 1722;
    pub const SERVER_TOO_BUSY: i32 = 1723;
    pub const NO_CALL_ACTIVE: i32 = 1725;
    pub const CALL_FAILED: i32 = 1726;
    pub const CALL_FAILED_DNE: i32 = 1727;
    pub const PROTOCOL: i32 = 1728;
    pub const UNSUPPORTED_SYNTAX: i32 = 1730;
    pub const DUPLICATE_ENDPOINT: i32 = 1740;
    pub const PROTSEQ_NOT_FOUND: i32 = 1744;
    pub const PROCNUM_OUT_OF_RANGE: i32 = 1745;
    pub const BINDING_HAS_NO_AUTH: i32 = 1746;
    pub const UNKNOWN_AUTHN_SERVICE: i32 = 1747;
    pub const NOT_REGISTERED: i32 = 1753;
    pub const CANNOT_SUPPORT: i32 = 1764;
    pub const NULL_CONTEXT: i32 = 1775;
    pub const NULL_REFERENCE: i32 = 1780;
    pub const CALL_CANCELLED: i32 = 1818;
    pub const UUID_LOCAL_ONLY: i32 = 1824;
    pub const INVALID_ASYNC_HANDLE: i32 = 1914;
    pub const INVALID_ASYNC_CALL: i32 = 1915;

    /// Whether the call did not get there, and not that the server has failed.
    pub fn is_of_communication(error: i32) -> bool {
        matches!(
            error,
            ACCESS_DENIED
                | OUT_OF_MEMORY
                | OUT_OF_RESOURCES
                | SERVER_UNAVAILABLE
                | SERVER_TOO_BUSY
                | CALL_FAILED
                | CALL_FAILED_DNE
                | PROTOCOL
                | UNKNOWN_INTERFACE
                | UNSUPPORTED_SYNTAX
                | PROCNUM_OUT_OF_RANGE
                | NOT_REGISTERED
                | CALL_CANCELLED
        )
    }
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
