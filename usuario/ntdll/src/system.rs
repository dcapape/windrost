//! What a program asks about the system, and the variants with more options of functions that
//! already exist.

use crate::path::from_pointer;
use crate::rtl::{RtlGetLastWin32Error, RtlSetLastWin32Error};
use crate::strings::BUFFER_TOO_SMALL;
use crate::syscalls::{
    NtAllocateVirtualMemory, NtClose, NtCreateSection, NtDuplicateObject, NtSetTimer,
};
use comun::nt::{ObjectAttributes, Status};

const THIS_PROCESS: u64 = u64::MAX;

// --- Which Windows it is ---

/// `NtProductWinNt`: neither a server nor a domain controller.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNtProductType(target: *mut u32) -> u8 {
    const WORKSTATION: u32 = 1;
    unsafe { *target = WORKSTATION };
    1
}

/// The same as in `GetVersionExW`: no special edition.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetSuiteMask() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlIsMultiUsersInSessionSku() -> u8 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetActiveConsoleId() -> u32 {
    comun::nt::SESSION
}

/// It is only for the system: nobody notes it down.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetConsoleSessionForegroundProcessId() -> u64 {
    0
}

/// Which of those registers of the processor can be used.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetEnabledExtendedFeatures(wanted: u64) -> u64 {
    // SAFETY: it has no requirements.
    wanted & unsafe { kernel32!("GetEnabledXStateFeatures" as fn() -> u64)() }
}

/// The name, in ANSI, of a group of functions such as `api-ms-win-core-file-l1-1-0`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsApiSetImplemented(name: *const u8) -> Status {
    const NOT_PRESENT: Status = Status(0xC000_0482);
    match unsafe { kernel32!("IsApiSetImplemented" as fn(*const u8) -> i32)(name) } {
        0 => NOT_PRESENT,
        _ => Status::SUCCESS,
    }
}

/// The checks that are asked for a component when testing it: none.
#[unsafe(no_mangle)]
pub extern "system" fn RtlQueryValidationRunlevel(_component: u64) -> u32 {
    0
}

/// If what changes is kept apart from Windows, as in some editions.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsStateSeparationEnabled() -> u8 {
    0
}

/// Where each thing has been moved with that separation. As there is none, it is where it always
/// was, which the program says. The sizes are in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetPersistedStateLocation(
    _source: *const u16,
    _custom: *const u16,
    default: *const u16,
    kind: u32,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
) -> Status {
    const KINDS: u32 = 2;
    if kind >= KINDS {
        return Status::INVALID_PARAMETER;
    }
    if default.is_null() {
        return Status::OBJECT_NAME_NOT_FOUND;
    }
    unsafe {
        let path = from_pointer(default);
        let bytes = size_of_val(path) as u32 + 2;
        if let Some(needed) = needed.as_mut() {
            *needed = bytes;
        }
        if target.is_null() || size < bytes {
            return Status::BUFFER_OVERFLOW;
        }
        target.copy_from(path.as_ptr(), path.len());
        *target.add(path.len()) = 0;
    }
    Status::SUCCESS
}

// --- With more options ---

/// `INIT_ONCE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlRunOnceInitialize(once: *mut u64) {
    unsafe { *once = 0 };
}

/// None of the extra parameters is there: ranges of addresses, nodes, partitions.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAllocateVirtualMemoryEx(
    process: u64,
    base: *mut u64,
    size: *mut u64,
    kind: u32,
    protection: u32,
    _parameters: u64,
    count: u32,
) -> Status {
    match count {
        0 => unsafe { NtAllocateVirtualMemory(process, base, 0, size, kind, protection) },
        _ => Status::NOT_SUPPORTED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateSectionEx(
    section: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    size: *const i64,
    protection: u32,
    kind: u32,
    file: u64,
    _parameters: u64,
    count: u32,
) -> Status {
    match count {
        0 => unsafe { NtCreateSection(section, access, attributes, size, protection, kind, file) },
        _ => Status::NOT_SUPPORTED,
    }
}

/// Only the warning that some memory is going to be used, which is always there.
#[unsafe(no_mangle)]
pub extern "system" fn NtSetInformationVirtualMemory(
    _process: u64,
    class: u32,
    count: u64,
    ranges: u64,
    options: *const u32,
    size: u32,
) -> Status {
    const PREFETCH: u32 = 0;
    if class != PREFETCH {
        return Status::NOT_SUPPORTED;
    }
    if count == 0 || ranges == 0 || options.is_null() || size != 4 {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    match unsafe { options.read_unaligned() } {
        0 => Status::SUCCESS,
        _ => Status::INVALID_PARAMETER,
    }
}

/// `TIMER_SET_COALESCABLE_TIMER_INFO`.
#[repr(C)]
pub struct Timer {
    due: i64,
    routine: u64,
    context: u64,
    /// If it can wake up the machine, why.
    wakes: u64,
    period: u32,
    /// How late it can be: it is always on time.
    delay: u32,
    before: *mut u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetTimerEx(
    timer: u64,
    class: u32,
    options: *const Timer,
    size: u32,
) -> Status {
    const COALESCABLE: u32 = 0;
    if class != COALESCABLE {
        return Status::INVALID_INFO_CLASS;
    }
    if (size as usize) < size_of::<Timer>() {
        return Status::INFO_LENGTH_MISMATCH;
    }
    unsafe {
        let options = &*options;
        let (due, wakes) = (&raw const options.due, (options.wakes != 0) as u8);
        let period = options.period as i32;
        NtSetTimer(
            timer,
            due,
            options.routine,
            options.context,
            wakes,
            period,
            options.before,
        )
    }
}

/// That its name disappears when the last one is closed, which is what always happens here.
#[unsafe(no_mangle)]
pub extern "system" fn NtMakeTemporaryObject(handle: u64) -> Status {
    const SAME_ACCESS: u32 = 2;
    let mut copy = 0;
    // SAFETY: if the handle is not valid, the kernel rejects it.
    unsafe {
        let copied = NtDuplicateObject(
            THIS_PROCESS,
            handle,
            THIS_PROCESS,
            &mut copy,
            0,
            0,
            SAME_ACCESS,
        );
        match copied.is_success() {
            true => NtClose(copy),
            false => copied,
        }
    }
}

// --- Domain names and composed letters ---

/// Without changing the last Win32 error. That of the call is returned.
fn with_error<T>(call: impl FnOnce() -> T) -> (T, u32) {
    let before = RtlGetLastWin32Error();
    RtlSetLastWin32Error(0);
    let result = call();
    let error = RtlGetLastWin32Error();
    RtlSetLastWin32Error(before);
    (result, error)
}

type Convert = unsafe extern "system" fn(u32, *const u16, i32, *mut u16, i32) -> i32;

/// Those of `kernel32` return the size; these leave it in `size`. With zero, it is only measured.
unsafe fn convert(
    call: Convert,
    kind: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: *mut i32,
) -> Status {
    const INSUFFICIENT_BUFFER: u32 = 122;
    const INVALID_NAME: u32 = 123;
    const NO_TRANSLATION: u32 = 1113;
    unsafe {
        let Some(size) = size.as_mut() else {
            return Status::INVALID_PARAMETER;
        };
        let (count, error) = with_error(|| call(kind, source, length, target, *size));
        match error {
            0 => {
                *size = count;
                Status::SUCCESS
            }
            INSUFFICIENT_BUFFER => {
                *size = with_error(|| call(kind, source, length, core::ptr::null_mut(), 0)).0;
                BUFFER_TOO_SMALL
            }
            INVALID_NAME => Status(0xC000_0716), // STATUS_INVALID_IDN_NORMALIZATION
            NO_TRANSLATION => {
                // Where it is.
                *size = count.saturating_neg();
                Status(0xC000_0717) // STATUS_NO_UNICODE_TRANSLATION
            }
            _ => Status::INVALID_PARAMETER,
        }
    }
}

macro_rules! conversions {
    ($($name:ident = $old:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            kind: u32,
            source: *const u16,
            length: i32,
            target: *mut u16,
            size: *mut i32,
        ) -> Status {
            let call = kernel32!($old as fn(u32, *const u16, i32, *mut u16, i32) -> i32);
            unsafe { convert(call, kind, source, length, target, size) }
        }
    )* };
}

conversions! {
    RtlIdnToAscii = "IdnToAscii";
    RtlIdnToNameprepUnicode = "IdnToNameprepUnicode";
    RtlIdnToUnicode = "IdnToUnicode";
    RtlNormalizeString = "NormalizeString";
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsNormalizedString(
    form: u32,
    source: *const u16,
    length: i32,
    result: *mut u8,
) -> Status {
    let check = kernel32!("IsNormalizedString" as fn(u32, *const u16, i32) -> i32);
    const NO_TRANSLATION: u32 = 1113;
    unsafe {
        let (is_normalized, error) = with_error(|| check(form, source, length));
        *result = (is_normalized != 0) as u8;
        match error {
            0 => Status::SUCCESS,
            NO_TRANSLATION => Status(0xC000_0717),
            _ => Status::INVALID_PARAMETER,
        }
    }
}
