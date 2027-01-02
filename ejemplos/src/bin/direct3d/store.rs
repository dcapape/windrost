//! Wrapping what Direct3D 11 makes for the APIs of the apps of the store, and getting it back. The
//! programs that share the screen use it.

use super::com::{Object, call, check};
use super::once::{B8G8R8A8, Renderer, Texture};
use super::{Result, library};
use std::ffi::{CStr, c_void};
use std::mem::transmute;

type Id = [u32; 4];
const UNKNOWN: Id = [0, 0, 0xC0, 0x4600_0000];
/// `IDXGIDevice` and `IDXGISurface`.
const DEVICE: Id = [0x54EC_77FA, 0x44E6_1377, 0xFD88_328C, 0x4CC8_445F];
const SURFACE: Id = [0xCAFC_B56C, 0x4889_6AC3, 0x239E_47BF, 0xEC60_D2BB];
/// `IDirect3DDevice`, `IDirect3DSurface`, `IClosable` and `IDirect3DDxgiInterfaceAccess`.
const STORE_DEVICE: Id = [0xA376_24AB, 0x4650_8D5F, 0xAE9E_3E9D, 0x70C6_9B3D];
const STORE_SURFACE: Id = [0x0BF4_A146, 0x4694_13C1, 0xBF7A_E3BE, 0x86F5_EA15];
const CLOSABLE: Id = [0x30D5_A829, 0x4026_7FA4, 0x5BD7_BB83, 0x9EA9_4EAE];
const ACCESS: Id = [0xA9B3_D012, 0x4EE3_3DF2, 0x9586_D1B8, 0xC1D3_57F4];

unsafe fn ask(object: &Object, id: &Id) -> Result<Object> {
    unsafe {
        Object::create(
            "QueryInterface",
            |target| call!(object, 0, (id => *const Id, target => *mut *mut c_void) -> i32),
        )
    }
}

/// Wraps an object and checks that it is the same as the one that comes out.
unsafe fn wrap(name: &CStr, object: &Object, own: &Id, kind: &Id) -> Result<Object> {
    type Create = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
    unsafe {
        let create = transmute::<*const c_void, Create>(library("d3d11.dll", name)?);
        let inside = ask(object, own)?;
        let wrapped = Object::create("la envoltura", |made| create(inside.raw(), made))?;
        let wrapped = ask(&wrapped, kind)?;
        check("Close", call!(ask(&wrapped, &CLOSABLE)?, 6, () -> i32))?;
        let access = ask(&wrapped, &ACCESS)?;
        let back = Object::create(
            "GetInterface",
            |made| call!(access, 3, (own => *const Id, made => *mut *mut c_void) -> i32),
        )?;
        // What identifies an object is this interface, also from the wrapping.
        if ask(&back, &UNKNOWN)?.raw() != ask(object, &UNKNOWN)?.raw()
            || ask(&access, &UNKNOWN)?.raw() != ask(&wrapped, &UNKNOWN)?.raw()
        {
            return Err("no es el mismo objeto".into());
        }
        Ok(wrapped)
    }
}

pub unsafe fn run() -> Result {
    const RENDER_TARGET: u32 = 0x20;
    const SIZE: [u32; 2] = [64, 32];
    unsafe {
        let (renderer, _) = Renderer::new(None)?;
        let name = c"CreateDirect3D11DeviceFromDXGIDevice";
        let device = wrap(name, &renderer.device, &DEVICE, &STORE_DEVICE)?;
        check("Trim", call!(device, 6, () -> i32))?;
        let texture = renderer.texture(&Texture {
            size: SIZE,
            levels: 1,
            count: 1,
            format: B8G8R8A8,
            samples: [1, 0],
            usage: 0,
            binding: RENDER_TARGET,
            access: 0,
            others: 0,
        })?;
        let name = c"CreateDirect3D11SurfaceFromDXGISurface";
        let surface = wrap(name, &texture, &SURFACE, &STORE_SURFACE)?;
        let mut description = [0; 5];
        check(
            "get_Description",
            call!(surface, 6, (&mut description => *mut [u32; 5]) -> i32),
        )?;
        let expected = [SIZE[0], SIZE[1], B8G8R8A8, 1, 0];
        if description != expected {
            return Err(format!("la superficie es {description:?}").into());
        }
    }
    println!("objetos de la tienda: todo bien");
    Ok(())
}
