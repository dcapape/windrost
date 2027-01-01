//! The privileges of the credentials: which ones there are, which ones a program has and turning
//! them on. Which ones each level has is in `comun::privilege`, and the kernel keeps them.

use crate::native::NtTokenControl;
use crate::text::{copy_text, wide};
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::token as operation;
use comun::privilege::{self, ENABLED, ENABLED_BY_DEFAULT, REMOVED};
use core::ptr;

const NOACCESS: u32 = 998;
const NO_SUCH_PRIVILEGE: u32 = 1313;
/// `SE_PRIVILEGE_USED_FOR_ACCESS`.
const USED: u32 = 0x8000_0000;
/// Bytes of a `LUID_AND_ATTRIBUTES`, which is only aligned to four.
const EACH: usize = 12;

/// The ones there are and the ones that are on, a bit for each. `None`, with the error already
/// set, if the credentials are not valid.
pub fn held(token: u64) -> Option<[u64; 2]> {
    ask(token, false)
}

/// Whoever is going to adjust them does not need to be able to look at the credentials.
fn ask(token: u64, is_to_adjust: bool) -> Option<[u64; 2]> {
    let mut bits = [0; 2];
    let at = &raw mut bits as u64;
    // SAFETY: the kernel checks the handle.
    let done =
        check(unsafe { NtTokenControl(operation::PRIVILEGES, token, at, is_to_adjust.into()) });
    (done != FALSE).then_some(bits)
}

/// Turns some on, others off, and takes away others for good.
pub fn change(token: u64, changes: [u64; 3]) -> Bool {
    let at = &raw const changes as u64;
    // SAFETY: as before.
    check(unsafe { NtTokenControl(operation::ADJUST_PRIVILEGES, token, at, 0) })
}

/// Whether this thread has it on.
pub fn is_on(number: u32) -> bool {
    held(operation::IN_USE).is_some_and(|[_, enabled]| enabled >> number & 1 != 0)
}

fn numbers(bits: u64) -> impl Iterator<Item = u32> {
    (0..u64::BITS).filter(move |number| bits >> number & 1 != 0)
}

/// `TOKEN_PRIVILEGES` with those, each one with the state given.
fn list(bits: u64, state: impl Fn(u32) -> u32) -> Vec<u8> {
    let mut data = bits.count_ones().to_le_bytes().to_vec();
    for number in numbers(bits) {
        data.extend((number as u64).to_le_bytes());
        data.extend(state(number).to_le_bytes());
    }
    data
}

fn state(number: u32, enabled: u64, level: u32) -> u32 {
    let is_in = |bits: u64| bits >> number & 1 != 0;
    let default = if is_in(privilege::enabled_at_start(level)) {
        ENABLED_BY_DEFAULT
    } else {
        0
    };
    default | if is_in(enabled) { ENABLED } else { 0 }
}

/// What `GetTokenInformation` says about them.
pub fn information(token: u64, level: u32) -> Option<Vec<u8>> {
    let [present, enabled] = held(token)?;
    Some(list(present, |number| state(number, enabled, level)))
}

/// The entries of a `TOKEN_PRIVILEGES` or `PRIVILEGE_SET`, after its header.
///
/// # Safety
/// The list has to have that many.
pub unsafe fn entries(list: *const u8, count: u32) -> Vec<(u64, u32)> {
    let one = |at: usize| unsafe {
        let entry = list.add(at * EACH);
        (
            entry.cast::<u64>().read_unaligned(),
            entry.add(8).cast::<u32>().read_unaligned(),
        )
    };
    (0..count as usize).map(one).collect()
}

pub fn bit(luid: u64) -> u64 {
    if luid < 64 { 1 << luid } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AdjustTokenPrivileges(
    token: u64,
    disable_all: Bool,
    new: *const u8,
    size: u32,
    old: *mut u8,
    needed: *mut u32,
) -> Bool {
    const NOT_ALL_ASSIGNED: u32 = 1300;
    if !old.is_null() && needed.is_null() {
        return fail(NOACCESS);
    }
    // Those of before are only told to whoever can look at them.
    let Some([present, enabled]) = ask(token, old.is_null()) else {
        return FALSE;
    };
    let (mut on, mut off, mut gone, mut missing) = (0, 0, 0, 0);
    if disable_all != FALSE {
        off = enabled;
    } else if !new.is_null() {
        let given = unsafe { entries(new.add(4), new.cast::<u32>().read_unaligned()) };
        for (luid, how) in given {
            let bit = bit(luid);
            match how {
                _ if bit & present == 0 => missing += 1,
                how if how & REMOVED != 0 => gone |= bit,
                how if how & ENABLED != 0 => on |= bit,
                _ => off |= bit,
            }
        }
    }
    // Only those that really change are told.
    let changed = on & !enabled | off & enabled;
    if !old.is_null() {
        let was = |number: u32| {
            if enabled >> number & 1 != 0 {
                ENABLED
            } else {
                0
            }
        };
        let data = list(changed, was);
        unsafe {
            *needed = data.len() as u32;
            if (size as usize) < data.len() {
                return fail(error::INSUFFICIENT_BUFFER);
            }
            old.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
    }
    if change(token, [on, off, gone]) == FALSE {
        return FALSE;
    }
    SetLastError(if missing > 0 { NOT_ALL_ASSIGNED } else { 0 });
    TRUE
}

/// `PRIVILEGE_SET`: how many, whether all are needed, and each one with its options, where the ones
/// that have been used are written down.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PrivilegeCheck(
    token: u64,
    wanted: *mut u32,
    result: *mut Bool,
) -> Bool {
    const ALL_NECESSARY: u32 = 1;
    if wanted.is_null() || result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let Some([_, enabled]) = held(token) else {
        return FALSE;
    };
    unsafe {
        let [count, control] = wanted.cast::<[u32; 2]>().read();
        let start = wanted.add(2).cast::<u8>();
        let given = entries(start, count);
        let mut found = 0;
        for (at, (luid, how)) in given.iter().enumerate() {
            if bit(*luid) & enabled != 0 {
                found += 1;
                let state = start.add(at * EACH + 8).cast::<u32>();
                state.write_unaligned(how | USED);
            }
        }
        *result = match control & ALL_NECESSARY {
            0 => found > 0 || count == 0,
            _ => found == count,
        } as Bool;
    }
    TRUE
}

unsafe fn value(name: String, target: *mut u64) -> Bool {
    match privilege::number(&name) {
        Some(number) if !target.is_null() => {
            unsafe { target.write_unaligned(number as u64) };
            TRUE
        }
        Some(_) => fail(NOACCESS),
        None => fail(NO_SUCH_PRIVILEGE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeValueW(
    _system: *const u16,
    name: *const u16,
    target: *mut u64,
) -> Bool {
    unsafe { value(String::from_utf16_lossy(wide(name)), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeValueA(
    _system: *const u8,
    name: *const u8,
    target: *mut u64,
) -> Bool {
    if name.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let name = unsafe { core::ffi::CStr::from_ptr(name.cast()) };
    unsafe { value(name.to_string_lossy().into_owned(), target) }
}

/// The size comes in with the zero at the end and goes out without it, unless it does not fit.
unsafe fn give<T: Copy + Default>(text: &[T], target: *mut T, size: *mut u32) -> Bool {
    if size.is_null() {
        return fail(NOACCESS);
    }
    unsafe {
        let room = if target.is_null() { 0 } else { *size };
        *size = copy_text(text, target, room);
        if *size as usize > text.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

fn name_of(luid: *const u64) -> Option<String> {
    let luid = unsafe { luid.as_ref() }.map(|luid| unsafe { ptr::read_unaligned(luid) })?;
    let (name, _) = privilege::name(u32::try_from(luid).ok()?)?;
    Some(format!("Se{name}Privilege"))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeNameW(
    _system: *const u16,
    luid: *const u64,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    match name_of(luid) {
        Some(name) => {
            let name: Vec<u16> = name.encode_utf16().collect();
            unsafe { give(&name, target, size) }
        }
        None => fail(NO_SUCH_PRIVILEGE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeNameA(
    _system: *const u8,
    luid: *const u64,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    match name_of(luid) {
        Some(name) => unsafe { give(name.as_bytes(), target, size) },
        None => fail(NO_SUCH_PRIVILEGE),
    }
}

const SPANISH: u32 = 0x0C0A;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeDisplayNameW(
    _system: *const u16,
    name: *const u16,
    target: *mut u16,
    size: *mut u32,
    language: *mut u32,
) -> Bool {
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    match privilege::number(&name).and_then(privilege::name) {
        Some((_, text)) => {
            if !language.is_null() {
                unsafe { *language = SPANISH };
            }
            let text: Vec<u16> = text.encode_utf16().collect();
            unsafe { give(&text, target, size) }
        }
        None => fail(NO_SUCH_PRIVILEGE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupPrivilegeDisplayNameA(
    _system: *const u8,
    name: *const u8,
    target: *mut u8,
    size: *mut u32,
    language: *mut u32,
) -> Bool {
    if name.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let name = unsafe { core::ffi::CStr::from_ptr(name.cast()) }.to_string_lossy();
    match privilege::number(&name).and_then(privilege::name) {
        Some((_, text)) => {
            if !language.is_null() {
                unsafe { *language = SPANISH };
            }
            // Those letters are the same in the code page of Western Europe.
            let text: Vec<u8> = text.chars().map(|letter| letter as u8).collect();
            unsafe { give(&text, target, size) }
        }
        None => fail(NO_SUCH_PRIVILEGE),
    }
}
