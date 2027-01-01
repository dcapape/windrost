//! Windows paths. The kernel only understands full paths: relative ones, dots and forward slashes
//! are resolved here, as in NT.

use crate::peb;
use crate::sync::Lock;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::slice;

const SEPARATOR: u16 = b'\\' as u16;
const COLON: u16 = b':' as u16;
/// Prefix by which the kernel tells Win32 paths apart.
const NT_PREFIX: &[u8; 4] = br"\??\";

pub unsafe fn from_pointer<'a>(string: *const u16) -> &'a [u16] {
    if string.is_null() {
        return &[];
    }
    unsafe {
        let length = (0..).find(|&i| *string.add(i) == 0).unwrap_or(0);
        slice::from_raw_parts(string, length)
    }
}

pub fn units(string: &UnicodeString) -> &[u16] {
    if string.length == 0 {
        return &[];
    }
    // SAFETY: it is a valid string of `length` bytes.
    unsafe { slice::from_raw_parts(string.buffer, string.length as usize / 2) }
}

fn is_separator(c: u16) -> bool {
    c == SEPARATOR || c == b'/' as u16
}

/// Protects the current folder, which is in the process parameters.
static DIRECTORY: Lock<()> = Lock::new(());

fn current_directory() -> Vec<u16> {
    let _guard = DIRECTORY.lock();
    // SAFETY: the kernel fills in the parameters.
    unsafe { units(&(*(*peb()).parameters).current_directory).to_vec() }
}

/// Prefix of devices: `\\.\NUL`.
const DEVICES: &[u8; 4] = br"\\.\";

/// Whether it starts with `\\.\` or `\\?\`.
fn has_prefix(path: &[u16]) -> bool {
    matches!(path, &[a, b, 0x2E | 0x3F, c, ..] if [a, b, c].into_iter().all(is_separator))
}

/// The name of the device a path refers to, such as `NUL` or `CONOUT$`. Only the bare name is
/// valid, except `NUL`, which is in every folder. A file `nul.txt` is an ordinary one.
fn device(path: &[u16]) -> Option<&[u16]> {
    const NAMES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let is = |name: &[u16], device: &str| {
        let upper = |&c: &u16| char::from_u32(c as u32).map(|c| c.to_ascii_uppercase());
        name.iter().map(upper).eq(device.chars().map(Some))
    };
    if has_prefix(path) {
        return None;
    }
    // Windows ignores whatever comes after: `NUL:`, `nul.`.
    let mut whole = path;
    while let [rest @ .., 0x20 | 0x2E | COLON] = whole {
        whole = rest;
    }
    let is_port = match whole {
        [kind @ .., number] => {
            // Superscript digits are valid too: `COM¹`.
            let digits = [0x31..=0x39, 0xB2..=0xB3, 0xB9..=0xB9];
            digits.iter().any(|digits| digits.contains(number))
                && (is(kind, "COM") || is(kind, "LPT"))
        }
        [] => false,
    };
    if is_port || NAMES.iter().any(|device| is(whole, device)) {
        return Some(whole);
    }
    let last = whole.rsplit(|&c| is_separator(c) || c == COLON).next()?;
    is(last, "NUL").then_some(last)
}

/// How much the drive takes up: `C:` or `\\server\share`. Nothing if it does not say it.
fn drive_length(path: &[u16]) -> usize {
    match path {
        [a, b, ..] if is_separator(*a) && is_separator(*b) => {
            let mut ends = (2..path.len()).filter(|&at| is_separator(path[at]));
            // After the computer and after the folder.
            ends.nth(1).unwrap_or(path.len())
        }
        [_, COLON, ..] => 2,
        _ => 0,
    }
}

/// Converts any path into a full one, such as `C:\carpeta\archivo`.
fn full_path(path: &[u16]) -> Vec<u16> {
    if let Some(name) = device(path) {
        return DEVICES
            .iter()
            .map(|&c| c.into())
            .chain(name.iter().copied())
            .collect();
    }
    let current = current_directory();
    let own = current.split_at(drive_length(&current));
    let length = drive_length(path);
    let has_drive = length > 0;
    // After `\\.\` or `\\?\` there is no drive: the prefix takes its place, without the last
    // backslash.
    let has_prefix = has_prefix(path);
    let is_network = has_drive && !has_prefix && is_separator(path[0]);
    let (drive, rest) = if has_prefix {
        path.split_at(3)
    } else if has_drive {
        path.split_at(length)
    } else {
        (own.0, path)
    };
    let absolute = rest.first().is_some_and(|&c| is_separator(c));
    // The current folder only counts in its own drive.
    let is_own = |drive: &[u16]| {
        let upper = |unit: u16| (unit as u8).to_ascii_uppercase();
        !is_network && own.0.len() == 2 && upper(drive[0]) == upper(current[0])
    };
    let elsewhere = has_drive && !has_prefix && !is_own(drive);
    let start: &[u16] = if absolute || elsewhere { &[] } else { own.1 };

    let mut parts: Vec<&[u16]> = Vec::new();
    for part in start
        .split(|&c| is_separator(c))
        .chain(rest.split(|&c| is_separator(c)))
    {
        let is_dots = |count| part.len() == count && part.iter().all(|&c| c == b'.' as u16);
        if is_dots(2) {
            parts.pop();
        } else if !part.is_empty() && !is_dots(1) {
            parts.push(part);
        }
    }

    let slashes = |&c: &u16| if is_separator(c) { SEPARATOR } else { c };
    let mut full: Vec<u16> = drive.iter().map(slashes).collect();
    for (index, part) in parts.iter().enumerate() {
        full.push(SEPARATOR);
        // From intermediate folders Windows only removes one final dot.
        let part = match part {
            [rest @ .., 0x2E] if index + 1 < parts.len() => rest,
            part => part,
        };
        full.extend(part);
    }
    // Windows ignores the final dots and spaces of the name.
    while !parts.is_empty() && matches!(full.last(), Some(0x20 | 0x2E)) {
        full.pop();
    }
    // A final backslash is kept; that of the root of a drive is mandatory.
    if parts.is_empty() && !is_network || path.last().is_some_and(|&c| is_separator(c)) {
        full.push(SEPARATOR);
    }
    full
}

/// Path for the kernel, ending in a null.
pub fn to_nt(path: &[u16]) -> Vec<u16> {
    let prefix = NT_PREFIX.map(u16::from);
    let verbatim = br"\\?\".map(u16::from);
    let mut nt = prefix.to_vec();
    match path.strip_prefix(&verbatim).or(path.strip_prefix(&prefix)) {
        Some(rest) => nt.extend(rest),
        None => {
            let full = full_path(path);
            let slashes = br"\\".map(u16::from);
            match full.strip_prefix(&DEVICES.map(u16::from)) {
                Some(device) => nt.extend(device),
                None => match full.strip_prefix(&slashes) {
                    Some(network) => {
                        nt.extend(br"UNC\".map(u16::from));
                        nt.extend(network);
                    }
                    None => nt.extend(&full),
                },
            }
        }
    }
    nt.push(0);
    nt
}

/// String that points to a text ending in a null.
pub fn unicode(text: &[u16]) -> UnicodeString {
    let bytes = (text.len() * 2) as u16;
    UnicodeString {
        length: bytes - 2,
        maximum_length: bytes,
        buffer: text.as_ptr() as *mut u16,
    }
}

/// Copies a text with its final null. If it does not fit, returns the size needed.
unsafe fn copy_out(text: &[u16], buffer: *mut u16, size: u32) -> u32 {
    let needed = (text.len() as u32 + 1) * 2;
    if needed > size {
        return needed;
    }
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *buffer.add(text.len()) = 0;
    }
    needed - 2
}

/// Devuelve bytes, no caracteres.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetFullPathName_U(
    path: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let path = unsafe { from_pointer(path) };
    if path.is_empty() {
        return 0;
    }
    let full = full_path(path);
    let result = unsafe { copy_out(&full, buffer, size) };
    if !file_part.is_null() {
        let is_device = device(path).is_some();
        let name = full
            .iter()
            .rposition(|&c| c == SEPARATOR)
            .map_or(0, |i| i + 1);
        let found = result < size && name < full.len() && !is_device;
        let pointer = if found {
            buffer.wrapping_add(name)
        } else {
            core::ptr::null_mut()
        };
        unsafe { *file_part = pointer };
    }
    result
}

/// The resulting string is freed with `RtlFreeUnicodeString`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U_WithStatus(
    path: *const u16,
    result: *mut UnicodeString,
    file_part: *mut *mut u16,
    _relative: u64,
) -> Status {
    let path = unsafe { from_pointer(path) };
    if path.is_empty() {
        return Status::OBJECT_NAME_INVALID;
    }
    if path.len() > 32_000 {
        return Status::NAME_TOO_LONG;
    }
    let nt = to_nt(path);
    let block = unsafe { crate::heap::RtlAllocateHeap(0, 0, nt.len() * 2) }.cast::<u16>();
    if block.is_null() {
        return Status::NO_MEMORY;
    }
    unsafe {
        block.copy_from_nonoverlapping(nt.as_ptr(), nt.len());
        *result = unicode(slice::from_raw_parts(block, nt.len()));
        if !file_part.is_null() {
            *file_part = core::ptr::null_mut();
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U(
    path: *const u16,
    result: *mut UnicodeString,
    file_part: *mut *mut u16,
    relative: u64,
) -> u8 {
    let convert = RtlDosPathNameToNtPathName_U_WithStatus;
    unsafe { convert(path, result, file_part, relative).is_success() as u8 }
}

/// Where the name of the device of a path is, in the high half, and how long it is, in bytes. Zero
/// if it is not that of a device.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsDosDeviceName_U(path: *const u16) -> u32 {
    let path = unsafe { from_pointer(path) };
    device(path).map_or(0, |name| {
        let start = name.as_ptr() as usize - path.as_ptr() as usize;
        (start as u32) << 16 | size_of_val(name) as u32
    })
}

/// `RTL_RELATIVE_NAME_U`: how to reach the same file from the current folder.
#[repr(C)]
pub struct RelativeName {
    name: UnicodeString,
    folder: u64,
    reference: u64,
}

/// The full path is always given: the relative one is left empty, as Windows does when the file is
/// not inside the current folder, and then nobody uses it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToRelativeNtPathName_U_WithStatus(
    path: *const u16,
    result: *mut UnicodeString,
    file_part: *mut *mut u16,
    relative: *mut RelativeName,
) -> Status {
    if !relative.is_null() {
        let name = UnicodeString {
            length: 0,
            maximum_length: 0,
            buffer: core::ptr::null_mut(),
        };
        let empty = RelativeName {
            name,
            folder: 0,
            reference: 0,
        };
        unsafe { relative.write(empty) };
    }
    unsafe { RtlDosPathNameToNtPathName_U_WithStatus(path, result, file_part, 0) }
}

/// The one above does not keep the current folder open: there is nothing to release.
#[unsafe(no_mangle)]
pub extern "system" fn RtlReleaseRelativeName(_relative: *mut RelativeName) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetCurrentDirectory_U(size: u32, buffer: *mut u16) -> u32 {
    let directory = current_directory();
    // Without the final backslash, except in the root of a drive.
    let trimmed = if directory.len() > 3 {
        directory.len() - 1
    } else {
        directory.len()
    };
    unsafe { copy_out(&directory[..trimmed], buffer, size) }
}

/// It does not check that the folder exists: `kernel32` does that beforehand.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetCurrentDirectory_U(path: *const UnicodeString) -> Status {
    let mut full = full_path(units(unsafe { &*path }));
    if full.last() != Some(&SEPARATOR) {
        full.push(SEPARATOR);
    }
    let _guard = DIRECTORY.lock();
    // SAFETY: the kernel fills in the parameters.
    let current = unsafe { &mut (*(*peb()).parameters).current_directory };
    if (full.len() + 1) * 2 > current.maximum_length as usize {
        return Status::OBJECT_NAME_INVALID;
    }
    current.length = full.len() as u16 * 2;
    // SAFETY: it has just been checked that it fits, with the final null.
    unsafe {
        current
            .buffer
            .copy_from_nonoverlapping(full.as_ptr(), full.len());
        *current.buffer.add(full.len()) = 0;
    }
    Status::SUCCESS
}

/// The value of `PATH`, empty if it does not exist.
pub fn search_path() -> Vec<u16> {
    const NAME: [u8; 5] = *b"PATH=";
    // SAFETY: the environment is a list of null-terminated texts that ends in an empty one.
    unsafe {
        let mut text = (*(*crate::peb()).parameters).environment.cast_const();
        while !text.is_null() && *text != 0 {
            let length = (0..).find(|&at| *text.add(at) == 0).unwrap_or(0);
            let variable = core::slice::from_raw_parts(text, length);
            let same = |(&unit, name): (&u16, u8)| {
                unit < 0x80 && (unit as u8).to_ascii_uppercase() == name
            };
            if length >= NAME.len() && variable.iter().zip(NAME).all(same) {
                return variable[NAME.len()..].to_vec();
            }
            text = text.add(length + 1);
        }
    }
    Vec::new()
}
