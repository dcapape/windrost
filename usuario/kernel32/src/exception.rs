use crate::Bool;
use crate::native::*;
use comun::nt::{Context, ExceptionRecord};
use core::arch::global_asm;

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

forward!("RtlCaptureStackBackTrace" "RtlCaptureContext" "RtlUnwindEx" "RtlUnwind" "RtlRestoreContext" "RtlVirtualUnwind"
    "RtlLookupFunctionEntry" "RtlAddFunctionTable" "RtlDeleteFunctionTable" "RtlInstallFunctionTableCallback" "RtlPcToFileHeader"
    "__C_specific_handler");

#[unsafe(no_mangle)]
pub extern "system" fn IsDebuggerPresent() -> Bool {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OutputDebugStringW(_text: *const u16) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OutputDebugStringA(_text: *const u8) {}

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
    pointer
}

#[unsafe(no_mangle)]
pub extern "system" fn DecodePointer(pointer: u64) -> u64 {
    pointer
}
