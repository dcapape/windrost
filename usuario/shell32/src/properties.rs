//! The properties of Explorer items (`IPropertyStore`): the name, the size, the dates, the version
//! of a program and where something in the Recycle Bin came from. They can be read, but only those
//! of a shortcut can be changed, since they are the ones saved with it.

use crate::item::{form, name};
use crate::items::{Place, find, resolve};
use crate::lazy::lazy;
use crate::object::{Object, Table, UNKNOWN, guid, interface, method, query};
use crate::owned::{Owned, ask, id_bytes};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, FILE_NOT_FOUND, S_OK};
use crate::{bin, columns, info, paths, shortcut};
use alloc::vec::Vec;
use core::ptr;

const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const ACCESS_DENIED: i32 = 0x8003_0005_u32 as i32;
const TYPE_MISMATCH: i32 = 0x8002_0005_u32 as i32;
/// `ERROR_NOT_FOUND`: the item does not have that property.
const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
pub const STORE: u128 = 0x886D8EEB_8CF2_4446_8D02_CDBA1DBDCF99;

lazy! { c"version.dll":
    fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(name: *const u16, handle: u32, size: u32, target: *mut u8) -> i32;
    fn VerQueryValueW(block: *const u8, path: *const u16, value: *mut u64, size: *mut u32) -> i32;
}

lazy! { c"propsys.dll":
    fn PSCreateMemoryPropertyStore(id: *const u8, target: *mut u64) -> i32;
}

/// `PROPERTYKEY`, with the identifier as a number.
#[derive(Clone, Copy, PartialEq)]
pub struct Key(u128, u32);

impl Key {
    pub unsafe fn read(from: *const u8) -> Self {
        unsafe { Self(guid(from), from.add(16).cast::<u32>().read_unaligned()) }
    }

    unsafe fn write(self, target: *mut u8) {
        unsafe {
            target.cast::<[u8; 16]>().write_unaligned(id_bytes(self.0));
            target.add(16).cast::<u32>().write_unaligned(self.1);
        }
    }
}

#[derive(Clone)]
pub enum Value {
    Text(Vec<u16>),
    Number(u32),
    Long(u64),
    Time(u64),
}

mod kind {
    pub const NUMBER: u64 = 19;
    pub const LONG: u64 = 21;
    pub const TEXT: u64 = 31;
    pub const TIME: u64 = 64;
}

impl Value {
    /// As a `PROPVARIANT`.
    unsafe fn write(&self, target: *mut [u64; 3]) -> i32 {
        let (kind, value) = match self {
            Self::Text(text) => (kind::TEXT, allocated(text) as u64),
            Self::Number(number) => (kind::NUMBER, *number as u64),
            Self::Long(number) => (kind::LONG, *number),
            Self::Time(time) => (kind::TIME, *time),
        };
        if kind == kind::TEXT && value == 0 {
            return E_OUTOFMEMORY;
        }
        unsafe { target.write([kind, value, 0]) };
        S_OK
    }

    fn number(&self) -> Option<u64> {
        match self {
            Self::Number(number) => Some(*number as u64),
            Self::Long(number) => Some(*number),
            _ => None,
        }
    }
}

const STORAGE: u128 = 0xB725F130_47EF_101A_A5F1_02608C9EEBAC;
const SHELL: u128 = 0x28636AA6_953D_11D2_B5D6_00C04FD918D0;
const PATHS: u128 = 0xE3E0584C_B788_4A5A_BB20_7F5A44C9ACDD;
const ITEM_NAME: Key = Key(0x6B8DA074_3B5C_43BC_886F_0A2CDCE00B6F, 100);
const FILE_NAME: Key = Key(0x41CF5AE0_F75A_4806_BD87_59C7D9248EB9, 100);
const EXTENSION: Key = Key(0xE4F10A3C_49E6_405D_8288_A23BD4EEAA6C, 100);
const DELETED: u128 = 0x9B174B33_40FF_11D2_A27E_00C04FC30871;
const VERSION: u128 = 0x0CEF7D53_FA64_11D1_A203_0000F81FEDEE;

/// What a program or a library says about itself, and its property.
const FROM_PROGRAM: [(&str, Key); 8] = [
    ("FileDescription", Key(VERSION, 3)),
    ("FileVersion", Key(VERSION, 4)),
    ("InternalName", Key(VERSION, 5)),
    ("OriginalFilename", Key(VERSION, 6)),
    ("ProductName", Key(VERSION, 7)),
    ("ProductVersion", Key(VERSION, 8)),
    (
        "CompanyName",
        Key(0xD5CDD502_2E9C_101B_9397_08002B2CF9AE, 15),
    ),
    (
        "LegalCopyright",
        Key(0x64440492_4C8B_11D1_8B70_080036B11A03, 11),
    ),
];

/// The version texts of a file, if it has any.
fn version_of(path: &[u16], all: &mut Vec<(Key, Value)>) {
    let path = terminated(path);
    // SAFETY: the texts end in a null, and what is returned lives in `data`.
    unsafe {
        let mut none = 0;
        let size = GetFileVersionInfoSizeW(path.as_ptr(), &mut none);
        if size == 0 {
            return;
        }
        let mut data = alloc::vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr()) == 0 {
            return;
        }
        let find = |path: &str| {
            let (path, mut value, mut size) = (terminated(&wide(path)), 0, 0);
            let found = VerQueryValueW(data.as_ptr(), path.as_ptr(), &mut value, &mut size);
            (found != 0 && size > 0).then_some(value)
        };
        let Some(language) = find(r"\VarFileInfo\Translation") else {
            return;
        };
        let language = (language as *const [u16; 2]).read_unaligned();
        for (name, key) in FROM_PROGRAM {
            let [tongue, page] = language;
            let path = alloc::format!(r"\StringFileInfo\{tongue:04x}{page:04x}\{name}");
            if let Some(text) = find(&path) {
                all.push((key, Value::Text(units(text as *const u16).to_vec())));
            }
        }
    }
}

/// All the properties of an item.
pub fn of(place: &Place) -> Vec<(Key, Value)> {
    let mut all = Vec::new();
    let named = [
        (Key(STORAGE, 10), form::SHOWN),
        (ITEM_NAME, form::RELATIVE),
        (Key(PATHS, 7), form::WHOLE_EDITED),
        (Key(SHELL, 24), form::NAME),
        (Key(SHELL, 30), form::WHOLE),
    ];
    for (key, form) in named {
        if let Ok(text) = name(place, form) {
            all.push((key, Value::Text(text)));
        }
    }
    let Place::Path(path) = place else {
        return all;
    };
    let is_drive = path.len() == paths::root_length(path);
    let attributes = info::attributes(path);
    let mut add = |key: Key, value: Value| all.push((key, value));
    add(
        Key(STORAGE, 4),
        Value::Text(info::kind_name(path, attributes)),
    );
    add(Key(STORAGE, 13), Value::Number(attributes));
    if let Some(deleted) = bin::about(path) {
        add(Key(DELETED, 2), Value::Text(deleted.folder()));
        add(Key(DELETED, 3), Value::Time(deleted.time));
        add(Key(STORAGE, 12), Value::Long(deleted.size));
    }
    if is_drive {
        return all;
    }
    let at = paths::name_start(path);
    let folder = path[..at].strip_suffix(&[BACKSLASH]).unwrap_or(&path[..at]);
    add(FILE_NAME, Value::Text(path[at..].to_vec()));
    add(Key(PATHS, 6), Value::Text(folder.to_vec()));
    add(Key(STORAGE, 2), Value::Text(bin::shown_name(folder)));
    let Some(found) = find(path) else {
        return all;
    };
    let is_folder = paths::is_folder(path);
    let extension = match is_folder {
        true => wide("Directory"),
        false => path[paths::extension_start(path)..].to_vec(),
    };
    add(Key(SHELL, 11), Value::Text(extension.clone()));
    if !is_folder {
        add(EXTENSION, Value::Text(extension));
        let size = columns::Facts::new(&found).size;
        // The Recycle Bin one is already set, and it is the same.
        if !bin::holds(path) {
            add(Key(STORAGE, 12), Value::Long(size));
        }
    }
    // Created, read and changed, in the order in which the disk gives them.
    for (at, number) in [15, 16, 14].into_iter().enumerate() {
        let time = (found.times[at * 2 + 1] as u64) << 32 | found.times[at * 2] as u64;
        if time != 0 {
            add(Key(STORAGE, number), Value::Time(time));
        }
    }
    let has_version = [".exe", ".dll", ".sys", ".ocx", ".cpl"].map(wide);
    let extension = &path[paths::extension_start(path)..];
    if !is_folder && has_version.iter().any(|kind| same(kind, extension)) {
        version_of(path, &mut all);
    }
    all
}

// --- The store ---

type Store = Object<Vec<(Key, Value)>>;

static STORE_TABLE: Table<8> = Table([
    store_query as *const (),
    Store::add_reference as *const (),
    Store::release as *const (),
    count as *const (),
    key_at as *const (),
    value_of as *const (),
    read_only as *const (),
    read_only_done as *const (),
]);

unsafe extern "system" fn store_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STORE]) }
}

unsafe extern "system" fn count(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = Store::at(this).data.len() as u32 };
    S_OK
}

unsafe extern "system" fn key_at(this: u64, at: u32, target: *mut u8) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    match unsafe { &Store::at(this).data }.get(at as usize) {
        Some((key, _)) => {
            unsafe { key.write(target) };
            S_OK
        }
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn value_of(this: u64, key: *const u8, target: *mut [u64; 3]) -> i32 {
    if key.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        target.write([0; 3]);
        match value_in(&Store::at(this).data, key) {
            Some(value) => value.write(target),
            // A missing one is returned empty.
            None => S_OK,
        }
    }
}

unsafe fn value_in(all: &[(Key, Value)], key: *const u8) -> Option<&Value> {
    let key = unsafe { Key::read(key) };
    let found = all.iter().find(|(known, _)| *known == key);
    found.map(|(_, value)| value)
}

extern "system" fn read_only(_: u64, _key: u64, _value: u64) -> i32 {
    ACCESS_DENIED
}

extern "system" fn read_only_done(_: u64) -> i32 {
    S_OK
}

// --- That of a shortcut ---

/// The properties of the shortcut and its file.
struct Link {
    store: Owned,
    file: Owned,
    writes: bool,
}

type LinkStore = Object<Link>;

static LINK_TABLE: Table<8> = Table([
    store_query as *const (),
    LinkStore::add_reference as *const (),
    LinkStore::release as *const (),
    link_count as *const (),
    link_key as *const (),
    link_value as *const (),
    link_set as *const (),
    link_commit as *const (),
]);

type Two = unsafe extern "system" fn(u64, u64, u64) -> i32;

unsafe fn pass(this: u64, function: usize, first: u64, second: u64) -> i32 {
    unsafe {
        let store = LinkStore::at(this).data.store.0;
        method::<Two>(store, function)(store, first, second)
    }
}

unsafe extern "system" fn link_count(this: u64, target: u64) -> i32 {
    unsafe { pass(this, 3, target, 0) }
}

unsafe extern "system" fn link_key(this: u64, at: u32, target: u64) -> i32 {
    unsafe { pass(this, 4, at as u64, target) }
}

unsafe extern "system" fn link_value(this: u64, key: u64, target: u64) -> i32 {
    unsafe { pass(this, 5, key, target) }
}

unsafe extern "system" fn link_set(this: u64, key: u64, value: u64) -> i32 {
    unsafe {
        match LinkStore::at(this).data.writes {
            true => pass(this, 6, key, value),
            false => ACCESS_DENIED,
        }
    }
}

/// The changes are saved to the file.
unsafe extern "system" fn link_commit(this: u64) -> i32 {
    type Save = unsafe extern "system" fn(u64, *const u16, i32) -> i32;
    unsafe {
        let link = &LinkStore::at(this).data;
        match link.writes {
            true => method::<Save>(link.file.0, 6)(link.file.0, ptr::null(), 1),
            false => S_OK,
        }
    }
}

fn of_link(path: &[u16], writes: bool) -> Result<u64, i32> {
    type Load = unsafe extern "system" fn(u64, *const u16, u32) -> i32;
    const PERSIST_FILE: u128 = interface(0x10B);
    let mut whole = 0;
    // SAFETY: the object belongs to this function, and the text ends in a null.
    unsafe {
        let status = shortcut::create(0, id_bytes(UNKNOWN).as_ptr(), &mut whole);
        if status != S_OK {
            return Err(status);
        }
        let whole = Owned(whole);
        let parts = (ask(whole.0, STORE), ask(whole.0, PERSIST_FILE));
        let (Some(store), Some(file)) = parts else {
            return Err(E_FAIL);
        };
        let status = method::<Load>(file.0, 5)(file.0, terminated(path).as_ptr(), 0);
        if status != S_OK {
            return Err(status);
        }
        let link = Link {
            store,
            file,
            writes,
        };
        Ok(LinkStore::create(&LINK_TABLE, link))
    }
}

/// The store of an item. Only a shortcut can be written to.
pub fn store(place: &Place, flags: u32) -> Result<u64, i32> {
    const WRITES: u32 = 2;
    let writes = flags & WRITES != 0;
    if let Place::Path(path) = place {
        if info::attributes(path) == u32::MAX {
            return Err(FILE_NOT_FOUND);
        }
        if same(&path[paths::extension_start(path)..], &wide(".lnk")) {
            return of_link(path, writes);
        }
    }
    match writes {
        true => Err(ACCESS_DENIED),
        false => Ok(Store::create(&STORE_TABLE, of(place))),
    }
}

/// The same, with the requested interface.
pub unsafe fn give_store(place: &Place, flags: u32, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match store(place, flags) {
            Ok(store) => crate::item::hand_over(store, id, target),
            Err(status) => status,
        }
    }
}

// --- What `IShellItem2` adds ---

unsafe fn wanted(place: Option<Place>, key: *const u8) -> Result<Value, i32> {
    if key.is_null() {
        return Err(E_INVALIDARG);
    }
    let all = of(&place.ok_or(E_FAIL)?);
    unsafe { value_in(&all, key) }.cloned().ok_or(NOT_FOUND)
}

pub unsafe fn value(place: Option<Place>, key: *const u8, target: *mut [u64; 3]) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        target.write([0; 3]);
        match wanted(place, key) {
            Ok(value) => value.write(target),
            Err(status) => status,
        }
    }
}

pub unsafe fn time(place: Option<Place>, key: *const u8, target: *mut u64) -> i32 {
    let found = match unsafe { wanted(place, key) } {
        Ok(Value::Time(time)) => time,
        Ok(_) => return TYPE_MISMATCH,
        Err(status) => return status,
    };
    unsafe { target.write_unaligned(found) };
    S_OK
}

pub unsafe fn text(place: Option<Place>, key: *const u8, target: *mut *mut u16) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = ptr::null_mut() };
    let text = match unsafe { wanted(place, key) } {
        Ok(Value::Text(text)) => text,
        Ok(value) => match value.number() {
            Some(number) => wide(&alloc::format!("{number}")),
            None => return TYPE_MISMATCH,
        },
        Err(status) => return status,
    };
    unsafe {
        *target = allocated(&text);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}

/// A number, if it fits in what is requested.
pub unsafe fn number<T: TryFrom<u64>>(place: Option<Place>, key: *const u8, target: *mut T) -> i32 {
    const OVERFLOW: i32 = 0x8007_0216_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    let found = match unsafe { wanted(place, key) } {
        Ok(value) => value.number(),
        Err(status) => return status,
    };
    match found.map(T::try_from) {
        Some(Ok(number)) => {
            unsafe { target.write(number) };
            S_OK
        }
        Some(Err(_)) => OVERFLOW,
        None => TYPE_MISMATCH,
    }
}

// --- The functions ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPropertyStoreFromParsingName(
    name: *const u16,
    _context: u64,
    flags: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut list = ptr::null_mut();
        let none = ptr::null_mut();
        let status = crate::items::SHParseDisplayName(name, 0, &mut list, 0, none);
        if status != S_OK {
            return status;
        }
        let status = SHGetPropertyStoreFromIDList(list, flags, id, target);
        free(list);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPropertyStoreFromIDList(
    list: *const u8,
    flags: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match resolve(list) {
            Some(place) => give_store(&place, flags, id, target),
            None => E_INVALIDARG,
        }
    }
}

/// Those of the windows, which last as long as the program. They are only its own: the taskbar
/// belongs to another one and does not see them.
static WINDOWS: comun::user::Lock<Vec<(u64, u64)>> = comun::user::Lock::new(Vec::new());

/// The properties of a window, such as the name it is grouped by.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetPropertyStoreForWindow(
    window: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    if window == 0 || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut windows = WINDOWS.lock();
        let known = windows.iter().find(|(known, _)| *known == window);
        let store = match known {
            Some(&(_, store)) => store,
            None => {
                let mut store = 0;
                let status = PSCreateMemoryPropertyStore(id_bytes(STORE).as_ptr(), &mut store);
                if status != S_OK {
                    return status;
                }
                windows.push((window, store));
                store
            }
        };
        method::<Query>(store, 0)(store, id, target)
    }
}

/// File properties are not stored anywhere, so they are not set either.
#[unsafe(no_mangle)]
pub extern "system" fn SHSetDefaultProperties(
    _window: u64,
    _item: u64,
    _flags: u32,
    _sink: u64,
) -> i32 {
    E_NOTIMPL
}
