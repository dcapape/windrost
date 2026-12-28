//! Devices (`ID2D1Device`), where the contexts that draw on bitmaps and lists come from, and the
//! little that can be said about colors (`ID2D1ColorContext`).

use crate::factory::{create_factory, nothing};
use crate::object::{Object, Table, method, query};
use crate::owned::{Owned, ask, id_bytes};
use crate::surface::{DXGI_DEVICE, SURFACE};
use crate::target::{self, State, state};
use crate::types::{COLOR_CONTEXT, DEVICE, FACTORY, RESOURCE};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK, bitmap, give};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub struct Data {
    factory: Owned,
    /// The `IDXGIDevice` it came from, if it came from one.
    _source: Owned,
    memory: AtomicU64,
}

type Device = Object<Data>;

static TABLE: Table<9> = Table([
    query_device as *const (),
    Device::add_reference as *const (),
    Device::release as *const (),
    factory as *const (),
    create as *const (),
    create_print as *const (),
    set_memory as *const (),
    memory as *const (),
    clear as *const (),
]);

pub fn new(factory: &Owned, source: Owned) -> u64 {
    const USUAL: u64 = 256 << 20;
    let data = Data {
        factory: factory.clone(),
        _source: source,
        memory: AtomicU64::new(USUAL),
    };
    Device::create(&TABLE, data)
}

/// The factory's `CreateDevice`.
pub unsafe extern "system" fn from_factory(this: u64, source: u64, target: *mut u64) -> i32 {
    unsafe {
        let Some(source) = ask(source, DXGI_DEVICE) else {
            return nothing(target, E_INVALIDARG);
        };
        *target = new(&Owned::new(this), source);
    }
    S_OK
}

unsafe fn new_factory() -> Result<Owned, i32> {
    let mut factory = 0;
    // SAFETY: the pointers last for the whole call.
    let status = unsafe {
        create_factory(
            0,
            id_bytes(FACTORY).as_ptr(),
            core::ptr::null(),
            &mut factory,
        )
    };
    if status < 0 {
        Err(status)
    } else {
        Ok(Owned(factory))
    }
}

pub unsafe extern "system" fn create_device(source: u64, _options: u64, target: *mut u64) -> i32 {
    unsafe {
        match new_factory() {
            Ok(factory) => from_factory(factory.0, source, target),
            Err(status) => nothing(target, status),
        }
    }
}

/// The context of a surface, ready to draw on it.
pub unsafe extern "system" fn create_context(surface: u64, options: u64, target: *mut u64) -> i32 {
    type GetDevice = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        let Some(surface) = ask(surface, SURFACE) else {
            return nothing(target, E_INVALIDARG);
        };
        let (mut source, id) = (0, id_bytes(DXGI_DEVICE));
        let status = method::<GetDevice>(surface.0, 7)(surface.0, id.as_ptr(), &mut source);
        if status < 0 {
            return nothing(target, status);
        }
        let source = Owned(source);
        let mut device = 0;
        let status = create_device(source.0, options, &mut device);
        if status < 0 {
            return nothing(target, status);
        }
        let device = Owned(device);
        let mut bitmap = 0;
        let factory = &Device::at(device.0).data.factory;
        let status = bitmap::from_surface(factory, surface.0, None, &mut bitmap);
        if status < 0 {
            return nothing(target, status);
        }
        let bitmap = Owned(bitmap);
        let status = create(device.0, 0, target);
        if status >= 0 {
            state(*target).bind(bitmap.0);
        }
        status
    }
}

unsafe extern "system" fn query_device(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, DEVICE]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Device::at(this).data.factory, target) }
}

/// The options are for drawing with several threads, and make no difference.
unsafe extern "system" fn create(this: u64, _options: u32, target: *mut u64) -> i32 {
    unsafe {
        let factory = &Device::at(this).data.factory;
        *target = target::made(factory, false, State::empty(), Owned::new(this));
    }
    S_OK
}

/// Printing goes with XPS documents, which do not exist here.
unsafe extern "system" fn create_print(
    _: u64,
    _imaging: u64,
    _document: u64,
    _properties: u64,
    target: *mut u64,
) -> i32 {
    unsafe { nothing(target, E_NOTIMPL) }
}

unsafe extern "system" fn set_memory(this: u64, most: u64) {
    unsafe { Device::at(this) }.data.memory.store(most, Relaxed);
}

unsafe extern "system" fn memory(this: u64) -> u64 {
    unsafe { Device::at(this) }.data.memory.load(Relaxed)
}

/// Nothing is kept here between one drawing and the next.
extern "system" fn clear(_: u64, _milliseconds: u32) {}

// --- Colors ---

/// Which colors they are (`D2D1_COLOR_SPACE`: 0 those of the profile, 1 sRGB, 2 scRGB) and their
/// profile.
type Colors = Object<(Owned, u32, Vec<u8>)>;

static COLORS_TABLE: Table<7> = Table([
    query_colors as *const (),
    Colors::add_reference as *const (),
    Colors::release as *const (),
    colors_factory as *const (),
    space as *const (),
    profile_size as *const (),
    profile as *const (),
]);

pub fn new_colors(factory: &Owned, space: u32, profile: Vec<u8>) -> u64 {
    Colors::create(&COLORS_TABLE, (factory.clone(), space, profile))
}

/// Which colors an object states, if it is one of these.
pub unsafe fn space_of(colors: u64) -> Option<u32> {
    // SAFETY: the caller guarantees it.
    unsafe { Colors::is(colors, &COLORS_TABLE).then(|| Colors::at(colors).data.1) }
}

unsafe extern "system" fn query_colors(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, COLOR_CONTEXT]) }
}

unsafe extern "system" fn colors_factory(this: u64, target: *mut u64) {
    unsafe { give(&Colors::at(this).data.0, target) }
}

unsafe extern "system" fn space(this: u64) -> u32 {
    unsafe { Colors::at(this) }.data.1
}

unsafe extern "system" fn profile_size(this: u64) -> u32 {
    unsafe { Colors::at(this) }.data.2.len() as u32
}

unsafe extern "system" fn profile(this: u64, target: *mut u8, size: u32) -> i32 {
    unsafe {
        let own = &Colors::at(this).data.2;
        if (size as usize) < own.len() {
            return E_INVALIDARG;
        }
        core::ptr::copy_nonoverlapping(own.as_ptr(), target, own.len());
    }
    S_OK
}
