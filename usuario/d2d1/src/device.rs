//! Devices (`ID2D1Device`), where the contexts that draw on bitmaps and lists come from, and the
//! little that can be said about colors (`ID2D1ColorContext`).

use crate::factory::{create_factory, nothing};
use crate::object::{Object, Table, method, query};
use crate::owned::{Owned, ask, id_bytes};
use crate::surface::{DXGI_DEVICE, SURFACE};
use crate::target::{self, State, state};
use crate::types::{COLOR_CONTEXT, COLOR_CONTEXT_1, DEVICE, FACTORY, NEWER_DEVICES, RESOURCE};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK, bitmap, give};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

pub struct Data {
    factory: Owned,
    /// The `IDXGIDevice` it came from, if it came from one.
    source: Owned,
    memory: AtomicU64,
    glyph_memory: AtomicU64,
    /// `D2D1_RENDERING_PRIORITY`, which makes no difference.
    priority: AtomicU32,
}

type Device = Object<Data>;

static TABLE: Table<20> = Table([
    query_device as *const (),
    Device::add_reference as *const (),
    Device::release as *const (),
    factory as *const (),
    create as *const (),
    create_print as *const (),
    set_memory as *const (),
    memory as *const (),
    clear as *const (),
    // ID2D1Device1
    priority as *const (),
    set_priority as *const (),
    create as *const (),
    // ID2D1Device2
    create as *const (),
    flush as *const (),
    dxgi_device as *const (),
    // ID2D1Device3
    create as *const (),
    // ID2D1Device4
    create as *const (),
    set_glyph_memory as *const (),
    glyph_memory as *const (),
    // ID2D1Device5
    create as *const (),
]);

pub fn new(factory: &Owned, source: Owned) -> u64 {
    const USUAL: u64 = 256 << 20;
    let data = Data {
        factory: factory.clone(),
        source,
        memory: AtomicU64::new(USUAL),
        glyph_memory: AtomicU64::new(USUAL),
        priority: AtomicU32::new(0),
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
    let [a, b, c, d, e] = NEWER_DEVICES;
    unsafe { query(this, id, target, &[RESOURCE, DEVICE, a, b, c, d, e]) }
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

unsafe extern "system" fn priority(this: u64) -> u32 {
    unsafe { Device::at(this) }.data.priority.load(Relaxed)
}

unsafe extern "system" fn set_priority(this: u64, priority: u32) {
    let own = unsafe { Device::at(this) };
    own.data.priority.store(priority, Relaxed);
}

/// Nothing is left half done.
extern "system" fn flush(_: u64, _bitmap: u64) {}

unsafe extern "system" fn dxgi_device(this: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let source = &Device::at(this).data.source;
        if source.0 == 0 {
            return E_INVALIDARG;
        }
        give(source, target);
    }
    S_OK
}

unsafe extern "system" fn set_glyph_memory(this: u64, most: u64) {
    let own = unsafe { Device::at(this) };
    own.data.glyph_memory.store(most, Relaxed);
}

unsafe extern "system" fn glyph_memory(this: u64) -> u64 {
    unsafe { Device::at(this) }.data.glyph_memory.load(Relaxed)
}

// --- Colors ---

/// `D2D1_SIMPLE_COLOR_PROFILE`: where red, green, blue and white are, and the curve.
pub type Simple = [f32; 9];

/// Where some colors come from.
enum Origin {
    Profile(Vec<u8>),
    Simple(Simple),
    /// One of the DXGI ones.
    Space(u32),
}

struct ColorData {
    factory: Owned,
    /// `D2D1_COLOR_SPACE`: 0 those of the profile, 1 sRGB, 2 scRGB.
    space: u32,
    origin: Origin,
}

type Colors = Object<ColorData>;

static COLORS_TABLE: Table<10> = Table([
    query_colors as *const (),
    Colors::add_reference as *const (),
    Colors::release as *const (),
    colors_factory as *const (),
    space as *const (),
    profile_size as *const (),
    profile as *const (),
    // ID2D1ColorContext1
    origin as *const (),
    dxgi_space as *const (),
    simple as *const (),
]);

/// `DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709` and `DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709`.
const DXGI_SRGB: u32 = 0;
const DXGI_SCRGB: u32 = 1;
const DXGI_CUSTOM: u32 = u32::MAX;

fn made_colors(factory: &Owned, space: u32, origin: Origin) -> u64 {
    let data = ColorData {
        factory: factory.clone(),
        space,
        origin,
    };
    Colors::create(&COLORS_TABLE, data)
}

pub fn new_colors(factory: &Owned, space: u32, profile: Vec<u8>) -> u64 {
    made_colors(factory, space, Origin::Profile(profile))
}

pub fn colors_from_space(factory: &Owned, space: u32) -> u64 {
    let known = match space {
        DXGI_SRGB => 1,
        DXGI_SCRGB => 2,
        _ => 0,
    };
    made_colors(factory, known, Origin::Space(space))
}

pub fn simple_colors(factory: &Owned, given: Simple) -> u64 {
    made_colors(factory, 0, Origin::Simple(given))
}

/// Which colors an object states, if it is one of these.
pub unsafe fn space_of(colors: u64) -> Option<u32> {
    // SAFETY: the caller guarantees it.
    unsafe { Colors::is(colors, &COLORS_TABLE).then(|| Colors::at(colors).data.space) }
}

unsafe extern "system" fn query_colors(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        query(
            this,
            id,
            target,
            &[RESOURCE, COLOR_CONTEXT, COLOR_CONTEXT_1],
        )
    }
}

unsafe extern "system" fn colors_factory(this: u64, target: *mut u64) {
    unsafe { give(&Colors::at(this).data.factory, target) }
}

unsafe extern "system" fn space(this: u64) -> u32 {
    unsafe { Colors::at(this) }.data.space
}

/// The bytes of its profile, if it came from one.
unsafe fn profile_of<'a>(this: u64) -> &'a [u8] {
    // SAFETY: the caller guarantees it.
    match &unsafe { Colors::at(this) }.data.origin {
        Origin::Profile(profile) => profile,
        _ => &[],
    }
}

unsafe extern "system" fn profile_size(this: u64) -> u32 {
    unsafe { profile_of(this) }.len() as u32
}

unsafe extern "system" fn profile(this: u64, target: *mut u8, size: u32) -> i32 {
    unsafe {
        let own = profile_of(this);
        if (size as usize) < own.len() {
            return E_INVALIDARG;
        }
        core::ptr::copy_nonoverlapping(own.as_ptr(), target, own.len());
    }
    S_OK
}

/// `D2D1_COLOR_CONTEXT_TYPE`.
unsafe extern "system" fn origin(this: u64) -> u32 {
    match unsafe { Colors::at(this) }.data.origin {
        Origin::Profile(_) => 0,
        Origin::Simple(_) => 1,
        Origin::Space(_) => 2,
    }
}

unsafe extern "system" fn dxgi_space(this: u64) -> u32 {
    match unsafe { Colors::at(this) }.data.origin {
        Origin::Space(space) => space,
        _ => match unsafe { Colors::at(this) }.data.space {
            1 => DXGI_SRGB,
            2 => DXGI_SCRGB,
            _ => DXGI_CUSTOM,
        },
    }
}

unsafe extern "system" fn simple(this: u64, target: *mut Simple) -> i32 {
    unsafe {
        match Colors::at(this).data.origin {
            Origin::Simple(own) => *target = own,
            _ => return E_INVALIDARG,
        }
    }
    S_OK
}
