//! The driver itself.

use crate::memory;
use crate::nt::*;
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::{device, pnp, table};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

/// `WDF_DRIVER_GLOBALS`, and after it, what only is known here.
#[repr(C)]
pub struct Globals {
    pub driver: Handle,
    flags: u32,
    tag: u32,
    name: [u8; 32],
    /// The code that goes inside the driver puts its own function to end it.
    takes_unload: u8,
    object: *mut Driver,
    key: Vec<u16>,
}

impl Globals {
    pub unsafe fn new(driver: *mut Driver, key: *const UnicodeString) -> *mut Self {
        let key = UnicodeString::copy(key);
        let mut name = [0; 32];
        let own = key.rsplit(|&unit| unit == u16::from(b'\\')).next();
        for (to, from) in name.iter_mut().take(31).zip(own.unwrap_or_default()) {
            *to = *from as u8;
        }
        Box::into_raw(Box::new(Self {
            driver: null_mut(),
            flags: 0,
            tag: crate::TAG,
            name,
            takes_unload: 0,
            object: driver,
            key,
        }))
    }

    pub unsafe fn free(globals: *mut Self) {
        if globals.is_null() {
            return;
        }
        // Whoever fails to start does not get to be told to end.
        end(globals);
        drop(Box::from_raw(globals));
    }

    /// Its name ends in a null.
    pub unsafe fn name(globals: *const Self) -> *const u8 {
        if globals.is_null() {
            return c"?".as_ptr().cast();
        }
        (&raw const (*globals).name).cast()
    }
}

/// `WDF_DRIVER_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    add: Option<unsafe extern "win64" fn(Handle, *mut device::Init) -> i32>,
    unload: Option<unsafe extern "win64" fn(Handle)>,
    flags: u32,
    tag: u32,
}

struct Own {
    object: *mut Driver,
    globals: *mut Globals,
    config: Config,
    is_ended: Cell<bool>,
}

impl Body for Own {
    const KIND: Kind = Kind::Driver;
}

/// The driver of an object of the kernel.
unsafe fn find(driver: *mut Driver) -> Option<Handle> {
    let first = DRIVERS.lock();
    first
        .iter()
        .find(|one| one.0 == driver as u64)
        .map(|one| one.1 as Handle)
}

static DRIVERS: crate::locks::Guarded<Vec<(u64, u64)>> = crate::locks::Guarded::new(Vec::new());

pub unsafe extern "win64" fn create(
    globals: Handle,
    driver: *mut Driver,
    _key: *const UnicodeString,
    settings: *const Settings,
    config: *const Config,
    result: *mut Handle,
) -> i32 {
    const NOT_OF_DEVICES: u32 = 1;
    const KEEPS_ITS_OWN: u32 = 2;
    let globals = globals.cast::<Globals>();
    if driver.is_null() || config.is_null() || !(*globals).driver.is_null() {
        return INVALID_PARAMETER;
    }
    let config = object::read(config);
    let own = Own {
        object: driver,
        globals,
        config,
        is_ended: Cell::new(false),
    };
    let handle = match object::create_under(null_mut(), settings, own) {
        Ok(handle) => handle,
        Err(error) => return error,
    };
    object::set_globals(handle, globals);
    (*globals).driver = handle;
    (*globals).flags |= config.flags;
    if config.tag != 0 {
        (*globals).tag = config.tag;
    }
    DRIVERS.lock().push((driver as u64, handle as u64));
    if config.flags & KEEPS_ITS_OWN == 0 {
        (*driver).major = [Some(pnp::dispatch); major::COUNT];
        if config.flags & NOT_OF_DEVICES == 0 {
            (*(*driver).extension).add_device = Some(add_device);
        }
        (*driver).unload = Some(unload);
        (*globals).takes_unload = 1;
    }
    if !result.is_null() {
        *result = handle;
    }
    SUCCESS
}

unsafe extern "win64" fn add_device(driver: *mut Driver, bus: *mut Device) -> i32 {
    let Some(handle) = find(driver) else {
        return INVALID_DEVICE_REQUEST;
    };
    let Some(add) = body::<Own>(handle).config.add else {
        return INVALID_DEVICE_REQUEST;
    };
    device::add(handle, bus, |init| add(handle, init))
}

unsafe extern "win64" fn unload(driver: *mut Driver) {
    if let Some(handle) = find(driver) {
        tell_end(handle);
        // What goes inside the driver comes afterwards, with `WdfVersionUnbind`.
    }
}

unsafe fn tell_end(driver: Handle) {
    let own = body::<Own>(driver);
    if !own.is_ended.replace(true)
        && let Some(unload) = own.config.unload
    {
        unload(driver);
    }
}

unsafe fn end(globals: *mut Globals) {
    let driver = core::mem::replace(&mut (*globals).driver, null_mut());
    if driver.is_null() {
        return;
    }
    let object = body::<Own>(driver).object as u64;
    DRIVERS.lock().retain(|one| one.0 != object);
    object::delete(driver);
}

pub unsafe fn object(driver: Handle) -> *mut Driver {
    body::<Own>(driver).object
}

/// `\Registry\Machine\System\CurrentControlSet\Services\...`, with its null.
pub unsafe fn key<'a>(driver: Handle) -> &'a [u16] {
    &(*body::<Own>(driver).globals).key
}

pub unsafe extern "win64" fn registry_path(_: Handle, driver: Handle) -> *const u16 {
    key(driver).as_ptr()
}

pub unsafe extern "win64" fn kernel_object(_: Handle, driver: Handle) -> *mut Driver {
    object(driver)
}

pub unsafe extern "win64" fn of_kernel_object(_: Handle, driver: *mut Driver) -> Handle {
    find(driver).unwrap_or(null_mut())
}

pub unsafe extern "win64" fn register_trace(_: Handle, _: *mut c_void) -> i32 {
    // Nobody listens to them.
    SUCCESS
}

pub unsafe extern "win64" fn version_text(_: Handle, _: Handle, target: Handle) -> i32 {
    memory::set_text(target, &[0x31, 0x2E, 0x33, 0x33, 0])
}

pub unsafe extern "win64" fn is_version_available(
    _: Handle,
    _: Handle,
    wanted: *const [u32; 3],
) -> u8 {
    let [_, major, minor] = *wanted;
    (major == table::MAJOR && minor <= table::MINOR).into()
}

/// The drivers that only use part of the framework end it themselves.
pub unsafe extern "win64" fn miniport_unload(globals: Handle, driver: Handle) {
    tell_end(driver);
    end(globals.cast());
}
