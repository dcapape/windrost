//! More `shlwapi` shortcuts for the registry: the single-byte character ones, and those that look
//! first at the user's part and then at the machine's.

use crate::text::*;
use crate::words::from_narrow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

pub const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;
pub const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
const ANY_KIND: u32 = 0xFFFF;
const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const ALL_ACCESS: u32 = 0xF003F;
const SET_VALUE: u32 = 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegCloseKey(key: u64) -> u32;
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const u8,
        target: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegDeleteValueW(key: u64, name: *const u16) -> u32;
    fn RegEnumKeyExW(
        key: u64,
        index: u32,
        name: *mut u16,
        name_size: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_size: *mut u32,
        time: *mut u64,
    ) -> u32;
    fn RegEnumValueW(
        key: u64,
        index: u32,
        name: *mut u16,
        name_size: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegGetValueA(
        key: u64,
        path: *const u8,
        name: *const u8,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(
        key: u64,
        path: *const u16,
        options: u32,
        access: u32,
        target: *mut u64,
    ) -> u32;
    fn RegQueryValueExW(
        key: u64,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetValueExA(
        key: u64,
        name: *const u8,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegSetValueExW(
        key: u64,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
}

/// A key opened here, which closes itself.
pub struct Key(pub u64);

impl Key {
    /// Stores a raw data value. The name ends in a null.
    pub fn put(&self, name: &[u16], data: &[u8]) {
        const BINARY: u32 = 3;
        let (name, size) = (name.as_ptr(), data.len() as u32);
        // SAFETY: the amount of data is given.
        unsafe { RegSetValueExW(self.0, name, 0, BINARY, data.as_ptr(), size) };
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it was opened by `open` or `create`.
        unsafe { RegCloseKey(self.0) };
    }
}

pub unsafe fn open(key: u64, path: *const u16, access: u32) -> Result<Key, u32> {
    let mut opened = 0;
    match unsafe { RegOpenKeyExW(key, path, 0, access, &mut opened) } {
        0 => Ok(Key(opened)),
        error => Err(error),
    }
}

pub unsafe fn create(key: u64, path: *const u16, access: u32) -> Result<Key, u32> {
    let mut opened = 0;
    let (none, target) = (null_mut(), &mut opened);
    match unsafe { RegCreateKeyExW(key, path, 0, null(), 0, access, null(), target, none) } {
        0 => Ok(Key(opened)),
        error => Err(error),
    }
}

fn status(result: Result<(), u32>) -> u32 {
    result.err().unwrap_or(0)
}

/// The unnamed text of a key.
pub fn text(key: u64, path: &[u16]) -> Option<Vec<u16>> {
    const TEXTS: u32 = 2;
    let path = terminated(path);
    let mut text = alloc::vec![0u16; 1024];
    let mut size = size_of_val(&text[..]) as u32;
    // SAFETY: the text ends in a null and how much fits is given.
    let error = unsafe {
        let data = text.as_mut_ptr();
        RegGetValueW(
            key,
            path.as_ptr(),
            null(),
            TEXTS,
            null_mut(),
            data,
            &mut size,
        )
    };
    text.truncate(text.iter().position(|&c| c == 0)?);
    (error == 0 && !text.is_empty()).then_some(text)
}

// --- Single-byte characters ---

pub unsafe fn given(text: *const u8) -> Option<Vec<u16>> {
    (!text.is_null()).then(|| terminated(&unsafe { from_narrow(text) }))
}

pub fn pointer(text: &Option<Vec<u16>>) -> *const u16 {
    text.as_ref().map_or(null(), |text| text.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetValueA(
    key: u64,
    path: *const u8,
    name: *const u8,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe {
        if !kind.is_null() {
            *kind = 0;
        }
        RegGetValueA(key, path, name, ANY_KIND, kind, data, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHSetValueA(
    key: u64,
    path: *const u8,
    name: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    unsafe {
        let path = given(path);
        match create(key, pointer(&path), SET_VALUE) {
            Ok(opened) => RegSetValueExA(opened.0, name, 0, kind, data, size),
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteValueA(key: u64, path: *const u8, name: *const u8) -> u32 {
    unsafe {
        let (path, name) = (given(path), given(name));
        match open(key, pointer(&path), SET_VALUE) {
            Ok(opened) => RegDeleteValueW(opened.0, pointer(&name)),
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteKeyA(key: u64, path: *const u8) -> u32 {
    unsafe {
        let path = given(path);
        RegDeleteTreeW(key, pointer(&path))
    }
}

// --- Reading and enumerating ---

/// Like `RegGetValueW`: here nobody locks values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { RegGetValueW(key, path, name, flags, kind, data.cast(), size) }
}

/// Texts with variables are returned already expanded.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryValueExW(
    key: u64,
    name: *const u16,
    _reserved: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { RegGetValueW(key, null(), name, ANY_KIND, kind, data.cast(), size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetPathW(
    key: u64,
    path: *const u16,
    name: *const u16,
    target: *mut u16,
    _flags: u32,
) -> u32 {
    const TEXTS: u32 = 2;
    let mut size = MAX_PATH as u32 * 2;
    unsafe { RegGetValueW(key, path, name, TEXTS, null_mut(), target, &mut size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegSetPathW(
    key: u64,
    path: *const u16,
    name: *const u16,
    value: *const u16,
    _flags: u32,
) -> u32 {
    const EXPANDABLE: u32 = 2;
    unsafe {
        let text = terminated(units(value));
        match create(key, path, SET_VALUE) {
            Ok(opened) => {
                let size = size_of_val(&text[..]) as u32;
                RegSetValueExW(opened.0, name, 0, EXPANDABLE, text.as_ptr().cast(), size)
            }
            Err(error) => error,
        }
    }
}

comun::numbered! {
    SHRegGetIntW: SHRegGetIntW = 280;
}

/// A number, whether it is stored as a number or as text.
unsafe extern "system" fn SHRegGetIntW(key: u64, name: *const u16, default: i32) -> i32 {
    const TEXT: u32 = 1;
    const NUMBER: u32 = 4;
    let mut data = [0u16; 40];
    let (mut kind, mut size) = (0, size_of_val(&data) as u32 - 2);
    // SAFETY: the available room is stated.
    let error = unsafe {
        let target = data.as_mut_ptr().cast();
        RegQueryValueExW(key, name, null_mut(), &mut kind, target, &mut size)
    };
    match (error, kind) {
        (0, NUMBER) => (data[0] as u32 | (data[1] as u32) << 16) as i32,
        // SAFETY: there are zeros left after it.
        (0, TEXT) => crate::words::number(unsafe { units(data.as_ptr()) }),
        _ => default,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEnumKeyExW(
    key: u64,
    index: u32,
    name: *mut u16,
    size: *mut u32,
) -> u32 {
    let (none, no_size) = (null_mut(), null_mut());
    unsafe {
        RegEnumKeyExW(
            key,
            index,
            name,
            size,
            null_mut(),
            none,
            no_size,
            null_mut(),
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHEnumValueW(
    key: u64,
    index: u32,
    name: *mut u16,
    name_size: *mut u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { RegEnumValueW(key, index, name, name_size, null_mut(), kind, data, size) }
}

/// The longest names in the registry, with their null.
const LONGEST_NAME: usize = 16384;

/// Copies the values of a key and everything inside it.
fn copy(from: &Key, to: &Key) -> Result<(), u32> {
    const NO_MORE: u32 = 259;
    let check = |error| if error == 0 { Ok(()) } else { Err(error) };
    let mut name = alloc::vec![0u16; LONGEST_NAME];
    for index in 0.. {
        let (mut length, mut kind, mut size) = (LONGEST_NAME as u32, 0, 0);
        let name = name.as_mut_ptr();
        // SAFETY: the available room is given, and the value is read once its size is known.
        unsafe {
            let (none, no_data) = (null_mut(), null_mut());
            let (kind, size) = (&mut kind, &mut size);
            match RegEnumValueW(from.0, index, name, &mut length, none, kind, no_data, size) {
                NO_MORE => break,
                error => check(error)?,
            }
            let mut data = alloc::vec![0u8; *size as usize];
            let block = data.as_mut_ptr();
            check(RegQueryValueExW(
                from.0,
                name,
                null_mut(),
                kind,
                block,
                size,
            ))?;
            check(RegSetValueExW(to.0, name, 0, *kind, block, *size))?;
        }
    }
    for index in 0.. {
        let mut length = LONGEST_NAME as u32;
        let name = name.as_mut_ptr();
        // SAFETY: the available room is given, and the name ends in a null.
        unsafe {
            match SHEnumKeyExW(from.0, index, name, &mut length) {
                NO_MORE => break,
                error => check(error)?,
            }
            copy(
                &open(from.0, name, ALL_ACCESS)?,
                &create(to.0, name, ALL_ACCESS)?,
            )?;
        }
    }
    Ok(())
}

/// What is inside a key, into another one that already exists.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCopyKeyW(
    from: u64,
    path: *const u16,
    to: u64,
    _reserved: u32,
) -> u32 {
    let opened = unsafe { open(from, path, ALL_ACCESS) };
    let target = unsafe { open(to, null(), ALL_ACCESS) };
    status(opened.and_then(|from| copy(&from, &target?)))
}

// --- The user's and, failing that, the machine's ---

/// `HUSKEY`: the same key in both places, if it exists.
struct Both {
    user: Option<Key>,
    machine: Option<Key>,
}

/// The two keys of one of those: the user's and the machine's.
pub unsafe fn parts(key: u64) -> Option<(Option<u64>, Option<u64>)> {
    // SAFETY: it is zero or was created by one of the ones below.
    let both = unsafe { (key as *const Both).as_ref() }?;
    let own = |key: &Option<Key>| key.as_ref().map(|key| key.0);
    Some((own(&both.user), own(&both.machine)))
}

/// Removes the beginning that says where it is, if it has one.
unsafe fn relative(path: *const u16) -> Vec<u16> {
    let path = unsafe { units(path) };
    let roots = [
        "HKCU\\",
        "HKLM\\",
        "HKEY_CURRENT_USER\\",
        "HKEY_LOCAL_MACHINE\\",
    ];
    let root = roots.iter().find(|root| starts_with(path, root));
    terminated(&path[root.map_or(0, |root| root.len())..])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegOpenUSKeyW(
    path: *const u16,
    access: u32,
    parent: *const u8,
    target: *mut u64,
    ignore_user: i32,
) -> u32 {
    if path.is_null() || target.is_null() {
        return INVALID_PARAMETER;
    }
    unsafe {
        *target = 0;
        let (user, machine) = match parent.cast::<Both>().as_ref() {
            Some(both) => (
                both.user.as_ref().map(|key| key.0),
                both.machine.as_ref().map(|key| key.0),
            ),
            None => (Some(CURRENT_USER), Some(LOCAL_MACHINE)),
        };
        let path = relative(path);
        let find = |root: Option<u64>| root.and_then(|root| open(root, path.as_ptr(), access).ok());
        let both = Both {
            user: if ignore_user != 0 { None } else { find(user) },
            machine: find(machine),
        };
        if both.user.is_none() && both.machine.is_none() {
            return FILE_NOT_FOUND;
        }
        *target = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(both)) as u64;
    }
    0
}

const FOR_USER: u32 = 1;
const FORCE_USER: u32 = 2;
const FOR_MACHINE: u32 = 4;
const FORCE_MACHINE: u32 = 8;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegCreateUSKeyW(
    path: *const u16,
    access: u32,
    parent: *const u8,
    target: *mut u64,
    flags: u32,
) -> u32 {
    if path.is_null() || target.is_null() {
        return INVALID_PARAMETER;
    }
    unsafe {
        *target = 0;
        let parent = parent.cast::<Both>().as_ref();
        let relative = relative(path);
        let make = |wanted: u32, own: Option<u64>, root: u64| match flags & wanted {
            0 => Ok(None),
            _ => create(own.unwrap_or(root), relative.as_ptr(), access).map(Some),
        };
        let own = |key: &Option<Key>| key.as_ref().map(|key| key.0);
        let user = parent.and_then(|both| own(&both.user));
        let machine = parent.and_then(|both| own(&both.machine));
        let user = make(FOR_USER | FORCE_USER, user, CURRENT_USER);
        let machine = make(FOR_MACHINE | FORCE_MACHINE, machine, LOCAL_MACHINE);
        match (user, machine) {
            (Err(error), _) | (_, Err(error)) => error,
            (Ok(user), Ok(machine)) => {
                let both = alloc::boxed::Box::new(Both { user, machine });
                *target = alloc::boxed::Box::into_raw(both) as u64;
                0
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegCloseUSKey(key: u64) -> u32 {
    if key == 0 {
        return INVALID_PARAMETER;
    }
    // SAFETY: it was created by one of the ones above.
    drop(unsafe { alloc::boxed::Box::from_raw(key as *mut Both) });
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegQueryUSValueW(
    key: u64,
    name: *const u16,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ignore_user: i32,
    default: *const u8,
    default_size: u32,
) -> u32 {
    unsafe {
        let Some(both) = (key as *const Both).as_ref() else {
            return INVALID_PARAMETER;
        };
        let room = if size.is_null() { 0 } else { *size };
        let user = both.user.as_ref().filter(|_| ignore_user == 0);
        for key in [user, both.machine.as_ref()].into_iter().flatten() {
            if !size.is_null() {
                *size = room;
            }
            let error = RegGetValueW(key.0, null(), name, ANY_KIND, kind, data.cast(), size);
            if error != FILE_NOT_FOUND {
                return error;
            }
        }
        if default.is_null() || data.is_null() || room < default_size {
            return FILE_NOT_FOUND;
        }
        data.copy_from(default, default_size as usize);
        *size = default_size;
    }
    0
}

/// Opens it, queries it and closes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetUSValueW(
    path: *const u16,
    name: *const u16,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ignore_user: i32,
    default: *const u8,
    default_size: u32,
) -> u32 {
    const READ: u32 = 0x20019;
    unsafe {
        let mut key = 0;
        if SHRegOpenUSKeyW(path, READ, null(), &mut key, ignore_user) != 0 {
            // Without a key, the default for when it does not exist is left.
            let none = Both {
                user: None,
                machine: None,
            };
            key = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(none)) as u64;
        }
        let error = SHRegQueryUSValueW(
            key,
            name,
            kind,
            data,
            size,
            ignore_user,
            default,
            default_size,
        );
        SHRegCloseUSKey(key);
        error
    }
}

/// `YES`, `TRUE` or a number other than zero are valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegGetBoolUSValueW(
    path: *const u16,
    name: *const u16,
    ignore_user: i32,
    default: i32,
) -> i32 {
    const TEXT: u32 = 1;
    let mut data = [0u16; 12];
    let (mut kind, mut size) = (0, size_of_val(&data) as u32 - 2);
    // SAFETY: the available room is given, and there are zeros left after it.
    let (error, text) = unsafe {
        let target = data.as_mut_ptr().cast();
        let (kind, size) = (&mut kind, &mut size);
        let error = SHRegGetUSValueW(path, name, kind, target, size, ignore_user, null(), 0);
        (error, units(data.as_ptr()))
    };
    if error != 0 {
        return default;
    }
    if kind != TEXT {
        return data[..2].iter().any(|&part| part != 0) as i32;
    }
    let is_any = |words: [&str; 3]| words.iter().any(|word| same(text, &wide(word)));
    match () {
        _ if is_any(["YES", "TRUE", "1"]) => 1,
        _ if is_any(["NO", "FALSE", "0"]) => 0,
        _ => default,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegWriteUSValueW(
    key: u64,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
    flags: u32,
) -> u32 {
    unsafe {
        let Some(both) = (key as *const Both).as_ref() else {
            return INVALID_PARAMETER;
        };
        let places = [
            (&both.user, FOR_USER, FORCE_USER),
            (&both.machine, FOR_MACHINE, FORCE_MACHINE),
        ];
        for (key, softly, force) in places {
            let Some(key) = key else { continue };
            // Unless forced, only if it does not exist yet.
            let none = null_mut();
            let is_new =
                || RegQueryValueExW(key.0, name, null_mut(), none, null_mut(), null_mut()) != 0;
            if flags & force != 0 || flags & softly != 0 && is_new() {
                let error = RegSetValueExW(key.0, name, 0, kind, data, size);
                if error != 0 {
                    return error;
                }
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHRegSetUSValueW(
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
    flags: u32,
) -> u32 {
    const READ_WRITE: u32 = 0x2001F;
    unsafe {
        let mut key = 0;
        let error = SHRegCreateUSKeyW(path, READ_WRITE, null(), &mut key, flags);
        if error != 0 {
            return error;
        }
        let error = SHRegWriteUSValueW(key, name, kind, data, size, flags);
        SHRegCloseUSKey(key);
        error
    }
}

/// The identifier of a class, written as text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHStringFromGUIDW(id: *const u8, target: *mut u16, size: i32) -> i32 {
    let id = unsafe { crate::object::guid(id) };
    let digits = alloc::format!("{id:032X}");
    let text: String = alloc::format!(
        "{{{}-{}-{}-{}-{}}}",
        &digits[..8],
        &digits[8..12],
        &digits[12..16],
        &digits[16..20],
        &digits[20..]
    );
    if size <= text.len() as i32 {
        return 0;
    }
    unsafe { put(target, &wide(&text)) };
    text.len() as i32 + 1
}
