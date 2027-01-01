//! The registry for the drivers. The kernel does not know it: `services.exe` does what they ask for
//! (`comun::driver::registry`).

use super::files::Attributes;
use super::layout::text;
use super::objects::{self, Kernel};
use crate::helper::Helper;
use alloc::string::String;
use alloc::vec::Vec;
use comun::driver::{Entry, registry as operation};
use comun::nt::{Status, UnicodeString};
use comun::redirector::{Plain, Request};

type Result<T = ()> = core::result::Result<T, Status>;

pub static HELPER: Helper = Helper::new(Status::CONNECTION_DISCONNECTED, || {});

pub const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const DWORD: u32 = 4;
pub const MULTI_SZ: u32 = 7;

fn ask(what: u32, path: &str, name: &str, kind: u32, data: &[u8]) -> Result<Vec<u8>> {
    let request = Request {
        operation: what,
        root: kind,
        values: [path.len() as u64, name.len() as u64, 0],
        ..Request::default()
    };
    let whole = [path.as_bytes(), name.as_bytes(), data].concat();
    HELPER.ask(request, whole)
}

struct Value {
    name: String,
    kind: u32,
    data: Vec<u8>,
}

fn entries(answer: &[u8]) -> Vec<Value> {
    let mut rest = answer;
    core::iter::from_fn(|| {
        let ((kind, name, data), next) = Entry::split(rest)?;
        rest = next;
        Some(Value {
            name: name.into(),
            kind,
            data: data.to_vec(),
        })
    })
    .collect()
}

fn value(path: &str, name: &str) -> Result<Value> {
    let answer = ask(operation::VALUE, path, name, 0, &[])?;
    let found = entries(&answer).pop().ok_or(Status::UNSUCCESSFUL)?;
    Ok(Value {
        name: name.into(),
        ..found
    })
}

/// Nothing if it is not there.
fn optional(path: &str, name: &str) -> Result<Option<Value>> {
    match value(path, name) {
        Ok(value) => Ok(Some(value)),
        Err(Status::OBJECT_NAME_NOT_FOUND) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The type of a value, and its data as it is.
pub fn raw(path: &str, name: &str) -> Result<Option<(u32, Vec<u8>)>> {
    Ok(optional(path, name)?.map(|value| (value.kind, value.data)))
}

/// Makes a key if it is not there, and those that contain it.
fn make(path: &str) -> Result {
    let create = || ask(operation::CREATE, path, "", 0, &[]).map(drop);
    match (create(), path.rsplit_once('\\')) {
        (Err(Status::OBJECT_NAME_NOT_FOUND), Some((above, _))) if !above.is_empty() => {
            make(above)?;
            create()
        }
        (result, _) => result,
    }
}

/// Opens a key, for a driver, and makes it if it is not there.
pub fn create(path: &str) -> Result<u64> {
    make(path)?;
    Ok(objects::open(Kernel::Key(path.into())))
}

/// Writes a value, and makes its key if it is not there.
pub fn set(path: &str, name: &str, kind: u32, data: &[u8]) -> Result {
    make(path)?;
    ask(operation::SET, path, name, kind, data).map(drop)
}

pub fn number(path: &str, name: &str) -> Result<Option<u32>> {
    let value = optional(path, name)?.filter(|value| value.kind == DWORD);
    let number = value.and_then(|value| Some(*value.data.first_chunk()?));
    Ok(number.map(u32::from_le_bytes))
}

pub fn string(path: &str, name: &str) -> Result<Option<String>> {
    let value = optional(path, name)?;
    let value = value.filter(|value| matches!(value.kind, SZ | EXPAND_SZ));
    Ok(value.map(|value| {
        let units = value.data.as_chunks::<2>().0.iter();
        let units = units.map(|&pair| u16::from_le_bytes(pair));
        let units = units.take_while(|&unit| unit != 0);
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }))
}

fn done(result: Result) -> Status {
    result.map_or_else(|error| error, |()| Status::SUCCESS)
}

fn key(handle: u64) -> Result<String> {
    match objects::get(handle)? {
        Kernel::Key(path) => Ok(path),
        _ => Err(Status::OBJECT_TYPE_MISMATCH),
    }
}

/// The path that some attributes give, from another key or from the start.
unsafe fn path_of(attributes: *const Attributes) -> Result<String> {
    let (root, name) = unsafe { ((*attributes).root, text((*attributes).name)) };
    let path = match root {
        0 => name,
        root if name.is_empty() => key(root)?,
        root => key(root)? + "\\" + &name,
    };
    Ok(path.trim_end_matches('\\').into())
}

pub unsafe extern "win64" fn open_key(
    handle: *mut u64,
    _access: u32,
    attributes: *const Attributes,
) -> Status {
    let open = || {
        let path = unsafe { path_of(attributes)? };
        ask(operation::OPEN, &path, "", 0, &[])?;
        unsafe { *handle = objects::open(Kernel::Key(path)) };
        Ok(())
    };
    done(open())
}

pub unsafe extern "win64" fn open_key_ex(
    handle: *mut u64,
    access: u32,
    attributes: *const Attributes,
    _options: u32,
) -> Status {
    unsafe { open_key(handle, access, attributes) }
}

pub unsafe extern "win64" fn create_key(
    handle: *mut u64,
    _access: u32,
    attributes: *const Attributes,
    _index: u32,
    _class: *const UnicodeString,
    options: u32,
    disposition: *mut u32,
) -> Status {
    const VOLATILE: u32 = 1;
    const OPENED: u32 = 2;
    const CREATED: u32 = 1;
    let create = || {
        let path = unsafe { path_of(attributes)? };
        let answer = ask(operation::CREATE, &path, "", options & VOLATILE, &[])?;
        let is_new = u64::split(&answer).is_some_and(|(new, _)| new != 0);
        unsafe {
            *handle = objects::open(Kernel::Key(path));
            if !disposition.is_null() {
                *disposition = if is_new { CREATED } else { OPENED };
            }
        }
        Ok(())
    };
    done(create())
}

/// Leaves an answer as the functions that ask for data do: what fits, and how much it takes up. The
/// part that has always the same size has to fit.
unsafe fn give(
    answer: &[u8],
    fixed: usize,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let size = size as usize;
    unsafe {
        *needed = answer.len() as u32;
        if size < fixed {
            return Status::BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(answer.as_ptr(), size.min(answer.len()));
    }
    match size < answer.len() {
        true => Status::BUFFER_OVERFLOW,
        false => Status::SUCCESS,
    }
}

fn numbers(values: &[u32]) -> Vec<u8> {
    values.iter().copied().flat_map(u32::to_le_bytes).collect()
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The structures of `KEY_VALUE_INFORMATION_CLASS`, and the size of what is not the name or data.
fn show_value(value: &Value, class: u32) -> Result<(Vec<u8>, usize)> {
    const BASIC: u32 = 0;
    const FULL: u32 = 1;
    const PARTIAL: u32 = 2;
    let (name, size) = (wide(&value.name), value.data.len() as u32);
    let name_size = name.len() as u32;
    Ok(match class {
        BASIC => ([numbers(&[0, value.kind, name_size]), name].concat(), 12),
        FULL => {
            let place = (20 + name.len()).next_multiple_of(8);
            let head = numbers(&[0, value.kind, place as u32, size, name_size]);
            let mut whole = [head, name].concat();
            whole.resize(place, 0);
            whole.extend_from_slice(&value.data);
            (whole, 20)
        }
        PARTIAL => {
            let head = numbers(&[0, value.kind, size]);
            ([&head[..], &value.data].concat(), 12)
        }
        _ => return Err(Status::INVALID_PARAMETER),
    })
}

pub unsafe extern "win64" fn query_value(
    handle: u64,
    name: *const UnicodeString,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let query = || {
        let value = value(&key(handle)?, &unsafe { text(name) })?;
        let (answer, fixed) = show_value(&value, class)?;
        unsafe { give(&answer, fixed, target, size, needed) }.ok()
    };
    query().unwrap_or_else(|error| error)
}

pub unsafe extern "win64" fn enumerate_value(
    handle: u64,
    index: u32,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let enumerate = || {
        let answer = ask(operation::VALUES, &key(handle)?, "", 0, &[])?;
        let all = entries(&answer);
        let value = all.get(index as usize).ok_or(Status::NO_MORE_ENTRIES)?;
        let (answer, fixed) = show_value(value, class)?;
        unsafe { give(&answer, fixed, target, size, needed) }.ok()
    };
    enumerate().unwrap_or_else(|error| error)
}

/// The structures of `KEY_INFORMATION_CLASS`. The time of the last change is not known.
fn show_key(path: &str, class: u32) -> Result<(Vec<u8>, usize)> {
    const BASIC: u32 = 0;
    const NODE: u32 = 1;
    const FULL: u32 = 2;
    const NOWHERE: u32 = u32::MAX;
    let name = wide(path.rsplit('\\').next().unwrap_or(path));
    let size = name.len() as u32;
    Ok(match class {
        BASIC => ([numbers(&[0, 0, 0, size]), name].concat(), 16),
        NODE => ([numbers(&[0, 0, 0, NOWHERE, 0, size]), name].concat(), 24),
        FULL => {
            let keys = entries(&ask(operation::KEYS, path, "", 0, &[])?);
            let values = entries(&ask(operation::VALUES, path, "", 0, &[])?);
            let longest = |all: &[Value]| {
                let sizes = all.iter().map(|one| wide(&one.name).len() as u32);
                sizes.max().unwrap_or(0)
            };
            let data = values.iter().map(|one| one.data.len() as u32).max();
            let whole = numbers(&[
                0,
                0,
                0,
                NOWHERE,
                0,
                keys.len() as u32,
                longest(&keys),
                0,
                values.len() as u32,
                longest(&values),
                data.unwrap_or(0),
            ]);
            let fixed = whole.len();
            (whole, fixed)
        }
        _ => return Err(Status::INVALID_PARAMETER),
    })
}

pub unsafe extern "win64" fn query_key(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let query = || {
        let (answer, fixed) = show_key(&key(handle)?, class)?;
        unsafe { give(&answer, fixed, target, size, needed) }.ok()
    };
    query().unwrap_or_else(|error| error)
}

pub unsafe extern "win64" fn enumerate_key(
    handle: u64,
    index: u32,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let enumerate = || {
        let path = key(handle)?;
        let answer = ask(operation::KEYS, &path, "", 0, &[])?;
        let all = entries(&answer);
        let found = all.get(index as usize).ok_or(Status::NO_MORE_ENTRIES)?;
        let path = path + "\\" + &found.name;
        let (answer, fixed) = show_key(&path, class)?;
        unsafe { give(&answer, fixed, target, size, needed) }.ok()
    };
    enumerate().unwrap_or_else(|error| error)
}

pub unsafe extern "win64" fn set_value(
    handle: u64,
    name: *const UnicodeString,
    _index: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    let set = || {
        let data = match size {
            0 => &[][..],
            size => unsafe { core::slice::from_raw_parts(data, size as usize) },
        };
        let name = unsafe { text(name) };
        ask(operation::SET, &key(handle)?, &name, kind, data).map(drop)
    };
    done(set())
}

pub unsafe extern "win64" fn delete_value(handle: u64, name: *const UnicodeString) -> Status {
    let name = unsafe { text(name) };
    done(key(handle).and_then(|path| ask(operation::DELETE_VALUE, &path, &name, 0, &[]).map(drop)))
}

pub extern "win64" fn delete_key(handle: u64) -> Status {
    done(key(handle).and_then(|path| ask(operation::DELETE, &path, "", 0, &[]).map(drop)))
}

/// It is written on its own shortly after changing.
pub extern "win64" fn flush_key(handle: u64) -> Status {
    done(key(handle).map(drop))
}

// The functions that start from one of the known folders.

/// `RTL_REGISTRY_...`.
unsafe fn known_path(relative: u32, path: *const u16) -> Result<String> {
    const HANDLE: u32 = 0x4000_0000;
    const OPTIONAL: u32 = 0x8000_0000;
    if relative & HANDLE != 0 {
        return key(path as u64);
    }
    let start = match relative & !OPTIONAL {
        0 => "",
        1 => r"\Registry\Machine\System\CurrentControlSet\Services\",
        2 => r"\Registry\Machine\System\CurrentControlSet\Control\",
        3 => r"\Registry\Machine\Software\Microsoft\Windows NT\CurrentVersion\",
        4 => r"\Registry\Machine\Hardware\DeviceMap\",
        5 => r"\Registry\User\.Default\",
        _ => return Err(Status::INVALID_PARAMETER),
    };
    let rest = unsafe { super::strings::from_wide(path) };
    Ok((String::from(start) + &rest).trim_end_matches('\\').into())
}

pub unsafe extern "win64" fn write_registry_value(
    relative: u32,
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    let write = || {
        let path = unsafe { known_path(relative, path)? };
        let name = unsafe { super::strings::from_wide(name) };
        let data = match size {
            0 => &[][..],
            size => unsafe { core::slice::from_raw_parts(data, size as usize) },
        };
        ask(operation::SET, &path, &name, kind, data).map(drop)
    };
    done(write())
}

pub unsafe extern "win64" fn delete_registry_value(
    relative: u32,
    path: *const u16,
    name: *const u16,
) -> Status {
    let delete = || {
        let path = unsafe { known_path(relative, path)? };
        let name = unsafe { super::strings::from_wide(name) };
        ask(operation::DELETE_VALUE, &path, &name, 0, &[]).map(drop)
    };
    done(delete())
}

pub unsafe extern "win64" fn check_registry_key(relative: u32, path: *const u16) -> Status {
    let check = || {
        let path = unsafe { known_path(relative, path)? };
        ask(operation::OPEN, &path, "", 0, &[]).map(drop)
    };
    done(check())
}

pub unsafe extern "win64" fn create_registry_key(relative: u32, path: *const u16) -> Status {
    let create = || {
        let path = unsafe { known_path(relative, path)? };
        ask(operation::CREATE, &path, "", 0, &[]).map(drop)
    };
    done(create())
}

/// `RTL_QUERY_REGISTRY_TABLE`.
#[repr(C)]
pub struct Query {
    routine: Option<unsafe extern "win64" fn(*const u16, u32, *const u8, u32, u64, u64) -> Status>,
    flags: u32,
    name: *const u16,
    context: u64,
    default_kind: u32,
    default_data: *const u8,
    default_size: u32,
}

const _: () = assert!(size_of::<Query>() == 56);

const SUBKEY: u32 = 1;
const TOP_KEY: u32 = 2;
const REQUIRED: u32 = 4;
const NO_VALUE: u32 = 8;
const NO_EXPAND: u32 = 0x10;
const DIRECT: u32 = 0x20;
const DELETE: u32 = 0x40;
const TYPE_CHECK: u32 = 0x100;

pub unsafe extern "win64" fn query_values(
    relative: u32,
    path: *const u16,
    table: *const Query,
    context: u64,
    _environment: u64,
) -> Status {
    let query = || {
        let top = unsafe { known_path(relative, path)? };
        ask(operation::OPEN, &top, "", 0, &[])?;
        let mut path = top.clone();
        for index in 0.. {
            // SAFETY: the table ends with one that is empty, and the driver guarantees the rest.
            let entry = unsafe { &*table.add(index) };
            if entry.routine.is_none() && entry.flags & (SUBKEY | DIRECT) == 0 {
                break;
            }
            if entry.flags & (TOP_KEY | SUBKEY) != 0 {
                path = top.clone();
            }
            unsafe { query_one(entry, &mut path, context)? };
        }
        Ok(())
    };
    done(query())
}

unsafe fn query_one(entry: &Query, path: &mut String, context: u64) -> Result {
    let name = unsafe { super::strings::from_wide(entry.name) };
    if entry.flags & SUBKEY != 0 {
        *path = path.clone() + "\\" + &name;
        match ask(operation::OPEN, path, "", 0, &[]) {
            Err(Status::OBJECT_NAME_NOT_FOUND) if entry.flags & REQUIRED == 0 => return Ok(()),
            result => _ = result?,
        }
        if entry.routine.is_none() {
            return Ok(());
        }
        let all = entries(&ask(operation::VALUES, path, "", 0, &[])?);
        return all
            .iter()
            .try_for_each(|value| unsafe { deliver(entry, value, context) });
    }
    if entry.flags & NO_VALUE != 0 {
        return match entry.routine {
            None => Ok(()),
            Some(routine) => {
                let null = core::ptr::null();
                unsafe { routine(entry.name, 0, null, 0, context, entry.context) }
                    .ok()
                    .map(drop)
            }
        };
    }
    if entry.name.is_null() {
        let all = entries(&ask(operation::VALUES, path, "", 0, &[])?);
        return all
            .iter()
            .try_for_each(|value| unsafe { deliver(entry, value, context) });
    }
    match optional(path, &name)? {
        Some(value) => {
            unsafe { deliver(entry, &value, context)? };
            if entry.flags & DELETE != 0 {
                ask(operation::DELETE_VALUE, path, &name, 0, &[])?;
            }
            Ok(())
        }
        None if entry.flags & REQUIRED != 0 => Err(Status::OBJECT_NAME_NOT_FOUND),
        None if entry.default_kind & 0xFF == 0 => Ok(()),
        None => {
            let kind = entry.default_kind & 0xFF;
            let size = match entry.default_size {
                0 if matches!(kind, SZ | EXPAND_SZ) => unsafe {
                    super::strings::wide_length(entry.default_data.cast()) * 2 + 2
                },
                size => size as usize,
            };
            let data = match size {
                0 => Vec::new(),
                size => unsafe { core::slice::from_raw_parts(entry.default_data, size) }.to_vec(),
            };
            unsafe { deliver(entry, &Value { name, kind, data }, context) }
        }
    }
}

/// Gives a value to the function of the driver, or leaves it where it wants.
unsafe fn deliver(entry: &Query, value: &Value, context: u64) -> Result {
    let (mut kind, mut data) = (value.kind, value.data.clone());
    if kind == EXPAND_SZ && entry.flags & NO_EXPAND == 0 {
        data = expand(&data);
        kind = SZ;
    }
    if entry.flags & DIRECT != 0 {
        let wanted = entry.default_kind >> 24;
        if entry.flags & TYPE_CHECK != 0 && wanted != 0 && wanted != value.kind {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        }
        return unsafe { leave(entry.context as *mut u8, kind, &data) };
    }
    let Some(routine) = entry.routine else {
        return Ok(());
    };
    let name: Vec<u16> = value.name.encode_utf16().chain([0]).collect();
    let call = |data: &[u8]| {
        let size = data.len() as u32;
        // SAFETY: it is the function of the driver, which has this form.
        let status = unsafe {
            routine(
                name.as_ptr(),
                kind,
                data.as_ptr(),
                size,
                context,
                entry.context,
            )
        };
        match status {
            Status::BUFFER_TOO_SMALL => Ok(()),
            status => status.ok().map(drop),
        }
    };
    if kind == MULTI_SZ && entry.flags & NO_EXPAND == 0 {
        // One by one.
        kind = SZ;
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .collect();
        let texts = units
            .split(|&unit| unit == 0)
            .filter(|text| !text.is_empty());
        for text in texts {
            let one: Vec<u8> = text
                .iter()
                .chain(&[0])
                .flat_map(|unit| unit.to_le_bytes())
                .collect();
            let size = one.len() as u32;
            // SAFETY: as above.
            let status = unsafe {
                routine(
                    name.as_ptr(),
                    kind,
                    one.as_ptr(),
                    size,
                    context,
                    entry.context,
                )
            };
            if status != Status::BUFFER_TOO_SMALL {
                status.ok()?;
            }
        }
        return Ok(());
    }
    call(&data)
}

/// Texts go to a `UNICODE_STRING`, which is given memory if it has none; numbers, as they are; and
/// the rest, after its size and its type.
unsafe fn leave(target: *mut u8, kind: u32, data: &[u8]) -> Result {
    unsafe {
        if matches!(kind, SZ | EXPAND_SZ | MULTI_SZ) {
            let string = target.cast::<UnicodeString>();
            let size = data.len().min(u16::MAX as usize & !1);
            if (*string).buffer.is_null() {
                let block = super::memory::allocate(size.max(2), true);
                if block.is_null() {
                    return Err(Status::INSUFFICIENT_RESOURCES);
                }
                (*string).buffer = block.cast();
                (*string).maximum_length = size.max(2) as u16;
            } else if ((*string).maximum_length as usize) < size {
                return Err(Status::BUFFER_TOO_SMALL);
            }
            (*string)
                .buffer
                .cast::<u8>()
                .copy_from_nonoverlapping(data.as_ptr(), size);
            let length = match kind {
                MULTI_SZ => size,
                _ => size.saturating_sub(2),
            };
            (*string).length = length as u16;
            return Ok(());
        }
        if data.len() <= 4 {
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
            return Ok(());
        }
        // How much fits is there, with a minus sign.
        let room = target.cast::<i32>().read();
        let place = if room < 0 {
            if (room.unsigned_abs() as usize) < data.len() + 8 {
                return Err(Status::BUFFER_TOO_SMALL);
            }
            target.cast::<u32>().write(data.len() as u32);
            target.cast::<u32>().add(1).write(kind);
            target.add(8)
        } else {
            if (room as usize) < data.len() {
                return Err(Status::BUFFER_TOO_SMALL);
            }
            target
        };
        place.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    Ok(())
}

/// The only variables that there are in the kernel.
fn expand(data: &[u8]) -> Vec<u8> {
    let units = data.as_chunks::<2>().0.iter();
    let units = units.map(|&pair| u16::from_le_bytes(pair));
    let mut text: String = char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    for (name, value) in [("%systemroot%", r"C:\Windows"), ("%systemdrive%", "C:")] {
        while let Some(at) = text.to_ascii_lowercase().find(name) {
            text.replace_range(at..at + name.len(), value);
        }
    }
    wide(&text)
}
