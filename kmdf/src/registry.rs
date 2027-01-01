//! `WDFKEY`.

use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::{driver, memory};
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

struct Key {
    handle: Cell<u64>,
}

impl Body for Key {
    const KIND: Kind = Kind::Key;

    unsafe fn dispose(&self, _: Handle) {
        let handle = self.handle.take();
        if handle != 0 {
            ZwClose(handle);
        }
    }
}

const TEXT: u32 = 1;
const BINARY: u32 = 3;
const NUMBER: u32 = 4;
const TEXTS: u32 = 7;

unsafe fn keep(parent: Handle, handle: u64, settings: *const Settings, result: *mut Handle) -> i32 {
    let handle = Cell::new(handle);
    match object::create_under(parent, settings, Key { handle }) {
        Ok(key) => {
            *result = key;
            SUCCESS
        }
        Err(error) => error,
    }
}

unsafe fn handle(key: Handle) -> u64 {
    body::<Key>(key).handle.get()
}

pub unsafe fn open_of_device(
    parent: Handle,
    bus: *mut Device,
    which: u32,
    access: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let mut handle = 0;
    let status = IoOpenDeviceRegistryKey(bus, which, access, &mut handle);
    if !is_good(status) {
        return status;
    }
    keep(parent, handle, settings, result)
}

/// `Parameters`, in the key of the service. It is made if it is not there.
pub unsafe extern "win64" fn open_parameters(
    globals: Handle,
    driver: Handle,
    access: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let mut units = driver::key(driver).to_vec();
    units.pop();
    units.extend("\\Parameters\0".encode_utf16());
    let name = UnicodeString::of(&units);
    create(
        globals,
        null_mut(),
        &name,
        access,
        0,
        null_mut(),
        settings,
        result,
    )
}

pub unsafe extern "win64" fn open(
    globals: Handle,
    parent: Handle,
    name: *const UnicodeString,
    access: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let root = if parent.is_null() { 0 } else { handle(parent) };
    let mut key = 0;
    let status = ZwOpenKey(&mut key, access, &Attributes::new(root, name));
    if !is_good(status) {
        return status;
    }
    keep(object::driver(globals), key, settings, result)
}

pub unsafe extern "win64" fn create(
    globals: Handle,
    parent: Handle,
    name: *const UnicodeString,
    access: u32,
    options: u32,
    disposition: *mut u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let root = if parent.is_null() { 0 } else { handle(parent) };
    let attributes = Attributes::new(root, name);
    let (mut key, none) = (0, core::ptr::null());
    let status = ZwCreateKey(&mut key, access, &attributes, 0, none, options, disposition);
    if !is_good(status) {
        return status;
    }
    keep(object::driver(globals), key, settings, result)
}

pub unsafe extern "win64" fn close(_: Handle, key: Handle) {
    object::delete(key);
}

pub unsafe extern "win64" fn get_handle(_: Handle, key: Handle) -> u64 {
    handle(key)
}

pub unsafe extern "win64" fn remove_key(_: Handle, key: Handle) -> i32 {
    let status = ZwDeleteKey(handle(key));
    if is_good(status) {
        object::delete(key);
    }
    status
}

pub unsafe extern "win64" fn remove_value(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
) -> i32 {
    ZwDeleteValueKey(handle(key), name)
}

/// The type and the data.
unsafe fn value(key: Handle, name: *const UnicodeString) -> Result<(u32, Vec<u8>)> {
    const PARTIAL: u32 = 2;
    /// What goes before the data: an index, the type and the size.
    const BEFORE: usize = 12;
    let mut data = vec![0u32; 32];
    loop {
        let size = (data.len() * 4) as u32;
        let target = data.as_mut_ptr().cast::<c_void>();
        let mut needed = 0;
        let status = ZwQueryValueKey(handle(key), name, PARTIAL, target, size, &mut needed);
        if (status == BUFFER_OVERFLOW || status == BUFFER_TOO_SMALL) && needed > size {
            data.resize((needed as usize).div_ceil(4), 0);
            continue;
        }
        check(status)?;
        let bytes = data.as_ptr().cast::<u8>().add(BEFORE);
        let bytes = core::slice::from_raw_parts(bytes, data[2] as usize);
        return Ok((data[1], bytes.to_vec()));
    }
}

fn units(data: &[u8]) -> Vec<u16> {
    let (pairs, _) = data.as_chunks();
    pairs.iter().map(|&pair| u16::from_le_bytes(pair)).collect()
}

/// The text of a value, with its null.
unsafe fn text(key: Handle, name: *const UnicodeString) -> Result<Vec<u16>> {
    let (kind, data) = value(key, name)?;
    if kind != TEXT {
        return Err(OBJECT_TYPE_MISMATCH);
    }
    let mut units = units(&data);
    if let Some(end) = units.iter().position(|&unit| unit == 0) {
        units.truncate(end);
    }
    units.push(0);
    Ok(units)
}

fn code(result: Result) -> i32 {
    result.err().unwrap_or(SUCCESS)
}

pub unsafe extern "win64" fn query(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    size: u32,
    target: *mut u8,
    length: *mut u32,
    kind: *mut u32,
) -> i32 {
    let (its_kind, data) = match value(key, name) {
        Ok(found) => found,
        Err(error) => return error,
    };
    if !length.is_null() {
        *length = data.len() as u32;
    }
    if !kind.is_null() {
        *kind = its_kind;
    }
    if target.is_null() || (size as usize) < data.len() {
        return BUFFER_OVERFLOW;
    }
    target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    SUCCESS
}

pub unsafe extern "win64" fn query_memory(
    globals: Handle,
    key: Handle,
    name: *const UnicodeString,
    _pool: u32,
    settings: *const Settings,
    result: *mut Handle,
    kind: *mut u32,
) -> i32 {
    match value(key, name) {
        Ok((its_kind, data)) => {
            if !kind.is_null() {
                *kind = its_kind;
            }
            memory::copy_into(globals, settings, &data, result)
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn query_texts(
    globals: Handle,
    key: Handle,
    name: *const UnicodeString,
    settings: *const Settings,
    collection: Handle,
) -> i32 {
    let (kind, data) = match value(key, name) {
        Ok(found) => found,
        Err(error) => return error,
    };
    if kind != TEXTS {
        return OBJECT_TYPE_MISMATCH;
    }
    let units = units(&data);
    for text in units.split(|&unit| unit == 0).filter(|one| !one.is_empty()) {
        let mut whole = text.to_vec();
        whole.push(0);
        let mut made = null_mut();
        let status = memory::create_text(globals, &UnicodeString::of(&whole), settings, &mut made);
        if !is_good(status) {
            return status;
        }
        memory::add(globals, collection, made);
    }
    SUCCESS
}

pub unsafe extern "win64" fn query_unicode(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    length: *mut u16,
    target: *mut UnicodeString,
) -> i32 {
    let units = match text(key, name) {
        Ok(units) => units,
        Err(error) => return error,
    };
    let size = units.len() * 2;
    if !length.is_null() {
        *length = size as u16;
    }
    if target.is_null() || usize::from((*target).maximum) < size - 2 {
        return BUFFER_OVERFLOW;
    }
    let fits = usize::from((*target).maximum) >= size;
    let count = units.len() - usize::from(!fits);
    (*target)
        .buffer
        .copy_from_nonoverlapping(units.as_ptr(), count);
    (*target).length = (size - 2) as u16;
    SUCCESS
}

pub unsafe extern "win64" fn query_text(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    target: Handle,
) -> i32 {
    match text(key, name) {
        Ok(units) => memory::set_text(target, &units),
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn query_number(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    target: *mut u32,
) -> i32 {
    match value(key, name) {
        Ok((NUMBER, data)) if data.len() == 4 => {
            *target = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
            SUCCESS
        }
        Ok(_) => OBJECT_TYPE_MISMATCH,
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn assign(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    kind: u32,
    size: u32,
    data: *const c_void,
) -> i32 {
    ZwSetValueKey(handle(key), name, 0, kind, data, size)
}

pub unsafe extern "win64" fn assign_memory(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    kind: u32,
    source: Handle,
    part: *const memory::Offset,
) -> i32 {
    code(memory::part(source, part).and_then(|(address, size)| {
        check(ZwSetValueKey(
            handle(key),
            name,
            0,
            if kind == 0 { BINARY } else { kind },
            address.cast(),
            size as u32,
        ))
    }))
}

unsafe fn assign_units(key: Handle, name: *const UnicodeString, kind: u32, units: &[u16]) -> i32 {
    let size = (units.len() * 2) as u32;
    ZwSetValueKey(handle(key), name, 0, kind, units.as_ptr().cast(), size)
}

pub unsafe extern "win64" fn assign_unicode(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    text: *const UnicodeString,
) -> i32 {
    assign_units(key, name, TEXT, &UnicodeString::copy(text))
}

pub unsafe extern "win64" fn assign_text(
    globals: Handle,
    key: Handle,
    name: *const UnicodeString,
    text: Handle,
) -> i32 {
    let mut found = UnicodeString::NONE;
    memory::get_text(globals, text, &mut found);
    assign_unicode(globals, key, name, &found)
}

pub unsafe extern "win64" fn assign_texts(
    globals: Handle,
    key: Handle,
    name: *const UnicodeString,
    collection: Handle,
) -> i32 {
    let mut units = Vec::new();
    for at in 0..memory::count(globals, collection) {
        let mut found = UnicodeString::NONE;
        memory::get_text(globals, memory::item(globals, collection, at), &mut found);
        units.extend(UnicodeString::copy(&found));
    }
    units.push(0);
    assign_units(key, name, TEXTS, &units)
}

pub unsafe extern "win64" fn assign_number(
    _: Handle,
    key: Handle,
    name: *const UnicodeString,
    number: u32,
) -> i32 {
    ZwSetValueKey(handle(key), name, 0, NUMBER, (&raw const number).cast(), 4)
}
