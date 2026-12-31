//! What was left of `shell32`: folders, items, icons of a file, properties and what does not exist
//! in windrost.

use crate::items::{content, elements, from_path, give};
use crate::object::guid;
use crate::text::*;
use crate::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, FILE_NOT_FOUND, FOLDERS, S_FALSE, S_OK, paths, place,
};
use alloc::vec::Vec;
use core::ptr;

const NOT_SUPPORTED: i32 = 0x8007_0032_u32 as i32;
const ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CLSIDFromString(text: *const u16, target: *mut u8) -> i32;
    fn CoCreateInstance(
        class: *const u8,
        outer: u64,
        context: u32,
        id: *const u8,
        target: *mut u64,
    ) -> i32;
    fn PropVariantClear(value: u64) -> i32;
}

crate::lazy::lazy! { c"advapi32.dll":
    fn CheckTokenMembership(token: u64, sid: *const u8, member: *mut i32) -> i32;
}

crate::lazy::lazy! { c"user32.dll":
    fn CopyIcon(icon: u64) -> u64;
}

comun::numbered! {
    IsUserAnAdmin: IsUserAnAdmin = 680;
    ILRemoveLastID: ILRemoveLastID = 17;
    ILFindChild: ILFindChild = 24;
    ILGetNext: ILGetNext = 153;
    ILCloneFirst: ILCloneFirst = 19;
    SHCoCreateInstance: SHCoCreateInstance = 102;
    SHCLSIDFromString: SHCLSIDFromString = 147;
    SHFlushSFCache: SHFlushSFCache = 526;
    SHShellFolderView_Message: SHShellFolderView_Message = 73;
    SHCreateFileExtractIconW: SHCreateFileExtractIconW = 743;
    SHPropStgCreate: SHPropStgCreate = 685;
    SHPropStgReadMultiple: SHPropStgReadMultiple = 688;
    SHPropStgWriteMultiple: SHPropStgWriteMultiple = 689;
}

// --- Identifier lists ---

/// Removes the last one from the list in place.
unsafe extern "system" fn ILRemoveLastID(list: *mut u8) -> i32 {
    if list.is_null() {
        return 0;
    }
    unsafe {
        let whole = content(list);
        let Some(last) = elements(whole).last() else {
            return 0;
        };
        let end = whole.len() - last.len();
        list.add(end).cast::<u16>().write_unaligned(0);
    }
    1
}

/// What remains of `child` after removing `parent`, if it is inside.
unsafe extern "system" fn ILFindChild(parent: *const u8, child: *const u8) -> *const u8 {
    if parent.is_null() || child.is_null() {
        return ptr::null();
    }
    unsafe {
        let parent = content(parent);
        match content(child).starts_with(parent) {
            true => child.add(parent.len()),
            false => ptr::null(),
        }
    }
}

unsafe extern "system" fn ILGetNext(list: *const u8) -> *const u8 {
    if list.is_null() {
        return list;
    }
    match elements(unsafe { content(list) }).next() {
        Some(first) => list.wrapping_add(first.len()),
        None => ptr::null(),
    }
}

unsafe extern "system" fn ILCloneFirst(list: *const u8) -> *mut u8 {
    if list.is_null() {
        return ptr::null_mut();
    }
    let mut copy = ptr::null_mut();
    unsafe { give(&mut copy, elements(content(list)).next().unwrap_or(&[])) };
    copy
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPathFromIDListEx(
    list: *const u8,
    target: *mut u16,
    size: u32,
    _options: u32,
) -> i32 {
    let mut path = [0u16; MAX_PATH];
    unsafe {
        if target.is_null() || crate::items::SHGetPathFromIDListW(list, path.as_mut_ptr()) == 0 {
            return 0;
        }
        let path = units(path.as_ptr());
        let fits = path.len() < size as usize;
        if fits {
            put(target, path);
        }
        fits as i32
    }
}

/// Like `SHGetSpecialFolderLocation`, with the arguments of the new ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderLocation(
    window: u64,
    which: i32,
    _token: u64,
    _reserved: u32,
    target: *mut *mut u8,
) -> i32 {
    unsafe { crate::items::SHGetSpecialFolderLocation(window, which, target) }
}

// --- Carpetas ---

/// Creates the folder with all its missing parents.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateDirectoryExW(
    _window: u64,
    path: *const u16,
    security: u64,
) -> i32 {
    const BAD_PATH: i32 = 161;
    const PATH_NOT_FOUND: i32 = 3;
    const TOO_LONG: i32 = 206;
    let path = unsafe { units(path) };
    let path: Vec<u16> = path
        .iter()
        .map(|&c| if c == SLASH { BACKSLASH } else { c })
        .collect();
    if paths::root_length(&path) < 2 {
        return BAD_PATH;
    }
    if path.len() > MAX_PATH - 12 {
        return TOO_LONG;
    }
    let make = |path: &[u16]| {
        let path = terminated(path);
        // SAFETY: the text ends in a null.
        unsafe {
            match CreateDirectoryW(path.as_ptr(), security) {
                0 => GetLastError() as i32,
                _ => 0,
            }
        }
    };
    let status = make(&path);
    if status != PATH_NOT_FOUND {
        return status;
    }
    let start = paths::root_length(&path);
    for at in start..path.len() {
        if path[at] == BACKSLASH && at > start {
            make(&path[..at]);
        }
    }
    make(&path)
}

/// A known folder and another one inside it, which is created if requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFolderPathAndSubDirW(
    window: u64,
    which: i32,
    token: u64,
    how: u32,
    inside: *const u16,
    target: *mut u16,
) -> i32 {
    const CREATE: i32 = 0x8000;
    const PATH_NOT_FOUND: i32 = 0x8007_0003_u32 as i32;
    unsafe {
        let status = crate::SHGetFolderPathW(window, which, token, how, target);
        if status != S_OK || units(inside).is_empty() {
            return status;
        }
        if paths::PathAppendW(target, inside) == 0 {
            return E_INVALIDARG;
        }
        if which & CREATE != 0 {
            SHCreateDirectoryExW(0, target, 0);
        }
        match paths::is_folder(units(target)) {
            true => S_OK,
            false => PATH_NOT_FOUND,
        }
    }
}

/// The user's folders have a fixed place.
#[unsafe(no_mangle)]
pub extern "system" fn SHSetKnownFolderPath(_id: u64, _flags: u32, _token: u64, _path: u64) -> i32 {
    ACCESS_DENIED
}

#[unsafe(no_mangle)]
pub extern "system" fn SHSetFolderPathW(_which: i32, _token: u64, _flags: u32, _path: u64) -> i32 {
    ACCESS_DENIED
}

/// Translated names are stored in `desktop.ini`, which is not looked at here.
#[unsafe(no_mangle)]
pub extern "system" fn SHSetLocalizedName(_path: u64, _library: u64, _id: i32) -> i32 {
    NOT_SUPPORTED
}

extern "system" fn SHFlushSFCache() {}

/// Everyone is, except for the programs that have been opened with fewer rights.
extern "system" fn IsUserAnAdmin() -> i32 {
    /// `S-1-5-32-544`.
    const ADMINISTRATORS: [u8; 16] = [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];
    let mut is_member = 0;
    // SAFETY: the pointers are valid during the call.
    unsafe { CheckTokenMembership(0, ADMINISTRATORS.as_ptr(), &mut is_member) };
    is_member
}

// --- Elementos ---

/// One by its list: absolute, or its folder's and its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateShellItem(
    parent: *const u8,
    folder: u64,
    item: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || item.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut start = ptr::null_mut();
        if parent.is_null() && folder != 0 {
            let status = crate::item::SHGetIDListFromObject(folder, &mut start);
            if status != S_OK {
                return status;
            }
        }
        let before = if start.is_null() { parent } else { start };
        let list = [content(before), content(item)].concat();
        crate::text::free(start);
        *target = crate::item::from_list(&list);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateItemInKnownFolder(
    folder: *const u8,
    _flags: u32,
    name: *const u16,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if folder.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let wanted = guid(folder);
        let Some(folder) = FOLDERS.iter().find(|folder| folder.id == wanted) else {
            return FILE_NOT_FOUND;
        };
        let mut path = place(folder, true);
        path.pop(); // the null
        let name = units(name);
        if !name.is_empty() {
            path = [&path[..], &[BACKSLASH], name].concat();
        }
        match from_path(&path) {
            Ok(list) => crate::item::hand_over(crate::item::from_list(&list), id, target),
            Err(status) => status,
        }
    }
}

/// There is nowhere to keep properties while something is being opened.
#[unsafe(no_mangle)]
pub extern "system" fn SHSetTemporaryPropertyForItem(_item: u64, _key: u64, _value: u64) -> i32 {
    E_NOTIMPL
}

/// Tells which programs the requester offers for some classes: none is offered.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocCreateForClasses(
    _classes: u64,
    _count: u32,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    E_NOTIMPL
}

// --- Programas e iconos ---

/// Which program a file is opened with. More than 32 if it knows.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindExecutableW(
    file: *const u16,
    folder: *const u16,
    target: *mut u16,
) -> u64 {
    const FOUND: u64 = 42;
    const NOT_FOUND: u64 = 2;
    const NO_ASSOCIATION: u64 = 31;
    unsafe {
        if !target.is_null() {
            *target = 0;
        }
        let (file, folder) = (units(file), units(folder));
        let inside = [folder, &[BACKSLASH], file].concat();
        let whole = match () {
            _ if !folder.is_empty() && paths::exists(&inside) => inside,
            _ if paths::exists(file) => paths::canonical(file),
            _ => match crate::execute::search(None, file) {
                Some(path) => path,
                None => return NOT_FOUND,
            },
        };
        let extension = &whole[paths::extension_start(&whole)..];
        let is_program = same(extension, &wide(".exe")) || same(extension, &wide(".com"));
        let program = match is_program {
            true => whole,
            false => {
                let Some(line) = crate::execute::associated(extension) else {
                    return NO_ASSOCIATION;
                };
                crate::info::launched(&line).unwrap_or_default()
            }
        };
        if program.is_empty() {
            return NO_ASSOCIATION;
        }
        if program.len() < MAX_PATH && !target.is_null() {
            put(target, &program);
        }
    }
    FOUND
}

/// The icon a file is shown with: its own or that of its type. `path` receives where it came from.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractAssociatedIconW(
    module: u64,
    path: *mut u16,
    index: *mut u16,
) -> u64 {
    const ICON: u32 = 0x100;
    if path.is_null() || index.is_null() {
        return 0;
    }
    unsafe {
        let own = crate::icons::ExtractIconW(0, path, *index as u32);
        if own > 1 {
            return own;
        }
        let mut info = crate::info::FileInfo::new();
        let size = size_of::<crate::info::FileInfo>() as u32;
        crate::info::SHGetFileInfoW(path, 0, &mut info, size, ICON);
        if info.icon != 0 {
            GetModuleFileNameW(module, path, MAX_PATH as u32);
            *index = 0;
        }
        info.icon
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtractAssociatedIconExW(
    path: *mut u16,
    index: *mut u16,
    id: *mut u16,
) -> u64 {
    unsafe {
        if !id.is_null() {
            *id = 0;
        }
        ExtractAssociatedIconW(0, path, index)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateIcon(_module: u64, icon: u64) -> u64 {
    unsafe { CopyIcon(icon) }
}

/// Provides the icon of a file, which may not exist: what is said about it is enough.
unsafe extern "system" fn SHCreateFileExtractIconW(
    path: *const u16,
    attributes: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || path.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        crate::folder::icon_of(units(path), Some(attributes), id, target)
    }
}

/// There are no overlays to put on icons.
#[unsafe(no_mangle)]
pub extern "system" fn SHLoadNonloadedIconOverlayIdentifiers() -> i32 {
    S_OK
}

/// There are no network files stored for when the network is unavailable.
#[unsafe(no_mangle)]
pub extern "system" fn SHIsFileAvailableOffline(_path: u64, _status: u64) -> i32 {
    E_FAIL
}

/// `SHFileOperationW` deletes them before returning: they are never handed out.
#[unsafe(no_mangle)]
pub extern "system" fn SHFreeNameMappings(_mappings: u64) {}

// --- How files are shown ---

/// Extensions are shown, and hidden files are not. It is all in bits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSettings(target: *mut u32, mask: u32) {
    const SHOW_EXTENSIONS: u32 = 2;
    if !target.is_null() {
        unsafe { *target = SHOW_EXTENSIONS & mask };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetSetSettings(target: *mut u32, mask: u32, set: i32) {
    if set == 0 {
        unsafe { SHGetSettings(target, mask) };
    }
}

/// There are no Explorer windows to send anything to.
extern "system" fn SHShellFolderView_Message(_window: u64, _message: u32, _value: u64) -> usize {
    0
}

// --- COM ---

unsafe extern "system" fn SHCLSIDFromString(text: *const u16, target: *mut u8) -> i32 {
    unsafe { CLSIDFromString(text, target) }
}

/// The class may be given in writing.
unsafe extern "system" fn SHCoCreateInstance(
    text: *const u16,
    class: *const u8,
    outer: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const IN_PROCESS: u32 = 1;
    let mut own = [0u8; 16];
    unsafe {
        if text.is_null() {
            return CoCreateInstance(class, outer, IN_PROCESS, id, target);
        }
        match CLSIDFromString(text, own.as_mut_ptr()) {
            S_OK => CoCreateInstance(own.as_ptr(), outer, IN_PROCESS, id, target),
            status => status,
        }
    }
}

// --- Property sets (`IPropertyStorage`) ---

type Method = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;

/// Reads several properties from a set of the program and fills in the code page if missing.
unsafe extern "system" fn SHPropStgReadMultiple(
    storage: u64,
    _page: u32,
    count: u32,
    which: u64,
    values: u64,
) -> i32 {
    if storage == 0 {
        return E_INVALIDARG;
    }
    unsafe { crate::object::method::<Method>(storage, 3)(storage, count, which, values) }
}

unsafe extern "system" fn SHPropStgWriteMultiple(
    storage: u64,
    _page: *mut u32,
    count: u32,
    which: u64,
    values: u64,
    first: u32,
) -> i32 {
    type Write = unsafe extern "system" fn(u64, u32, u64, u64, u32) -> i32;
    if storage == 0 {
        return E_INVALIDARG;
    }
    unsafe { crate::object::method::<Write>(storage, 4)(storage, count, which, values, first) }
}

/// Opens it, or creates it if allowed.
unsafe extern "system" fn SHPropStgCreate(
    set: u64,
    id: *const u8,
    class: *const u8,
    flags: u32,
    mode: u32,
    how: u32,
    target: *mut u64,
    page: *mut u32,
) -> i32 {
    type Open = unsafe extern "system" fn(u64, *const u8, u32, *mut u64) -> i32;
    type Create = unsafe extern "system" fn(u64, *const u8, *const u8, u32, u32, *mut u64) -> i32;
    const OPEN_EXISTING: u32 = 3;
    const CREATE_ALWAYS: u32 = 2;
    const UTF8: u32 = 65001;
    if set == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if !page.is_null() {
            *page = UTF8;
        }
        if how != CREATE_ALWAYS {
            let status = crate::object::method::<Open>(set, 4)(set, id, mode, target);
            if status >= 0 || how == OPEN_EXISTING {
                return status;
            }
        }
        crate::object::method::<Create>(set, 3)(set, id, class, flags, mode, target)
    }
}

/// Clears several values at once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHClearPropVariantArray(values: u64, count: u32) -> i32 {
    /// `PROPVARIANT`.
    const SIZE: u64 = 24;
    for at in 0..count as u64 {
        unsafe { PropVariantClear(values + at * SIZE) };
    }
    S_OK
}

// --- Several from `shlwapi` ---

comun::numbered! {
    IsOS: IsOS = 437;
    SHCreateThreadWithHandle: SHCreateThreadWithHandle = 615;
}

/// Which Windows it is: a modern 64-bit one, for one person.
extern "system" fn IsOS(which: u32) -> i32 {
    const NT: u32 = 1;
    const TWO_THOUSAND_OR_LATER: [u32; 3] = [7, 8, 18];
    const PROFESSIONAL: u32 = 20;
    const SIXTY_FOUR: u32 = 33;
    (which == NT
        || TWO_THOUSAND_OR_LATER.contains(&which)
        || [PROFESSIONAL, SIXTY_FOUR].contains(&which)) as i32
}

type Routine = unsafe extern "system" fn(u64) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: *const u16) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: Routine,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn SetEvent(event: u64) -> i32;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: u64, how: u32) -> i32;
    fn CoUninitialize();
}

const START_COM: u32 = 8;
const APARTMENT: u32 = 2;

struct Start {
    routine: Option<Routine>,
    /// Runs on the new thread while the creating one waits.
    before: Option<Routine>,
    argument: u64,
    flags: u32,
    ready: u64,
}

unsafe extern "system" fn started(argument: u64) -> u32 {
    unsafe {
        let start = alloc::boxed::Box::from_raw(argument as *mut Start);
        let with_com = start.flags & START_COM != 0 && CoInitializeEx(0, APARTMENT) >= 0;
        if let Some(before) = start.before {
            before(start.argument);
        }
        if start.ready != 0 {
            SetEvent(start.ready);
        }
        let result = start.routine.map_or(0, |routine| routine(start.argument));
        if with_com {
            CoUninitialize();
        }
        result
    }
}

/// If the thread is requested, it must be closed.
unsafe extern "system" fn SHCreateThreadWithHandle(
    routine: Option<Routine>,
    argument: u64,
    flags: u32,
    before: Option<Routine>,
    target: *mut u64,
) -> i32 {
    const FOREVER: u32 = u32::MAX;
    unsafe {
        let ready = match before {
            Some(_) => CreateEventW(0, 1, 0, ptr::null()),
            None => 0,
        };
        let start = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Start {
            routine,
            before,
            argument,
            flags,
            ready,
        }));
        let thread = CreateThread(0, 0, started, start as u64, 0, ptr::null_mut());
        if thread == 0 {
            drop(alloc::boxed::Box::from_raw(start));
        } else if ready != 0 {
            WaitForSingleObject(ready, FOREVER);
        }
        if ready != 0 {
            CloseHandle(ready);
        }
        match target.is_null() {
            true if thread != 0 => _ = CloseHandle(thread),
            true => {}
            false => *target = thread,
        }
        (thread != 0) as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateThread(
    routine: Option<Routine>,
    argument: u64,
    flags: u32,
    before: Option<Routine>,
) -> i32 {
    unsafe { SHCreateThreadWithHandle(routine, argument, flags, before, ptr::null_mut()) }
}

/// Completes what is typed with file names: there is no list to offer, and the box stays as it was.
#[unsafe(no_mangle)]
pub extern "system" fn SHAutoComplete(window: u64, _flags: u32) -> i32 {
    if window == 0 { E_INVALIDARG } else { S_OK }
}

/// The types that can do something when opened.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocIsDangerous(name: *const u16) -> i32 {
    const DANGEROUS: [&str; 24] = [
        ".bat", ".chm", ".cmd", ".com", ".cpl", ".exe", ".gadget", ".hta", ".inf", ".js", ".jse",
        ".lnk", ".msi", ".msp", ".pif", ".ps1", ".reg", ".scr", ".sct", ".url", ".vb", ".vbe",
        ".vbs", ".wsf",
    ];
    let name = unsafe { units(name) };
    let extension = &name[paths::extension_start(name)..];
    let is_dangerous = |kind: &str| same(extension, &wide(kind));
    DANGEROUS.iter().any(|kind| is_dangerous(kind)) as i32
}

/// The queries on an already open key: only their order is known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocQueryStringByKeyW(
    _flags: u32,
    kind: u32,
    key: u64,
    verb: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    const COMMAND: u32 = 1;
    const PROGRAM: u32 = 2;
    const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;
    const E_POINTER: i32 = 0x8000_4003_u32 as i32;
    if size.is_null() || !matches!(kind, COMMAND | PROGRAM) {
        return E_INVALIDARG;
    }
    let verb = match unsafe { units(verb) } {
        [] => wide("open"),
        verb => verb.to_vec(),
    };
    let path = [&wide("shell\\")[..], &verb, &wide("\\command")].concat();
    let Some(mut text) = crate::settings::text(key, &path) else {
        return NO_ASSOCIATION;
    };
    if kind == PROGRAM {
        match crate::info::launched(&text) {
            Some(program) => text = program,
            None => return NO_ASSOCIATION,
        }
    }
    unsafe {
        let needed = text.len() as u32 + 1;
        let room = core::mem::replace(&mut *size, needed);
        match () {
            _ if target.is_null() => S_FALSE,
            _ if room < needed => E_POINTER,
            _ => {
                put(target, &text);
                S_OK
            }
        }
    }
}

/// The total size of what is in a folder. Installers use it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetDiskFreeSpaceExW(
    path: *const u16,
    available: *mut u64,
    total: *mut u64,
    free: *mut u64,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    unsafe { GetDiskFreeSpaceExW(path, available, total, free) }
}

/// Registers programs for file types (`IApplicationAssociationRegistration`): here the user always
/// chooses.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateAssociationRegistration(
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 0 };
    E_NOTIMPL
}
