//! Messages for the debugger, the levels that are shown, and what only administrators change in
//! the whole system.

use crate::bridge::{as_status, status_of};
use crate::exception::RtlRaiseException;
use crate::rights::need;
use crate::syscalls::{NtObjectControl, NtSetSystemTime};
use crate::{loader, peb};
use alloc::vec::Vec;
use comun::nt::{ExceptionRecord, Status, control, system};
use comun::privilege;
use core::arch::naked_asm;
use core::ffi::CStr;
use core::ptr;

/// `DBG_PRINTEXCEPTION_C` and `DBG_PRINTEXCEPTION_WIDE_C`: if nobody looks at them, nothing
/// happens.
pub const MESSAGE: u32 = 0x4001_0006;
pub const WIDE_MESSAGE: u32 = 0x4001_000A;

pub fn is_being_debugged() -> bool {
    const BEING_DEBUGGED: u64 = 0xFF << 16;
    // SAFETY: the block of the process is always valid.
    unsafe { (*peb()).flags & BEING_DEBUGGED != 0 }
}

/// What `DbgPrint` writes in at most 512 bytes, without its zero.
unsafe fn compose(prefix: &[u8], format: *const u8, arguments: *const u64) -> Vec<u8> {
    const MOST: usize = 512;
    type Print = unsafe extern "C" fn(*mut u8, usize, *const u8, *const u64) -> i32;
    let mut text = prefix.to_vec();
    text.truncate(MOST);
    let before = text.len();
    let library: Vec<u16> = "msvcrt.dll".encode_utf16().collect();
    let name = comun::nt::UnicodeString {
        length: library.len() as u16 * 2,
        maximum_length: library.len() as u16 * 2,
        buffer: library.as_ptr().cast_mut(),
    };
    let mut module = 0;
    // SAFETY: the name is valid during the call.
    unsafe { loader::LdrLoadDll(ptr::null(), ptr::null_mut(), &name, &mut module) };
    let print = loader::from_loaded("msvcrt.dll", c"_vsnprintf");
    if print == 0 {
        return text;
    }
    text.resize(MOST, 0);
    // SAFETY: it is that function, and it does not write beyond the end. If it does not fit, it
    // gives a negative number and fills everything.
    let written = unsafe {
        let print: Print = core::mem::transmute(print);
        print(
            text.as_mut_ptr().add(before),
            MOST - before,
            format,
            arguments,
        )
    };
    if let Ok(written) = usize::try_from(written) {
        text.truncate(before + written);
    }
    text
}

unsafe fn print(
    prefix: &[u8],
    component: u32,
    level: u32,
    format: *const u8,
    arguments: *const u64,
) -> Status {
    // Without a debugger there is nobody to read it.
    if DbgQueryDebugFilterState(component, level) != Status(1) || !is_being_debugged() {
        return Status::SUCCESS;
    }
    let mut text = unsafe { compose(prefix, format, arguments) };
    text.push(0);
    write(&text);
    Status::SUCCESS
}

/// Something that ends in a zero, for whoever debugs this program.
pub fn write(text: &[u8]) {
    if !is_being_debugged() {
        return;
    }
    let mut record = ExceptionRecord {
        code: MESSAGE,
        ..ExceptionRecord::default()
    };
    record.parameter_count = 2;
    record.parameters[..2].copy_from_slice(&[text.len() as u64, text.as_ptr() as u64]);
    // SAFETY: the text is valid while the exception is handled.
    unsafe { RtlRaiseException(&mut record) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vDbgPrintEx(
    component: u32,
    level: u32,
    format: *const u8,
    arguments: *const u64,
) -> Status {
    unsafe { print(&[], component, level, format, arguments) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vDbgPrintExWithPrefix(
    prefix: *const u8,
    component: u32,
    level: u32,
    format: *const u8,
    arguments: *const u64,
) -> Status {
    let prefix = match prefix.is_null() {
        true => c"",
        // SAFETY: the caller guarantees that it ends in a zero.
        false => unsafe { CStr::from_ptr(prefix.cast()) },
    };
    unsafe { print(prefix.to_bytes(), component, level, format, arguments) }
}

/// The arguments that follow the format are left in the stack, one after another, as a `va_list`
/// has them. It is always shown.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn DbgPrint(format: *const u8) -> Status {
    naked_asm!(
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], r8",
        "mov [rsp + 32], r9",
        "mov r8, rcx",
        "lea r9, [rsp + 16]",
        "mov ecx, -1",
        "xor edx, edx",
        "jmp {}",
        sym vDbgPrintEx,
    )
}

#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn DbgPrintEx(component: u32, level: u32, format: *const u8) -> Status {
    naked_asm!(
        "mov [rsp + 32], r9",
        "lea r9, [rsp + 32]",
        "jmp {}",
        sym vDbgPrintEx,
    )
}

// --- Which messages are shown ---

#[unsafe(no_mangle)]
pub extern "system" fn DbgQueryDebugFilterState(component: u32, level: u32) -> Status {
    let (component, level) = (component as u64, level as u64);
    // SAFETY: no pointer is passed to it.
    unsafe { NtObjectControl(control::QUERY_FILTER, component, level, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn NtQueryDebugFilterState(component: u32, level: u32) -> Status {
    DbgQueryDebugFilterState(component, level)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtSetDebugFilterState(component: u32, level: u32, is_on: u8) -> Status {
    let (component, level) = (component as u64, level as u64);
    // SAFETY: no pointer is passed to it.
    unsafe { NtObjectControl(control::SET_FILTER, component, level, is_on as u64, 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgSetDebugFilterState(component: u32, level: u32, is_on: u8) -> Status {
    NtSetDebugFilterState(component, level, is_on)
}

// --- The whole system ---

/// The debugger of the kernel, which has to be chosen when the machine starts. Here there is none.
#[unsafe(no_mangle)]
pub extern "system" fn NtSystemDebugControl(
    _command: u32,
    _input: *const u8,
    _input_size: u32,
    _output: *mut u8,
    _output_size: u32,
    _needed: *mut u32,
) -> Status {
    const DEBUGGER_INACTIVE: Status = Status(0xC000_0354);
    // As in Windows, this is said before looking at the privilege.
    DEBUGGER_INACTIVE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetSystemInformation(
    class: u32,
    data: *const u8,
    size: u32,
) -> Status {
    const TIME_OF_DAY: u32 = 3;
    const FILE_CACHE: u32 = 21;
    const PRIORITY_SEPARATION: u32 = 39;
    const MEMORY_LISTS: u32 = 80;
    match class {
        // SYSTEM_SET_TIME_ADJUST_INFORMATION: how much each tick adds, and whether to stop doing it.
        system::TIME_ADJUSTMENT => {
            if size != 8 || data.is_null() {
                return Status::INFO_LENGTH_MISMATCH;
            }
            // SAFETY: the caller guarantees that size.
            let (rate, is_right) = unsafe { (data.cast::<u32>().read_unaligned(), *data.add(4)) };
            let rate = match (rate, is_right) {
                (_, 1..) => 0,
                (0, _) => return Status::INVALID_PARAMETER,
                (rate, 0) => rate as u64,
            };
            // SAFETY: no pointer is passed to it.
            unsafe { NtObjectControl(control::SET_CLOCK_RATE, rate, 0, 0, 0, 0) }
        }
        TIME_OF_DAY if size == 8 && !data.is_null() => {
            let now = unsafe { data.cast::<i64>().read_unaligned() };
            unsafe { NtSetSystemTime(&now, ptr::null_mut()) }
        }
        FILE_CACHE => unsafe { set_file_cache(data, size) },
        MEMORY_LISTS => {
            /// `MemoryPurgeStandbyList` and `MemoryPurgeLowPriorityStandbyList`.
            const PURGES: [u32; 2] = [4, 5];
            if let Err(error) = need(privilege::PROFILE_SINGLE_PROCESS) {
                return error;
            }
            if size != 4 || data.is_null() {
                return Status::INFO_LENGTH_MISMATCH;
            }
            // What is not used by any program is only the cache of the disk.
            // SAFETY: the caller guarantees that size, and the kernel gets no pointers.
            unsafe {
                match PURGES.contains(&data.cast::<u32>().read_unaligned()) {
                    true => NtObjectControl(control::EMPTY_FILE_CACHE, 0, 0, 0, 0, 0),
                    false => Status::NOT_SUPPORTED,
                }
            }
        }
        // What the kernel decides by itself, and cannot be told.
        PRIORITY_SEPARATION => {
            let needed = privilege::TCB;
            need(needed).err().unwrap_or(Status::NOT_SUPPORTED)
        }
        _ => Status::INVALID_INFO_CLASS,
    }
}

/// `SYSTEM_FILECACHE_INFORMATION`, or the one of before, which ends in the largest size. It only has a
/// largest size: the cache gives its memory to whoever needs it.
///
/// # Safety
/// The data has that size.
unsafe fn set_file_cache(data: *const u8, size: u32) -> Status {
    const LEAST: usize = 24;
    const MOST: usize = 32;
    const FLAGS: usize = 60;
    const HARD_LEAST: u32 = 4;
    if data.is_null() || (size as usize) < MOST + 8 {
        return Status::INFO_LENGTH_MISMATCH;
    }
    // SAFETY: they are within the size.
    let (least, most, flags) = unsafe {
        let flags = match size as usize > FLAGS {
            true => data.add(FLAGS).cast::<u32>().read_unaligned(),
            false => 0,
        };
        let number = |at: usize| data.add(at).cast::<u64>().read_unaligned();
        (number(LEAST), number(MOST), flags)
    };
    if let Err(error) = need(privilege::INCREASE_QUOTA) {
        return error;
    }
    // SAFETY: no pointer is passed to it.
    unsafe {
        // Both of them like this only empty it.
        if (least, most) == (u64::MAX, u64::MAX) {
            return NtObjectControl(control::EMPTY_FILE_CACHE, 0, 0, 0, 0, 0);
        }
        if flags & HARD_LEAST != 0 {
            return Status::NOT_SUPPORTED;
        }
        if least > most {
            return Status::INVALID_PARAMETER;
        }
        NtObjectControl(control::LIMIT_FILE_CACHE, most, 0, 0, 0, 0)
    }
}

/// The name of a language by its number, with its null.
fn name_of(number: u32) -> Option<[u16; 85]> {
    let find = kernel32!("LCIDToLocaleName" as fn(u32, *mut u16, i32, u32) -> i32);
    let mut name = [0; 85];
    // SAFETY: the size is that of the text.
    let length = unsafe { find(number, name.as_mut_ptr(), name.len() as i32, 0) };
    (length > 1).then_some(name)
}

/// It only notes the number: see `locale_numbers.rs` in `kernel32`.
#[unsafe(no_mangle)]
pub extern "system" fn NtSetDefaultLocale(of_user: u8, number: u32) -> Status {
    let set = kernel32!("MiosSetLocaleNumber" as fn(u8, u32) -> u32);
    // SAFETY: it takes no pointers.
    status_of(unsafe { set(of_user, number) })
}

/// The language in which the user wants to see the programs. Those already open do not change.
#[unsafe(no_mangle)]
pub extern "system" fn NtSetDefaultUILanguage(language: u16) -> Status {
    const NO_MORE_ENTRIES: Status = Status(0x8000_001A);
    if language == 0 {
        return NO_MORE_ENTRIES;
    }
    // As in Windows, nothing happens with that of no language.
    let Some(name) = name_of(language as u32) else {
        return Status::SUCCESS;
    };
    let mut names = [0_u16; 87];
    names[..name.len()].copy_from_slice(&name);
    let choose = kernel32!("MiosSetUserLanguages" as fn(*const u16) -> i32);
    as_status(|| unsafe { choose(names.as_ptr()) })
}
