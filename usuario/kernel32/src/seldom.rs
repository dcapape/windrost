//! Functions that very few programs ask for: single-byte versions, shutting down the machine, and
//! queries about things windrost does not have.

use crate::locale::Locale;
use crate::process::{CreateProcessA, ProcessInformation, StartupInfo};
use crate::regions::{
    CurrencyFormat, FindNLSStringEx, GetCurrencyFormatW, GetNumberFormatW, NumberFormat,
    calendar_text,
};
use crate::text::{pointer, to_wide};
use crate::{Bool, FALSE, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Context, ContextExtension, ExtendedRegisters, Status};
use core::ptr;

// --- `advapi32` ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessAsUserA(
    _token: u64,
    program: *const u8,
    line: *const u8,
    process_security: u64,
    thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u8,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        CreateProcessA(
            program,
            line,
            process_security,
            thread_security,
            inherit,
            flags,
            variables,
            directory,
            startup,
            result,
        )
    }
}

/// Shutting down the machine needs a privilege that nobody has (see `AdjustTokenPrivileges`).
const NO_PRIVILEGE: u32 = 5;

#[unsafe(no_mangle)]
pub extern "system" fn InitiateShutdownW(
    _machine: u64,
    _message: u64,
    _seconds: u32,
    _flags: u32,
    _reason: u32,
) -> u32 {
    NO_PRIVILEGE
}

macro_rules! no_shutdown {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail(NO_PRIVILEGE)
        }
    )* };
}

no_shutdown! { InitiateSystemShutdownA InitiateSystemShutdownW }

/// The passwords and data of the security authority. `LsaOpenPolicy` never gives a handle, so
/// whatever they bring is not one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaQueryInformationPolicy(
    _policy: u64,
    _class: u32,
    target: *mut u64,
) -> Status {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    Status::INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaRetrievePrivateData(
    _policy: u64,
    _name: u64,
    target: *mut u64,
) -> Status {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    Status::INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaAddAccountRights(_: u64, _: u64, _: u64, _: u32) -> Status {
    Status::INVALID_HANDLE
}

/// Privileges have no number, so none has a name.
macro_rules! no_privileges {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            const NO_SUCH_PRIVILEGE: u32 = 1313;
            fail(NO_SUCH_PRIVILEGE)
        }
    )* };
}

no_privileges! { LookupPrivilegeNameA LookupPrivilegeNameW }

#[unsafe(no_mangle)]
pub extern "system" fn IsTokenRestricted(_token: u64) -> Bool {
    SetLastError(0);
    FALSE
}

/// The disk is FAT: there are no encrypted files.
#[unsafe(no_mangle)]
pub extern "system" fn DecryptFileW(_name: *const u16, _reserved: u32) -> Bool {
    fail(error::NOT_SUPPORTED)
}

/// Counters provided by the program itself: it has not been allowed to start providing them.
#[unsafe(no_mangle)]
pub extern "system" fn PerfCreateInstance(_: u64, _: u64, _: u64, _: u32) -> u64 {
    fail(error::NOT_SUPPORTED) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn PerfDeleteInstance(_: u64, _: u64) -> u32 {
    error::INVALID_PARAMETER
}

// --- Idiomas ---

#[unsafe(no_mangle)]
pub extern "system" fn EnumCalendarInfoW(
    callback: extern "system" fn(*mut u16) -> Bool,
    locale: u32,
    _calendar: u32,
    kind: u32,
) -> Bool {
    let Some(text) = calendar_text(Locale::by_number_or_english(locale), kind) else {
        return fail(error::INVALID_FLAGS);
    };
    let mut text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    callback(text.as_mut_ptr());
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumCalendarInfoExEx(
    callback: extern "system" fn(*mut u16, u32, *mut u16, u64) -> Bool,
    locale: *const u16,
    _calendar: u32,
    _reserved: u64,
    kind: u32,
    context: u64,
) -> Bool {
    const GREGORIAN: u32 = 1;
    let Some(locale) = (unsafe { Locale::by_name(locale) }) else {
        return fail(error::INVALID_PARAMETER);
    };
    let Some(text) = calendar_text(locale, kind) else {
        return fail(error::INVALID_FLAGS);
    };
    let mut text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    callback(text.as_mut_ptr(), GREGORIAN, ptr::null_mut(), context);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumUILanguagesW(
    callback: extern "system" fn(*mut u16, u64) -> Bool,
    flags: u32,
    context: u64,
) -> Bool {
    /// The names instead of the numbers.
    const NAMES: u32 = 8;
    let language = if flags & NAMES != 0 {
        "es-ES\0"
    } else {
        "0C0A\0"
    };
    let mut language: Vec<u16> = language.encode_utf16().collect();
    callback(language.as_mut_ptr(), context);
    TRUE
}

/// The languages written with the same characters: only Western Europe.
const WESTERN: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn IsValidLanguageGroup(group: u32, _flags: u32) -> Bool {
    (group == WESTERN) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemLanguageGroupsW(
    callback: extern "system" fn(u32, *mut u16, *mut u16, u32, i64) -> Bool,
    _flags: u32,
    context: i64,
) -> Bool {
    const INSTALLED: u32 = 1;
    let text = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (mut number, mut name) = (text("1"), text("Europa occidental y Estados Unidos"));
    callback(
        WESTERN,
        number.as_mut_ptr(),
        name.as_mut_ptr(),
        INSTALLED,
        context,
    );
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindNLSString(
    _locale: u32,
    flags: u32,
    source: *const u16,
    source_length: i32,
    value: *const u16,
    value_length: i32,
    found: *mut i32,
) -> i32 {
    unsafe {
        let locale = ptr::null();
        FindNLSStringEx(
            locale,
            flags,
            source,
            source_length,
            value,
            value_length,
            found,
            0,
            0,
            0,
        )
    }
}

/// What a function gives in two-byte characters, in single-byte ones. Without room, the size.
unsafe fn narrowed(
    value: *const u8,
    target: *mut u8,
    size: i32,
    convert: impl Fn(*const u16, *mut u16, i32) -> i32,
) -> i32 {
    const LONGEST: usize = 512;
    let mut text = [0; LONGEST];
    unsafe {
        let value = to_wide(value);
        let length = convert(pointer(&value), text.as_mut_ptr(), LONGEST as i32);
        if length == 0 {
            return 0;
        }
        let text = String::from_utf16_lossy(&text[..length as usize]);
        if size == 0 {
            return text.len() as i32;
        }
        if target.is_null() || (size as usize) < text.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        text.len() as i32
    }
}

/// Custom formats carry single-byte texts: only the language's own is handled.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatA(
    locale: u32,
    flags: u32,
    value: *const u8,
    format: *const NumberFormat,
    target: *mut u8,
    size: i32,
) -> i32 {
    if !format.is_null() {
        return fail(error::NOT_SUPPORTED);
    }
    let convert = |value, target, size| unsafe {
        GetNumberFormatW(locale, flags, value, ptr::null(), target, size)
    };
    unsafe { narrowed(value, target, size, convert) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatA(
    locale: u32,
    flags: u32,
    value: *const u8,
    format: *const CurrencyFormat,
    target: *mut u8,
    size: i32,
) -> i32 {
    if !format.is_null() {
        return fail(error::NOT_SUPPORTED);
    }
    let convert = |value, target, size| unsafe {
        GetCurrencyFormatW(locale, flags, value, ptr::null(), target, size)
    };
    unsafe { narrowed(value, target, size, convert) }
}

// --- The rest ---

/// Memory above 64 KiB stopped being different with 32 bits.
#[unsafe(no_mangle)]
pub extern "system" fn IsBadHugeReadPtr(address: u64, size: usize) -> Bool {
    crate::remote::IsBadReadPtr(address, size)
}

/// Where a file is looked for first: always in the system folders, which is the safe choice.
#[unsafe(no_mangle)]
pub extern "system" fn SetSearchPathMode(flags: u32) -> Bool {
    const SAFE: u32 = 1;
    const UNSAFE: u32 = 0x1_0000;
    match flags & (SAFE | UNSAFE) {
        SAFE => TRUE,
        UNSAFE => fail(NO_PRIVILEGE),
        _ => fail(error::INVALID_PARAMETER),
    }
}

/// Prepares a place for the registers of a thread, with the AVX ones if they are asked for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeContext(
    buffer: *mut u8,
    flags: u32,
    target: *mut *mut Context,
    size: *mut u32,
) -> Bool {
    // The registers go aligned to 64, and with them the context: the rest is of fixed size.
    const REGISTERS: usize =
        (size_of::<Context>() + size_of::<ContextExtension>()).next_multiple_of(64);
    let is_extended = flags & Context::EXTENDED == Context::EXTENDED;
    let (all, alignment) = match is_extended {
        true => (REGISTERS + size_of::<ExtendedRegisters>(), 64),
        false => (size_of::<Context>(), align_of::<Context>()),
    };
    let needed = (all + alignment - 1) as u32;
    if size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if is_extended && !crate::system::has_avx() {
        return fail(error::NOT_SUPPORTED);
    }
    unsafe {
        let room = size.replace(needed);
        if buffer.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        let context = buffer.add(buffer.align_offset(alignment));
        context.write_bytes(0, all);
        let context = context.cast::<Context>();
        (*context).flags = flags;
        if is_extended {
            let extension = context.add(1).cast::<ContextExtension>();
            *extension = ContextExtension::new(REGISTERS);
        }
        *target = context;
    }
    TRUE
}

/// Copies the requested groups of registers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyContext(
    target: *mut Context,
    flags: u32,
    source: *mut Context,
) -> Bool {
    const CONTROL: u32 = 1;
    const INTEGERS: u32 = 2;
    const SEGMENTS: u32 = 4;
    const FLOATING: u32 = 8;
    const DEBUG: u32 = 0x10;
    const RSP: usize = Context::RSP;
    if target.is_null() || source.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if flags & Context::EXTENDED == Context::EXTENDED {
        match unsafe { (extended(target), extended(source)) } {
            (Some(target), Some(source)) => {
                (target.mask, target.high) = (source.mask, source.high);
            }
            _ => return fail(error::INVALID_PARAMETER),
        }
    }
    let (target, source) = unsafe { (&mut *target, &*source) };
    let has = |group| flags & group != 0;
    if has(CONTROL) {
        (target.cs, target.ss) = (source.cs, source.ss);
        (target.rip, target.rflags) = (source.rip, source.rflags);
        target.registers[RSP] = source.registers[RSP];
    }
    if has(INTEGERS) {
        let own = target.registers[RSP];
        target.registers = source.registers;
        target.registers[RSP] = if has(CONTROL) {
            source.registers[RSP]
        } else {
            own
        };
    }
    if has(SEGMENTS) {
        (target.ds, target.es) = (source.ds, source.es);
        (target.fs, target.gs) = (source.fs, source.gs);
    }
    if has(FLOATING) {
        (target.mxcsr, target.float) = (source.mxcsr, source.float);
    }
    if has(DEBUG) {
        target.debug = source.debug;
    }
    target.flags |= flags;
    TRUE
}

/// The AVX registers of a context, if it has a place for them.
unsafe fn extended<'a>(context: *mut Context) -> Option<&'a mut ExtendedRegisters> {
    // SAFETY: the caller guarantees that it is one of `InitializeContext` or of an exception, and
    // then what the flag announces comes after it.
    unsafe {
        if !(*context).is_extended() {
            return None;
        }
        let extension = context.add(1).cast::<ContextExtension>();
        let distance = (*extension).registers()? as isize;
        Some(&mut *extension.byte_offset(distance).cast())
    }
}

/// `CONTEXT_FLOATING_POINT`, and the bits of the x87 and SSE registers, which go with it.
const FLOATING_POINT: u32 = 0x10_0008;
const LEGACY_FEATURES: u64 = 3;

/// Where some registers are in a context: the x87 ones, the SSE ones or the upper halves of the AVX
/// ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocateXStateFeature(
    context: *mut Context,
    feature: u32,
    length: *mut u32,
) -> *mut u8 {
    const SSE_REGISTERS: usize = 0xA0;
    let found = unsafe {
        let float = (&raw mut (*context).float).cast::<u8>();
        match feature {
            0 => (float, SSE_REGISTERS),
            1 => (float.add(SSE_REGISTERS), 0x100),
            2 => match extended(context) {
                Some(registers) => (
                    (&raw mut registers.high).cast(),
                    size_of_val(&registers.high),
                ),
                None => return ptr::null_mut(),
            },
            _ => return ptr::null_mut(),
        }
    };
    if !length.is_null() {
        unsafe { *length = found.1 as u32 };
    }
    found.0
}

/// Which registers of a context are set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetXStateFeaturesMask(context: *mut Context, mask: *mut u64) -> Bool {
    unsafe {
        let legacy = match (*context).flags & FLOATING_POINT == FLOATING_POINT {
            true => LEGACY_FEATURES,
            false => 0,
        };
        *mask = legacy | extended(context).map_or(0, |registers| registers.mask);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetXStateFeaturesMask(context: *mut Context, mask: u64) -> Bool {
    unsafe {
        let rest = mask & !LEGACY_FEATURES;
        match extended(context) {
            Some(registers) => registers.mask = rest & ExtendedRegisters::AVX,
            None if rest != 0 => return FALSE,
            None => {}
        }
        if mask & LEGACY_FEATURES != 0 {
            (*context).flags |= FLOATING_POINT;
        }
    }
    TRUE
}
