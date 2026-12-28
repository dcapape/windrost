//! A `dxgi.dll` that says there are no adapters for Direct3D. It goes next to the programs that
//! only want to know which ones there are, such as the task manager. The others use the one from
//! DXVK, which loads lavapipe in order to answer, and that is 60 MB of memory.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory1(_interface: u64, factory: *mut u64) -> u32 {
    const DXGI_ERROR_UNSUPPORTED: u32 = 0x887A_0004;
    unsafe { *factory = 0 };
    DXGI_ERROR_UNSUPPORTED
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory(interface: u64, factory: *mut u64) -> u32 {
    unsafe { CreateDXGIFactory1(interface, factory) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDXGIFactory2(
    _flags: u32,
    interface: u64,
    factory: *mut u64,
) -> u32 {
    unsafe { CreateDXGIFactory1(interface, factory) }
}

/// There is no adapter that can be removed.
#[unsafe(no_mangle)]
pub extern "system" fn DXGIDeclareAdapterRemovalSupport() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DXGIDisableVBlankVirtualization() -> u32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DXGIGetDebugInterface1(
    _flags: u32,
    interface: u64,
    target: *mut u64,
) -> u32 {
    unsafe { CreateDXGIFactory1(interface, target) }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dxgi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
