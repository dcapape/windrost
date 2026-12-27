//! Una `dxgi.dll` que dice que no hay tarjetas para Direct3D. Va al lado de los programas que
//! solo quieren saber cuáles hay, como el administrador de tareas. Los demás usan la de DXVK,
//! que para contestar carga lavapipe, y son 60 MB de memoria.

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
pub extern "system" fn inicio_dxgi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
