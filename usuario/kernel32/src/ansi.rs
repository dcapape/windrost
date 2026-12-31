//! Functions ending in `A` that only translate the texts and call the one ending in `W`.

use crate::file::*;
use crate::regions::give_narrow;
use crate::search::{FindData, FindFirstFileA};
use crate::sync::*;
use crate::text::{collect, copy_text, pointer, to_wide};
use crate::volume::*;
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

/// Calls the function ending in `W` with the texts converted to UTF-16.
macro_rules! wrappers {
    ($($name:ident = $wide:path, ($($arg:ident: $kind:ty),*), ($($given:expr),*) -> $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        #[allow(unused_unsafe)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> $result {
            unsafe { $wide($($given),*) }
        }
    )* };
}

/// The text in UTF-16, which lasts until the call that uses it ends.
macro_rules! w {
    ($text:expr) => {
        pointer(&to_wide($text))
    };
}

type Text = *const u8;

wrappers! {
    OpenFileMappingA = crate::mapping::OpenFileMappingW, (access: u32, inherit: Bool, name: Text),
        (access, inherit, w!(name)) -> u64;
    OpenSemaphoreA = OpenSemaphoreW, (access: u32, inherit: Bool, name: Text),
        (access, inherit, w!(name)) -> u64;
    CreateEventExA = CreateEventExW, (security: *const Security, name: Text, flags: u32,
        access: u32), (security, w!(name), flags, access) -> u64;
    CreateJobObjectA = crate::job::CreateJobObjectW, (security: *const Security, name: Text),
        (security, w!(name)) -> u64;
    OpenJobObjectA = crate::job::OpenJobObjectW, (access: u32, inherit: Bool, name: Text),
        (access, inherit, w!(name)) -> u64;
    ReplaceFileA = ReplaceFileW, (replaced: Text, replacement: Text, backup: Text, flags: u32,
        exclude: u64, reserved: u64),
        (w!(replaced), w!(replacement), w!(backup), flags, exclude, reserved) -> Bool;
    CreateDirectoryExA = CreateDirectoryExW, (like: Text, path: Text,
        security: *const Security),
        (w!(like), w!(path), security) -> Bool;
    SetDllDirectoryA = crate::module::SetDllDirectoryW, (path: Text), (w!(path)) -> Bool;
    GetPrivateProfileIntA = crate::profile::GetPrivateProfileIntW, (section: Text, key: Text,
        default: i32, file: Text), (w!(section), w!(key), default, w!(file)) -> u32;
    GetProfileIntA = crate::profile::GetPrivateProfileIntW, (section: Text, key: Text,
        default: i32), (w!(section), w!(key), default, ptr::null()) -> u32;
    GetProfileIntW = crate::profile::GetPrivateProfileIntW, (section: *const u16,
        key: *const u16, default: i32), (section, key, default, ptr::null()) -> u32;
    GetProfileStringW = crate::profile::GetPrivateProfileStringW, (section: *const u16,
        key: *const u16, default: *const u16, target: *mut u16, size: u32),
        (section, key, default, target, size, ptr::null()) -> u32;
    GetProfileStringA = GetPrivateProfileStringA, (section: Text, key: Text, default: Text,
        target: *mut u8, size: u32), (section, key, default, target, size, ptr::null()) -> u32;
    GetProfileSectionW = crate::profile::GetPrivateProfileSectionW, (section: *const u16,
        target: *mut u16, size: u32), (section, target, size, ptr::null()) -> u32;
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyFileExA(
    from: Text,
    to: Text,
    progress: Option<Progress>,
    data: u64,
    cancel: u64,
    flags: u32,
) -> Bool {
    // SAFETY: the texts belong to the caller.
    let (from, to) = unsafe { (to_wide(from), to_wide(to)) };
    CopyFileExW(pointer(&from), pointer(&to), progress, data, cancel, flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsA(
    source: Text,
    buffer: *mut u8,
    size: u32,
) -> u32 {
    let source = unsafe { to_wide(source) };
    let expand = crate::environment::ExpandEnvironmentStringsW;
    // This one counts the null even when it fits.
    let expanded = unsafe {
        let mut text = alloc::vec![0; expand(pointer(&source), ptr::null_mut(), 0) as usize];
        expand(pointer(&source), text.as_mut_ptr(), text.len() as u32);
        text.pop();
        String::from_utf16_lossy(&text)
    };
    unsafe { copy_text(expanded.as_bytes(), buffer, size) };
    expanded.len() as u32 + 1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsForUserA(
    _token: u64,
    source: Text,
    buffer: *mut u8,
    size: u32,
) -> Bool {
    let needed = unsafe { ExpandEnvironmentStringsA(source, buffer, size) };
    if needed > size {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileExA(
    path: Text,
    _level: u32,
    data: *mut FindData<u8>,
    _search: u32,
    _filter: u64,
    _flags: u32,
) -> u64 {
    unsafe { FindFirstFileA(path, data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFinalPathNameByHandleA(
    handle: u64,
    buffer: *mut u8,
    size: u32,
    flags: u32,
) -> u32 {
    // SAFETY: `collect` gives more than enough room.
    let path =
        collect(|size, target| unsafe { GetFinalPathNameByHandleW(handle, target, size, flags) });
    unsafe { give_narrow(path, buffer, size) }
}

macro_rules! same_path {
    ($($name:ident = $wide:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: Text, buffer: *mut u8, size: u32) -> u32 {
            let path = unsafe { to_wide(path) };
            // SAFETY: `collect` gives more than enough room.
            let found = collect(|size, target| unsafe {
                crate::other::$wide(pointer(&path), target, size)
            });
            unsafe { give_narrow(found, buffer, size) }
        }
    )* };
}

same_path! {
    GetShortPathNameA = GetShortPathNameW;
    GetLongPathNameA = GetLongPathNameW;
}

/// The maximum size of any of the following texts.
const PLENTY: usize = 0x400;

fn lossy(text: &[u16]) -> String {
    let length = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..length])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumeInformationA(
    root: Text,
    label: *mut u8,
    label_size: u32,
    serial: *mut u32,
    maximum_name: *mut u32,
    flags: *mut u32,
    system: *mut u8,
    system_size: u32,
) -> Bool {
    let (mut name, mut kind) = ([0; PLENTY], [0; PLENTY]);
    unsafe {
        let root = to_wide(root);
        let (name, kind) = (&mut name, &mut kind);
        let size = PLENTY as u32;
        let done = GetVolumeInformationW(
            pointer(&root),
            name.as_mut_ptr(),
            size,
            serial,
            maximum_name,
            flags,
            kind.as_mut_ptr(),
            size,
        );
        if done == FALSE {
            return FALSE;
        }
        for (text, target, size) in [(name, label, label_size), (kind, system, system_size)] {
            let text = lossy(text);
            if !target.is_null() && copy_text(text.as_bytes(), target, size) >= size {
                return fail(error::MORE_DATA);
            }
        }
    }
    TRUE
}

/// The size comes in counting the null and goes out without counting it, if it fits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerNameExA(
    kind: u32,
    buffer: *mut u8,
    size: *mut u32,
) -> Bool {
    let mut name = [0; PLENTY];
    let mut length = PLENTY as u32;
    unsafe {
        if crate::system::GetComputerNameExW(kind, name.as_mut_ptr(), &mut length) == FALSE {
            return FALSE;
        }
        let name = lossy(&name);
        let room = size.replace(name.len() as u32);
        if buffer.is_null() || room <= name.len() as u32 {
            *size = name.len() as u32 + 1;
            return fail(error::MORE_DATA);
        }
        copy_text(name.as_bytes(), buffer, room);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryFullProcessImageNameA(
    process: u64,
    flags: u32,
    buffer: *mut u8,
    size: *mut u32,
) -> Bool {
    let mut path = alloc::vec![0; 0x8000];
    let mut length = path.len() as u32;
    let query = crate::processes::QueryFullProcessImageNameW;
    unsafe {
        if query(process, flags, path.as_mut_ptr(), &mut length) == FALSE {
            return FALSE;
        }
        let path = lossy(&path);
        if *size <= path.len() as u32 {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        copy_text(path.as_bytes(), buffer, *size);
        *size = path.len() as u32;
    }
    TRUE
}

/// A list of texts ending in a null, with another null at the end. Returns its size without the
/// last one and, if it does not fit, the size minus two and whatever has fit.
unsafe fn give_list(list: &[u16], target: *mut u8, size: u32) -> u32 {
    let text = String::from_utf16_lossy(list).into_bytes();
    if target.is_null() || size < 2 {
        return 0;
    }
    let count = text.len().min(size as usize - 2);
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        target.add(count).cast::<[u8; 2]>().write_unaligned([0; 2]);
    }
    count as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileStringA(
    section: Text,
    key: Text,
    default: Text,
    target: *mut u8,
    size: u32,
    file: Text,
) -> u32 {
    let is_list = section.is_null() || key.is_null();
    let mut found = alloc::vec![0; 0x1_0000];
    unsafe {
        let (section, key, default) = (to_wide(section), to_wide(key), to_wide(default));
        let length = crate::profile::GetPrivateProfileStringW(
            pointer(&section),
            pointer(&key),
            pointer(&default),
            found.as_mut_ptr(),
            found.len() as u32,
            w!(file),
        );
        found.truncate(length as usize);
        if is_list {
            return give_list(&found, target, size);
        }
        if target.is_null() || size == 0 {
            return 0;
        }
        let text = String::from_utf16_lossy(&found);
        let count = text.floor_char_boundary(size as usize - 1);
        copy_text(&text.as_bytes()[..count], target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionA(
    section: Text,
    target: *mut u8,
    size: u32,
    file: Text,
) -> u32 {
    let mut found = alloc::vec![0; 0x1_0000];
    unsafe {
        let section = to_wide(section);
        let length = crate::profile::GetPrivateProfileSectionW(
            pointer(&section),
            found.as_mut_ptr(),
            found.len() as u32,
            w!(file),
        );
        give_list(&found[..length as usize], target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateProfileSectionNamesA(
    target: *mut u8,
    size: u32,
    file: Text,
) -> u32 {
    unsafe { GetPrivateProfileStringA(ptr::null(), ptr::null(), ptr::null(), target, size, file) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalDriveStringsA(size: u32, target: *mut u8) -> u32 {
    let mut list = [0; PLENTY];
    unsafe {
        let length = GetLogicalDriveStringsW(PLENTY as u32, list.as_mut_ptr()) as usize;
        let list = String::from_utf16_lossy(&list[..length]);
        copy_text(list.as_bytes(), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVolumePathNameA(path: Text, target: *mut u8, size: u32) -> Bool {
    let mut found = [0; PLENTY];
    unsafe {
        if GetVolumePathNameW(w!(path), found.as_mut_ptr(), PLENTY as u32) == FALSE {
            return FALSE;
        }
        let found = lossy(&found);
        if copy_text(found.as_bytes(), target, size) >= size {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDosDeviceA(name: Text, target: *mut u8, size: u32) -> u32 {
    let mut found: Vec<u16> = alloc::vec![0; 0x1_0000];
    unsafe {
        let length = QueryDosDeviceW(w!(name), found.as_mut_ptr(), found.len() as u32) as usize;
        let list = String::from_utf16_lossy(&found[..length]);
        if length == 0 {
            return 0;
        }
        if list.len() > size as usize {
            return fail(error::INSUFFICIENT_BUFFER) as u32;
        }
        target.copy_from_nonoverlapping(list.as_ptr(), list.len());
        list.len() as u32
    }
}

macro_rules! folders {
    ($($name:ident($($extra:ident: $kind:ty),*) = $wide:ident;)*) => { $(
        /// The size, with the null, comes in and goes out through `size`.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            $($extra: $kind,)*
            buffer: *mut u8,
            size: *mut u32,
        ) -> Bool {
            let mut path = [0; PLENTY];
            let mut length = PLENTY as u32;
            unsafe {
                if crate::other::$wide($($extra,)* path.as_mut_ptr(), &mut length) == FALSE {
                    return FALSE;
                }
                crate::other::copy_sized(lossy(&path).as_bytes(), buffer, size)
            }
        }
    )* };
}

folders! {
    GetProfilesDirectoryA() = GetProfilesDirectoryW;
    GetUserProfileDirectoryA(token: u64) = GetUserProfileDirectoryW;
}
