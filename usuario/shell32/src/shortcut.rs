//! The shortcuts that programs create and read: the `ShellLink` object, with `IShellLinkW`,
//! `IShellLinkA`, `IPersistFile`, `IShellLinkDataList` and the properties (`IPropertyStore`), which
//! is where the name that windows are grouped by goes.

use crate::link;
use crate::link_file::{Link, PARTS};
use crate::object::{UNKNOWN, guid, interface};
use crate::text::*;
use crate::words::from_narrow;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, S_FALSE, S_OK};
use crate::{execute, items, paths};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering};

const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const CLASS: u128 = interface(0x0002_1401);

/// The interfaces, in the order of their tables in the object.
const WIDE: usize = 0;
const NARROW: usize = 1;
const FILE: usize = 2;
const PROPERTIES: usize = 3;
const BLOCKS: usize = 4;
const INTERFACES: [(u128, usize); 6] = [
    (interface(0x0002_14F9), WIDE),
    (interface(0x0002_14EE), NARROW),
    (interface(0x10B), FILE), // IPersistFile
    (interface(0x10C), FILE), // IPersist
    (0x886D8EEB_8CF2_4446_8D02_CDBA1DBDCF99, PROPERTIES),
    (0x45E2B4AE_B1C3_11D0_B92F_00A0C90312E1, BLOCKS),
];

/// A property: whose it is, its number, its type and its value as stored in the file.
#[derive(Clone)]
struct Property {
    key: Key,
    kind: u16,
    value: Vec<u8>,
}

/// `PROPERTYKEY`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Key {
    set: [u8; 16],
    id: u32,
}

struct State {
    link: Link,
    properties: Vec<Property>,
    /// Where it was saved or read from.
    file: Vec<u16>,
    is_changed: bool,
}

impl State {
    /// What it opens, without variables.
    fn whole_path(&self) -> Vec<u16> {
        execute::expanded(&self.link.path)
    }
}

/// A function of a table.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Method(*const ());

// SAFETY: it is the address of a function, which does not change.
unsafe impl Sync for Method {}

/// The object: first come the addresses of the tables, which are the interfaces.
#[repr(C)]
struct Whole {
    tables: [*const Method; 5],
    references: AtomicU32,
    state: Lock<State>,
}

macro_rules! table {
    ($name:ident, $at:expr, [$($method:expr),* $(,)?]) => {
        static $name: &[Method] = &[
            Method(query::<{ $at }> as *const ()),
            Method(keep::<{ $at }> as *const ()),
            Method(drop_one::<{ $at }> as *const ()),
            $(Method($method as *const ()),)*
        ];
    };
}

table!(
    WIDE_TABLE,
    WIDE,
    [
        get_path,
        get_list::<WIDE>,
        set_list::<WIDE>,
        get_text::<DESCRIPTION>,
        set_text::<DESCRIPTION>,
        get_text::<FOLDER>,
        set_text::<FOLDER>,
        get_text::<ARGUMENTS>,
        set_text::<ARGUMENTS>,
        get_hot_key::<WIDE>,
        set_hot_key::<WIDE>,
        get_show::<WIDE>,
        set_show::<WIDE>,
        get_icon,
        set_icon,
        set_relative,
        resolve::<WIDE>,
        set_path,
    ]
);
table!(
    NARROW_TABLE,
    NARROW,
    [
        get_path_narrow,
        get_list::<NARROW>,
        set_list::<NARROW>,
        get_text_narrow::<DESCRIPTION>,
        set_text_narrow::<DESCRIPTION>,
        get_text_narrow::<FOLDER>,
        set_text_narrow::<FOLDER>,
        get_text_narrow::<ARGUMENTS>,
        set_text_narrow::<ARGUMENTS>,
        get_hot_key::<NARROW>,
        set_hot_key::<NARROW>,
        get_show::<NARROW>,
        set_show::<NARROW>,
        get_icon_narrow,
        set_icon_narrow,
        set_relative_narrow,
        resolve::<NARROW>,
        set_path_narrow,
    ]
);
table!(
    FILE_TABLE,
    FILE,
    [class_of, is_changed, load, save, saved, current_file]
);
table!(
    PROPERTIES_TABLE,
    PROPERTIES,
    [count, key_at, value_of, set_value, commit]
);
table!(
    BLOCKS_TABLE,
    BLOCKS,
    [
        add_block,
        copy_block,
        remove_block,
        get_options,
        set_options
    ]
);

/// An empty object, for `CoCreateInstance`.
pub unsafe extern "system" fn create(_: u64, id: *const u8, target: *mut u64) -> i32 {
    let tables = [
        WIDE_TABLE,
        NARROW_TABLE,
        FILE_TABLE,
        PROPERTIES_TABLE,
        BLOCKS_TABLE,
    ];
    let whole = Whole {
        tables: tables.map(<[Method]>::as_ptr),
        references: AtomicU32::new(1),
        state: Lock::new(State {
            link: Link::new(),
            properties: Vec::new(),
            file: Vec::new(),
            is_changed: false,
        }),
    };
    let this = Box::into_raw(Box::new(whole)) as u64;
    // SAFETY: it has just been created, and the reference held here is released.
    unsafe {
        let result = query::<WIDE>(this, id, target);
        drop_one::<WIDE>(this);
        result
    }
}

unsafe fn whole<'a, const AT: usize>(this: u64) -> &'a Whole {
    // SAFETY: each interface is the address of its slot in `tables`.
    unsafe { &*((this - 8 * AT as u64) as *const Whole) }
}

unsafe extern "system" fn query<const AT: usize>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        let wanted = guid(id);
        let known = INTERFACES.iter().find(|(own, _)| *own == wanted);
        let at = match known {
            Some(&(_, at)) => at,
            None if wanted == UNKNOWN => WIDE,
            None => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        keep::<AT>(this);
        *target = this - 8 * AT as u64 + 8 * at as u64;
    }
    S_OK
}

unsafe extern "system" fn keep<const AT: usize>(this: u64) -> u32 {
    unsafe { whole::<AT>(this) }
        .references
        .fetch_add(1, Ordering::Relaxed)
        + 1
}

unsafe extern "system" fn drop_one<const AT: usize>(this: u64) -> u32 {
    let left = unsafe { whole::<AT>(this) }
        .references
        .fetch_sub(1, Ordering::AcqRel)
        - 1;
    if left == 0 {
        // SAFETY: it was the last reference to what `create` made.
        drop(unsafe { Box::from_raw((this - 8 * AT as u64) as *mut Whole) });
    }
    left
}

/// Changes something, and records that it must be saved.
unsafe fn change<const AT: usize>(this: u64, action: impl FnOnce(&mut State)) -> i32 {
    let mut state = unsafe { whole::<AT>(this) }.state.lock();
    action(&mut state);
    state.is_changed = true;
    S_OK
}

const NO_ROOM: i32 = 0x8007_007A_u32 as i32;

/// Copies a text to the program's buffer. If it does not fit, gives what fits and says so.
unsafe fn copy(text: &[u16], target: *mut u16, room: i32) -> i32 {
    if target.is_null() || room <= 0 {
        return E_INVALIDARG;
    }
    let count = text.len().min(room as usize - 1);
    // SAFETY: it fits, with its null.
    unsafe { put(target, &text[..count]) };
    if count < text.len() { NO_ROOM } else { S_OK }
}

unsafe fn copy_narrow(text: &[u16], target: *mut u8, room: i32) -> i32 {
    if target.is_null() || room <= 0 {
        return E_INVALIDARG;
    }
    let text = String::from_utf16_lossy(text);
    let mut count = text.len().min(room as usize - 1);
    while !text.is_char_boundary(count) {
        count -= 1;
    }
    // SAFETY: it fits, with its null.
    unsafe {
        target.copy_from(text.as_ptr(), count);
        *target.add(count) = 0;
    }
    if count < text.len() { NO_ROOM } else { S_OK }
}

/// What `GetPath` returns: the text, and whether there was anything.
fn wanted_path(state: &State, flags: u32) -> (Vec<u16>, i32) {
    const RAW: u32 = 4;
    let path = match flags & RAW {
        0 => state.whole_path(),
        _ => state.link.path.clone(),
    };
    let result = if path.is_empty() { S_FALSE } else { S_OK };
    (path, result)
}

unsafe extern "system" fn get_path(
    this: u64,
    target: *mut u16,
    room: i32,
    found: *mut items::Found,
    flags: u32,
) -> i32 {
    unsafe {
        let state = whole::<WIDE>(this).state.lock();
        let (path, result) = wanted_path(&state, flags);
        if !found.is_null() {
            *found = items::find(&state.whole_path()).unwrap_or(items::Found::new());
        }
        match copy(&path, target, room) {
            S_OK => result,
            error => error,
        }
    }
}

unsafe extern "system" fn get_path_narrow(
    this: u64,
    target: *mut u8,
    room: i32,
    found: *mut u8,
    flags: u32,
) -> i32 {
    /// What precedes the names in `WIN32_FIND_DATAA`, and its full size.
    const BEFORE: usize = 44;
    const SIZE: usize = 320;
    unsafe {
        let state = whole::<NARROW>(this).state.lock();
        let (path, result) = wanted_path(&state, flags);
        if !found.is_null() {
            found.write_bytes(0, SIZE);
            if let Some(data) = items::find(&state.whole_path()) {
                found.copy_from((&raw const data).cast(), BEFORE);
                copy_narrow(data.name(), found.add(BEFORE), MAX_PATH as i32);
            }
        }
        match copy_narrow(&path, target, room) {
            S_OK => result,
            error => error,
        }
    }
}

/// Sets the path, with or without quotes. A bare name is searched for as in a command line and, if
/// it is not found, it is assumed to be on the desktop.
fn put_path(state: &mut State, path: &[u16]) {
    const QUOTE: u16 = b'"' as u16;
    let path = match path {
        [QUOTE, inside @ .., QUOTE] => inside,
        path => path,
    };
    let has_place = [BACKSLASH, COLON, SLASH].iter().any(|c| path.contains(c));
    state.link.path = match path {
        [] => Vec::new(),
        _ if has_place => path.to_vec(),
        _ => execute::search(None, path)
            .unwrap_or_else(|| [&items::desktop()[..], &[BACKSLASH], path].concat()),
    };
    state.link.others = Vec::new();
    state.link.list = Vec::new();
    state.link.relative = Vec::new();
}

unsafe extern "system" fn set_path(this: u64, path: *const u16) -> i32 {
    if path.is_null() {
        return E_INVALIDARG;
    }
    unsafe { change::<WIDE>(this, |state| put_path(state, units(path))) }
}

unsafe extern "system" fn set_path_narrow(this: u64, path: *const u8) -> i32 {
    if path.is_null() {
        return E_INVALIDARG;
    }
    unsafe { change::<NARROW>(this, |state| put_path(state, &from_narrow(path))) }
}

unsafe extern "system" fn get_list<const AT: usize>(this: u64, target: *mut *mut u8) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = core::ptr::null_mut();
        let state = whole::<AT>(this).state.lock();
        if state.link.path.is_empty() {
            return S_FALSE;
        }
        // Also valid for a path that no longer exists.
        let path = terminated(&state.whole_path());
        *target = items::SHSimpleIDListFromPath(path.as_ptr());
        if (*target).is_null() { S_FALSE } else { S_OK }
    }
}

unsafe extern "system" fn set_list<const AT: usize>(this: u64, list: *const u8) -> i32 {
    unsafe {
        match items::resolve(list) {
            Some(items::Place::Path(path)) => change::<AT>(this, |state| put_path(state, &path)),
            // "This PC" and the desktop are saved as their list.
            Some(_) => change::<AT>(this, |state| {
                put_path(state, &[]);
                state.link.list = [items::content(list), &[0, 0]].concat();
            }),
            None => E_INVALIDARG,
        }
    }
}

const DESCRIPTION: usize = 0;
const FOLDER: usize = 1;
const ARGUMENTS: usize = 2;

fn text_of(link: &mut Link, which: usize) -> &mut Vec<u16> {
    match which {
        DESCRIPTION => &mut link.description,
        FOLDER => &mut link.folder,
        _ => &mut link.arguments,
    }
}

unsafe extern "system" fn get_text<const WHICH: usize>(
    this: u64,
    target: *mut u16,
    room: i32,
) -> i32 {
    unsafe {
        let mut state = whole::<WIDE>(this).state.lock();
        copy(text_of(&mut state.link, WHICH), target, room)
    }
}

unsafe extern "system" fn set_text<const WHICH: usize>(this: u64, text: *const u16) -> i32 {
    unsafe {
        let text = units(text).to_vec();
        change::<WIDE>(this, |state| *text_of(&mut state.link, WHICH) = text)
    }
}

unsafe extern "system" fn get_text_narrow<const WHICH: usize>(
    this: u64,
    target: *mut u8,
    room: i32,
) -> i32 {
    unsafe {
        let mut state = whole::<NARROW>(this).state.lock();
        copy_narrow(text_of(&mut state.link, WHICH), target, room)
    }
}

/// A text with one byte per character, or empty if it is null.
unsafe fn given(text: *const u8) -> Vec<u16> {
    match text.is_null() {
        true => Vec::new(),
        // SAFETY: the caller guarantees it.
        false => unsafe { from_narrow(text) },
    }
}

unsafe extern "system" fn set_text_narrow<const WHICH: usize>(this: u64, text: *const u8) -> i32 {
    unsafe {
        let text = given(text);
        change::<NARROW>(this, |state| *text_of(&mut state.link, WHICH) = text)
    }
}

unsafe extern "system" fn get_hot_key<const AT: usize>(this: u64, target: *mut u16) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = whole::<AT>(this).state.lock().link.hot_key };
    S_OK
}

unsafe extern "system" fn set_hot_key<const AT: usize>(this: u64, key: u16) -> i32 {
    unsafe { change::<AT>(this, |state| state.link.hot_key = key) }
}

unsafe extern "system" fn get_show<const AT: usize>(this: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = whole::<AT>(this).state.lock().link.show };
    S_OK
}

unsafe extern "system" fn set_show<const AT: usize>(this: u64, show: i32) -> i32 {
    unsafe { change::<AT>(this, |state| state.link.show = show) }
}

unsafe extern "system" fn get_icon(this: u64, text: *mut u16, room: i32, index: *mut i32) -> i32 {
    if index.is_null() {
        return E_POINTER;
    }
    unsafe {
        let state = whole::<WIDE>(this).state.lock();
        *index = state.link.icon_index;
        copy(&state.link.icon, text, room)
    }
}

unsafe extern "system" fn set_icon(this: u64, text: *const u16, index: i32) -> i32 {
    unsafe {
        change::<WIDE>(this, |state| {
            (state.link.icon, state.link.icon_index) = (units(text).to_vec(), index);
        })
    }
}

unsafe extern "system" fn get_icon_narrow(
    this: u64,
    text: *mut u8,
    room: i32,
    index: *mut i32,
) -> i32 {
    if index.is_null() {
        return E_POINTER;
    }
    unsafe {
        let state = whole::<NARROW>(this).state.lock();
        *index = state.link.icon_index;
        copy_narrow(&state.link.icon, text, room)
    }
}

unsafe extern "system" fn set_icon_narrow(this: u64, text: *const u8, index: i32) -> i32 {
    unsafe {
        let text = given(text);
        change::<NARROW>(this, |state| {
            (state.link.icon, state.link.icon_index) = (text, index);
        })
    }
}

unsafe extern "system" fn set_relative(this: u64, text: *const u16, _: u32) -> i32 {
    unsafe { change::<WIDE>(this, |state| state.link.relative = units(text).to_vec()) }
}

unsafe extern "system" fn set_relative_narrow(this: u64, text: *const u8, _: u32) -> i32 {
    unsafe {
        let text = given(text);
        change::<NARROW>(this, |state| state.link.relative = text)
    }
}

/// Checks whether it is still there, or at another of the paths in the file. It does not search the
/// disk for it.
unsafe extern "system" fn resolve<const AT: usize>(this: u64, _window: u64, _flags: u32) -> i32 {
    let mut state = unsafe { whole::<AT>(this) }.state.lock();
    if state.link.path.is_empty() && !state.link.list.is_empty() {
        return S_OK;
    }
    let found = link::target(&state.link, &state.file);
    if found.is_empty() || !paths::exists(&found) {
        return S_FALSE;
    }
    if found != state.whole_path() {
        state.link.path = found;
        state.is_changed = true;
    }
    S_OK
}

// Saving and loading.

fn full_path(path: &[u16]) -> Vec<u16> {
    crate::operation::full(path).unwrap_or_else(|_| path.to_vec())
}

unsafe extern "system" fn class_of(_: u64, target: *mut u8) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    const {
        assert!(CLASS >> 64 == 0x0002_1401_0000_0000);
    }
    let bytes: [u8; 16] = [
        0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    unsafe { target.cast::<[u8; 16]>().write_unaligned(bytes) };
    S_OK
}

unsafe extern "system" fn is_changed(this: u64) -> i32 {
    match unsafe { whole::<FILE>(this) }.state.lock().is_changed {
        true => S_OK,
        false => S_FALSE,
    }
}

unsafe extern "system" fn load(this: u64, path: *const u16, _mode: u32) -> i32 {
    let path = unsafe { units(path) };
    if path.is_empty() {
        return E_INVALIDARG;
    }
    let path = full_path(path);
    let mut link = match link::load(&path) {
        Ok(link) => link,
        Err(error) => return error,
    };
    let is_properties = |block: &Vec<u8>| block.get(4..8) == Some(&PROPERTY_BLOCK.to_le_bytes());
    let properties = link.blocks.iter().position(is_properties);
    let properties = properties.map(|at| link.blocks.remove(at));
    let mut state = unsafe { whole::<FILE>(this) }.state.lock();
    *state = State {
        link,
        properties: properties.map_or(Vec::new(), |block| read_properties(&block[8..])),
        file: path,
        is_changed: false,
    };
    S_OK
}

/// Without a path, to the same file; if there is none, it does nothing.
unsafe extern "system" fn save(this: u64, path: *const u16, remember: i32) -> i32 {
    let mut state = unsafe { whole::<FILE>(this) }.state.lock();
    let path = match unsafe { units(path) } {
        [] if state.file.is_empty() => return S_OK,
        [] => state.file.clone(),
        path => full_path(path),
    };
    let mut link = state.link.clone();
    if !state.properties.is_empty() {
        link.blocks.push(property_block(&state.properties));
    }
    if let Err(status) = link::save(&link, &path) {
        return status;
    }
    if remember != 0 || state.file == path {
        state.file = path;
        state.is_changed = false;
    }
    S_OK
}

unsafe extern "system" fn saved(this: u64, path: *const u16) -> i32 {
    if !path.is_null() {
        let path = unsafe { units(path) }.to_vec();
        unsafe { whole::<FILE>(this) }.state.lock().file = path;
    }
    S_OK
}

unsafe extern "system" fn current_file(this: u64, target: *mut *mut u16) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    let state = unsafe { whole::<FILE>(this) }.state.lock();
    unsafe {
        *target = core::ptr::null_mut();
        if state.file.is_empty() {
            return S_FALSE;
        }
        *target = allocated(&state.file);
        match (*target).is_null() {
            true => E_OUTOFMEMORY,
            false => S_OK,
        }
    }
}

// Properties. They are stored as [MS-PROPSTORE] says.

const PROPERTY_BLOCK: u32 = 0xA000_0009;
const VERSION: [u8; 4] = *b"1SPS";
const EMPTY: u16 = 0;
const TEXT: u16 = 31;
const OLD_TEXT: u16 = 8;
const CLASS_ID: u16 = 72;

/// The size of the types that are a number.
fn number_size(kind: u16) -> Option<usize> {
    Some(match kind {
        16 | 17 => 1,
        2 | 18 | 11 => 2,
        3 | 19 | 4 | 10 | 22 | 23 => 4,
        20 | 21 | 5 | 7 | 64 => 8,
        _ => return None,
    })
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*bytes) as usize)
}

/// Those of a block. Those of unknown types are lost.
fn read_properties(mut data: &[u8]) -> Vec<Property> {
    const HEADER: usize = 24;
    let mut found = Vec::new();
    while let Some(size @ HEADER..) = long(data, 0) {
        let Some((storage, rest)) = data.split_at_checked(size) else {
            break;
        };
        data = rest;
        let Some(&set) = storage[8..].first_chunk::<16>() else {
            break;
        };
        if storage[4..8] != VERSION {
            continue;
        }
        let mut values = &storage[HEADER..];
        while let Some(size @ 13..) = long(values, 0) {
            let Some((value, rest)) = values.split_at_checked(size) else {
                break;
            };
            values = rest;
            let id = long(value, 4).unwrap_or(0) as u32;
            let kind = u16::from_le_bytes([value[9], value[10]]);
            let data = &value[13..];
            let data = match kind {
                TEXT => {
                    let count = long(data, 0).unwrap_or(0);
                    data.get(4..4 + 2 * count.saturating_sub(1))
                }
                CLASS_ID => data.get(..16),
                kind => number_size(kind).and_then(|size| data.get(..size)),
            };
            if let Some(data) = data {
                found.push(Property {
                    key: Key { set, id },
                    kind,
                    value: data.to_vec(),
                });
            }
        }
    }
    found
}

fn property_block(properties: &[Property]) -> Vec<u8> {
    let mut storages = Vec::new();
    let mut sets: Vec<[u8; 16]> = Vec::new();
    for property in properties {
        if !sets.contains(&property.key.set) {
            sets.push(property.key.set);
        }
    }
    for set in sets {
        let mut storage = [&[0; 4][..], &VERSION, &set].concat();
        for property in properties.iter().filter(|property| property.key.set == set) {
            let mut value = property.value.clone();
            if property.kind == TEXT {
                let count = value.len() as u32 / 2 + 1;
                value = [&count.to_le_bytes()[..], &value, &[0, 0]].concat();
            }
            value.resize(value.len().next_multiple_of(4), 0);
            storage.extend((13 + value.len() as u32).to_le_bytes());
            storage.extend(property.key.id.to_le_bytes());
            storage.push(0);
            storage.extend((property.kind as u32).to_le_bytes());
            storage.extend(value);
        }
        storage.extend([0; 4]);
        let size = storage.len() as u32;
        storage[..4].copy_from_slice(&size.to_le_bytes());
        storages.extend(storage);
    }
    storages.extend([0; 4]);
    let size = (8 + storages.len() as u32).to_le_bytes();
    [&size[..], &PROPERTY_BLOCK.to_le_bytes(), &storages].concat()
}

unsafe extern "system" fn count(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = whole::<PROPERTIES>(this).state.lock().properties.len() as u32 };
    S_OK
}

unsafe extern "system" fn key_at(this: u64, at: u32, target: *mut Key) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    let state = unsafe { whole::<PROPERTIES>(this) }.state.lock();
    match state.properties.get(at as usize) {
        Some(property) => {
            unsafe { target.write_unaligned(property.key) };
            S_OK
        }
        None => E_INVALIDARG,
    }
}

/// The size of a `PROPVARIANT`, and where it holds the value.
const VARIANT: usize = 24;
const VALUE: usize = 8;

unsafe extern "system" fn value_of(this: u64, key: *const Key, target: *mut u8) -> i32 {
    #[link(name = "combase")]
    unsafe extern "system" {
        fn CoTaskMemAlloc(size: usize) -> *mut u8;
    }
    if key.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        target.write_bytes(0, VARIANT);
        let key = key.read_unaligned();
        let state = whole::<PROPERTIES>(this).state.lock();
        // A missing one is returned empty.
        let Some(property) = state.properties.iter().find(|one| one.key == key) else {
            return S_OK;
        };
        let place = target.add(VALUE);
        let value = &property.value;
        match property.kind {
            TEXT | CLASS_ID => {
                let block = CoTaskMemAlloc(value.len() + 2);
                if block.is_null() {
                    return E_OUTOFMEMORY;
                }
                block.copy_from(value.as_ptr(), value.len());
                if property.kind == TEXT {
                    block.add(value.len()).cast::<u16>().write_unaligned(0);
                }
                place.cast::<*mut u8>().write_unaligned(block);
            }
            _ => place.copy_from(value.as_ptr(), value.len()),
        }
        target.cast::<u16>().write_unaligned(property.kind);
    }
    S_OK
}

unsafe extern "system" fn set_value(this: u64, key: *const Key, variant: *const u8) -> i32 {
    if key.is_null() || variant.is_null() {
        return E_POINTER;
    }
    unsafe {
        let key = key.read_unaligned();
        let kind = variant.cast::<u16>().read_unaligned();
        let place = variant.add(VALUE);
        let pointer = place.cast::<*const u8>();
        let (kind, value) = match kind {
            EMPTY => (EMPTY, Vec::new()),
            TEXT | OLD_TEXT => {
                let text = units(pointer.read_unaligned().cast());
                let bytes = text.iter().flat_map(|unit| unit.to_le_bytes());
                (TEXT, bytes.collect())
            }
            CLASS_ID => {
                let id = pointer.read_unaligned();
                if id.is_null() {
                    return E_INVALIDARG;
                }
                (kind, core::slice::from_raw_parts(id, 16).to_vec())
            }
            kind => match number_size(kind) {
                Some(size) => (kind, core::slice::from_raw_parts(place, size).to_vec()),
                None => return E_NOTIMPL,
            },
        };
        change::<PROPERTIES>(this, |state| {
            state.properties.retain(|property| property.key != key);
            if kind != EMPTY {
                state.properties.push(Property { key, kind, value });
            }
        })
    }
}

/// There is nothing pending: they are saved with the file.
unsafe extern "system" fn commit(_: u64) -> i32 {
    S_OK
}

// The blocks at the end and the flags.

unsafe extern "system" fn add_block(this: u64, block: *const u8) -> i32 {
    if block.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let size = block.cast::<u32>().read_unaligned() as usize;
        if size < 8 {
            return E_INVALIDARG;
        }
        let block = core::slice::from_raw_parts(block, size).to_vec();
        change::<BLOCKS>(this, |state| state.link.blocks.push(block))
    }
}

fn block_place(state: &State, kind: u32) -> Option<usize> {
    let is_wanted = |block: &Vec<u8>| block.get(4..8) == Some(&kind.to_le_bytes());
    state.link.blocks.iter().position(is_wanted)
}

unsafe extern "system" fn copy_block(this: u64, kind: u32, target: *mut *mut u8) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    }
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = core::ptr::null_mut();
        let state = whole::<BLOCKS>(this).state.lock();
        let Some(at) = block_place(&state, kind) else {
            return E_FAIL;
        };
        let block = &state.link.blocks[at];
        let copy = LocalAlloc(0, block.len());
        if copy.is_null() {
            return E_OUTOFMEMORY;
        }
        copy.copy_from(block.as_ptr(), block.len());
        *target = copy;
    }
    S_OK
}

unsafe extern "system" fn remove_block(this: u64, kind: u32) -> i32 {
    let at = block_place(&unsafe { whole::<BLOCKS>(this) }.state.lock(), kind);
    match at {
        Some(at) => unsafe {
            change::<BLOCKS>(this, |state| {
                state.link.blocks.remove(at);
            })
        },
        None => E_FAIL,
    }
}

unsafe extern "system" fn get_options(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = whole::<BLOCKS>(this).state.lock().link.options };
    S_OK
}

unsafe extern "system" fn set_options(this: u64, options: u32) -> i32 {
    unsafe {
        change::<BLOCKS>(this, |state| {
            state.link.options = options & !PARTS;
        })
    }
}
