//! The single-byte character forms of what is in `shlwapi` and `shell32`. The windrost code page is
//! UTF-8.

use crate::execute::{Information, ShellExecuteExW, ShellExecuteW};
use crate::paths::*;
use crate::routes::*;
use crate::text::*;
use crate::words::from_narrow;
use crate::{E_INVALIDARG, S_OK};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

type Bool = i32;

/// The null-terminated text, or nothing if the pointer is null.
pub unsafe fn given(text: *const u8) -> Option<Vec<u16>> {
    (!text.is_null()).then(|| terminated(&unsafe { from_narrow(text) }))
}

pub fn pointer(text: &Option<Vec<u16>>) -> *const u16 {
    text.as_ref().map_or(ptr::null(), |text| text.as_ptr())
}

/// Writes it if it fits, with its null.
pub unsafe fn write(target: *mut u8, room: usize, text: &[u16]) -> bool {
    let text = String::from_utf16_lossy(text);
    if target.is_null() || text.len() >= room {
        return false;
    }
    unsafe {
        target.copy_from(text.as_ptr(), text.len());
        *target.add(text.len()) = 0;
    }
    true
}

/// Where a character of the wide text falls in the bytes.
pub unsafe fn place(text: *const u8, wide: &[u16], at: *const u16) -> *mut u8 {
    if at.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: it belongs to that same text.
    let before = unsafe { at.offset_from(wide.as_ptr()) } as usize;
    text.wrapping_add(String::from_utf16_lossy(&wide[..before]).len())
        .cast_mut()
}

/// Calls the wide one with a buffer the size of a path and stores the result.
pub unsafe fn in_place<T>(path: *mut u8, change: impl FnOnce(*mut u16) -> T) -> T {
    let mut buffer = [0u16; MAX_PATH];
    let text = unsafe { from_narrow(path) };
    let count = text.len().min(MAX_PATH - 1);
    buffer[..count].copy_from_slice(&text[..count]);
    let result = change(buffer.as_mut_ptr());
    unsafe { write(path, MAX_PATH, units(buffer.as_ptr())) };
    result
}

macro_rules! questions {
    ($($name:ident $own:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *const u8) -> i32 {
            unsafe {
                let path = given(path);
                $own(pointer(&path))
            }
        }
    )* };
}

questions! {
    PathFileExistsA PathFileExistsW;
    PathIsUNCA PathIsUNCW;
    PathIsUNCServerA PathIsUNCServerW;
    PathIsUNCServerShareA PathIsUNCServerShareW;
    PathIsURLA PathIsURLW;
    PathIsDirectoryA PathIsDirectoryW;
    PathIsDirectoryEmptyA PathIsDirectoryEmptyW;
    PathIsRelativeA PathIsRelativeW;
    PathIsRootA PathIsRootW;
    PathIsFileSpecA PathIsFileSpecW;
    PathGetDriveNumberA PathGetDriveNumberW;
}

macro_rules! compared {
    ($($name:ident $own:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(a: *const u8, b: *const u8) -> i32 {
            unsafe {
                let (a, b) = (given(a), given(b));
                $own(pointer(&a), pointer(&b))
            }
        }
    )* };
}

compared! {
    PathIsSameRootA PathIsSameRootW;
    PathIsPrefixA PathIsPrefixW;
    PathMatchSpecA PathMatchSpecW;
}

macro_rules! changes {
    ($($name:ident $own:ident $(-> $result:ty)?;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *mut u8) $(-> $result)? {
            unsafe {
                if !path.is_null() {
                    return in_place(path, |path| $own(path));
                }
                $own(ptr::null_mut())
            }
        }
    )* };
}

changes! {
    PathRemoveExtensionA PathRemoveExtensionW;
    PathStripPathA PathStripPathW;
    PathStripToRootA PathStripToRootW -> Bool;
    PathRemoveFileSpecA PathRemoveFileSpecW -> Bool;
    PathRemoveBlanksA PathRemoveBlanksW;
    PathUnquoteSpacesA PathUnquoteSpacesW -> Bool;
    PathQuoteSpacesA PathQuoteSpacesW -> Bool;
    PathRemoveArgsA PathRemoveArgsW;
    PathMakePrettyA PathMakePrettyW -> Bool;
}

macro_rules! ends {
    ($($name:ident $own:ident;)*) => { $(
        /// Returns where it ends.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *mut u8) -> *mut u8 {
            unsafe {
                if path.is_null() || in_place(path, |path| $own(path)).is_null() {
                    return ptr::null_mut();
                }
                path.add(core::ffi::CStr::from_ptr(path.cast()).count_bytes())
            }
        }
    )* };
}

ends! {
    PathAddBackslashA PathAddBackslashW;
    PathRemoveBackslashA PathRemoveBackslashW;
}

macro_rules! places {
    ($($name:ident $own:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(path: *const u8) -> *mut u8 {
            unsafe {
                let Some(text) = given(path) else { return ptr::null_mut() };
                place(path, &text, $own(text.as_ptr()))
            }
        }
    )* };
}

places! {
    PathSkipRootA PathSkipRootW;
    PathFindNextComponentA PathFindNextComponentW;
    PathGetArgsA PathGetArgsW;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAppendA(path: *mut u8, more: *const u8) -> Bool {
    unsafe {
        let more = given(more);
        if path.is_null() {
            return 0;
        }
        in_place(path, |path| PathAppendW(path, pointer(&more)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathAddExtensionA(path: *mut u8, extension: *const u8) -> Bool {
    unsafe {
        let extension = given(extension);
        in_place(path, |path| PathAddExtensionW(path, pointer(&extension)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRenameExtensionA(path: *mut u8, extension: *const u8) -> Bool {
    unsafe {
        let extension = given(extension);
        in_place(path, |path| PathRenameExtensionW(path, pointer(&extension)))
    }
}

/// For those that write a path somewhere else.
pub unsafe fn made<T>(target: *mut u8, make: impl FnOnce(*mut u16) -> T) -> T {
    let mut buffer = [0u16; MAX_PATH];
    let result = make(buffer.as_mut_ptr());
    unsafe { write(target, MAX_PATH, units(buffer.as_ptr())) };
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCanonicalizeA(target: *mut u8, path: *const u8) -> Bool {
    unsafe {
        let path = given(path);
        made(target, |target| PathCanonicalizeW(target, pointer(&path)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCombineA(
    target: *mut u8,
    folder: *const u8,
    file: *const u8,
) -> *mut u8 {
    unsafe {
        let (folder, file) = (given(folder), given(file));
        let result = made(target, |target| {
            PathCombineW(target, pointer(&folder), pointer(&file))
        });
        if result.is_null() {
            ptr::null_mut()
        } else {
            target
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCommonPrefixA(
    a: *const u8,
    b: *const u8,
    target: *mut u8,
) -> i32 {
    unsafe {
        let (a, b) = (given(a), given(b));
        let mut buffer = [0u16; MAX_PATH];
        PathCommonPrefixW(pointer(&a), pointer(&b), buffer.as_mut_ptr());
        let text = units(buffer.as_ptr());
        write(target, MAX_PATH, text);
        String::from_utf16_lossy(text).len() as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathRelativePathToA(
    target: *mut u8,
    from: *const u8,
    from_attributes: u32,
    to: *const u8,
    to_attributes: u32,
) -> Bool {
    unsafe {
        let (from, to) = (given(from), given(to));
        let (from, to) = (pointer(&from), pointer(&to));
        made(target, |target| {
            PathRelativePathToW(target, from, from_attributes, to, to_attributes)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCompactPathA(context: u64, path: *mut u8, width: u32) -> Bool {
    unsafe { in_place(path, |path| PathCompactPathW(context, path, width)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PathCompactPathExA(
    target: *mut u8,
    path: *const u8,
    size: u32,
    flags: u32,
) -> Bool {
    unsafe {
        let path = given(path);
        let size = size.min(MAX_PATH as u32);
        made(target, |target| {
            PathCompactPathExW(target, pointer(&path), size, flags)
        })
    }
}

/// Those that give the available room in a number that goes in and out.
pub unsafe fn sized(
    target: *mut u8,
    size: *mut u32,
    make: impl FnOnce(*mut u16, *mut u32) -> i32,
) -> i32 {
    const E_POINTER: i32 = 0x8000_4003_u32 as i32;
    if target.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    let mut count = 0x8000;
    let mut buffer = alloc::vec![0u16; count as usize];
    let status = make(buffer.as_mut_ptr(), &mut count);
    if status < 0 {
        return status;
    }
    unsafe {
        let text = units(buffer.as_ptr());
        let length = String::from_utf16_lossy(text).len() as u32;
        if !write(target, *size as usize, text) {
            *size = length + 1;
            return E_POINTER;
        }
        *size = length;
    }
    status
}

macro_rules! converted {
    ($($name:ident $own:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            text: *const u8,
            target: *mut u8,
            size: *mut u32,
            flags: u32,
        ) -> i32 {
            unsafe {
                let text = given(text);
                sized(target, size, |target, size| $own(pointer(&text), target, size, flags))
            }
        }
    )* };
}

converted! {
    PathCreateFromUrlA PathCreateFromUrlW;
    UrlCreateFromPathA crate::urls::UrlCreateFromPathW;
    UrlCanonicalizeA crate::address::UrlCanonicalizeW;
    UrlApplySchemeA crate::address::UrlApplySchemeW;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlUnescapeA(
    url: *mut u8,
    target: *mut u8,
    size: *mut u32,
    flags: u32,
) -> i32 {
    const IN_PLACE: u32 = 0x10_0000;
    unsafe {
        let Some(mut text) = given(url) else {
            return E_INVALIDARG;
        };
        if flags & IN_PLACE != 0 {
            let none = ptr::null_mut();
            let status = crate::address::UrlUnescapeW(text.as_mut_ptr(), none, size, flags);
            // The result is never longer.
            write(url, usize::MAX, units(text.as_ptr()));
            return status;
        }
        sized(target, size, |target, size| {
            crate::address::UrlUnescapeW(text.as_mut_ptr(), target, size, flags)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlCombineA(
    base: *const u8,
    relative: *const u8,
    target: *mut u8,
    size: *mut u32,
    flags: u32,
) -> i32 {
    unsafe {
        let (base, relative) = (given(base), given(relative));
        let (base, relative) = (pointer(&base), pointer(&relative));
        sized(target, size, |target, size| {
            crate::address::UrlCombineW(base, relative, target, size, flags)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlGetPartA(
    url: *const u8,
    target: *mut u8,
    size: *mut u32,
    part: u32,
    flags: u32,
) -> i32 {
    unsafe {
        let url = given(url);
        sized(target, size, |target, size| {
            crate::address::UrlGetPartW(pointer(&url), target, size, part, flags)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlIsA(url: *const u8, what: i32) -> i32 {
    unsafe {
        let url = given(url);
        crate::address::UrlIsW(pointer(&url), what)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UrlHashA(url: *const u8, target: *mut u8, size: u32) -> i32 {
    unsafe {
        let url = given(url);
        crate::address::UrlHashW(pointer(&url), target, size)
    }
}

// --- `shell32` ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathA(
    owner: u64,
    which: i32,
    token: u64,
    how: u32,
    target: *mut u8,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        made(target, |target| {
            crate::SHGetFolderPathW(owner, which, token, how, target)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSpecialFolderPathA(
    owner: u64,
    target: *mut u8,
    which: i32,
    create: i32,
) -> i32 {
    if target.is_null() {
        return 0;
    }
    unsafe {
        made(target, |target| {
            crate::SHGetSpecialFolderPathW(owner, target, which, create)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPathFromIDListA(list: *const u8, target: *mut u8) -> i32 {
    if target.is_null() {
        return 0;
    }
    unsafe {
        made(target, |target| {
            crate::items::SHGetPathFromIDListW(list, target)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDirectoryExA(
    window: u64,
    path: *const u8,
    security: u64,
) -> i32 {
    unsafe {
        let path = given(path);
        crate::places::SHCreateDirectoryExW(window, pointer(&path), security)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteA(
    window: u64,
    verb: *const u8,
    file: *const u8,
    arguments: *const u8,
    folder: *const u8,
    show: i32,
) -> u64 {
    unsafe {
        let texts = [verb, file, arguments, folder].map(|text| given(text));
        let [verb, file, arguments, folder] = texts.each_ref().map(pointer);
        ShellExecuteW(window, verb, file, arguments, folder, show)
    }
}

/// The structure is the same, with single-byte texts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteExA(information: *mut Information) -> i32 {
    unsafe {
        let Some(narrow) = information.as_mut() else {
            return ShellExecuteExW(information);
        };
        let texts = [narrow.verb, narrow.file, narrow.arguments, narrow.folder];
        let own = texts.map(|text| given(text.cast()));
        let [verb, file, arguments, folder] = own.each_ref().map(pointer);
        (narrow.verb, narrow.file, narrow.arguments) = (verb, file, arguments);
        narrow.folder = folder;
        let done = ShellExecuteExW(narrow);
        let [verb, file, arguments, folder] = texts;
        (narrow.verb, narrow.file, narrow.arguments) = (verb, file, arguments);
        narrow.folder = folder;
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindExecutableA(
    file: *const u8,
    folder: *const u8,
    target: *mut u8,
) -> u64 {
    unsafe {
        let (file, folder) = (given(file), given(folder));
        made(target, |target| {
            crate::places::FindExecutableW(pointer(&file), pointer(&folder), target)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryFileA(
    drop: u64,
    index: u32,
    target: *mut u8,
    size: u32,
) -> u32 {
    const COUNT: u32 = u32::MAX;
    unsafe {
        let own = crate::dropped::DragQueryFileW;
        let length = own(drop, index, ptr::null_mut(), 0);
        if index == COUNT || length == 0 {
            return length;
        }
        let mut buffer = alloc::vec![0u16; length as usize + 1];
        own(drop, index, buffer.as_mut_ptr(), length + 1);
        let text = String::from_utf16_lossy(&buffer[..length as usize]);
        if target.is_null() || size == 0 {
            return text.len() as u32;
        }
        let count = text.len().min(size as usize - 1);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
        count as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconA(module: u64, path: *const u8, index: u32) -> u64 {
    unsafe {
        let path = given(path);
        crate::icons::ExtractIconW(module, pointer(&path), index)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractIconExA(
    path: *const u8,
    index: i32,
    large: *mut u64,
    small: *mut u64,
    count: u32,
) -> u32 {
    unsafe {
        let path = given(path);
        crate::icons::ExtractIconExW(pointer(&path), index, large, small, count)
    }
}

/// `SHFILEINFOA`.
#[repr(C)]
pub struct NarrowFileInfo {
    icon: u64,
    index: i32,
    attributes: u32,
    name: [u8; 260],
    kind: [u8; 80],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFileInfoA(
    path: *const u8,
    attributes: u32,
    target: *mut NarrowFileInfo,
    _size: u32,
    flags: u32,
) -> u64 {
    const BY_LIST: u32 = 8;
    const ATTRIBUTES_GIVEN: u32 = 0x2_0000;
    unsafe {
        let text = if flags & BY_LIST == 0 {
            given(path)
        } else {
            None
        };
        let start = match flags & BY_LIST {
            0 => pointer(&text),
            _ => path.cast(),
        };
        let mut info = crate::info::FileInfo::new();
        if flags & ATTRIBUTES_GIVEN != 0 && !target.is_null() {
            info.attributes = (*target).attributes;
        }
        let own = match target.is_null() {
            true => ptr::null_mut(),
            false => &raw mut info,
        };
        let size = size_of::<crate::info::FileInfo>() as u32;
        let result = crate::info::SHGetFileInfoW(start, attributes, own, size, flags);
        if let Some(target) = target.as_mut() {
            (target.icon, target.index) = (info.icon, info.index);
            target.attributes = info.attributes;
            write(target.name.as_mut_ptr(), 260, units(info.name.as_ptr()));
            write(target.kind.as_mut_ptr(), 80, units(info.kind.as_ptr()));
        }
        result
    }
}

/// `SHFILEOPSTRUCTA` has the same layout as the wide one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHFileOperationA(
    request: *mut crate::operation::FileOperation,
) -> i32 {
    /// Several consecutive texts, ending in another null.
    unsafe fn several(text: *const u16) -> Option<Vec<u16>> {
        let text: *const u8 = text.cast();
        if text.is_null() {
            return None;
        }
        let mut length = 0;
        // SAFETY: it ends in two nulls.
        let bytes = unsafe {
            while *text.add(length) != 0 || *text.add(length + 1) != 0 {
                length += 1;
            }
            core::slice::from_raw_parts(text, length)
        };
        let mut wide = wide(&String::from_utf8_lossy(bytes));
        wide.extend([0, 0]);
        Some(wide)
    }
    unsafe {
        let Some(narrow) = request.as_mut() else {
            return crate::operation::SHFileOperationW(request);
        };
        let old = (narrow.from, narrow.to, narrow.title);
        let (from, to, title) = (several(old.0), several(old.1), given(old.2.cast()));
        (narrow.from, narrow.to, narrow.title) = (pointer(&from), pointer(&to), pointer(&title));
        let status = crate::operation::SHFileOperationW(narrow);
        (narrow.from, narrow.to, narrow.title) = old;
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrRetToStrA(
    value: *mut crate::items::StrRet,
    item: *const u8,
    target: *mut *mut u8,
) -> i32 {
    #[link(name = "combase")]
    unsafe extern "system" {
        fn CoTaskMemAlloc(size: usize) -> *mut u8;
        fn CoTaskMemFree(block: *mut u8);
    }
    unsafe {
        let mut text = ptr::null_mut();
        let status = crate::items::StrRetToStrW(value, item, &mut text);
        if status != S_OK {
            return status;
        }
        let narrow = String::from_utf16_lossy(units(text));
        CoTaskMemFree(text.cast());
        *target = CoTaskMemAlloc(narrow.len() + 1);
        if (*target).is_null() {
            return crate::E_OUTOFMEMORY;
        }
        write(*target, usize::MAX, &wide(&narrow));
    }
    S_OK
}
