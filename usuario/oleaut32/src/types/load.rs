//! Finding a type library: in a `.tlb` file, among the resources of a program or a DLL, or from
//! what is recorded in the registry, in `HKEY_CLASSES_ROOT\TypeLib`.

use super::library::{is_own, loaded, model, open};
use super::model::*;
use super::{CANNOT_LOAD, E_POINTER, NOT_REGISTERED, REGISTRY_ACCESS, Result, basic, file, status};
use crate::E_INVALIDARG;
use crate::object::release;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SearchPathW(
        folders: *const u16,
        name: *const u16,
        extension: *const u16,
        size: u32,
        target: *mut u16,
        last: *mut *mut u16,
    ) -> u32;
    fn GetSystemDirectoryW(target: *mut u16, size: u32) -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const u8,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

// The registry is only needed for the ones recorded in it.
crate::lazy::lazy! { c"advapi32.dll":
    fn RegOpenKeyExW(
        key: u64, path: *const u16, options: u32, access: u32, target: *mut u64
    ) -> u32;
    fn RegCreateKeyExW(
        key: u64, path: *const u16, reserved: u32, class: *const u16, options: u32, access: u32,
        security: *const u8, target: *mut u64, disposition: *mut u32
    ) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegEnumKeyExW(
        key: u64, index: u32, name: *mut u16, size: *mut u32, reserved: u64, class: u64,
        class_size: u64, time: u64
    ) -> u32;
    fn RegGetValueW(
        key: u64, path: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u16,
        size: *mut u32
    ) -> u32;
    fn RegSetValueExW(
        key: u64, name: *const u16, reserved: u32, kind: u32, data: *const u16, size: u32
    ) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
}

const PATH_SIZE: usize = 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn text(units: &[u16]) -> Text {
    units
        .iter()
        .copied()
        .take_while(|&unit| unit != 0)
        .collect()
}

/// A file in the system folder.
pub fn system_file(name: &str) -> Text {
    let mut folder = [0; PATH_SIZE];
    // SAFETY: what is stated fits.
    unsafe { GetSystemDirectoryW(folder.as_mut_ptr(), PATH_SIZE as u32) };
    let mut path = text(&folder);
    path.push(b'\\' as u16);
    path.extend(name.encode_utf16());
    path
}

/// Where a file is, searched for as a DLL would be if it comes without a folder.
fn find(name: &[u16]) -> Option<Text> {
    let name: Vec<u16> = name.iter().copied().chain([0]).collect();
    let mut found = [0; PATH_SIZE];
    // SAFETY: the name ends in a null and the buffer has the size given.
    let size = unsafe {
        SearchPathW(
            null(),
            name.as_ptr(),
            null(),
            PATH_SIZE as u32,
            found.as_mut_ptr(),
            null_mut(),
        )
    };
    (size != 0 && (size as usize) < PATH_SIZE).then(|| text(&found))
}

/// The contents of a file, if it can be read.
pub fn file_bytes(path: &[u16]) -> Option<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    /// Anything larger than this is not a type library.
    const MOST: u64 = 256 << 20;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, null(), OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let (mut size, mut read) = (0, 0);
        let is_known = GetFileSizeEx(file, &mut size) != 0 && size <= MOST;
        let mut data = alloc::vec![0; if is_known { size as usize } else { 0 }];
        let is_read = ReadFile(file, data.as_mut_ptr(), data.len() as u32, &mut read, 0) != 0;
        CloseHandle(file);
        (is_known && is_read && read as usize == data.len()).then_some(data)
    }
}

// --- The resources of an executable ---

/// The library among the resources of a program: the one with that number or, if none is given, the
/// first.
fn resource(data: &[u8], number: Option<u32>) -> Option<&[u8]> {
    const IS_TEXT: u32 = 1 << 31;
    let word = |at: usize| {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let half = |at| Some(word(at)? as u16 as usize);
    let header = word(0x3C)? as usize;
    let (sections, optional) = (half(header + 6)?, half(header + 20)?);
    let start = header + 24;
    // The directories start earlier in 32-bit programs.
    const PROGRAM_64: usize = 0x20B;
    let directories = start + if half(start)? == PROGRAM_64 { 112 } else { 96 };
    let to_file = |address: usize| {
        (0..sections).find_map(|at| {
            let section = start + optional + at * 40;
            let (size, begin) = (word(section + 16)? as usize, word(section + 12)? as usize);
            let inside = address.checked_sub(begin).filter(|&at| at < size)?;
            Some(word(section + 20)? as usize + inside)
        })
    };
    let root = to_file(word(directories + 2 * 8)? as usize)?;
    // Each level is a list of name and place: what it is, which one and in what language.
    let entries = |table: usize| {
        let count = Some(half(table + 12)? + half(table + 14)?)?;
        Some((0..count).map(move |at| table + 16 + at * 8))
    };
    let inside = |entry: usize| Some(root + (word(entry + 4)? & !IS_TEXT) as usize);
    let is_library = |entry: usize| {
        const NAME: &[u8] = b"TYPELIB";
        let name = word(entry)?;
        let at = root + (name & !IS_TEXT) as usize;
        let is_it = name & IS_TEXT != 0 && half(at)? == NAME.len();
        let same = |(at, &unit): (usize, &u8)| half(at).is_some_and(|own| own == unit as usize);
        let places = (0..).map(|one| at + 2 + one * 2);
        (is_it && places.zip(NAME).all(same)).then_some(entry)
    };
    let libraries = inside(entries(root)?.find_map(is_library)?)?;
    let one = entries(libraries)?
        .find(|&entry| number.is_none_or(|number| word(entry) == Some(number)))?;
    let data_entry = inside(entries(inside(one)?)?.next()?)?;
    let begin = to_file(word(data_entry)? as usize)?;
    data.get(begin..begin.checked_add(word(data_entry + 4)? as usize)?)
}

/// Splits off the resource number a path may have at the end: `programa.exe\2`.
fn split(path: &[u16]) -> Option<(&[u16], u32)> {
    let at = path.iter().rposition(|&unit| unit == b'\\' as u16)?;
    let number = String::from_utf16(&path[at + 1..]).ok()?.parse().ok()?;
    Some((&path[..at], number))
}

/// Opens a library by its file.
pub fn from_file(name: &[u16]) -> Result<u64> {
    let (path, number) = match (find(name), split(name)) {
        (Some(path), _) => (path, None),
        (None, Some((path, number))) => (find(path).ok_or(CANNOT_LOAD)?, Some(number)),
        (None, None) => {
            // The OLE one is built in.
            let last = name.rsplit(|&unit| unit == b'\\' as u16).next();
            let own: Text = basic::FILE.encode_utf16().collect();
            return match last.is_some_and(|last| is_same(last, &own)) {
                true => Ok(basic::get()),
                false => Err(CANNOT_LOAD),
            };
        }
    };
    let data = file_bytes(&path).ok_or(CANNOT_LOAD)?;
    let content = match data.starts_with(b"MZ") {
        true => resource(&data, number).ok_or(CANNOT_LOAD)?,
        false => &data,
    };
    let library = file::read(content).map_err(|error| match error {
        file::UNSUPPORTED => CANNOT_LOAD,
        error => error,
    })?;
    let path = match number {
        Some(_) => name.to_vec(),
        None => path,
    };
    Ok(open(library, path))
}

/// The one used by another, which is at `path`.
pub fn linked(wanted: &Source, path: &[u16]) -> Result<u64> {
    if wanted.id == basic::ID && wanted.version.0 == basic::VERSION.0 {
        return Ok(basic::get());
    }
    if let Ok(found) = from_registry(&wanted.id, wanted.version, wanted.language) {
        return Ok(found);
    }
    let folder = path.iter().rposition(|&unit| unit == b'\\' as u16);
    let mut beside = path[..folder.map_or(0, |at| at + 1)].to_vec();
    beside.extend_from_slice(&wanted.file);
    from_file(&beside).or_else(|_| from_file(&wanted.file))
}

// --- The registry ---

const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
const USER: u64 = 0xFFFF_FFFF_8000_0001;
/// Where it is deleted from or created when it is only for this user.
const USER_CLASSES: &str = r"Software\Classes\";

/// An open key, which closes itself.
struct Key(u64);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this structure opened it.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: u64, path: &str) -> Option<Self> {
        const READ: u32 = 0x2_0019;
        let mut key = 0;
        // SAFETY: the pointers are valid during the call.
        let error = unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, READ, &mut key) };
        (error == 0).then_some(Self(key))
    }

    fn children(&self) -> Vec<String> {
        const SIZE: usize = 256;
        let mut found = Vec::new();
        loop {
            let mut name = [0; SIZE];
            let mut size = SIZE as u32;
            let (at, index) = (name.as_mut_ptr(), found.len() as u32);
            // SAFETY: the space is as large as stated.
            if unsafe { RegEnumKeyExW(self.0, index, at, &mut size, 0, 0, 0, 0) } != 0 {
                return found;
            }
            found.push(String::from_utf16_lossy(&text(&name)));
        }
    }
}

/// The main text of a key.
fn value(root: u64, path: &str) -> Option<Text> {
    /// `REG_SZ` and `REG_EXPAND_SZ`, with variables already expanded.
    const ANY_TEXT: u32 = 6;
    let mut found = [0; PATH_SIZE];
    let mut size = size_of_val(&found) as u32;
    let path = wide(path);
    // SAFETY: the space is as large as stated.
    let error = unsafe {
        RegGetValueW(
            root,
            path.as_ptr(),
            null(),
            ANY_TEXT,
            null_mut(),
            found.as_mut_ptr(),
            &mut size,
        )
    };
    (error == 0).then(|| text(&found))
}

/// Creates the key, if it is not there, and sets a text in it.
fn set(root: u64, path: &str, name: Option<&str>, new: &[u16]) -> Result<()> {
    const WRITE: u32 = 0x2_0006;
    const TEXT: u32 = 1;
    let mut key = 0;
    // SAFETY: the pointers are valid during each call, and the text has the size given.
    let error = unsafe {
        RegCreateKeyExW(
            root,
            wide(path).as_ptr(),
            0,
            null(),
            0,
            WRITE,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if error != 0 {
        return Err(REGISTRY_ACCESS);
    }
    let key = Key(key);
    let new: Vec<u16> = new.iter().copied().chain([0]).collect();
    let name = name.map(wide);
    let name = name.as_ref().map_or(null(), |name| name.as_ptr());
    let size = size_of_val(&new[..]) as u32;
    match unsafe { RegSetValueExW(key.0, name, 0, TEXT, new.as_ptr(), size) } {
        0 => Ok(()),
        _ => Err(REGISTRY_ACCESS),
    }
}

/// An identifier as it is written in the registry.
fn id_text(id: &Id) -> String {
    let number = |at: usize, count: usize| -> String {
        id[at..at + count]
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect()
    };
    let first = u32::from_le_bytes([id[0], id[1], id[2], id[3]]);
    let half = |at: usize| u16::from_le_bytes([id[at], id[at + 1]]);
    let (second, third) = (half(4), half(6));
    let (fourth, last) = (number(8, 2), number(10, 6));
    format!("{{{first:08X}-{second:04X}-{third:04X}-{fourth}-{last}}}")
}

/// The key of a version, which is in hexadecimal.
fn version_text((major, minor): (u16, u16)) -> String {
    format!("{major:x}.{minor:x}")
}

fn parse_version(text: &str) -> Option<(u16, u16)> {
    let (major, minor) = text.split_once('.')?;
    let read = |text| u16::from_str_radix(text, 16).ok();
    Some((read(major)?, read(minor)?))
}

/// Where the one recorded with that identifier is: the requested version or the newest one that can
/// stand in for it, and the language, the same one without the region or none.
fn registered_path(id: &Id, version: (u16, u16), language: u32) -> Result<Text> {
    /// Vale cualquiera.
    const NEWEST: u16 = 0xFFFF;
    let path = format!(r"TypeLib\{}", id_text(id));
    let key = Key::open(CLASSES, &path).ok_or(NOT_REGISTERED)?;
    let versions = key.children().into_iter();
    let fits = |found: &(u16, u16)| {
        version == (NEWEST, NEWEST) || found.0 == version.0 && found.1 >= version.1
    };
    let mut versions: Vec<_> = versions
        .filter_map(|name| Some((parse_version(&name).filter(fits)?, name)))
        .collect();
    // The same one before any other; otherwise, the highest.
    versions.sort_by_key(|(found, _)| (*found == version, *found));
    for (_, name) in versions.into_iter().rev() {
        const LANGUAGE_ONLY: u32 = 0x3FF;
        for language in [language, language & LANGUAGE_ONLY, 0] {
            for system in ["win64", "win32"] {
                let path = format!(r"{path}\{name}\{language:x}\{system}");
                if let Some(found) = value(CLASSES, &path) {
                    return Ok(found);
                }
            }
        }
    }
    Err(NOT_REGISTERED)
}

fn from_registry(id: &Id, version: (u16, u16), language: u32) -> Result<u64> {
    from_file(&registered_path(id, version, language)?)
}

/// `IID_IDispatch` and the one in charge of the interfaces described in a library.
const BY_NAME_PROXY: &str = "{00020420-0000-0000-C000-000000000046}";
const TYPES_PROXY: &str = "{00020424-0000-0000-C000-000000000046}";

/// The interfaces that are recorded: those used by name or that only carry types COM knows how to
/// pass.
fn interfaces(library: &Library) -> impl Iterator<Item = (&Type, &'static str)> {
    library.types.iter().filter_map(|one| {
        let has_types = one.flags & (flag::OLE | flag::DUAL) != 0;
        let proxy = match one.which {
            _ if one.id == NO_ID => return None,
            which::DISPATCH if !has_types => BY_NAME_PROXY,
            which::INTERFACE | which::DISPATCH if has_types => TYPES_PROXY,
            _ => return None,
        };
        Some((&**one, proxy))
    })
}

fn register(
    root: u64,
    base: &str,
    library: &Library,
    path: &[u16],
    help: Option<&[u16]>,
) -> Result<()> {
    let id = id_text(&library.id);
    let version = version_text(library.version);
    let ascii = |text: &str| -> Text { text.encode_utf16().collect() };
    let key = format!(r"{base}TypeLib\{id}\{version}");
    let name = library.help.text.as_ref().or(library.name.as_ref());
    set(root, &key, None, name.map_or(&[], |name| name))?;
    let system = if library.system == SYSTEM_64 {
        "win64"
    } else {
        "win32"
    };
    let language = library.language;
    set(root, &format!(r"{key}\{language:x}\{system}"), None, path)?;
    let flags = format!("{}", library.flags);
    set(root, &format!(r"{key}\FLAGS"), None, &ascii(&flags))?;
    // Unless another is given, the help is in its folder.
    let folder = path.iter().rposition(|&unit| unit == b'\\' as u16);
    let folder = &path[..folder.unwrap_or(0)];
    set(
        root,
        &format!(r"{key}\HELPDIR"),
        None,
        help.unwrap_or(folder),
    )?;
    for (one, proxy) in interfaces(library) {
        let key = format!(r"{base}Interface\{}", id_text(&one.id));
        set(root, &key, None, &one.name)?;
        set(
            root,
            &format!(r"{key}\ProxyStubClsid32"),
            None,
            &ascii(proxy),
        )?;
        let key = format!(r"{key}\TypeLib");
        set(root, &key, None, &ascii(&id))?;
        set(root, &key, Some("Version"), &ascii(&version))?;
    }
    Ok(())
}

fn remove(root: u64, path: &str) -> bool {
    // SAFETY: the text ends in a null.
    unsafe { RegDeleteTreeW(root, wide(path).as_ptr()) == 0 }
}

fn unregister(
    root: u64,
    base: &str,
    id: &Id,
    version: (u16, u16),
    language: u32,
    system: u32,
) -> Result<()> {
    let whole = format!(r"{base}TypeLib\{}", id_text(id));
    let one = format!(r"{whole}\{}", version_text(version));
    let system = if system == SYSTEM_64 {
        "win64"
    } else {
        "win32"
    };
    let language = format!(r"{one}\{language:x}");
    let file = format!(r"{language}\{system}");
    let path = value(root, &file).ok_or(NOT_REGISTERED)?;
    if let Ok(library) = from_file(&path) {
        // SAFETY: it has just been opened, and is released here.
        let content = unsafe { model(library) };
        for (one, _) in interfaces(&content) {
            let key = format!(r"{base}Interface\{}", id_text(&one.id));
            let owner = value(root, &format!(r"{key}\TypeLib"));
            // It may already belong to another library.
            if owner.is_some_and(|owner| is_same(&owner, &text(&wide(&id_text(id))))) {
                remove(root, &key);
            }
        }
        unsafe { release(library) };
    }
    if !remove(root, &file) {
        return Err(REGISTRY_ACCESS);
    }
    // And whatever is left with nothing useful inside.
    let is_empty = |path: &str, extra: &[&str]| {
        let key = Key::open(root, path);
        key.is_some_and(|key| key.children().iter().all(|name| extra.contains(&&name[..])))
    };
    if is_empty(&language, &[]) {
        remove(root, &language);
    }
    if is_empty(&one, &["FLAGS", "HELPDIR"]) {
        remove(root, &one);
    }
    if is_empty(&whole, &[]) {
        remove(root, &whole);
    }
    Ok(())
}

// --- What programs see ---

unsafe fn give_library(target: *mut u64, found: Result<u64>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = *found.as_ref().unwrap_or(&0) };
    status(found.map(|_| ()))
}

pub unsafe extern "system" fn LoadTypeLib(name: *const u16, target: *mut u64) -> i32 {
    unsafe { LoadTypeLibEx(name, 0, target) }
}

pub unsafe extern "system" fn LoadTypeLibEx(name: *const u16, how: u32, target: *mut u64) -> i32 {
    const DEFAULT: u32 = 0;
    const REGISTER: u32 = 1;
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let name = crate::text(name);
        let found = from_file(name);
        if let Ok(library) = found {
            let path = &loaded(library).path;
            let has_folder = name.contains(&(b'\\' as u16)) || name.contains(&(b'/' as u16));
            // If nothing is said, the one requested by name only is recorded. The OLE one always is
            // already.
            let is_basic = model(library).id == basic::ID;
            if how == REGISTER || how == DEFAULT && !has_folder && !is_basic {
                let done = register(CLASSES, "", &model(library), path, None);
                if let (Err(error), REGISTER) = (done, how) {
                    release(library);
                    return give_library(target, Err(error));
                }
            }
        }
        give_library(target, found)
    }
}

pub unsafe extern "system" fn LoadRegTypeLib(
    id: *const Id,
    major: u16,
    minor: u16,
    language: u32,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let id = &*id;
        let is_basic = *id == basic::ID && major == basic::VERSION.0;
        let found = match is_basic {
            true => Ok(basic::get()),
            false => from_registry(id, (major, minor), language),
        };
        give_library(target, found)
    }
}

pub unsafe extern "system" fn QueryPathOfRegTypeLib(
    id: *const Id,
    major: u16,
    minor: u16,
    language: u32,
    target: *mut *mut u16,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = null_mut();
        let id = &*id;
        let is_basic = *id == basic::ID && major == basic::VERSION.0;
        let found = match is_basic {
            true => Ok(system_file(basic::FILE)),
            false => registered_path(id, (major, minor), language),
        };
        status(found.and_then(|path| super::give_text(target, Some(&path))))
    }
}

unsafe fn register_in(
    root: u64,
    base: &str,
    library: u64,
    path: *const u16,
    help: *const u16,
) -> i32 {
    if library == 0 || path.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if !is_own(library) {
            return E_INVALIDARG;
        }
        let help = (!help.is_null()).then(|| crate::text(help));
        status(register(
            root,
            base,
            &model(library),
            crate::text(path),
            help,
        ))
    }
}

pub unsafe extern "system" fn RegisterTypeLib(
    library: u64,
    path: *const u16,
    help: *const u16,
) -> i32 {
    unsafe { register_in(CLASSES, "", library, path, help) }
}

pub unsafe extern "system" fn RegisterTypeLibForUser(
    library: u64,
    path: *const u16,
    help: *const u16,
) -> i32 {
    unsafe { register_in(USER, USER_CLASSES, library, path, help) }
}

pub unsafe extern "system" fn UnRegisterTypeLib(
    id: *const Id,
    major: u16,
    minor: u16,
    language: u32,
    system: u32,
) -> i32 {
    if id.is_null() {
        return E_POINTER;
    }
    let version = (major, minor);
    status(unregister(
        CLASSES,
        "",
        unsafe { &*id },
        version,
        language,
        system,
    ))
}

pub unsafe extern "system" fn UnRegisterTypeLibForUser(
    id: *const Id,
    major: u16,
    minor: u16,
    language: u32,
    system: u32,
) -> i32 {
    if id.is_null() {
        return E_POINTER;
    }
    let version = (major, minor);
    let id = unsafe { &*id };
    status(unregister(
        USER,
        USER_CLASSES,
        id,
        version,
        language,
        system,
    ))
}
