//! Environment variables: a list of `NOMBRE=valor` ending in an empty text.

use crate::native::parameters;
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::FIRST_PROGRAM;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering};

const EQUALS: u16 = b'=' as u16;

static LOCK: Lock<()> = Lock::new(());

/// What the kernel gives to the programs it opens itself, such as the desktop. It is empty in those
/// that others open, and once the program has changed its own variables.
static FIRST: Lock<Vec<u16>> = Lock::new(Vec::new());

/// Length of a list, with the final null.
unsafe fn block_length(block: *const u16) -> usize {
    let mut length = 0;
    loop {
        let variable = unsafe { wide(block.add(length)) };
        length += variable.len() + 1;
        if variable.is_empty() {
            return length;
        }
    }
}

/// Copy of the whole list, with the final null.
pub fn block() -> Vec<u16> {
    let _guard = LOCK.lock();
    // SAFETY: the kernel sets the list, and it is only changed with the lock.
    unsafe {
        let start = (*parameters()).environment.cast_const();
        core::slice::from_raw_parts(start, block_length(start)).to_vec()
    }
}

/// Copy of the list given by a program.
pub unsafe fn copy(start: *const u16) -> Vec<u16> {
    unsafe { core::slice::from_raw_parts(start, block_length(start)).to_vec() }
}

/// The same, if it is not in UTF-16.
pub unsafe fn copy_narrow(mut next: *const u8) -> Vec<u16> {
    let mut block = Vec::new();
    loop {
        let variable = unsafe { to_wide(next) };
        block.extend(&variable);
        if variable.len() <= 1 {
            return block;
        }
        next = unsafe { next.add(crate::text::lstrlenA(next) as usize + 1) };
    }
}

fn upper(c: u16) -> u16 {
    match c {
        c @ 0x61..=0x7A => c - 0x20,
        c => c,
    }
}

fn has_name(variable: &[u16], name: &[u16]) -> bool {
    // Some start with "=", like the folders of each drive.
    let equals = variable.iter().skip(1).position(|&c| c == EQUALS);
    equals.is_some_and(|at| {
        let found = &variable[..at + 1];
        found.len() == name.len() && found.iter().zip(name).all(|(&a, &b)| upper(a) == upper(b))
    })
}

fn variables(block: &[u16]) -> impl Iterator<Item = &[u16]> {
    block.split(|&c| c == 0).take_while(|v| !v.is_empty())
}

fn value_in(block: &[u16], name: &[u16]) -> Option<Vec<u16>> {
    variables(block)
        .find(|variable| has_name(variable, name))
        .map(|variable| variable[name.len() + 1..].to_vec())
}

pub fn find(name: &[u16]) -> Option<Vec<u16>> {
    let value = value_in(&block(), name);
    if value.is_none() {
        fail(error::ENVVAR_NOT_FOUND);
    }
    value
}

/// Empty values give zero, so it must be possible to tell them from an error.
fn found<T: Copy + Default>(value: &[T], buffer: *mut T, size: u32) -> u32 {
    SetLastError(0);
    // SAFETY: guaranteed by the caller of the exported function.
    unsafe { copy_text(value, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableW(
    name: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    find(unsafe { wide(name) }).map_or(0, |value| found(&value, buffer, size))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableA(
    name: *const u8,
    buffer: *mut u8,
    size: u32,
) -> u32 {
    let name = unsafe { to_wide(name) };
    find(unsafe { wide(pointer(&name)) }).map_or(0, |value| {
        found(String::from_utf16_lossy(&value).as_bytes(), buffer, size)
    })
}

/// The list with a variable changed, or without it.
fn changed(old: &[u16], name: &[u16], value: Option<&[u16]>) -> Vec<u16> {
    let mut list: Vec<&[u16]> = variables(old).filter(|v| !has_name(v, name)).collect();
    let variable;
    if let Some(value) = value {
        variable = [name, &[EQUALS], value].concat();
        list.push(&variable);
        // Windows keeps them sorted.
        let key = |v: &[u16]| -> Vec<u16> {
            let end = v.iter().skip(1).position(|&c| c == EQUALS);
            v[..end.map_or(v.len(), |i| i + 1)]
                .iter()
                .map(|&c| upper(c))
                .collect()
        };
        list.sort_by_key(|v| key(v));
    }
    let mut new: Vec<u16> = Vec::new();
    for variable in list {
        new.extend(variable);
        new.push(0);
    }
    new.push(0);
    new
}

/// Puts a list in place of the current one.
fn replace(new: Vec<u16>) {
    /// Whether the current list is from here or was set by the kernel.
    static OWNED: AtomicBool = AtomicBool::new(false);
    let new = new.leak().as_mut_ptr();
    let _guard = LOCK.lock();
    // SAFETY: nobody else uses the list while the lock is held.
    unsafe {
        let old = core::mem::replace(&mut (*parameters()).environment, new);
        if OWNED.swap(true, Ordering::Relaxed) {
            crate::memory::HeapFree(comun::user::process_heap(), 0, old.cast());
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> Bool {
    let name = unsafe { wide(name) };
    if name.is_empty() || name[1..].contains(&EQUALS) {
        return fail(error::INVALID_PARAMETER);
    }
    let value = (!value.is_null()).then(|| unsafe { wide(value) });
    let old = block();
    // Removing one that is not there is not a failure.
    if value.is_some() || value_in(&old, name).is_some() {
        FIRST.lock().clear();
        replace(changed(&old, name, value));
    }
    TRUE
}

/// The variables for a program that inherits those of this one. The desktop gives what is now
/// saved, as in Windows: otherwise, what is changed would not be seen until the next boot.
pub fn inherited() -> Vec<u16> {
    let first = FIRST.lock().clone();
    match first.is_empty() {
        true => block(),
        false => with_saved(&first),
    }
}

/// Those of a program that is confined with that token: what it writes goes to its folder, the only
/// one where it can.
pub fn confined(token: u64) -> Vec<u16> {
    let mut block = inherited();
    let data = crate::container::data_of(token).unwrap_or_default();
    let package = comun::access::Confined(&data).package();
    if let Some(folder) = crate::container::folder_of(package) {
        let temporary: Vec<u16> = r"\Temp".encode_utf16().collect();
        let temporary = [&folder[..], &temporary].concat();
        for (name, value) in [
            ("LOCALAPPDATA", &folder),
            ("TEMP", &temporary),
            ("TMP", &temporary),
        ] {
            let name: Vec<u16> = name.encode_utf16().collect();
            block = changed(&block, &name, Some(value));
        }
    }
    block
}

/// In the programs opened by the kernel, which knows nothing about the registry, adds the variables
/// saved in it. The others inherit them.
pub fn start() {
    let name: Vec<u16> = FIRST_PROGRAM.encode_utf16().collect();
    let given = block();
    if value_in(&given, &name).is_some() {
        let first = changed(&given, &name, None);
        replace(with_saved(&first));
        *FIRST.lock() = first;
    }
}

/// The list with what is saved in the registry: first that of the computer and then that of the
/// user, which wins. The `PATH` has all of it.
fn with_saved(block: &[u16]) -> Vec<u16> {
    const SEMICOLON: u16 = b';' as u16;
    let path: Vec<u16> = "PATH".encode_utf16().collect();
    let mut result = block.to_vec();
    for saved in crate::registry::read_environment() {
        // The ones that mention others go after them.
        let (expanded, plain): (Vec<_>, Vec<_>) = saved.into_iter().partition(|one| one.expands);
        for one in plain.into_iter().chain(expanded) {
            if one.name.is_empty() || one.name.contains(&EQUALS) || one.name.contains(&0) {
                continue;
            }
            let mut value = match one.expands {
                true => expanded_with(&one.value, |name| value_in(&result, name)),
                false => one.value,
            };
            if has_name(&[&one.name[..], &[EQUALS]].concat(), &path) {
                let mut all = value_in(&result, &path).unwrap_or_default();
                for part in value.split(|&c| c == SEMICOLON) {
                    let is_same = |other: &[u16]| {
                        other.len() == part.len()
                            && other.iter().zip(part).all(|(&a, &b)| upper(a) == upper(b))
                    };
                    if !part.is_empty() && !all.split(|&c| c == SEMICOLON).any(is_same) {
                        all.push(SEMICOLON);
                        all.extend(part);
                    }
                }
                value = all;
            }
            result = changed(&result, &one.name, Some(&value));
        }
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentVariableA(name: *const u8, value: *const u8) -> Bool {
    let (name, value) = unsafe { (to_wide(name), to_wide(value)) };
    unsafe { SetEnvironmentVariableW(pointer(&name), pointer(&value)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsW() -> *mut u16 {
    block().leak().as_mut_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeEnvironmentStringsW(block: *mut u16) -> Bool {
    unsafe { crate::memory::HeapFree(comun::user::process_heap(), 0, block.cast()) }
}

/// The variables with which a program of that user would start, and what is now saved in the
/// registry.
pub fn of_token(token: u64) -> Vec<u16> {
    let is_own = |who: &crate::security::Who| {
        // What a program of the system sees in the registry is of whoever has signed in.
        let own = crate::security::who();
        who.user == own.user && own.level < comun::nt::integrity::SYSTEM
    };
    match crate::security::who_of(token).filter(|who| !is_own(who)) {
        Some(who) => {
            let first = FIRST.lock().clone();
            let first = if first.is_empty() { block() } else { first };
            // What the registry of that user has is added when the program is opened.
            let name: Vec<u16> = FIRST_PROGRAM.encode_utf16().collect();
            let one = [b'1' as u16];
            changed(
                &crate::accounts::variables_of(&who, first),
                &name,
                Some(&one),
            )
        }
        None => with_saved(&inherited()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnvironmentBlock(
    target: *mut *mut u16,
    token: u64,
    _inherit: Bool,
) -> Bool {
    let block = of_token(token);
    unsafe { *target = block.leak().as_mut_ptr() };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DestroyEnvironmentBlock(block: *mut u16) -> Bool {
    unsafe { FreeEnvironmentStringsW(block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStrings() -> *mut u8 {
    let text = String::from_utf16_lossy(&block());
    text.into_bytes().leak().as_mut_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsA() -> *mut u8 {
    GetEnvironmentStrings()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeEnvironmentStringsA(block: *mut u8) -> Bool {
    unsafe { crate::memory::HeapFree(comun::user::process_heap(), 0, block) }
}

/// Replaces `%NOMBRE%` with its value, if it has one.
fn expanded_with(source: &[u16], find: impl Fn(&[u16]) -> Option<Vec<u16>>) -> Vec<u16> {
    const PERCENT: u16 = b'%' as u16;
    let mut rest = source;
    let mut result = Vec::new();
    while let Some(start) = rest.iter().position(|&c| c == PERCENT) {
        result.extend(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.iter().position(|&c| c == PERCENT);
        match end.and_then(|end| Some((end, find(&after[..end])?))) {
            Some((end, value)) => {
                result.extend(value);
                rest = &after[end + 1..];
            }
            None => {
                result.push(PERCENT);
                rest = after;
            }
        }
    }
    result.extend(rest);
    result
}

/// The same as `ExpandEnvironmentStringsW`, with the variables of another user.
///
/// # Safety
/// `source` ends in a null, and `buffer` has that size.
pub unsafe fn expand_for(token: u64, source: *const u16, buffer: *mut u16, size: u32) -> u32 {
    let block = of_token(token);
    let find = |name: &[u16]| {
        let same = |one: &[u16]| {
            let lower = |text: &[u16]| alloc::string::String::from_utf16_lossy(text).to_lowercase();
            lower(one) == lower(name)
        };
        block.split(|&unit| unit == 0).find_map(|one| {
            let at = one.iter().skip(1).position(|&unit| unit == b'=' as u16)? + 1;
            same(&one[..at]).then(|| one[at + 1..].to_vec())
        })
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let result = expanded_with(wide(source), find);
        copy_text(&result, buffer, size);
        result.len() as u32 + 1
    }
}

/// Counts the final null in the result.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsW(
    source: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    let result = expanded_with(unsafe { wide(source) }, find);
    unsafe { copy_text(&result, buffer, size) };
    result.len() as u32 + 1
}
