//! `combase.dll` of windrost, which also acts as `ole32.dll`: the COM memory and identifiers, files in
//! memory, object names, the Windows Runtime texts, the clipboard and drag and drop. Only the
//! objects of windrost's own DLLs can be created; the others fail as in Windows when they are not
//! registered.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod advise;
mod apartment;
mod block;
mod carry;
mod class;
mod clipboard;
mod composite;
mod compound;
mod context;
mod create;
mod dialogs;
mod drag;
mod embed;
mod hstring;
mod installed;
mod lazy;
mod marshal;
mod medium;
mod moniker;
mod object;
mod others;
mod propset;
mod relative;
mod rest;
mod runtime;
mod storage;
mod text;
mod thread;
mod variant;

use comun::user::process_heap;
use core::cell::UnsafeCell;
use core::ptr;

comun::runtime!();

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const CO_E_NOTINITIALIZED: i32 = 0x8004_01F0_u32 as i32;
const REGDB_E_CLASSNOTREG: i32 = 0x8004_0154_u32 as i32;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapReAlloc(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn TlsAlloc() -> u32;
    fn TlsGetValue(index: u32) -> u64;
    fn TlsSetValue(index: u32, value: u64) -> i32;
}

struct Index(UnsafeCell<u32>);

// SAFETY: it is only written when loading the DLL, before anyone uses it.
unsafe impl Sync for Index {}

/// Stores for each thread how many times it has initialized COM and whether it did so for itself
/// alone.
static INDEX: Index = Index(UnsafeCell::new(0));
const ALONE: u64 = 1;
const ONCE: u64 = 2;

#[unsafe(no_mangle)]
pub extern "system" fn inicio_combase(_module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    match reason {
        // SAFETY: nobody else uses it yet.
        PROCESS_ATTACH => unsafe { *INDEX.0.get() = TlsAlloc() },
        THREAD_DETACH => thread::finish(),
        _ => {}
    }
    1
}

fn state() -> u64 {
    // SAFETY: the index was obtained when loading the DLL.
    unsafe { TlsGetValue(*INDEX.0.get()) }
}

fn set_state(value: u64) {
    let is_last = value == 0;
    apartment::changed(state(), value);
    // SAFETY: same as above.
    unsafe { TlsSetValue(*INDEX.0.get(), value) };
    if is_last {
        runtime::ended();
    }
}

// --- Inicio ---

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeEx(_reserved: u64, mode: u32) -> i32 {
    const APARTMENT_THREADED: u32 = 2;
    let alone = (mode & APARTMENT_THREADED != 0) as u64 * ALONE;
    thread::start(mode, || match state() {
        0 => {
            set_state(ONCE | alone);
            S_OK
        }
        before if before & ALONE != alone => RPC_E_CHANGED_MODE,
        before => {
            set_state(before + ONCE);
            S_FALSE
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitialize(_reserved: u64) -> i32 {
    CoInitializeEx(0, 2)
}

#[unsafe(no_mangle)]
pub extern "system" fn OleInitialize(_reserved: u64) -> i32 {
    CoInitializeEx(0, 2)
}

/// `RO_INIT_SINGLETHREADED` is zero, and `RO_INIT_MULTITHREADED` is one.
#[unsafe(no_mangle)]
pub extern "system" fn RoInitialize(kind: u32) -> i32 {
    CoInitializeEx(0, if kind == 0 { 2 } else { 0 })
}

#[unsafe(no_mangle)]
pub extern "system" fn CoUninitialize() {
    if state() == 0 {
        return;
    }
    thread::end(|| match state() {
        0 => {}
        last if last & !ALONE == ONCE => set_state(0),
        before => set_state(before - ONCE),
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn OleUninitialize() {
    CoUninitialize();
}

#[unsafe(no_mangle)]
pub extern "system" fn RoUninitialize() {
    CoUninitialize();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoIncrementMTAUsage(cookie: *mut u64) -> i32 {
    unsafe { *cookie = 1 };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDecrementMTAUsage(_cookie: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeSecurity(
    _descriptor: u64,
    _services: i32,
    _list: u64,
    _reserved: u64,
    _authentication: u32,
    _impersonation: u32,
    _authentication_list: u64,
    _capabilities: u32,
    _reserved_too: u64,
) -> i32 {
    if state() == 0 {
        CO_E_NOTINITIALIZED
    } else {
        S_OK
    }
}

/// There are no objects of other processes whose security could be changed.
#[unsafe(no_mangle)]
pub extern "system" fn CoSetProxyBlanket() -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    E_NOINTERFACE
}

/// An error with its explanation. There is nowhere to store it, and it answers yes.
#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateErrorW(_error: i32, _length: u32, _text: *const u16) -> i32 {
    1
}

/// Being able to interrupt calls to other programs, which are not made.
#[unsafe(no_mangle)]
pub extern "system" fn CoEnableCallCancellation(_reserved: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDisableCallCancellation(_reserved: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoCancelCall(_thread: u32, _seconds: u32) -> i32 {
    const CO_E_CANCEL_DISABLED: i32 = 0x8001_0140_u32 as i32;
    CO_E_CANCEL_DISABLED
}

// --- Memoria ---

#[unsafe(no_mangle)]
pub extern "system" fn CoTaskMemAlloc(size: usize) -> *mut u8 {
    // SAFETY: it is the process heap.
    unsafe { HeapAlloc(process_heap(), 0, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemRealloc(block: *mut u8, size: usize) -> *mut u8 {
    unsafe {
        if block.is_null() {
            return CoTaskMemAlloc(size);
        }
        if size == 0 {
            CoTaskMemFree(block);
            return ptr::null_mut();
        }
        HeapReAlloc(process_heap(), 0, block, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTaskMemFree(block: *mut u8) {
    if !block.is_null() {
        unsafe { HeapFree(process_heap(), 0, block) };
    }
}

// --- Identificadores ---

/// `GUID`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Guid {
    first: u32,
    second: u16,
    third: u16,
    rest: [u8; 8],
}

impl From<u128> for Guid {
    /// With the parts in the order in which they are written.
    fn from(value: u128) -> Self {
        Self {
            first: (value >> 96) as u32,
            second: (value >> 80) as u16,
            third: (value >> 64) as u16,
            rest: (value as u64).to_be_bytes(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateGuid(target: *mut Guid) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let mut bytes = [0; 16];
    comun::random::fill(&mut bytes);
    // SAFETY: they have the same size and any combination of bits is valid.
    let mut guid: Guid = unsafe { core::mem::transmute(bytes) };
    guid.third = guid.third & 0x0FFF | 0x4000; // version 4: random
    guid.rest[0] = guid.rest[0] & 0x3F | 0x80;
    unsafe { *target = guid };
    S_OK
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`, with its null.
const GUID_TEXT: usize = 39;

fn guid_text(guid: &Guid) -> [u16; GUID_TEXT] {
    let mut text = [0; GUID_TEXT];
    let mut at = 0;
    let mut put = |c: u8| {
        text[at] = c as u16;
        at += 1;
    };
    let digits = |value: u64, count: u32, put: &mut dyn FnMut(u8)| {
        for index in (0..count).rev() {
            put(b"0123456789ABCDEF"[(value >> (index * 4)) as usize & 15]);
        }
    };
    put(b'{');
    digits(guid.first as u64, 8, &mut put);
    put(b'-');
    digits(guid.second as u64, 4, &mut put);
    put(b'-');
    digits(guid.third as u64, 4, &mut put);
    put(b'-');
    for (index, &byte) in guid.rest.iter().enumerate() {
        if index == 2 {
            put(b'-');
        }
        digits(byte as u64, 2, &mut put);
    }
    put(b'}');
    text
}

/// Returns how many characters it has written, or zero if they do not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromGUID2(
    guid: *const Guid,
    target: *mut u16,
    size: i32,
) -> i32 {
    if size < GUID_TEXT as i32 {
        return 0;
    }
    let text = guid_text(unsafe { &*guid });
    unsafe { target.copy_from_nonoverlapping(text.as_ptr(), GUID_TEXT) };
    GUID_TEXT as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromCLSID(guid: *const Guid, target: *mut *mut u16) -> i32 {
    const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
    let block = CoTaskMemAlloc(GUID_TEXT * 2).cast();
    unsafe {
        *target = block;
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        StringFromGUID2(guid, block, GUID_TEXT as i32);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromIID(guid: *const Guid, target: *mut *mut u16) -> i32 {
    unsafe { StringFromCLSID(guid, target) }
}
