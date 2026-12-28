//! `VerFindFile` and `VerInstallFile`: where to put a file, and putting it there if there is no
//! newer one.

use crate::{file, to_wide, units};
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CopyFileW(from: *const u16, to: *const u16, fail_if_exists: i32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn DeleteFileW(name: *const u16) -> i32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn GetLastError() -> u32;
    fn GetSystemDirectoryW(target: *mut u16, size: u32) -> u32;
    fn GetTempFileNameW(
        folder: *const u16,
        prefix: *const u16,
        number: u32,
        target: *mut u16,
    ) -> u32;
    fn GetWindowsDirectoryW(target: *mut u16, size: u32) -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}

/// The file is not where it is recommended.
const CURRENT_IS_NOT_DESTINATION: u32 = 1;
const FILE_IN_USE: u32 = 2;
const BUFFER_TOO_SMALL: u32 = 4;

/// It is there, but it is being used.
fn is_in_use(path: &str) -> bool {
    const READ_WRITE: u32 = 0xC000_0000;
    const OPEN_EXISTING: u32 = 3;
    const SHARING_VIOLATION: u32 = 32;
    let path = ended(path);
    // SAFETY: the text ends in a null, and the handle is from here.
    unsafe {
        let handle = CreateFileW(path.as_ptr(), READ_WRITE, 0, 0, OPEN_EXISTING, 0, 0);
        if handle == u64::MAX {
            return GetLastError() == SHARING_VIOLATION;
        }
        CloseHandle(handle);
    }
    false
}

fn ended(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn exists(path: &str) -> bool {
    // SAFETY: the text ends in a null.
    unsafe { GetFileAttributesW(ended(path).as_ptr()) != u32::MAX }
}

fn join(folder: &str, name: &str) -> String {
    match folder.is_empty() || folder.ends_with('\\') {
        true => alloc::format!("{folder}{name}"),
        false => alloc::format!("{folder}\\{name}"),
    }
}

fn folder(get: unsafe extern "system" fn(*mut u16, u32) -> u32) -> String {
    let mut text = [0; 260];
    // SAFETY: the size is its own.
    let length = unsafe { get(text.as_mut_ptr(), text.len() as u32) };
    String::from_utf16_lossy(&text[..(length as usize).min(text.len())])
}

/// Where it is now and where it should go.
fn find(flags: u32, name: &str, windows: &str, program: &str) -> (u32, String, String) {
    const IS_SHARED: u32 = 1;
    let system = folder(GetSystemDirectoryW);
    let own = folder(GetWindowsDirectoryW);
    let own = if windows.is_empty() {
        own.as_str()
    } else {
        windows
    };
    let destination = if flags & IS_SHARED != 0 {
        &system
    } else {
        program
    };
    let places = match flags & IS_SHARED {
        0 => [program, own, &system],
        _ => [own, &system, program],
    };
    let place = places.into_iter().find(|place| exists(&join(place, name)));
    let current = place.unwrap_or("");
    let mut result = 0;
    if !current.eq_ignore_ascii_case(destination) {
        result |= CURRENT_IS_NOT_DESTINATION;
    }
    if !current.is_empty() && is_in_use(&join(current, name)) {
        result |= FILE_IN_USE;
    }
    (result, current.into(), destination.into())
}

unsafe fn give<T: Copy>(text: &[T], target: *mut T, size: *mut u32) -> bool {
    // SAFETY: the caller guarantees it. The text carries its null.
    unsafe {
        if size.is_null() {
            return true;
        }
        let fits = size.replace(text.len() as u32) >= text.len() as u32 && !target.is_null();
        if fits {
            target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        }
        fits
    }
}

/// The fixed version of a file and its language.
fn version(path: &str) -> Option<([u32; 2], u32, [u8; 4])> {
    let path = ended(path);
    let resource = file::version(&path[..path.len() - 1]).ok()?;
    let fixed = crate::find(&resource, &[])?;
    let fixed = resource.get(fixed.at..fixed.at + fixed.length)?;
    let number = |index: usize| -> Option<u32> {
        let bytes = fixed.get(index * 4..index * 4 + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let name: Vec<u16> = r"\VarFileInfo\Translation".encode_utf16().collect();
    let language = crate::find(&resource, &name);
    let language = language.and_then(|found| resource.get(found.at..found.at + 4));
    let language = language.and_then(|bytes| bytes.try_into().ok());
    // The version, the kind (program, DLL…) and the language with its code page.
    Some((
        [number(2)?, number(3)?],
        number(9)?,
        language.unwrap_or_default(),
    ))
}

fn install(
    flags: u32,
    source: &str,
    destination: &str,
    from: &str,
    to: &str,
    current: &str,
) -> (u32, String) {
    const FORCE: u32 = 1;
    const KEEP_OLD: u32 = 2;
    const TEMPORARY: u32 = 1;
    const MISMATCH: u32 = 2;
    const OLDER: u32 = 4;
    const DIFFERENT_LANGUAGE: u32 = 8;
    const DIFFERENT_CODE_PAGE: u32 = 0x10;
    const DIFFERENT_KIND: u32 = 0x20;
    const IN_USE: u32 = 0x80;
    const NO_ROOM: u32 = 0x100;
    const CANNOT_CREATE: u32 = 0x800;
    const CANNOT_READ: u32 = 0x1_0000;
    const REPLACE: u32 = 1;
    const DISK_FULL: u32 = 112;
    let origin = join(from, source);
    let target = join(to, destination);
    if !exists(&origin) {
        return (CANNOT_READ, String::new());
    }
    let mut result = 0;
    if flags & FORCE == 0
        && let (Some(old), Some(new)) = (version(&target), version(&origin))
    {
        if new.0 < old.0 {
            result |= MISMATCH | OLDER;
        }
        if new.1 != old.1 {
            result |= MISMATCH | DIFFERENT_KIND;
        }
        if new.2[..2] != old.2[..2] {
            result |= MISMATCH | DIFFERENT_LANGUAGE;
        }
        if new.2[2..] != old.2[2..] {
            result |= MISMATCH | DIFFERENT_CODE_PAGE;
        }
    }
    let mut temporary = [0u16; 260];
    // SAFETY: the texts end in a null, and the space is the 260 that are needed.
    unsafe {
        let (folder, prefix) = (ended(to), ended("ver"));
        let made = GetTempFileNameW(folder.as_ptr(), prefix.as_ptr(), 0, temporary.as_mut_ptr());
        if made == 0 {
            return (result | CANNOT_CREATE, String::new());
        }
        let name = || {
            let end = temporary.iter().position(|&c| c == 0).unwrap_or(0);
            let path = String::from_utf16_lossy(&temporary[..end]);
            let start = path.rfind('\\').map_or(0, |at| at + 1);
            String::from(&path[start..])
        };
        if CopyFileW(ended(&origin).as_ptr(), temporary.as_ptr(), 0) == 0 {
            let error = if GetLastError() == DISK_FULL {
                NO_ROOM
            } else {
                CANNOT_CREATE
            };
            DeleteFileW(temporary.as_ptr());
            return (result | error, String::new());
        }
        // The caller decides whether to put it there anyway, with the name of the temporary one.
        if result != 0 {
            return (result | TEMPORARY, name());
        }
        if MoveFileExW(temporary.as_ptr(), ended(&target).as_ptr(), REPLACE) == 0 {
            return (IN_USE | TEMPORARY, name());
        }
        let old = join(current, destination);
        let is_elsewhere = !current.is_empty() && !current.eq_ignore_ascii_case(to);
        if is_elsewhere && flags & KEEP_OLD == 0 && exists(&old) {
            DeleteFileW(ended(&old).as_ptr());
        }
    }
    (0, String::new())
}

unsafe fn text(text: *const u16) -> String {
    match text.is_null() {
        true => String::new(),
        // SAFETY: the caller guarantees it.
        false => String::from_utf16_lossy(unsafe { units(text) }),
    }
}

unsafe fn narrow_text(text: *const u8) -> String {
    match text.is_null() {
        true => String::new(),
        // SAFETY: the caller guarantees it.
        false => {
            let text = unsafe { to_wide(text) };
            String::from_utf16_lossy(&text[..text.len() - 1])
        }
    }
}

fn narrow_ended(text: &str) -> Vec<u8> {
    text.bytes().chain([0]).collect()
}

macro_rules! exports {
    ($($find:ident $install:ident $unit:ty, $read:ident $end:ident;)*) => { $(
        #[unsafe(no_mangle)]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "system" fn $find(
            flags: u32,
            name: *const $unit,
            windows: *const $unit,
            program: *const $unit,
            current: *mut $unit,
            current_size: *mut u32,
            destination: *mut $unit,
            destination_size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let (name, windows, program) = ($read(name), $read(windows), $read(program));
                let (mut result, now, best) = find(flags, &name, &windows, &program);
                let has_room = give(&$end(&now), current, current_size)
                    & give(&$end(&best), destination, destination_size);
                if !has_room {
                    result |= BUFFER_TOO_SMALL;
                }
                result
            }
        }

        #[unsafe(no_mangle)]
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "system" fn $install(
            flags: u32,
            source: *const $unit,
            destination: *const $unit,
            from: *const $unit,
            to: *const $unit,
            current: *const $unit,
            temporary: *mut $unit,
            temporary_size: *mut u32,
        ) -> u32 {
            const BUFFER_TOO_SMALL: u32 = 0x2_0000;
            // SAFETY: the caller guarantees it.
            unsafe {
                let (source, destination) = ($read(source), $read(destination));
                let (from, to, current) = ($read(from), $read(to), $read(current));
                let (mut result, left) =
                    install(flags, &source, &destination, &from, &to, &current);
                if !give(&$end(&left), temporary, temporary_size) {
                    result |= BUFFER_TOO_SMALL;
                }
                result
            }
        }
    )* };
}

exports! {
    VerFindFileW VerInstallFileW u16, text ended;
    VerFindFileA VerInstallFileA u8, narrow_text narrow_ended;
}
