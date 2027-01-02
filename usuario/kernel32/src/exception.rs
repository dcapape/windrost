use crate::Bool;
use crate::native::*;
use crate::text::{WideCharToMultiByte, wide};
use alloc::vec;
use comun::nt::{Context, ExceptionRecord};
use core::arch::global_asm;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

const MAX_PARAMETERS: u32 = 15;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RaiseException(
    code: u32,
    flags: u32,
    count: u32,
    parameters: *const u64,
) {
    let mut record = ExceptionRecord {
        code,
        flags: flags & 1,
        ..ExceptionRecord::default()
    };
    if !parameters.is_null() {
        record.parameter_count = count.min(MAX_PARAMETERS);
        let count = record.parameter_count as usize;
        let source = unsafe { core::slice::from_raw_parts(parameters, count) };
        record.parameters[..count].copy_from_slice(source);
    }
    unsafe { RtlRaiseException(&mut record) };
}

#[unsafe(no_mangle)]
pub extern "system" fn SetUnhandledExceptionFilter(filter: u64) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { RtlSetUnhandledExceptionFilter(filter) }
}

/// What Windows would do without a filter: let the process end.
#[unsafe(no_mangle)]
pub extern "system" fn UnhandledExceptionFilter(_pointers: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn AddVectoredExceptionHandler(first: u32, handler: u64) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { RtlAddVectoredExceptionHandler(first, handler) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveVectoredExceptionHandler(handler: u64) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { RtlRemoveVectoredExceptionHandler(handler) }
}

#[unsafe(no_mangle)]
pub extern "system" fn AddVectoredContinueHandler(first: u32, handler: u64) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { RtlAddVectoredContinueHandler(first, handler) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveVectoredContinueHandler(handler: u64) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { RtlRemoveVectoredContinueHandler(handler) }
}

// These depend on who calls them, so they cannot go through another function: the export table
// forwards to those of `ntdll`.
macro_rules! forward {
    ($($name:literal)*) => {
        global_asm!(
            ".section .drectve,\"yn\"",
            $(concat!(".ascii \" -export:", $name, "=ntdll.", $name, "\""),)*
            ".text",
        );
    };
}

forward!("RtlCompareMemory" "RtlCaptureStackBackTrace" "RtlCaptureContext" "RtlUnwindEx" "RtlUnwind" "RtlRestoreContext" "RtlVirtualUnwind"
    "RtlLookupFunctionEntry" "RtlAddFunctionTable" "RtlDeleteFunctionTable" "RtlInstallFunctionTableCallback" "RtlPcToFileHeader"
    "__C_specific_handler");

#[unsafe(no_mangle)]
pub extern "system" fn IsDebuggerPresent() -> Bool {
    // SAFETY: the block of the process is always valid.
    unsafe { ((*peb()).flags >> 16 & 0xFF != 0) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OutputDebugStringW(text: *const u16) {
    let text = unsafe { wide(text) };
    // As much as three bytes each.
    let mut narrow = vec![0_u8; text.len() * 3 + 1];
    let (length, room) = (text.len() as i32, narrow.len() as i32 - 1);
    let place = narrow.as_mut_ptr();
    unsafe {
        WideCharToMultiByte(
            0,
            0,
            text.as_ptr(),
            length,
            place,
            room,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    unsafe { OutputDebugStringA(narrow.as_ptr()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OutputDebugStringA(text: *const u8) {
    const MESSAGE: u32 = 0x4001_0006;
    if IsDebuggerPresent() == 0 || text.is_null() {
        return;
    }
    // SAFETY: the text ends in a zero, as the caller guarantees.
    unsafe {
        let length = core::ffi::CStr::from_ptr(text.cast()).count_bytes() as u64 + 1;
        RaiseException(MESSAGE, 0, 2, [length, text as u64].as_ptr());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DebugBreak() {
    // SAFETY: it raises an exception, which is what is requested.
    unsafe { core::arch::asm!("int3") };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RaiseFailFastException(
    _record: *const ExceptionRecord,
    _context: *const Context,
    _flags: u32,
) -> ! {
    // SAFETY: it is the Windows way of terminating on the spot (`__fastfail`).
    unsafe { core::arch::asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EncodePointer(pointer: u64) -> u64 {
    hide(pointer, own_secret())
}

#[unsafe(no_mangle)]
pub extern "system" fn DecodePointer(pointer: u64) -> u64 {
    reveal(pointer, own_secret())
}

/// Those that every program understands, as long as the computer is not restarted.
#[unsafe(no_mangle)]
pub extern "system" fn EncodeSystemPointer(pointer: u64) -> u64 {
    hide(pointer, shared_secret())
}

#[unsafe(no_mangle)]
pub extern "system" fn DecodeSystemPointer(pointer: u64) -> u64 {
    reveal(pointer, shared_secret())
}

/// So that whoever can write in the memory of a program does not know what to write.
fn hide(pointer: u64, secret: u64) -> u64 {
    (pointer ^ secret).rotate_right(secret as u32 & 63)
}

fn reveal(pointer: u64, secret: u64) -> u64 {
    pointer.rotate_left(secret as u32 & 63) ^ secret
}

/// The one of this program: it is chosen the first time.
fn own_secret() -> u64 {
    static SECRET: AtomicU64 = AtomicU64::new(0);
    match SECRET.load(Ordering::Relaxed) {
        0 => {
            let new = comun::random::next() | 1;
            let before = SECRET.compare_exchange(0, new, Ordering::Relaxed, Ordering::Relaxed);
            before.map_or_else(|before| before, |_| new)
        }
        secret => secret,
    }
}

/// The one of the page that all programs share.
fn shared_secret() -> u64 {
    const COOKIE: *const u32 = 0x7FFE_0330 as *const u32;
    // SAFETY: the kernel puts that page in every program.
    let secret = unsafe { COOKIE.read_volatile() } as u64;
    secret << 32 | secret
}
