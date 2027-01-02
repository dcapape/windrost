//! `wow64.dll` of windrost: what lets 32-bit programs run. Such a program is in a process where
//! everything is below 2 GB, with the same 64-bit DLLs as the others. This one is between both:
//! `gateway.rs` changes the mode of the processor at each call and `convert.rs` the arguments, which
//! `signatures.txt` describes. What cannot be done that way is in `own.rs` and `crt.rs`.
//!
//! `ntdll.dll` loads it when it sees what the program is, and only uses `wow64_hooks`.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

comun::runtime!(|info| report(&alloc::format!("wow64: {info}")));

mod com;
mod convert;
mod crt;
mod cxx;
mod exports;
mod gateway;
mod lists;
mod messages;
mod native;
mod own;
mod printf;
mod seh;
mod sheets;
mod signatures;
mod sync;
mod thread;

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use comun::nt::{Context, ExceptionRecord, Status, UnicodeString};
use comun::user::Lock;
use comun::wow64::Hooks;
use core::ffi::{CStr, c_char};

extern crate alloc;

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn NtAllocateVirtualMemory(
        process: u64,
        base: *mut u64,
        zero_bits: u64,
        size: *mut u64,
        kind: u32,
        protection: u32,
    ) -> Status;
    pub fn NtReadVirtualMemory(
        process: u64,
        address: u64,
        buffer: u64,
        length: u64,
        read: *mut u64,
    ) -> Status;
    pub fn RtlSetLastWin32Error(error: u32);
    fn LdrGetDllHandle(
        path: *const u16,
        flags: *const u32,
        name: *const UnicodeString,
        base: *mut u64,
    ) -> Status;
    fn LdrGetProcedureAddress(
        base: u64,
        name: *const AnsiString,
        ordinal: u32,
        address: *mut u64,
    ) -> Status;
    pub fn NtContinue(context: *const Context, alert: u8) -> Status;
    pub fn NtRaiseException(
        record: *const ExceptionRecord,
        context: *const Context,
        first: u8,
    ) -> Status;
    pub fn RtlWaitOnAddress(
        address: *const u8,
        undesired: *const u8,
        size: usize,
        timeout: *const i64,
    ) -> Status;
    pub fn RtlWakeAddressAll(address: *const u8);
    pub fn RtlWakeAddressSingle(address: *const u8);
    pub fn RtlExitUserProcess(status: u32) -> !;
    fn NtDisplayString(text: *const UnicodeString) -> Status;
}

/// `STRING`.
#[repr(C)]
struct AnsiString {
    length: u16,
    maximum_length: u16,
    buffer: *const u8,
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_wow64(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// An address of this process, which are all below 2 GB.
pub fn low(address: u64) -> u32 {
    address as u32
}

/// Reads at a 32-bit address.
pub unsafe fn read<T: Copy>(at: u32) -> T {
    unsafe { (at as u64 as *const T).read_unaligned() }
}

pub unsafe fn write<T>(at: u32, value: T) {
    unsafe { (at as u64 as *mut T).write_unaligned(value) }
}

/// A text without its end.
pub unsafe fn bytes<'a>(at: u32) -> &'a [u8] {
    unsafe { CStr::from_ptr(at as u64 as *const c_char).to_bytes() }
}

/// A function of a 64-bit DLL that is loaded, or zero.
pub fn function(library: &str, name: &'static str) -> u64 {
    static KNOWN: Lock<BTreeMap<&str, u64>> = Lock::new(BTreeMap::new());
    if let Some(&known) = KNOWN.lock().get(name) {
        return known;
    }
    let mut wide: alloc::vec::Vec<u16> = library.encode_utf16().collect();
    let text = UnicodeString {
        length: wide.len() as u16 * 2,
        maximum_length: wide.len() as u16 * 2,
        buffer: wide.as_mut_ptr(),
    };
    let symbol = AnsiString {
        length: name.len() as u16,
        maximum_length: name.len() as u16,
        buffer: name.as_ptr(),
    };
    let (mut base, mut address) = (0, 0);
    // SAFETY: the texts are valid during the calls.
    unsafe {
        LdrGetDllHandle(core::ptr::null(), core::ptr::null(), &text, &mut base);
        if base != 0 {
            LdrGetProcedureAddress(base, &symbol, 0, &mut address);
        }
    }
    if address != 0 {
        KNOWN.lock().insert(name, address);
    }
    address
}

/// Calls a 64-bit function, or nothing if it is missing: then, zero.
pub unsafe fn call(target: u64, arguments: &[u64]) -> u64 {
    if target == 0 {
        return 0;
    }
    let mut float = 0.0;
    unsafe { gateway::call_64(target, arguments.as_ptr(), arguments.len(), &mut float) }
}

/// The same with a function of `kernel32.dll`.
pub unsafe fn kernel32(name: &'static str, arguments: &[u64]) -> u64 {
    unsafe { call(function("kernel32.dll", name), arguments) }
}

pub fn fail(error: u32) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { RtlSetLastWin32Error(error) };
    0
}

/// Explains something on the console.
pub fn report(text: &str) {
    let mut text: alloc::vec::Vec<u16> = text.encode_utf16().chain([13, 10]).collect();
    let text = UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_mut_ptr(),
    };
    // SAFETY: the text is valid during the call.
    unsafe { NtDisplayString(&text) };
}

unsafe extern "system" fn link(name: *const c_char, address: u64) -> u32 {
    let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return 0;
    };
    link_name(name, address)
}

/// Address for 32-bit code of a function or variable, or zero if it is not known how to call it.
pub fn link_name(name: &str, address: u64) -> u32 {
    static NAMES: Lock<BTreeMap<String, &'static str>> = Lock::new(BTreeMap::new());
    let name: &'static str = *NAMES
        .lock()
        .entry(name.to_string())
        .or_insert_with(|| name.to_string().leak());
    if let Some((own, places)) = own::find(name) {
        return gateway::to_own(address, name, own, places);
    }
    if let Some(found) = crt::link(name, address) {
        return found;
    }
    match native::function(name).or_else(|| signatures::function(name)) {
        Some(signature) if address != 0 => gateway::to_function(address, name, signature),
        _ => 0,
    }
}

/// The functions of a 32-bit DLL that Windows looks for by their name.
unsafe extern "system" fn export(name: *const c_char, address: u64) -> u64 {
    let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return address;
    };
    match native::export(name) {
        Some((shape, _)) => gateway::trampoline(low(address), shape),
        None => address,
    }
}

unsafe extern "system" fn plain(address: u64) -> u32 {
    signatures::parse("-", "S").map_or(0, |one| gateway::to_function(address, "", one))
}

/// What `ntdll.dll` uses.
#[unsafe(no_mangle)]
pub extern "system" fn wow64_hooks(hooks: &mut Hooks) {
    *hooks = Hooks {
        link,
        plain,
        attach: thread::attach,
        detach: thread::detach,
        add_tls: thread::add_tls,
        notify: thread::notify,
        run: thread::run,
        dispatch: seh::dispatch_hook,
        export,
        gate: gateway::gate_range(),
    };
}
