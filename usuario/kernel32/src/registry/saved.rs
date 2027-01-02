//! Saving a part of the registry in a file and bringing it back, or hanging it from
//! `HKEY_LOCAL_MACHINE` or `HKEY_USERS` for a while (`RegLoadKeyW`). It is only for those who can
//! make backup copies: an administrator who turns on that privilege.
//!
//! What is hung is one more part of the registry. Its file is written when it is taken down or
//! with `RegFlushKey`, and which file it is is noted where Windows does, in `hivelist`. When the
//! machine starts nothing of it is left, as in Windows.

use super::hive::{self, Node, Version};
use super::security::{Own, Way};
use super::store::{change, with};
use super::*;
use crate::file::{CloseHandle, CreateFileW, DeleteFileW};
use crate::overlapped::{ReadFile, WriteFile};
use crate::privileges;
use comun::access::Identity;
use comun::nt::integrity;
use comun::privilege::{BACKUP, RESTORE};
use core::ptr;

const COLON: u16 = b':' as u16;
const PRIVILEGE_NOT_HELD: u32 = 1314;
/// `ERROR_NOT_REGISTRY_FILE`.
const NOT_A_HIVE: u32 = 1017;
/// `ERROR_BADDB`, which is what is said of a file that is going to be hung.
const DAMAGED: u32 = 1015;
/// `STATUS_CANNOT_DELETE`, for `NtRestoreKey`. The others say `ERROR_ACCESS_DENIED`.
const CANNOT_DELETE: u32 = 19;
const LIST: &str = r"SYSTEM\CurrentControlSet\Control\hivelist";
const EVERYTHING: u32 = 7;

fn need(number: u32) -> Result {
    match privileges::is_on(number) {
        true => Ok(()),
        false => Err(PRIVILEGE_NOT_HELD),
    }
}

fn encode_text(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

// --- Files ---

const FAILED: u64 = u64::MAX;

fn error_now() -> u32 {
    crate::GetLastError()
}

fn read_file(path: &[u16]) -> Result<Vec<u8>> {
    const READ_DATA: u32 = 0x8000_0000;
    const EXISTING: u32 = 3;
    const LARGEST: i64 = 512 << 20;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ_DATA, 1, ptr::null(), EXISTING, 0, 0);
        if file == FAILED {
            return Err(error_now());
        }
        let mut size = 0;
        crate::file::GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size.clamp(0, LARGEST) as usize];
        let mut count = 0;
        let (at, length) = (data.as_mut_ptr(), data.len() as u32);
        let done = ReadFile(file, at, length, &mut count, ptr::null_mut());
        let code = error_now();
        CloseHandle(file);
        match done {
            FALSE => Err(code),
            _ if count == length => Ok(data),
            _ => Err(NOT_A_HIVE),
        }
    }
}

fn write_file(path: &[u16], data: &[u8], disposition: u32) -> Result {
    const WRITE_DATA: u32 = 0x4000_0000;
    // SAFETY: as before.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE_DATA, 0, ptr::null(), disposition, 0, 0);
        if file == FAILED {
            return Err(error_now());
        }
        let mut count = 0;
        let done = WriteFile(
            file,
            data.as_ptr(),
            data.len() as u32,
            &mut count,
            ptr::null_mut(),
        );
        let code = error_now();
        crate::file::FlushFileBuffers(file);
        CloseHandle(file);
        if done == FALSE {
            DeleteFileW(path.as_ptr());
            return Err(code);
        }
    }
    Ok(())
}

/// Writes it apart first, so that a power cut leaves either the old one or the new one.
fn replace_file(path: &[u16], data: &[u8]) -> Result {
    const ALWAYS: u32 = 2;
    const REPLACE: u32 = 1 | 8;
    let end = path
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path.len());
    let new = [&path[..end], &encode_text(".new\0")].concat();
    write_file(&new, data, ALWAYS)?;
    // SAFETY: both end in zero.
    match unsafe { crate::volume::MoveFileExW(new.as_ptr(), path.as_ptr(), REPLACE) } {
        FALSE => Err(error_now()),
        _ => Ok(()),
    }
}

/// The whole path, ended in zero.
fn full(path: &[u16]) -> Vec<u16> {
    let path = [path, &[0]].concat();
    let get = crate::file::GetFullPathNameW;
    let mut room = alloc::vec![0; 1024];
    // SAFETY: it does not write beyond the size given.
    let count = unsafe { get(path.as_ptr(), 1024, room.as_mut_ptr(), ptr::null_mut()) } as usize;
    match count {
        1..1024 => room[..=count].to_vec(),
        _ => path,
    }
}

// --- From one tree to the other ---

/// What there is in a key. What disappears on restart is not saved.
fn node(tree: &Tree, id: Id) -> Result<Node> {
    let key = tree.get(id).ok_or(KEY_DELETED)?;
    let children = key.children.iter().copied();
    let lasts = |&id: &Id| tree.get(id).is_some_and(|key| !key.volatile);
    Ok(Node {
        name: key.name.clone(),
        class: key.class.clone(),
        time: key.trace.modified.time,
        security: security::describe(tree, id, EVERYTHING),
        values: key
            .values
            .iter()
            .map(|value| (value.name.clone(), value.kind, value.data.clone()))
            .collect(),
        children: children
            .filter(lasts)
            .map(|id| node(tree, id))
            .collect::<Result<_>>()?,
    })
}

/// The permissions that a file says, if they make sense.
fn protection(descriptor: &[u8]) -> Option<Own> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlValidRelativeSecurityDescriptor(data: *const u8, size: u32, wanted: u32) -> u8;
    }
    const NEEDED: u32 = 1 | 4;
    // SAFETY: it does not look beyond that size.
    let is_valid = unsafe {
        RtlValidRelativeSecurityDescriptor(descriptor.as_ptr(), descriptor.len() as u32, NEEDED)
    };
    if is_valid == 0 {
        return None;
    }
    // SAFETY: it has just been checked.
    let whole = unsafe { Whole::read(descriptor.as_ptr()) }?;
    let mut own = Own::default();
    let given = if whole.parts[1].is_some() {
        EVERYTHING
    } else {
        NEEDED
    };
    own.change(
        given,
        &whole,
        Identity::usual(integrity::SYSTEM),
        Way::Inherit,
    )
    .ok()?;
    Some(own)
}

/// The changes that put in a key what a file has.
fn fill(id: Id, from: &Node, volatile: bool, next: &mut Id, changes: &mut Vec<Change>) {
    if let Some(own) = protection(&from.security).filter(|own| !own.is_default()) {
        changes.push(Change::Protect(id, own));
    }
    for (name, kind, data) in &from.values {
        changes.push(Change::Set(
            id,
            Value::new(name.clone(), *kind, data.clone()),
        ));
    }
    for child in &from.children {
        let new = *next;
        *next += 1;
        changes.push(Change::Create {
            id: new,
            parent: id,
            volatile,
            modified: child.time,
            name: child.name.clone(),
            class: child.class.clone(),
        });
        fill(new, child, volatile, next, changes);
    }
}

/// Changes everything that a key has for what a file has.
fn restore(store: &mut Store, id: Id, from: &Node, volatile: bool) -> Result {
    let key = store.tree.get(id).ok_or(KEY_DELETED)?;
    if !key
        .children
        .iter()
        .all(|&child| store.tree.can_delete(child))
    {
        return Err(error::ACCESS_DENIED);
    }
    let mut changes: Vec<Change> = Vec::new();
    changes.extend(key.children.iter().map(|&child| Change::DeleteKey(child)));
    let values = key.values.iter();
    changes.extend(values.map(|value| Change::DeleteValue(id, value.name.clone())));
    let mut next = store.tree.next(id);
    let volatile = volatile || key.volatile;
    fill(id, from, volatile, &mut next, &mut changes);
    changes.push(Change::Touch(id, time::now()));
    store.commit(changes)
}

// --- What is hung ---

/// Where the ones of `hivelist` are.
fn list(tree: &Tree) -> Option<Id> {
    let path = encode_text(LIST);
    walk(tree, tree::MACHINE, &split(&path).ok()?)
}

/// The name with which a key is noted there.
fn listed_name(tree: &Tree, id: Id) -> Option<Vec<u16>> {
    let key = tree.get(id)?;
    let root = match tree.parent(id)? {
        tree::MACHINE => r"\REGISTRY\MACHINE\",
        tree::USERS => r"\REGISTRY\USER\",
        _ => return None,
    };
    Some([&encode_text(root)[..], &key.name].concat())
}

/// What `hivelist` says of one that is hung.
fn listed(tree: &Tree, id: Id) -> Option<Vec<u16>> {
    if !tree.get(id)?.volatile {
        return None;
    }
    let value = tree.get(list(tree)?)?.value(&listed_name(tree, id)?)?;
    Some(units(&value.data))
}

/// The file of one that is hung, ended in zero. Without anything if it is no longer to be written.
fn file_of(tree: &Tree, id: Id) -> Option<Vec<u16>> {
    listed(tree, id).map(|path| from_device(&path))
}

/// `C:\…`, ended in zero, as `hivelist` says it: `\Device\HarddiskVolume1\…`, with one more zero.
fn to_device(path: &[u16]) -> Vec<u16> {
    let [letter, COLON, rest @ ..] = path else {
        return path.to_vec();
    };
    match crate::volume::drive_device(*letter) {
        Ok(device) => [&device[..], rest, &[0]].concat(),
        Err(_) => path.to_vec(),
    }
}

/// The other way round.
fn from_device(path: &[u16]) -> Vec<u16> {
    const SLASH: u16 = b'\\' as u16;
    if !path.starts_with(&encode_text(r"\Device\")) {
        return path.to_vec();
    }
    let mut drives = crate::volume::letters();
    let found = drives.find_map(|letter| {
        let device = crate::volume::drive_device(letter).ok()?;
        let rest = path.strip_prefix(&device[..])?;
        (rest.first() == Some(&SLASH)).then(|| [&[letter, COLON], rest].concat())
    });
    found.unwrap_or_else(|| path.to_vec())
}

/// Whether two paths, each one up to its first zero, are the same file.
fn is_same_file(one: &[u16], other: &[u16]) -> bool {
    let until_zero = |path: &[u16]| path.split(|&unit| unit == 0).next().map(<[u16]>::to_vec);
    let (one, other) = (until_zero(one), until_zero(other));
    tree::same(&one.unwrap_or_default(), &other.unwrap_or_default())
}

/// Whether what is created inside lasts, although the key itself is taken away on restart.
pub fn is_hung(tree: &Tree, id: Id) -> bool {
    listed(tree, id).is_some()
}

/// Writes the file of the one that a key belongs to, if it is one of these.
pub fn flush(tree: &Tree, mut id: Id) -> Result {
    loop {
        if let Some(file) = file_of(tree, id) {
            return write_back(tree, id, &file);
        }
        match tree.parent(id) {
            Some(parent) => id = parent,
            None => return Ok(()),
        }
    }
}

fn write_back(tree: &Tree, id: Id, file: &[u16]) -> Result {
    match file.first() {
        None | Some(0) => Ok(()),
        Some(_) => replace_file(file, &hive::encode(&node(tree, id)?, Version::Latest)),
    }
}

/// The root of one of the two, for the functions that hang and take down.
fn root(key: u64) -> Result<Id> {
    match predefined(key) {
        Some(Ok(places)) if matches!(places[..], [tree::MACHINE | tree::USERS]) => Ok(places[0]),
        _ => Err(error::INVALID_PARAMETER),
    }
}

fn load(key: u64, name: &[u16], file: &[u16]) -> Result {
    need(BACKUP)?;
    need(RESTORE)?;
    let root = root(key)?;
    let path = full(file);
    let from = match read_file(&path) {
        // It is created if it is not there.
        Err(error::FILE_NOT_FOUND) => {
            let empty = Node {
                name: name.to_vec(),
                class: Vec::new(),
                time: time::now(),
                security: Vec::new(),
                values: Vec::new(),
                children: Vec::new(),
            };
            write_file(&path, &hive::encode(&empty, Version::Latest), 1)?;
            empty
        }
        data => hive::decode(&data?).ok_or(DAMAGED)?,
    };
    change(|store| {
        let parts = split(name)?;
        let [name] = parts[..] else {
            return Err(error::INVALID_PARAMETER);
        };
        if let Some(known) = store.tree.child(root, name) {
            // As in Windows, hanging again the one that is already there is not an error.
            return match file_of(&store.tree, known) {
                Some(file) if is_same_file(&file, &path) => Ok(()),
                _ => Err(error::ACCESS_DENIED),
            };
        }
        let noted = encode_text(LIST);
        let machine = alloc::vec![tree::MACHINE];
        let (noted, _) = create(store, machine, &noted, &[], true, None, false)?;
        let id = store.tree.next(root);
        store.commit(alloc::vec![Change::Create {
            id,
            parent: root,
            volatile: true,
            modified: from.time,
            name: name.to_vec(),
            class: from.class.clone(),
        }])?;
        let name = listed_name(&store.tree, id).ok_or(error::INVALID_PARAMETER)?;
        let mut next = store.tree.next(id);
        let mut changes = alloc::vec![Change::Set(
            noted[0],
            Value::new(name, SZ, to_bytes(&to_device(&path)))
        )];
        fill(id, &from, false, &mut next, &mut changes);
        store.commit(changes)
    })
}

fn unload(key: u64, name: &[u16]) -> Result {
    need(BACKUP)?;
    need(RESTORE)?;
    let root = root(key)?;
    change(|store| {
        let id = find(&store.tree, &[root], name)?[0];
        let file = file_of(&store.tree, id).ok_or(error::INVALID_PARAMETER)?;
        if has_open_inside(&store.tree, id, true) {
            return Err(CANNOT_DELETE);
        }
        write_back(&store.tree, id, &file)?;
        let mut changes = alloc::vec![Change::DeleteKey(id)];
        if let (Some(list), Some(name)) = (list(&store.tree), listed_name(&store.tree, id)) {
            changes.push(Change::DeleteValue(list, name));
        }
        store.commit(changes)
    })
}

/// Puts another file in the place of that of one that is hung, whose content goes to `old`. It is
/// seen the next time that it is hung.
fn replace(key: u64, name: Option<Vec<u16>>, new: &[u16], old: &[u16]) -> Result {
    const ONLY_NEW: u32 = 1;
    need(BACKUP)?;
    need(RESTORE)?;
    let data = read_file(&full(new))?;
    hive::decode(&data).ok_or(NOT_A_HIVE)?;
    change(|store| {
        let mut places = places(&store.tree, key, 0)?;
        if let Some(name) = &name {
            places = find(&store.tree, &places, name)?;
        }
        let id = places[0];
        let file = file_of(&store.tree, id).filter(|file| file.first().is_some_and(|&c| c != 0));
        let file = file.ok_or(error::INVALID_PARAMETER)?;
        let before = hive::encode(&node(&store.tree, id)?, Version::Latest);
        write_file(&full(old), &before, ONLY_NEW)?;
        replace_file(&file, &data)?;
        // What there is now is no longer to be written there.
        let list = list(&store.tree).ok_or(error::INVALID_PARAMETER)?;
        let name = listed_name(&store.tree, id).ok_or(error::INVALID_PARAMETER)?;
        let none = Value::new(name, SZ, to_bytes(&[0]));
        store.commit(alloc::vec![Change::Set(list, none)])
    })
}

/// A key as a file.
fn save(key: u64, version: Version) -> Result<Vec<u8>> {
    need(BACKUP)?;
    with(|store| {
        let id = places(&store.tree, key, 0)?[0];
        Ok(hive::encode(&node(&store.tree, id)?, version))
    })
}

/// Whether this program has some key inside that one open, or that one if it `counts`. Those of the
/// others are not known.
fn has_open_inside(tree: &Tree, id: Id, counts: bool) -> bool {
    let is_inside = |place: Id| {
        let above = core::iter::successors(tree.parent(tree.actual(place)), |&at| tree.parent(at));
        let is_it = counts && tree.actual(place) == id;
        tree.get(place).is_some() && (is_it || above.into_iter().any(|at| at == id))
    };
    let handles = HANDLES.lock();
    let mut places = handles.open.values().flat_map(|open| &open.places);
    places.any(|&place| is_inside(place))
}

fn bring_back(key: u64, data: &[u8], flags: u32) -> Result {
    const VOLATILE: u32 = 1;
    /// `REG_FORCE_RESTORE`: even if there are keys inside that are open.
    const FORCE: u32 = 8;
    need(BACKUP)?;
    need(RESTORE)?;
    if flags & !(VOLATILE | FORCE) != 0 {
        return Err(error::INVALID_PARAMETER);
    }
    let from = hive::decode(data).ok_or(NOT_A_HIVE)?;
    change(|store| {
        let id = places(&store.tree, key, 0)?[0];
        if flags & FORCE == 0 && has_open_inside(&store.tree, id, false) {
            return Err(CANNOT_DELETE);
        }
        restore(store, id, &from, flags & VOLATILE != 0)
    })
}

/// `REG_STANDARD_FORMAT`, `REG_LATEST_FORMAT` or `REG_NO_COMPRESSION`, which is the latest one.
fn version(format: u32) -> Result<Version> {
    match format {
        1 => Ok(Version::Old),
        2 | 4 => Ok(Version::Latest),
        _ => Err(error::INVALID_PARAMETER),
    }
}

// --- The functions ---

/// Specific to windrost, for `NtSaveKeyEx`: the file, in a block that is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiOsHiveOfKey(
    key: u64,
    format: u32,
    target: *mut *mut u8,
    size: *mut u32,
) -> u32 {
    finish(version(format).and_then(|version| {
        let data = save(key, version)?;
        // SAFETY: the block has that size, and the caller guarantees the pointers.
        unsafe {
            let block = crate::memory::LocalAlloc(0, data.len() as _);
            if block.is_null() {
                return Err(error::NOT_ENOUGH_MEMORY);
            }
            block.copy_from_nonoverlapping(data.as_ptr(), data.len());
            (*target, *size) = (block, data.len() as u32);
        }
        Ok(())
    }))
}

/// What the functions that are not of `ntdll` say when something is open.
fn denied(code: u32) -> u32 {
    match code {
        CANNOT_DELETE => error::ACCESS_DENIED,
        code => code,
    }
}

/// Specific to windrost, for `NtUnloadKey`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiOsUnloadKey(key: u64, name: *const u16) -> u32 {
    // SAFETY: the caller guarantees it.
    let name = unsafe { given(name) };
    finish(unload(key, &name.unwrap_or_default()))
}

/// Specific to windrost, for `NtRestoreKey`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiOsKeyFromHive(
    key: u64,
    data: *const u8,
    size: u32,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let data = unsafe { slice::from_raw_parts(data, size as usize) };
    finish(bring_back(key, data, flags))
}

/// Specific to windrost, for `NtQueryKey`: the whole name, without a zero at the end. `size` is the
/// room there is, and then what is needed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiOsNameOfKey(key: u64, target: *mut u16, size: *mut u32) -> u32 {
    const MORE_DATA: u32 = 234;
    finish(with_key(key, |store| {
        let name = noted::path_of(&store.tree, places(&store.tree, key, 0)?[0])?;
        // SAFETY: the caller guarantees the room.
        unsafe {
            let room = core::mem::replace(&mut *size, name.len() as u32);
            if (room as usize) < name.len() {
                return Err(MORE_DATA);
            }
            target.copy_from_nonoverlapping(name.as_ptr(), name.len());
        }
        Ok(())
    }))
}

/// Specific to windrost, for `NtQueryObject`: what a key was opened for.
#[unsafe(no_mangle)]
pub extern "system" fn MiOsAccessOfKey(key: u64) -> u32 {
    let handles = HANDLES.lock();
    handles.open.get(&key).map_or(0, |open| open.access)
}

/// Likewise: how many keys this program has open.
#[unsafe(no_mangle)]
pub extern "system" fn MiOsCountKeys() -> u32 {
    HANDLES.lock().open.len() as u32
}

/// Specific to windrost, for `NtSetInformationKey`: changes the date of the last change.
#[unsafe(no_mangle)]
pub extern "system" fn MiOsTouchKey(key: u64, time: i64) -> u32 {
    finish(change_key(key, |store| {
        let id = places(&store.tree, key, SET_VALUE)?[0];
        store.commit(alloc::vec![Change::Touch(id, time)])
    }))
}

type Text = Option<Vec<u16>>;

fn save_to(key: u64, file: Text, format: u32) -> u32 {
    const ONLY_NEW: u32 = 1;
    const FILE_EXISTS: u32 = 80;
    const ALREADY_EXISTS: u32 = 183;
    let Some(file) = file else {
        return error::INVALID_PARAMETER;
    };
    let result = version(format).and_then(|version| {
        write_file(&full(&file), &save(key, version)?, ONLY_NEW).map_err(|code| match code {
            FILE_EXISTS => ALREADY_EXISTS,
            code => code,
        })
    });
    finish(result)
}

fn restore_from(key: u64, file: Text, flags: u32) -> u32 {
    let Some(file) = file else {
        return error::INVALID_PARAMETER;
    };
    // Without the privilege nothing is said about the file.
    let result = need(RESTORE).and_then(|()| read_file(&full(&file)));
    let result = result.and_then(|data| bring_back(key, &data, flags));
    finish(result.map_err(denied))
}

fn load_from(key: u64, name: Text, file: Text) -> u32 {
    match (name, file) {
        (Some(name), Some(file)) => finish(load(key, &name, &file)),
        _ => error::INVALID_PARAMETER,
    }
}

fn replace_with(key: u64, name: Text, new: Text, old: Text) -> u32 {
    match (new, old) {
        (Some(new), Some(old)) => finish(replace(key, name, &new, &old)),
        _ => error::INVALID_PARAMETER,
    }
}

/// Those with texts of two bytes and those with texts of one.
macro_rules! pairs {
    ($($wide:ident $narrow:ident ($($number:ident: $kind:ty),*) ($($text:ident),+)
        ($($more:ident: $more_kind:ty),*) => $body:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(
            $($number: $kind,)* $($text: *const u16,)+ $($more: $more_kind),*
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            let ($($text,)+) = unsafe { ($(given($text),)+) };
            $body
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow(
            $($number: $kind,)* $($text: *const u8,)+ $($more: $more_kind),*
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            let ($($text,)+) = unsafe { ($(narrow($text),)+) };
            $body
        }
    )* };
}

pairs! {
    RegSaveKeyW RegSaveKeyA (key: u64) (file) (_security: u64) => save_to(key, file, 1);
    RegSaveKeyExW RegSaveKeyExA (key: u64) (file) (_security: u64, format: u32) =>
        save_to(key, file, format);
    RegRestoreKeyW RegRestoreKeyA (key: u64) (file) (flags: u32) => restore_from(key, file, flags);
    RegLoadKeyW RegLoadKeyA (key: u64) (name, file) () => load_from(key, name, file);
    RegUnLoadKeyW RegUnLoadKeyA (key: u64) (name) () => {
        finish(unload(key, &name.unwrap_or_default()).map_err(denied))
    };
    RegReplaceKeyW RegReplaceKeyA (key: u64) (name, new, old) () => {
        replace_with(key, name, new, old)
    };
}
