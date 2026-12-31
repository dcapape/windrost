//! `d3d12.dll` of windrost. It answers like Windows with a card that does not support Direct3D 12:
//! programs then use Direct3D 11, which does exist.

#![no_std]
#![allow(clippy::missing_safety_doc, non_snake_case)]

comun::runtime!();

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// `DXGI_ERROR_UNSUPPORTED`.
const UNSUPPORTED: i32 = 0x887A_0004_u32 as i32;

unsafe fn clear(target: *mut u64) {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = 0 };
    }
}

unsafe extern "system" fn create_device(
    _adapter: u64,
    _level: u32,
    _interface: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { clear(target) };
    UNSUPPORTED
}

unsafe extern "system" fn debug(_interface: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { clear(target) };
    E_NOINTERFACE
}

unsafe extern "system" fn interface(_class: u64, _interface: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { clear(target) };
    E_NOINTERFACE
}

extern "system" fn experimental(_count: u32, _which: u64, _settings: u64, _sizes: u64) -> i32 {
    E_NOINTERFACE
}

/// Without a device there is nothing to use a root signature for.
unsafe extern "system" fn serialize(
    _description: u64,
    _version: u32,
    target: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        clear(target);
        clear(errors);
    }
    E_NOTIMPL
}

unsafe extern "system" fn serialize_versioned(
    _description: u64,
    target: *mut u64,
    errors: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        clear(target);
        clear(errors);
    }
    E_NOTIMPL
}

unsafe extern "system" fn deserialize(
    data: u64,
    _size: usize,
    _interface: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { clear(target) };
    if data == 0 { E_INVALIDARG } else { E_NOTIMPL }
}

// The two that programs ask for by number. Those without one on Windows only go by name.
comun::numbered! {
    D3D12CreateDevice: create_device = 101;
    D3D12GetDebugInterface: debug = 102;
}
comun::numbers_above!("200");

macro_rules! named {
    ($($name:ident: $function:ident($($argument:ident: $type:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: $type),*) -> i32 {
            // SAFETY: the caller guarantees it.
            #[allow(unused_unsafe)]
            unsafe { $function($($argument),*) }
        }
    )* };
}

named! {
    D3D12GetInterface: interface(class: u64, id: u64, target: *mut u64);
    D3D12EnableExperimentalFeatures: experimental(count: u32, which: u64, settings: u64, sizes: u64);
    D3D12SerializeRootSignature:
        serialize(description: u64, version: u32, target: *mut u64, errors: *mut u64);
    D3D12SerializeVersionedRootSignature:
        serialize_versioned(description: u64, target: *mut u64, errors: *mut u64);
    D3D12CreateRootSignatureDeserializer:
        deserialize(data: u64, size: usize, id: u64, target: *mut u64);
    D3D12CreateVersionedRootSignatureDeserializer:
        deserialize(data: u64, size: usize, id: u64, target: *mut u64);
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_d3d12(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
