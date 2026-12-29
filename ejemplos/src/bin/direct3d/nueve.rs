//! The triangle with Direct3D 9. Without shaders, DXVK supplies them on its own.

use super::com::{Object, call, check};
use super::{Handle, Result, create_window, describe, library};
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr;

const X8R8G8B8: u32 = 22;
const SIDE: u32 = 64;

/// `D3DPRESENT_PARAMETERS`.
#[repr(C)]
#[derive(Default)]
struct Presentation {
    size: [u32; 2],
    format: u32,
    count: u32,
    samples: [u32; 2],
    effect: u32,
    window: Handle,
    windowed: i32,
    depth: [u32; 2],
    flags: u32,
    refresh: u32,
    interval: u32,
}

/// `D3DLOCKED_RECT`.
#[repr(C)]
struct Locked {
    pitch: i32,
    data: *mut u8,
}

/// A point already in pixels, with its color.
#[repr(C)]
struct Vertex {
    position: [f32; 4],
    color: u32,
}

pub unsafe fn compare(shaders: Option<[&[u8]; 2]>) -> Result {
    const VERSION: u32 = 32;
    const HARDWARE: u32 = 1;
    const SOFTWARE_VERTICES: u32 = 0x20;
    const DISCARD: u32 = 1;
    const TARGET: u32 = 1;
    const POSITION_AND_COLOR: u32 = 0x44;
    /// `D3DFVF_XYZW`, which does not go directly to the image.
    const FOR_SHADER: u32 = 0x4042;
    const TRIANGLES: u32 = 4;
    const SYSTEM_MEMORY: u32 = 2;
    const READ_ONLY: u32 = 0x10;
    type Create = unsafe extern "system" fn(u32) -> *mut c_void;
    unsafe {
        let create = transmute::<*const c_void, Create>(library("d3d9.dll", c"Direct3DCreate9")?);
        let direct3d = Object::create("Direct3DCreate9", |target| {
            *target = create(VERSION);
            0
        })?;
        let window = create_window([SIDE as i32; 2], false)?;
        let mut presentation = Presentation {
            size: [SIDE; 2],
            format: X8R8G8B8,
            effect: DISCARD,
            window,
            windowed: 1,
            ..Presentation::default()
        };
        let device = Object::create("CreateDevice", |target| {
            call!(direct3d, 16, (
                0 => u32, HARDWARE => u32, window => Handle, SOFTWARE_VERTICES => u32,
                &mut presentation => *mut Presentation, target => *mut *mut c_void,
            ) -> i32)
        })?;

        let side = SIDE as f32;
        let vertex = |x: f32, y: f32, color| Vertex {
            position: [(1.0 + x) / 2.0 * side, (1.0 - y) / 2.0 * side, 0.0, 1.0],
            color,
        };
        let vertices = [
            vertex(0.0, 0.7, 0xFFFF_0000),
            vertex(0.7, -0.6, 0xFF00_FF00),
            vertex(-0.7, -0.6, 0xFF00_00FF),
        ];
        check(
            "Clear",
            call!(device, 43, (
                0 => u32, ptr::null() => *const c_void, TARGET => u32, 0xFF00_0033 => u32,
                1.0 => f32, 0 => u32,
            ) -> i32),
        )?;
        check("BeginScene", call!(device, 41, () -> i32))?;
        check(
            "SetFVF",
            call!(device, 89, (if shaders.is_some() { FOR_SHADER } else { POSITION_AND_COLOR } => u32) -> i32),
        )?;
        // Kept until the end: the device uses them.
        let mut used = Vec::new();
        if let Some([vertices, pixels]) = shaders {
            for (what, create, code) in [
                ("CreateVertexShader", 91, vertices),
                ("CreatePixelShader", 106, pixels),
            ] {
                let shader = Object::create(what, |target| {
                    call!(device, create, (
                        code.as_ptr() => *const u8, target => *mut *mut c_void,
                    ) -> i32)
                })?;
                // The one that uses it goes after the one that creates it.
                check(
                    what,
                    call!(device, create + 1, (shader.raw() => *mut c_void) -> i32),
                )?;
                used.push(shader);
            }
            // The size of the image, to undo that the points are given in pixels.
            for index in [94, 109] {
                check(
                    "SetShaderConstantF",
                    call!(device, index, (
                        0 => u32, &[side, side, 0.0, 1.0] => *const [f32; 4], 1 => u32,
                    ) -> i32),
                )?;
            }
        }
        check(
            "DrawPrimitiveUP",
            call!(device, 83, (
                TRIANGLES => u32, 1 => u32, vertices.as_ptr() => *const Vertex,
                size_of::<Vertex>() as u32 => u32,
            ) -> i32),
        )?;
        check("EndScene", call!(device, 42, () -> i32))?;

        let drawn = Object::create(
            "GetRenderTarget",
            |target| call!(device, 38, (0 => u32, target => *mut *mut c_void) -> i32),
        )?;
        let copy = Object::create("CreateOffscreenPlainSurface", |target| {
            call!(device, 36, (
                SIDE => u32, SIDE => u32, X8R8G8B8 => u32, SYSTEM_MEMORY => u32,
                target => *mut *mut c_void, ptr::null() => *const c_void,
            ) -> i32)
        })?;
        check(
            "GetRenderTargetData",
            call!(device, 32, (drawn.raw() => *mut c_void, copy.raw() => *mut c_void) -> i32),
        )?;
        let mut locked = Locked {
            pitch: 0,
            data: ptr::null_mut(),
        };
        check(
            "LockRect",
            call!(copy, 13, (
                &mut locked => *mut Locked, ptr::null() => *const c_void, READ_ONLY => u32,
            ) -> i32),
        )?;
        describe(SIDE as usize, |x, y| {
            let at = y * locked.pitch as usize + x * 4;
            let [blue, green, red, _] = *locked.data.add(at).cast::<[u8; 4]>();
            [red, green, blue]
        });
        check("UnlockRect", call!(copy, 14, () -> i32))?;
        check(
            "Present",
            call!(device, 17, (
                ptr::null() => *const c_void, ptr::null() => *const c_void, 0 => Handle,
                ptr::null() => *const c_void,
            ) -> i32),
        )
    }
}
