//! The environment variables: those of the program, which `kernel32` keeps, and lists apart. A list
//! has texts of the form `NAME=value`, each ending in null, and one more null at the end.

use crate::bridge::as_status;
use crate::path::from_pointer as wide;
use crate::path::units;
use crate::strings::upper;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::ptr;

const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
const VARIABLE_NOT_FOUND: Status = Status(0xC000_0100);
const EQUALS: u16 = b'=' as u16;
const PERCENT: u16 = b'%' as u16;

fn free(block: *mut u8) {
    unsafe { crate::heap::RtlFreeHeap(comun::user::process_heap(), 0, block) };
}

fn new_block(text: &[u16]) -> *mut u16 {
    let heap = comun::user::process_heap();
    let block = unsafe { crate::heap::RtlAllocateHeap(heap, 0, size_of_val(text)) }.cast::<u16>();
    if !block.is_null() {
        unsafe { block.copy_from_nonoverlapping(text.as_ptr(), text.len()) };
    }
    block
}

unsafe fn split(mut list: *const u16) -> Vec<Vec<u16>> {
    let mut variables = Vec::new();
    loop {
        let one = unsafe { wide(list) };
        if one.is_empty() {
            return variables;
        }
        variables.push(one.to_vec());
        list = unsafe { list.add(one.len() + 1) };
    }
}

/// The variables of a list or, if it is null, those of the program.
unsafe fn variables(list: *const u16) -> Vec<Vec<u16>> {
    if !list.is_null() {
        return unsafe { split(list) };
    }
    let copy = unsafe { kernel32!("GetEnvironmentStringsW" as fn() -> *mut u16)() };
    let found = unsafe { split(copy) };
    free(copy.cast());
    found
}

fn joined(variables: &[Vec<u16>]) -> Vec<u16> {
    let mut list: Vec<u16> = Vec::new();
    for one in variables {
        list.extend(one);
        list.push(0);
    }
    if variables.is_empty() {
        list.push(0);
    }
    list.push(0);
    list
}

/// Where the value starts. The names of the folders of each drive start with an equals sign.
fn value_at(variable: &[u16]) -> usize {
    let equals = variable.iter().skip(1).position(|&unit| unit == EQUALS);
    equals.map_or(variable.len(), |at| at + 2)
}

fn compare(a: &[u16], b: &[u16]) -> core::cmp::Ordering {
    let units = |name: &[u16]| name.iter().map(|&unit| upper(unit)).collect::<Vec<_>>();
    units(a).cmp(&units(b))
}

fn name_of(variable: &[u16]) -> &[u16] {
    &variable[..value_at(variable).saturating_sub(1).min(variable.len())]
}

fn find<'a>(variables: &'a [Vec<u16>], name: &[u16]) -> Option<&'a [u16]> {
    let mut all = variables.iter();
    let found = all.find(|one| compare(name_of(one), name).is_eq())?;
    Some(&found[value_at(found)..])
}

/// A new list, empty or with those of the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateEnvironment(inherit: u8, target: *mut *mut u16) -> Status {
    let list = match inherit {
        0 => Vec::new(),
        _ => unsafe { variables(ptr::null()) },
    };
    let block = new_block(&joined(&list));
    if block.is_null() {
        return Status::NO_MEMORY;
    }
    unsafe { *target = block };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyEnvironment(list: *mut u16) -> Status {
    free(list.cast());
    Status::SUCCESS
}

/// The list becomes that of the program, which keeps a copy. If they ask for the old one, they have
/// to free it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCurrentEnvironment(
    list: *mut u16,
    old: *mut *mut u16,
) -> Status {
    unsafe {
        let before = kernel32!("GetEnvironmentStringsW" as fn() -> *mut u16)();
        let set = kernel32!("SetEnvironmentStringsW" as fn(*const u16) -> i32);
        let status = as_status(|| set(list));
        if status.is_success() && !old.is_null() {
            *old = before;
        } else {
            free(before.cast());
        }
        if status.is_success() {
            free(list.cast());
        }
        status
    }
}

/// Without a value, it is deleted. The list of the caller may move.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetEnvironmentVariable(
    list: *mut *mut u16,
    name: *const UnicodeString,
    value: *const UnicodeString,
) -> Status {
    let name = unsafe { units(&*name) };
    if name.is_empty() || name[1..].contains(&EQUALS) {
        return Status::INVALID_PARAMETER;
    }
    let value = (!value.is_null()).then(|| unsafe { units(&*value) });
    if list.is_null() {
        let set = kernel32!("SetEnvironmentVariableW" as fn(*const u16, *const u16) -> i32);
        let name = [name, &[0]].concat();
        let value = value.map(|value| [value, &[0]].concat());
        let value = value.as_ref().map_or(ptr::null(), |value| value.as_ptr());
        return as_status(|| unsafe { set(name.as_ptr(), value) });
    }
    let mut all = unsafe { split(*list) };
    let before = all.len();
    all.retain(|one| compare(name_of(one), name).is_ne());
    match value {
        Some(value) => {
            let mut at = all.iter();
            let at = at.position(|one| compare(name_of(one), name).is_gt());
            let new = [name, &[EQUALS], value].concat();
            all.insert(at.unwrap_or(all.len()), new);
        }
        None if all.len() == before => return VARIABLE_NOT_FOUND,
        None => {}
    }
    let block = new_block(&joined(&all));
    if block.is_null() {
        return Status::NO_MEMORY;
    }
    unsafe { free(core::mem::replace(&mut *list, block).cast()) };
    Status::SUCCESS
}

/// Lengths in characters. If it does not fit, the one given counts the final null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryEnvironmentVariable(
    list: *const u16,
    name: *const u16,
    name_length: usize,
    value: *mut u16,
    room: usize,
    length: *mut usize,
) -> Status {
    let name = unsafe { core::slice::from_raw_parts(name, name_length) };
    let all = unsafe { variables(list) };
    let Some(found) = find(&all, name) else {
        return VARIABLE_NOT_FOUND;
    };
    unsafe {
        if room <= found.len() || value.is_null() {
            *length = found.len() + 1;
            return BUFFER_TOO_SMALL;
        }
        value.copy_from_nonoverlapping(found.as_ptr(), found.len());
        *value.add(found.len()) = 0;
        *length = found.len();
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryEnvironmentVariable_U(
    list: *const u16,
    name: *const UnicodeString,
    value: *mut UnicodeString,
) -> Status {
    let all = unsafe { variables(list) };
    let Some(found) = find(&all, unsafe { units(&*name) }) else {
        return VARIABLE_NOT_FOUND;
    };
    unsafe { fill(&mut *value, found) }
}

/// Leaves a text in the buffer of a string, with its null if there is room for it.
unsafe fn fill(target: &mut UnicodeString, text: &[u16]) -> Status {
    let bytes = size_of_val(text);
    target.length = bytes.min(0xFFFE) as u16;
    if bytes > target.maximum_length as usize {
        return BUFFER_TOO_SMALL;
    }
    unsafe {
        let buffer = target.buffer;
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        if bytes + 2 <= target.maximum_length as usize {
            *buffer.add(text.len()) = 0;
        }
    }
    Status::SUCCESS
}

/// Puts the values of the `%NAMES%`. Those that do not exist stay as they were.
fn expanded(all: &[Vec<u16>], mut text: &[u16]) -> Vec<u16> {
    let mut new = Vec::new();
    while let Some(start) = text.iter().position(|&unit| unit == PERCENT) {
        new.extend(&text[..start]);
        text = &text[start..];
        let end = text[1..].iter().position(|&unit| unit == PERCENT);
        let Some(end) = end else { break };
        match find(all, &text[1..end + 1]) {
            Some(value) => {
                new.extend(value);
                text = &text[end + 2..];
            }
            // The second sign can start another name.
            None => {
                new.extend(&text[..end + 1]);
                text = &text[end + 1..];
            }
        }
    }
    new.extend(text);
    new
}

/// The length needed counts the final null, in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExpandEnvironmentStrings_U(
    list: *const u16,
    source: *const UnicodeString,
    target: *mut UnicodeString,
    needed: *mut u32,
) -> Status {
    unsafe {
        let mut text = expanded(&variables(list), units(&*source));
        text.push(0);
        let bytes = size_of_val(text.as_slice());
        if !needed.is_null() {
            *needed = bytes as u32;
        }
        if bytes > (*target).maximum_length as usize {
            return BUFFER_TOO_SMALL;
        }
        fill(&mut *target, &text[..text.len() - 1])
    }
}

/// The same, with lengths in characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExpandEnvironmentStrings(
    list: *const u16,
    source: *const u16,
    source_length: usize,
    target: *mut u16,
    room: usize,
    needed: *mut usize,
) -> Status {
    unsafe {
        let source = core::slice::from_raw_parts(source, source_length);
        let mut text = expanded(&variables(list), source);
        if text.last() != Some(&0) {
            text.push(0);
        }
        if !needed.is_null() {
            *needed = text.len();
        }
        if text.len() > room {
            return BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    Status::SUCCESS
}
