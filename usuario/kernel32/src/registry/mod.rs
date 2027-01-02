//! The registry of `advapi32`: `HKEY_LOCAL_MACHINE`, `HKEY_USERS`, `HKEY_CURRENT_USER` and
//! `HKEY_CLASSES_ROOT`. The kernel knows nothing about it: it is files that the DLLs of each
//! process read and write in turns (see `store.rs`).
//!
//! As in Windows, programs without the rights of an administrator only change what belongs to the
//! user (see `broker.rs`).
//!
//! Each key has its permissions (see `security.rs`).
//!
//! Differences from Windows: there are no links between keys; the two views, the 32-bit and the
//! 64-bit one, share the classes entirely; and neither `HKEY_CURRENT_CONFIG` nor the performance data exist.

mod broker;
mod formats;
mod former;
mod hive;
pub mod more;
mod noted;
mod notify;
mod old;
mod saved;
pub mod security;
mod store;
mod transacted;
mod tree;
mod zone;

use crate::entries::Whole;
use crate::environment::ExpandEnvironmentStringsW;
use crate::text::{copy_text, wide};
use crate::{Bool, FALSE, error, time};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;
pub use formats::{
    compatibility, read_environment, read_formats, read_languages, save_formats, save_languages,
};
pub use noted::turn_off as note_nothing;
pub use store::SWITCHES;
use store::Store;
use transacted::{Deal, change_in, change_key, deal_of, with_key};
use tree::{Change, Id, Key, Tree, Value};
pub use zone::{read_zone, save_zone};

/// A Win32 error, which is what all these functions return.
type Result<T = ()> = core::result::Result<T, u32>;

const UNKNOWN_KEY: u32 = 1010; // ERROR_BADKEY
const KEY_DELETED: u32 = 1018;
const CHILD_MUST_BE_VOLATILE: u32 = 1021;
const BAD_PATHNAME: u32 = 161;
const NO_MORE_ITEMS: u32 = 259;
const NOACCESS: u32 = 998;
const DATATYPE_MISMATCH: u32 = 1629;
const UNSUPPORTED_TYPE: u32 = 1630;

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const BINARY: u32 = 3;
const DWORD: u32 = 4;
const MULTI_SZ: u32 = 7;
const QWORD: u32 = 11;

/// Permissions with which a key is opened.
const QUERY_VALUE: u32 = 1;
const SET_VALUE: u32 = 2;
const ENUMERATE: u32 = 8;
const NOTIFY: u32 = 0x10;
const DELETE: u32 = 0x1_0000;
const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;
const ALL_ACCESS: u32 = 0xF_003F;
/// 64-bit and 32-bit views.
const VIEWS: u32 = 0x300;
const VIEW_32: u32 = 0x200;

const MAX_KEY_NAME: usize = 256;
const MAX_VALUE_NAME: usize = 16383;

/// An open key.
struct Open {
    /// Where it is: those of `HKEY_CLASSES_ROOT` can be in two places, first that of the user and
    /// then that of the machine.
    places: Vec<Id>,
    access: u32,
    watches: Vec<Arc<notify::Watch>>,
    /// The transaction that it was opened in.
    deal: Option<Arc<Deal>>,
}

struct Handles {
    open: BTreeMap<u64, Open>,
    next: u64,
}

/// They resemble those of Windows in that they are multiples of four. They start far from those of
/// the kernel, and below the predefined keys.
static HANDLES: Lock<Handles> = Lock::new(Handles {
    open: BTreeMap::new(),
    next: 0x1000_0000,
});

fn finish(result: Result) -> u32 {
    noted::flush();
    result.err().unwrap_or(0)
}

/// Reads arbitrary data as UTF-16. If there is an extra byte, it is completed with a zero.
pub fn units(data: &[u8]) -> Vec<u16> {
    let unit = |pair: &[u8]| u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]);
    data.chunks(2).map(unit).collect()
}

fn to_bytes(text: &[u16]) -> Vec<u8> {
    text.iter().flat_map(|unit| unit.to_le_bytes()).collect()
}

/// Text argument of a function ending in `A`.
unsafe fn narrow(text: *const u8) -> Option<Vec<u16>> {
    if text.is_null() {
        return None;
    }
    let mut text = unsafe { crate::text::to_wide(text) };
    text.pop();
    Some(text)
}

/// And of one ending in `W`.
unsafe fn given(text: *const u16) -> Option<Vec<u16>> {
    (!text.is_null()).then(|| unsafe { wide(text) }.to_vec())
}

fn to_narrow(text: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(text).into_bytes()
}

fn is_text(kind: u32) -> bool {
    matches!(kind, SZ | EXPAND_SZ | MULTI_SZ)
}

// --- Claves abiertas ---

/// Where a predefined key is. In 64-bit programs they may come sign-extended or not.
fn predefined(key: u64) -> Option<Result<Vec<Id>>> {
    if !matches!(key >> 32, 0 | 0xFFFF_FFFF) {
        return None;
    }
    Some(Ok(match key as u32 {
        0x8000_0000 => alloc::vec![tree::USER_CLASSES, tree::MACHINE_CLASSES],
        0x8000_0001 => alloc::vec![tree::USER],
        0x8000_0002 => alloc::vec![tree::MACHINE],
        0x8000_0003 => alloc::vec![tree::USERS],
        // The performance data and the current configuration.
        0x8000_0004 | 0x8000_0005 | 0x8000_0050 | 0x8000_0060 => {
            return Some(Err(error::FILE_NOT_FOUND));
        }
        _ => return None,
    }))
}

/// Places where a key is, if it was opened with these permissions. The predefined ones have not been
/// opened by anyone: it is looked at each time.
fn places(tree: &Tree, key: u64, access: u32) -> Result<Vec<Id>> {
    let places = match predefined(key) {
        Some(found) => {
            let found = found?;
            if access != 0 {
                security::need(tree, found[0], access)?;
            }
            found
        }
        None => {
            let handles = HANDLES.lock();
            let open = handles.open.get(&key).ok_or(error::INVALID_HANDLE)?;
            if open.access & access != access {
                return Err(error::ACCESS_DENIED);
            }
            open.places.clone()
        }
    };
    let places: Vec<Id> = places
        .into_iter()
        .filter(|&id| tree.get(id).is_some())
        .collect();
    if places.is_empty() {
        return Err(KEY_DELETED);
    }
    Ok(places)
}

/// Specific permissions the generic ones are equivalent to.
fn expand_access(access: u32) -> u32 {
    let generic = [
        (0x8000_0000, READ),
        (0x4000_0000, WRITE),
        (0x2000_0000, READ),
        (0x1000_0000, ALL_ACCESS),
    ];
    let given = generic.iter().filter(|(bit, _)| access & bit != 0);
    given.fold(access & !VIEWS, |all, (_, meaning)| all | meaning)
}

/// The permissions that a key is opened with. It fails if it does not allow them, unless what is
/// asked for is whatever there may be.
fn allowed(store: &Store, places: &[Id], access: u32) -> Result<u32> {
    let Some(&id) = places.first() else {
        return Ok(access);
    };
    let granted = security::granted(&store.tree, id, crate::security::who().identity());
    let wanted = expand_access(access & !MAXIMUM_ALLOWED);
    if wanted & SYSTEM_SECURITY != 0 {
        security::need_audit()?;
    }
    if wanted & !granted & ALL_ACCESS != 0 {
        noted::used(&store.tree, id, wanted, None);
        return Err(error::ACCESS_DENIED);
    }
    match access & MAXIMUM_ALLOWED {
        0 => Ok(wanted),
        _ if granted == 0 => Err(error::ACCESS_DENIED),
        _ => Ok(granted | wanted),
    }
}

fn new_handle(store: &Store, places: Vec<Id>, access: u32) -> u64 {
    let mut handles = HANDLES.lock();
    let key = handles.next;
    handles.next += 4;
    let open = Open {
        places,
        access: expand_access(access),
        watches: Vec::new(),
        deal: store.deal.clone(),
    };
    let (first, access) = (open.places.first().copied(), open.access);
    handles.open.insert(key, open);
    drop(handles);
    if let Some(id) = first {
        noted::used(&store.tree, id, access, Some(key));
    }
    key
}

/// Splits a path. Repeated and trailing backslashes are accepted, but not leading ones.
fn split(path: &[u16]) -> Result<Vec<&[u16]>> {
    const SLASH: u16 = b'\\' as u16;
    if path.first() == Some(&SLASH) {
        return Err(BAD_PATHNAME);
    }
    let parts: Vec<&[u16]> = path
        .split(|&c| c == SLASH)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.iter().any(|part| part.len() > MAX_KEY_NAME) {
        return Err(error::INVALID_PARAMETER);
    }
    Ok(parts)
}

fn walk(tree: &Tree, start: Id, parts: &[&[u16]]) -> Option<Id> {
    parts
        .iter()
        .try_fold(start, |id, part| tree.child(id, part))
}

/// Places where a key inside another one is.
fn find(tree: &Tree, places: &[Id], path: &[u16]) -> Result<Vec<Id>> {
    let parts = split(path)?;
    let found: Vec<Id> = places
        .iter()
        .filter_map(|&start| walk(tree, start, &parts))
        .collect();
    if found.is_empty() {
        return Err(error::FILE_NOT_FOUND);
    }
    Ok(found)
}

/// Where a path starts to be looked for, and which one it is, according to the requested view. As
/// in Windows, what a 32-bit program would have in `HKLM\SOFTWARE` is in `WOW6432Node`, even when
/// starting from a key of the other view. Without requesting the 32-bit one nothing changes.
fn in_view(tree: &Tree, places: Vec<Id>, path: Vec<u16>, view: u32) -> Result<(Vec<Id>, Vec<u16>)> {
    match view & VIEWS {
        VIEWS => return Err(error::INVALID_PARAMETER),
        VIEW_32 => {}
        _ => return Ok((places, path)),
    }
    let [start] = places[..] else {
        return Ok((places, path));
    };
    let mut parts = split(&path)?;
    let mut top = start;
    // The names from the root.
    while let Some(parent) = tree.parent(top) {
        if let Some(key) = tree.get(top) {
            parts.insert(0, &key.name);
        }
        top = parent;
    }
    let child = |id, at: usize| parts.get(at).and_then(|name| tree.child(id, name));
    let shared = [Some(tree::MACHINE_CLASSES), Some(tree::SOFTWARE_32)];
    if top != tree::MACHINE
        || child(top, 0) != Some(tree::MACHINE_SOFTWARE)
        || shared.contains(&child(tree::MACHINE_SOFTWARE, 1))
    {
        return Ok((places, path));
    }
    let path = parts[1..].join(&(b'\\' as u16));
    Ok((alloc::vec![tree::SOFTWARE_32], path))
}

// --- Opening, creating and closing ---

unsafe fn open_key(key: u64, path: Option<Vec<u16>>, access: u32, result: *mut u64) -> u32 {
    unsafe { open_in(deal_of(key), key, path, access, result) }
}

/// The same, in a transaction if there is one.
unsafe fn open_in(
    deal: Option<Arc<Deal>>,
    key: u64,
    path: Option<Vec<u16>>,
    access: u32,
    result: *mut u64,
) -> u32 {
    if result.is_null() {
        return error::INVALID_PARAMETER;
    }
    let opened = change_in(deal, |store| {
        let places = places(&store.tree, key, 0)?;
        let (places, path) = in_view(
            &store.tree,
            places,
            path.clone().unwrap_or_default(),
            access,
        )?;
        let found = find(&store.tree, &places, &path)?;
        // Without requesting any permission it is not opened.
        if expand_access(access) == 0 {
            return Err(error::ACCESS_DENIED);
        }
        let access = allowed(store, &found, access)?;
        Ok(new_handle(store, found, access))
    });
    unsafe { *result = opened.unwrap_or(0) };
    finish(opened.map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyExW(
    key: u64,
    path: *const u16,
    _options: u32,
    access: u32,
    result: *mut u64,
) -> u32 {
    unsafe { open_key(key, given(path), access, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyExA(
    key: u64,
    path: *const u8,
    _options: u32,
    access: u32,
    result: *mut u64,
) -> u32 {
    unsafe { open_key(key, narrow(path), access, result) }
}

const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const SYSTEM_SECURITY: u32 = comun::nt::rights::SYSTEM_SECURITY;

/// The old ones, without a path, return the same key they receive.
unsafe fn open_old(key: u64, path: Option<Vec<u16>>, result: *mut u64) -> u32 {
    if path.as_ref().is_none_or(Vec::is_empty) && !result.is_null() {
        unsafe { *result = key };
        return 0;
    }
    unsafe { open_key(key, path, MAXIMUM_ALLOWED, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyW(key: u64, path: *const u16, result: *mut u64) -> u32 {
    unsafe { open_old(key, given(path), result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyA(key: u64, path: *const u8, result: *mut u64) -> u32 {
    unsafe { open_old(key, narrow(path), result) }
}

const OPTION_VOLATILE: u32 = 1;
const OPTION_CREATE_LINK: u32 = 2;
const KNOWN_OPTIONS: u32 = 0x1F;

/// Creates a key and any missing ones that contain it, unless it `is_single`. Returns its places and
/// whether it is new.
fn create(
    store: &mut Store,
    places: Vec<Id>,
    path: &[u16],
    class: &[u16],
    volatile: bool,
    protection: Option<&Whole>,
    is_single: bool,
) -> Result<(Vec<Id>, bool)> {
    match find(&store.tree, &places, path) {
        Err(error::FILE_NOT_FOUND) => {}
        found => return Ok((found?, false)),
    }
    // Anything new in `HKEY_CLASSES_ROOT` is for the whole machine.
    let mut current = places[places.len() - 1];
    let mut parts = split(path)?.into_iter().peekable();
    while let Some(next) = parts
        .peek()
        .and_then(|part| store.tree.child(current, part))
    {
        current = next;
        parts.next();
    }
    if is_single && parts.clone().count() > 1 {
        return Err(error::FILE_NOT_FOUND);
    }
    if !volatile
        && store.tree.get(current).is_some_and(|key| key.volatile)
        && !saved::is_hung(&store.tree, current)
    {
        return Err(CHILD_MUST_BE_VOLATILE);
    }
    security::need(&store.tree, current, security::CREATE_SUB_KEY)?;
    let own = security::for_new(&store.tree, current, None)?;
    let last_own = security::for_new(&store.tree, current, protection)?;
    let modified = time::now();
    let mut changes = alloc::vec![Change::Touch(current, modified)];
    let mut id = store.tree.next(current);
    while let Some(part) = parts.next() {
        let last = parts.peek().is_none();
        changes.push(Change::Create {
            id,
            parent: current,
            volatile,
            modified,
            name: part.to_vec(),
            class: if last { class.to_vec() } else { Vec::new() },
        });
        // What is asked for is only for the last one.
        if let Some(own) = if last { &last_own } else { &own } {
            changes.push(Change::Protect(id, own.clone()));
        }
        (current, id) = (id, id + 1);
    }
    store.commit(changes)?;
    Ok((alloc::vec![current], true))
}

/// What the functions that create a key ask for.
struct Creation {
    path: Option<Vec<u16>>,
    reserved: u32,
    class: Option<Vec<u16>>,
    options: u32,
    access: u32,
    attributes: u64,
    /// The ones that contain it have to be there.
    is_single: bool,
}

unsafe fn create_key(key: u64, request: Creation, result: *mut u64, disposition: *mut u32) -> u32 {
    unsafe { create_in(deal_of(key), key, request, result, disposition) }
}

/// The same, in a transaction if there is one.
unsafe fn create_in(
    deal: Option<Arc<Deal>>,
    key: u64,
    request: Creation,
    result: *mut u64,
    disposition: *mut u32,
) -> u32 {
    const CREATED: u32 = 1;
    const EXISTED: u32 = 2;
    let (Some(path), false) = (request.path, result.is_null()) else {
        return UNKNOWN_KEY;
    };
    if request.reserved != 0 || request.options & !KNOWN_OPTIONS != 0 {
        return error::INVALID_PARAMETER;
    }
    if request.options & OPTION_CREATE_LINK != 0 {
        return error::NOT_SUPPORTED;
    }
    let class = request.class.unwrap_or_default();
    let protection = match unsafe { security::requested(request.attributes) } {
        Ok(protection) => protection,
        Err(code) => return code,
    };
    let created = change_in(deal, |store| {
        let places = places(&store.tree, key, 0)?;
        let (places, path) = in_view(&store.tree, places, path.clone(), request.access)?;
        let volatile = request.options & OPTION_VOLATILE != 0;
        let protection = protection.as_ref();
        let single = request.is_single;
        let (found, is_new) = create(store, places, &path, &class, volatile, protection, single)?;
        let access = allowed(store, &found, request.access)?;
        Ok((new_handle(store, found, access), is_new))
    });
    finish(created.map(|(handle, is_new)| unsafe {
        *result = handle;
        if !disposition.is_null() {
            *disposition = if is_new { CREATED } else { EXISTED };
        }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyExW(
    key: u64,
    path: *const u16,
    reserved: u32,
    class: *const u16,
    options: u32,
    access: u32,
    attributes: u64,
    result: *mut u64,
    disposition: *mut u32,
) -> u32 {
    let request = Creation {
        path: unsafe { given(path) },
        reserved,
        class: unsafe { given(class) },
        options,
        access,
        attributes,
        is_single: false,
    };
    unsafe { create_key(key, request, result, disposition) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyExA(
    key: u64,
    path: *const u8,
    reserved: u32,
    class: *const u8,
    options: u32,
    access: u32,
    attributes: u64,
    result: *mut u64,
    disposition: *mut u32,
) -> u32 {
    let request = Creation {
        path: unsafe { narrow(path) },
        reserved,
        class: unsafe { narrow(class) },
        options,
        access,
        attributes,
        is_single: false,
    };
    unsafe { create_key(key, request, result, disposition) }
}

/// Specific to windrost, for `NtCreateKey` and `NtCreateKeyTransacted`: as in Windows, they do not
/// create the keys that contain it. Without a transaction, it is that of the key.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiOsCreateKey(
    key: u64,
    path: *const u16,
    class: *const u16,
    options: u32,
    access: u32,
    attributes: u64,
    result: *mut u64,
    disposition: *mut u32,
    transaction: u64,
) -> u32 {
    let request = Creation {
        path: unsafe { given(path) },
        reserved: 0,
        class: unsafe { given(class) },
        options,
        access,
        attributes,
        is_single: true,
    };
    let deal = match transaction {
        0 => Ok(deal_of(key)),
        transaction => transacted::choose(key, transaction),
    };
    match deal {
        Ok(deal) => unsafe { create_in(deal, key, request, result, disposition) },
        Err(code) => code,
    }
}

unsafe fn create_old(key: u64, path: Option<Vec<u16>>, result: *mut u64) -> u32 {
    let request = Creation {
        path: path.filter(|path| !path.is_empty()),
        reserved: 0,
        class: None,
        options: 0,
        access: MAXIMUM_ALLOWED,
        attributes: 0,
        is_single: false,
    };
    unsafe { create_key(key, request, result, core::ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyW(key: u64, path: *const u16, result: *mut u64) -> u32 {
    unsafe { create_old(key, given(path), result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyA(key: u64, path: *const u8, result: *mut u64) -> u32 {
    unsafe { create_old(key, narrow(path), result) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RegCloseKey(key: u64) -> u32 {
    let closed = HANDLES.lock().open.remove(&key);
    match closed {
        Some(open) => {
            open.watches.iter().for_each(|watch| watch.key_closed());
            0
        }
        // Also the predefined ones, as in Windows.
        None => error::INVALID_HANDLE,
    }
}

/// The other processes see what is written at once, but the kernel takes up to a second to secure
/// it on disk. This does not return until it is.
#[unsafe(no_mangle)]
pub extern "system" fn RegFlushKey(key: u64) -> u32 {
    finish(with_key(key, |store| {
        let place = places(&store.tree, key, 0)?[0];
        saved::flush(&store.tree, place)?;
        store.flush()
    }))
}

// --- Leer valores ---

/// A value, from the first place that has it.
fn value<'a>(tree: &'a Tree, places: &[Id], name: &[u16]) -> Result<&'a Value> {
    let mut keys = places.iter().filter_map(|&id| tree.get(id));
    keys.find_map(|key| key.value(name))
        .ok_or(error::FILE_NOT_FOUND)
}

/// Hands over some data with the size in `size`, which comes in and goes out. Without room for it,
/// only the size.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Result {
    if size.is_null() {
        return Ok(());
    }
    let room = unsafe { size.replace(data.len() as u32) };
    if target.is_null() {
        return Ok(());
    }
    if (room as usize) < data.len() {
        return Err(error::MORE_DATA);
    }
    unsafe { target.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    Ok(())
}

unsafe fn put<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write_unaligned(value) };
    }
}

/// The data of a value, as given by a `W` function or an `A` one.
fn data_for(value: &Value, ansi: bool) -> Vec<u8> {
    if ansi && is_text(value.kind) {
        to_narrow(&units(&value.data))
    } else {
        value.data.clone()
    }
}

unsafe fn query(
    key: u64,
    name: Option<Vec<u16>>,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ansi: bool,
) -> u32 {
    if !reserved.is_null() || !data.is_null() && size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let found = with_key(key, |store| {
        let places = places(&store.tree, key, QUERY_VALUE)?;
        value(&store.tree, &places, &name.unwrap_or_default()).cloned()
    });
    unsafe {
        if let Err(error::FILE_NOT_FOUND) = found {
            put(kind, 0);
            if data.is_null() {
                put(size, 0);
            }
        }
        finish(found.and_then(|value| {
            put(kind, value.kind);
            give(&data_for(&value, ansi), data, size)
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueExW(
    key: u64,
    name: *const u16,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { query(key, given(name), reserved, kind, data, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueExA(
    key: u64,
    name: *const u8,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { query(key, narrow(name), reserved, kind, data, size, true) }
}

/// The types that are accepted in `RegGetValue` and what else is wanted.
const ALLOWED_TYPES: u32 = 0xFFFF;
const ALLOW_DWORD: u32 = 0x18;
const ALLOW_QWORD: u32 = 0x48;
const NO_EXPAND: u32 = 0x1000_0000;
const ZERO_ON_FAILURE: u32 = 0x2000_0000;

fn allows(flags: u32, kind: u32) -> bool {
    let allowed = flags & ALLOWED_TYPES;
    allowed == ALLOWED_TYPES
        || match kind {
            // From `REG_NONE` to `REG_DWORD` they are consecutive.
            0..=4 => allowed & 1 << kind != 0,
            MULTI_SZ => allowed & 0x20 != 0,
            QWORD => allowed & 0x40 != 0,
            _ => false,
        }
}

/// Adds any missing nulls at the end: one in texts and two in lists.
fn terminate(data: &mut Vec<u8>, kind: u32, unit: usize) {
    if !data.len().is_multiple_of(unit) {
        data.push(0);
    }
    let wanted = if kind == MULTI_SZ { 2 } else { 1 };
    let ends = data.rchunks(unit).take(wanted);
    let present = ends.take_while(|end| end.iter().all(|&b| b == 0)).count();
    data.extend(
        (present..wanted)
            .flat_map(|_| [0, 0])
            .take((wanted - present) * unit),
    );
}

/// Replaces the variables of a text with its null.
fn expand(data: &[u8]) -> Vec<u8> {
    let mut text = units(data);
    text.push(0);
    // SAFETY: it ends in a null, and it is given the space it asks for.
    let expand =
        |target: *mut u16, size| unsafe { ExpandEnvironmentStringsW(text.as_ptr(), target, size) };
    let mut expanded = alloc::vec![0; expand(core::ptr::null_mut(), 0) as usize];
    expand(expanded.as_mut_ptr(), expanded.len() as u32);
    to_bytes(&expanded)
}

/// How far the flags of `RegGetValue` have to be shifted down to get the views.
const PATH_VIEWS: u32 = 8;

struct Wanted {
    path: Option<Vec<u16>>,
    name: Option<Vec<u16>>,
    flags: u32,
    ansi: bool,
}

unsafe fn get_value(
    key: u64,
    wanted: Wanted,
    kind: *mut u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    let flags = wanted.flags;
    if flags & ALLOWED_TYPES == 0 || !target.is_null() && size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let room = if size.is_null() { 0 } else { unsafe { *size } };
    let found = with_key(key, |store| {
        let name = wanted.name.unwrap_or_default();
        let found = match wanted.path.filter(|path| !path.is_empty()) {
            // The function itself opens it, so the permissions of this one do not count.
            Some(path) => {
                let places = places(&store.tree, key, 0)?;
                let (places, path) = in_view(&store.tree, places, path, flags >> PATH_VIEWS)?;
                let found = find(&store.tree, &places, &path)?;
                security::need(&store.tree, found[0], QUERY_VALUE)?;
                found
            }
            None => places(&store.tree, key, QUERY_VALUE)?,
        };
        value(&store.tree, &found, &name).cloned()
    });
    let result = (|| unsafe {
        let mut value = found.inspect_err(|&failure| {
            if failure == error::FILE_NOT_FOUND {
                put(kind, 0);
                if target.is_null() {
                    put(size, 0);
                }
            }
        })?;
        if value.kind == EXPAND_SZ && flags & NO_EXPAND == 0 {
            value.kind = SZ;
            value.data = expand(&value.data);
        }
        let unit = if wanted.ansi { 1 } else { 2 };
        let mut data = data_for(&value, wanted.ansi);
        // Windows does not look at the text if it does not fit, so it assumes that its nulls are
        // missing.
        let unseen = target.is_null() || (room as usize) < data.len();
        if is_text(value.kind) {
            if unseen && !data.is_empty() {
                let nulls = if value.kind == MULTI_SZ { 2 } else { 1 };
                data.resize(data.len() + nulls * unit, 0);
            } else {
                terminate(&mut data, value.kind, unit);
            }
        }
        put(kind, value.kind);
        let limit = match flags & (ALLOW_DWORD | ALLOW_QWORD) {
            _ if value.kind != BINARY || flags & ALLOWED_TYPES == ALLOWED_TYPES => usize::MAX,
            ALLOW_DWORD => 4,
            ALLOW_QWORD => 8,
            _ => usize::MAX,
        };
        if !allows(flags, value.kind) || data.len() > limit {
            put(size, data.len() as u32);
            return Err(if data.len() > limit {
                DATATYPE_MISMATCH
            } else {
                UNSUPPORTED_TYPE
            });
        }
        give(&data, target, size)
    })();
    if result.is_err() && flags & ZERO_ON_FAILURE != 0 && !target.is_null() {
        unsafe { target.write_bytes(0, room as usize) };
    }
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    let wanted = Wanted {
        path: unsafe { given(path) },
        name: unsafe { given(name) },
        flags,
        ansi: false,
    };
    unsafe { get_value(key, wanted, kind, data, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetValueA(
    key: u64,
    path: *const u8,
    name: *const u8,
    flags: u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    let wanted = Wanted {
        path: unsafe { narrow(path) },
        name: unsafe { narrow(name) },
        flags,
        ansi: true,
    };
    unsafe { get_value(key, wanted, kind, data, size) }
}

// --- Enumerar ---

/// The keys inside. If it is in two places, the user's one hides the machine's one.
fn children(tree: &Tree, places: &[Id]) -> Vec<Id> {
    let keys = places.iter().filter_map(|&id| tree.get(id));
    let mut all: Vec<Id> = keys.flat_map(|key| key.children.iter().copied()).collect();
    if places.len() > 1 {
        let name = |id: &Id| tree.get(*id).map_or(&[][..], |key| &key.name);
        // It is a stable sort: of two equal ones, the first remains.
        all.sort_by(|a, b| tree::compare(name(a), name(b)));
        all.dedup_by(|b, a| tree::same(name(a), name(b)));
    }
    all
}

fn values<'a>(tree: &'a Tree, places: &[Id]) -> Vec<&'a Value> {
    let mut all: Vec<&Value> = Vec::new();
    for key in places.iter().filter_map(|&id| tree.get(id)) {
        let hidden = all.len();
        for value in &key.values {
            if !all[..hidden]
                .iter()
                .any(|v| tree::same(&v.name, &value.name))
            {
                all.push(value);
            }
        }
    }
    all
}

/// Copies a name and its null. The size comes in counting the null and goes out without it; if it
/// does not fit, it does not change.
unsafe fn give_name<T: Copy + Default>(name: &[T], target: *mut T, size: *mut u32) -> Result {
    if size.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    unsafe {
        if target.is_null() || *size as usize <= name.len() {
            return Err(error::MORE_DATA);
        }
        *size = copy_text(name, target, *size);
    }
    Ok(())
}

/// The class of a key, which almost nobody uses.
unsafe fn give_class<T: Copy + Default>(class: &[T], target: *mut T, size: *mut u32) -> Result {
    unsafe {
        if target.is_null() || size.is_null() {
            put(size, 0);
            return if target.is_null() {
                Ok(())
            } else {
                Err(error::INVALID_PARAMETER)
            };
        }
        match *size as usize {
            0 => Ok(()),
            room if room <= class.len() => {
                *size = class.len() as u32;
                Err(error::MORE_DATA)
            }
            room => {
                *size = copy_text(class, target, room as u32);
                Ok(())
            }
        }
    }
}

/// Name, class and date of one of the keys inside.
fn child_at(key: u64, index: u32) -> Result<(Vec<u16>, Vec<u16>, i64)> {
    with_key(key, |store| {
        let places = places(&store.tree, key, ENUMERATE)?;
        let children = children(&store.tree, &places);
        let child = children.get(index as usize).ok_or(NO_MORE_ITEMS)?;
        let child = store.tree.get(*child).ok_or(NO_MORE_ITEMS)?;
        Ok((
            child.name.clone(),
            child.class.clone(),
            child.trace.modified.time,
        ))
    })
}

unsafe fn enumerate_key<T: Copy + Default>(
    child: Result<(Vec<u16>, Vec<u16>, i64)>,
    convert: impl Fn(&[u16]) -> Vec<T>,
    name: (*mut T, *mut u32),
    reserved: *const u32,
    class: (*mut T, *mut u32),
    modified: *mut i64,
) -> u32 {
    if !reserved.is_null() || !class.0.is_null() && class.1.is_null() {
        return error::INVALID_PARAMETER;
    }
    finish(child.and_then(|(found, found_class, time)| unsafe {
        give_class(&convert(&found_class), class.0, class.1)?;
        give_name(&convert(&found), name.0, name.1)?;
        put(modified, time);
        Ok(())
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyExW(
    key: u64,
    index: u32,
    name: *mut u16,
    name_size: *mut u32,
    reserved: *const u32,
    class: *mut u16,
    class_size: *mut u32,
    modified: *mut i64,
) -> u32 {
    let (name, class) = ((name, name_size), (class, class_size));
    let child = child_at(key, index);
    unsafe { enumerate_key(child, <[u16]>::to_vec, name, reserved, class, modified) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyExA(
    key: u64,
    index: u32,
    name: *mut u8,
    name_size: *mut u32,
    reserved: *const u32,
    class: *mut u8,
    class_size: *mut u32,
    modified: *mut i64,
) -> u32 {
    let (name, class) = ((name, name_size), (class, class_size));
    let child = child_at(key, index);
    unsafe { enumerate_key(child, to_narrow, name, reserved, class, modified) }
}

fn value_at(key: u64, index: u32) -> Result<Value> {
    with_key(key, |store| {
        let places = places(&store.tree, key, QUERY_VALUE)?;
        let values = values(&store.tree, &places);
        let value = values.get(index as usize).ok_or(NO_MORE_ITEMS)?;
        Ok((*value).clone())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumValueW(
    key: u64,
    index: u32,
    name: *mut u16,
    name_size: *mut u32,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    if !reserved.is_null() || !data.is_null() && size.is_null() {
        return error::INVALID_PARAMETER;
    }
    finish(value_at(key, index).and_then(|value| unsafe {
        put(kind, value.kind);
        let copied = give_name(&value.name, name, name_size);
        let data = if copied.is_ok() {
            data
        } else {
            core::ptr::null_mut()
        };
        give(&value.data, data, size).and(copied)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumValueA(
    key: u64,
    index: u32,
    name: *mut u8,
    name_size: *mut u32,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    if !reserved.is_null() || !data.is_null() && size.is_null() {
        return error::INVALID_PARAMETER;
    }
    finish(value_at(key, index).and_then(|value| unsafe {
        put(kind, value.kind);
        let copied = give_name(&to_narrow(&value.name), name, name_size);
        let data = if copied.is_ok() {
            data
        } else {
            core::ptr::null_mut()
        };
        give(&data_for(&value, true), data, size).and(copied)
    }))
}

/// How many keys and values it has, and the sizes needed to enumerate them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryInfoKeyW(
    key: u64,
    class: *mut u16,
    class_size: *mut u32,
    reserved: *const u32,
    children_count: *mut u32,
    longest_child: *mut u32,
    longest_class: *mut u32,
    values_count: *mut u32,
    longest_value_name: *mut u32,
    longest_data: *mut u32,
    security: *mut u32,
    modified: *mut i64,
) -> u32 {
    if !reserved.is_null() {
        return error::INVALID_PARAMETER;
    }
    finish(with_key(key, |store| {
        let tree = &store.tree;
        let places = places(tree, key, QUERY_VALUE)?;
        let children: Vec<&Key> = children(tree, &places)
            .iter()
            .filter_map(|&id| tree.get(id))
            .collect();
        let values = values(tree, &places);
        let longest = |sizes: &mut dyn Iterator<Item = usize>| sizes.max().unwrap_or(0) as u32;
        let own = tree.get(places[0]).ok_or(KEY_DELETED)?;
        unsafe {
            give_class(&own.class, class, class_size)?;
            put(children_count, children.len() as u32);
            put(
                longest_child,
                longest(&mut children.iter().map(|k| k.name.len())),
            );
            put(
                longest_class,
                longest(&mut children.iter().map(|k| k.class.len())),
            );
            put(values_count, values.len() as u32);
            put(
                longest_value_name,
                longest(&mut values.iter().map(|v| v.name.len())),
            );
            put(
                longest_data,
                longest(&mut values.iter().map(|v| v.data.len())),
            );
            // Keys do not have permissions of their own.
            put(security, 0);
            put(modified, own.trace.modified.time);
        }
        Ok(())
    }))
}

/// Who created and changed a key (without `name`) or one of its values (the default one is called
/// ""), and when. It is not from Windows: the `autoria` command uses it.
///
/// `times` receives the creation date and that of the last change, zero if not known. `texts`
/// receives, one after another and each with its null: the program that created it, the one that
/// changed it, the user who created it and the one who changed it (their SID). Those not known,
/// empty. The size comes in and goes out in characters; if it does not fit, it gives
/// `ERROR_MORE_DATA`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosRegQueryAuthors(
    key: u64,
    name: *const u16,
    times: *mut [i64; 2],
    texts: *mut u16,
    size: *mut u32,
) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let name = unsafe { given(name) };
    finish(with_key(key, |store| {
        let tree = &store.tree;
        let places = places(tree, key, QUERY_VALUE)?;
        let trace = match name {
            Some(name) => value(tree, &places, &name)?.trace,
            None => tree.get(places[0]).ok_or(KEY_DELETED)?.trace,
        };
        let (created, modified) = (trace.created, trace.modified);
        let mut all = Vec::new();
        for name in [
            created.program,
            modified.program,
            created.user,
            modified.user,
        ] {
            all.extend(tree.name(name));
            all.push(0);
        }
        unsafe {
            put(times, [created.time, modified.time]);
            let room = size.replace(all.len() as u32) as usize;
            if texts.is_null() || room < all.len() {
                return Err(error::MORE_DATA);
            }
            texts.copy_from_nonoverlapping(all.as_ptr(), all.len());
        }
        Ok(())
    }))
}

// --- Escribir valores ---

/// The data given by a program. The null is added to a text if the program has forgotten to count
/// it, but it is right after it: Windows also does this.
unsafe fn received(kind: u32, data: *const u8, size: u32, unit: usize) -> Result<Vec<u8>> {
    const PAGE: usize = 4096;
    let size = size as usize;
    if data.is_null() {
        return if size == 0 {
            Ok(Vec::new())
        } else {
            Err(NOACCESS)
        };
    }
    let mut copy = unsafe { slice::from_raw_parts(data, size) }.to_vec();
    let ends_in_null = copy.len() < unit || copy[size - unit..].iter().all(|&b| b == 0);
    // What follows does not belong to the data: it is only looked at if it is in the same page as
    // the last byte, which has just been read.
    let readable =
        !(data.addr() + size).is_multiple_of(PAGE) && (data.addr() + size) % PAGE + unit <= PAGE;
    if is_text(kind) && size.is_multiple_of(unit) && !ends_in_null && readable {
        // SAFETY: the page exists. They are `volatile` because it is not known whose they are.
        let null = (0..unit).all(|at| unsafe { data.add(size + at).read_volatile() } == 0);
        if null {
            copy.resize(size + unit, 0);
        }
    }
    Ok(copy)
}

fn set_value(store: &mut Store, key: u64, places: &[Id], value: Value) -> Result {
    if value.name.len() > MAX_VALUE_NAME {
        return Err(error::INVALID_PARAMETER);
    }
    let id = places[0];
    let old = store.tree.get(id).and_then(|key| key.value(&value.name));
    // If it was already like that, in Windows the date of the key does not change either and nobody
    // is notified.
    if old.is_some_and(|old| old.holds(&value)) {
        return Ok(());
    }
    noted::changed(&store.tree, id, key, old, Some(&value));
    store.commit(alloc::vec![
        Change::Set(id, value),
        Change::Touch(id, time::now()),
    ])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueExW(
    key: u64,
    name: *const u16,
    _reserved: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    let name = unsafe { given(name) }.unwrap_or_default();
    let data = unsafe { received(kind, data, size, 2) };
    finish(change_key(key, |store| {
        let places = places(&store.tree, key, SET_VALUE)?;
        let data = data.clone()?;
        set_value(store, key, &places, Value::new(name.clone(), kind, data))
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueExA(
    key: u64,
    name: *const u8,
    _reserved: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    let name = unsafe { narrow(name) }.unwrap_or_default();
    let data = unsafe { received(kind, data, size, 1) }.map(|data| {
        if is_text(kind) {
            let text = String::from_utf8_lossy(&data);
            text.encode_utf16().flat_map(u16::to_le_bytes).collect()
        } else {
            data
        }
    });
    finish(change_key(key, |store| {
        let places = places(&store.tree, key, SET_VALUE)?;
        let data = data.clone()?;
        set_value(store, key, &places, Value::new(name.clone(), kind, data))
    }))
}

/// Like `RegSetValueExW`, but creates the key if it is missing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetKeyValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    let path = unsafe { given(path) }.filter(|path| !path.is_empty());
    let name = unsafe { given(name) }.unwrap_or_default();
    let data = unsafe { received(kind, data, size, 2) };
    finish(change_key(key, |store| {
        let (access, path) = match &path {
            Some(path) => (0, &path[..]),
            None => (SET_VALUE, &[][..]),
        };
        let places = places(&store.tree, key, access)?;
        let data = data.clone()?;
        let volatile = places
            .iter()
            .any(|&id| store.tree.get(id).is_some_and(|key| key.volatile));
        let (places, _) = create(store, places, path, &[], volatile, None, false)?;
        if !path.is_empty() {
            security::need(&store.tree, places[0], SET_VALUE)?;
        }
        set_value(store, key, &places, Value::new(name.clone(), kind, data))
    }))
}

// --- Borrar ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteValueW(key: u64, name: *const u16) -> u32 {
    let name = unsafe { given(name) }.unwrap_or_default();
    finish(change_key(key, |store| {
        let places = places(&store.tree, key, SET_VALUE)?;
        let has = |id: &Id| {
            store
                .tree
                .get(*id)
                .is_some_and(|k| k.value(&name).is_some())
        };
        let id = places.into_iter().find(has).ok_or(error::FILE_NOT_FOUND)?;
        let old = store.tree.get(id).and_then(|key| key.value(&name));
        noted::changed(&store.tree, id, key, old, None);
        store.commit(alloc::vec![
            Change::DeleteValue(id, name.clone()),
            Change::Touch(id, time::now()),
        ])
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteValueA(key: u64, name: *const u8) -> u32 {
    let name = unsafe { crate::text::to_wide(name) };
    unsafe { RegDeleteValueW(key, crate::text::pointer(&name)) }
}

/// Fails if this program cannot delete a key or something of what is inside.
fn need_to_delete(tree: &Tree, id: Id) -> Result {
    security::need(tree, id, DELETE)?;
    let children = tree.get(id).map(|key| &key.children);
    let mut children = children.into_iter().flatten();
    children.try_for_each(|&child| need_to_delete(tree, child))
}

/// Deletes a key. If it has others inside, only if told to.
unsafe fn delete_key(key: u64, path: Option<Vec<u16>>, view: u32, with_children: bool) -> u32 {
    unsafe { delete_in(deal_of(key), key, path, view, with_children) }
}

/// The same, in a transaction if there is one.
unsafe fn delete_in(
    deal: Option<Arc<Deal>>,
    key: u64,
    path: Option<Vec<u16>>,
    view: u32,
    with_children: bool,
) -> u32 {
    let Some(path) = path else {
        return error::INVALID_PARAMETER;
    };
    finish(change_in(deal, |store| {
        let places = places(&store.tree, key, 0)?;
        let (places, path) = in_view(&store.tree, places, path.clone(), view)?;
        let id = find(&store.tree, &places, &path)?[0];
        let children = store.tree.get(id).map_or(0, |key| key.children.len());
        if !store.tree.can_delete(id) || children > 0 && !with_children {
            return Err(error::ACCESS_DENIED);
        }
        need_to_delete(&store.tree, id)?;
        let mut changes = alloc::vec![Change::DeleteKey(id)];
        if let Some(parent) = store.tree.parent(id) {
            changes.push(Change::Touch(parent, time::now()));
        }
        store.commit(changes)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyW(key: u64, path: *const u16) -> u32 {
    unsafe { delete_key(key, given(path), 0, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyA(key: u64, path: *const u8) -> u32 {
    unsafe { delete_key(key, narrow(path), 0, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyExW(
    key: u64,
    path: *const u16,
    view: u32,
    reserved: u32,
) -> u32 {
    if reserved != 0 {
        return error::INVALID_PARAMETER;
    }
    unsafe { delete_key(key, given(path), view, false) }
}

/// Deletes a key with everything inside it. Without a path, it empties it but leaves it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteTreeW(key: u64, path: *const u16) -> u32 {
    let path = unsafe { given(path) }.filter(|path| !path.is_empty());
    if path.is_some() {
        return unsafe { delete_key(key, path, 0, true) };
    }
    finish(change_key(key, |store| {
        let places = places(&store.tree, key, DELETE | ENUMERATE | QUERY_VALUE)?;
        let mut changes = Vec::new();
        for id in places {
            let Some(key) = store.tree.get(id) else {
                continue;
            };
            if !key
                .children
                .iter()
                .all(|&child| store.tree.can_delete(child))
            {
                return Err(error::ACCESS_DENIED);
            }
            for &child in &key.children {
                need_to_delete(&store.tree, child)?;
                changes.push(Change::DeleteKey(child));
            }
            if !key.values.is_empty() {
                security::need(&store.tree, id, SET_VALUE)?;
            }
            let names = key.values.iter().map(|value| value.name.clone());
            changes.extend(names.map(|name| Change::DeleteValue(id, name)));
            changes.push(Change::Touch(id, time::now()));
        }
        store.commit(changes)
    }))
}

/// Gives another name to a key, which stays in the same place.
const INVALID_FUNCTION: u32 = 1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegRenameKey(key: u64, path: *const u16, name: *const u16) -> u32 {
    let (path, name) = unsafe { (given(path).unwrap_or_default(), given(name)) };
    let is_valid = |name: &Vec<u16>| {
        !name.is_empty() && name.len() <= MAX_KEY_NAME && !name.contains(&(b'\\' as u16))
    };
    let Some(name) = name.filter(is_valid) else {
        return error::INVALID_PARAMETER;
    };
    if deal_of(key).is_some() {
        // Windows does not do it in a transaction.
        return INVALID_FUNCTION;
    }
    finish(change_key(key, |store| {
        let places = places(&store.tree, key, 0)?;
        let id = find(&store.tree, &places, &path)?[0];
        let parent = store.tree.parent(id).ok_or(error::ACCESS_DENIED)?;
        // The one it already has is not valid either, not even to change its case: Windows does not
        // allow it.
        if !store.tree.can_delete(id) || store.tree.child(parent, &name).is_some() {
            return Err(error::ACCESS_DENIED);
        }
        need_to_delete(&store.tree, id)?;
        security::need(&store.tree, parent, security::CREATE_SUB_KEY)?;
        let mut changes = store.tree.rename(id, &name);
        // As in Windows, only the one that contains it has changed.
        changes.push(Change::Touch(parent, time::now()));
        store.commit(changes)
    }))
}

// --- Avisos ---

/// Notifies of the next change of a key: with an event or, if it is not asynchronous, by not
/// returning until then.
#[unsafe(no_mangle)]
pub extern "system" fn RegNotifyChangeKeyValue(
    key: u64,
    subtree: Bool,
    filter: u32,
    event: u64,
    asynchronous: Bool,
) -> u32 {
    let asynchronous = asynchronous != FALSE;
    if filter & !notify::KNOWN != 0 || asynchronous && event == 0 {
        return error::INVALID_PARAMETER;
    }
    let event = if asynchronous { event } else { 0 };
    finish(notify::start(key, subtree != FALSE, filter, event))
}

// --- Transactions ---

/// A pair of functions that take a transaction, for each kind of text.
macro_rules! transacted {
    ($($open:ident $create:ident $delete:ident $unit:ty = $text:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $open(
            key: u64,
            path: *const $unit,
            _options: u32,
            access: u32,
            result: *mut u64,
            transaction: u64,
            _parameter: u64,
        ) -> u32 {
            match transacted::choose(key, transaction) {
                Ok(deal) => unsafe { open_in(deal, key, $text(path), access, result) },
                Err(code) => code,
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $create(
            key: u64,
            path: *const $unit,
            reserved: u32,
            class: *const $unit,
            options: u32,
            access: u32,
            attributes: u64,
            result: *mut u64,
            disposition: *mut u32,
            transaction: u64,
            _parameter: u64,
        ) -> u32 {
            let request = Creation {
                path: unsafe { $text(path) },
                reserved,
                class: unsafe { $text(class) },
                options,
                access,
                attributes,
                is_single: false,
            };
            match transacted::choose(key, transaction) {
                Ok(deal) => unsafe { create_in(deal, key, request, result, disposition) },
                Err(code) => code,
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $delete(
            key: u64,
            path: *const $unit,
            view: u32,
            reserved: u32,
            transaction: u64,
            _parameter: u64,
        ) -> u32 {
            if reserved != 0 {
                return error::INVALID_PARAMETER;
            }
            match transacted::choose(key, transaction) {
                Ok(deal) => unsafe { delete_in(deal, key, $text(path), view, false) },
                Err(code) => code,
            }
        }
    )* };
}

transacted! {
    RegOpenKeyTransactedW RegCreateKeyTransactedW RegDeleteKeyTransactedW u16 = given;
    RegOpenKeyTransactedA RegCreateKeyTransactedA RegDeleteKeyTransactedA u8 = narrow;
}
