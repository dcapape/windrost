//! The properties of the devices, which are those of the kernel with the newer names.

use crate::device::Own as Device;
use crate::memory;
use crate::nt::*;
use crate::object::{Handle, Settings, body};
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;

pub unsafe fn whole(bus: *mut Lower, which: u32) -> Result<Vec<u8>> {
    let mut data = vec![0u8; 256];
    loop {
        let mut needed = 0;
        let size = data.len() as u32;
        let target = data.as_mut_ptr().cast();
        let status = IoGetDeviceProperty(bus, which, size, target, &mut needed);
        if status == BUFFER_TOO_SMALL && needed > size {
            data.resize(needed as usize, 0);
            continue;
        }
        check(status)?;
        data.truncate(needed as usize);
        return Ok(data);
    }
}

type Lower = crate::nt::Device;

pub unsafe fn into_memory(
    globals: Handle,
    bus: *mut Lower,
    which: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    match whole(bus, which) {
        Ok(data) => memory::copy_into(globals, settings, &data, result),
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn query(
    _: Handle,
    device: Handle,
    which: u32,
    size: u32,
    target: *mut c_void,
    needed: *mut u32,
) -> i32 {
    IoGetDeviceProperty(body::<Device>(device).bus, which, size, target, needed)
}

pub unsafe extern "win64" fn query_memory(
    globals: Handle,
    device: Handle,
    which: u32,
    _pool: u32,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let bus = body::<Device>(device).bus;
    into_memory(globals, bus, which, settings, result)
}

/// `WDF_DEVICE_PROPERTY_DATA`.
#[repr(C)]
pub struct Wanted {
    size: u32,
    key: *const Key,
    language: u32,
    flags: u32,
}

/// `DEVPROPKEY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Key {
    group: Guid,
    number: u32,
}

/// That of `IoGetDeviceProperty` which is the same as a newer one, and its type.
unsafe fn old(wanted: *const Wanted) -> Result<(u32, u32)> {
    /// `{a45c254e-df1c-4efd-8020-67d146a850e0}`.
    const GROUP: Guid = [0xA45C_254E, 0x4EFD_DF1C, 0xD167_2080, 0xE050_A846];
    const TEXT: u32 = 0x12;
    const TEXTS: u32 = 0x2012;
    const NUMBER: u32 = 7;
    /// The number in the group, and that of `DEVICE_REGISTRY_PROPERTY`.
    const SAME: [(u32, u32, u32); 13] = [
        (2, 0, TEXT),
        (3, 1, TEXTS),
        (4, 2, TEXTS),
        (9, 5, TEXT),
        (11, 7, TEXT),
        (13, 8, TEXT),
        (14, 9, TEXT),
        (15, 10, TEXT),
        (16, 11, TEXT),
        (18, 17, NUMBER),
        (23, 14, NUMBER),
        (24, 15, TEXT),
        (30, 16, NUMBER),
    ];
    let key = (*wanted).key.read_unaligned();
    let found = SAME
        .iter()
        .find(|one| key.group == GROUP && one.0 == key.number);
    found.map(|one| (one.1, one.2)).ok_or(OBJECT_NAME_NOT_FOUND)
}

unsafe fn query_new_of(
    bus: *mut Lower,
    wanted: *const Wanted,
    size: u32,
    target: *mut c_void,
    needed: *mut u32,
    kind: *mut u32,
) -> i32 {
    match old(wanted) {
        Ok((which, its_kind)) => {
            *kind = its_kind;
            IoGetDeviceProperty(bus, which, size, target, needed)
        }
        Err(error) => {
            *needed = 0;
            error
        }
    }
}

pub unsafe extern "win64" fn query_new(
    _: Handle,
    device: Handle,
    wanted: *const Wanted,
    size: u32,
    target: *mut c_void,
    needed: *mut u32,
    kind: *mut u32,
) -> i32 {
    let bus = body::<Device>(device).bus;
    query_new_of(bus, wanted, size, target, needed, kind)
}

pub unsafe extern "win64" fn init_query_new(
    globals: Handle,
    init: *mut crate::device::Init,
    wanted: *const Wanted,
    size: u32,
    target: *mut c_void,
    needed: *mut u32,
    kind: *mut u32,
) -> i32 {
    let bus = crate::device::init_bus(globals, init);
    query_new_of(bus, wanted, size, target, needed, kind)
}

pub unsafe extern "win64" fn query_new_memory(
    globals: Handle,
    device: Handle,
    wanted: *const Wanted,
    _pool: u32,
    settings: *const Settings,
    result: *mut Handle,
    kind: *mut u32,
) -> i32 {
    *result = null_mut();
    match old(wanted) {
        Ok((which, its_kind)) => {
            *kind = its_kind;
            into_memory(globals, body::<Device>(device).bus, which, settings, result)
        }
        Err(error) => error,
    }
}
