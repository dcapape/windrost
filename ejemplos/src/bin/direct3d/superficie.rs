//! Direct2D encima de lo que dibuja Direct3D 11: en la misma imagen, con un sitio donde dibujar
//! hecho de ella (`CreateDxgiSurfaceRenderTarget`) y con un contexto de dispositivo.

use super::com::{Object, call, check};
use super::once::{B8G8R8A8, Mapped, Renderer, Texture};
use super::{Result, library};
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr;

type Id = [u32; 4];
/// `ID2D1Factory1`, `IDXGISurface` e `IDXGIDevice`.
const FACTORY: Id = [0xBB12_D362, 0x4B9A_DAEE, 0xBA14_1DAA, 0x1FFA_1C40];
const SURFACE: Id = [0xCAFC_B56C, 0x4889_6AC3, 0x239E_47BF, 0xEC60_D2BB];
const DEVICE: Id = [0x54EC_77FA, 0x44E6_1377, 0xFD88_328C, 0x4CC8_445F];

const SIDE: u32 = 64;
const PREMULTIPLIED: u32 = 1;

/// `D2D1_BITMAP_PROPERTIES1`.
#[repr(C)]
struct Properties {
    format: [u32; 2],
    dpi: [f32; 2],
    options: u32,
    color: *const c_void,
}

unsafe fn ask(object: &Object, id: &Id) -> Result<Object> {
    unsafe {
        Object::create(
            "QueryInterface",
            |target| call!(object, 0, (id => *const Id, target => *mut *mut c_void) -> i32),
        )
    }
}

/// Un cuadro medio transparente en una esquina.
unsafe fn paint(target: &Object, color: [f32; 4], area: [f32; 4]) -> Result {
    unsafe {
        let brush = Object::create("CreateSolidColorBrush", |made| {
            call!(target, 8, (
                &color => *const [f32; 4], ptr::null() => *const c_void,
                made => *mut *mut c_void,
            ) -> i32)
        })?;
        call!(target, 48, ());
        call!(target, 17, (&area => *const [f32; 4], brush.raw() => *mut c_void));
        check(
            "EndDraw",
            call!(target, 49, (
                ptr::null_mut() => *mut u64, ptr::null_mut() => *mut u64,
            ) -> i32),
        )
    }
}

unsafe fn show(renderer: &Renderer, name: &str, drawn: &Object, copy: &Object) -> Result {
    const READ: u32 = 1;
    let context = &renderer.context;
    unsafe {
        call!(context, 47, (copy.raw() => *mut c_void, drawn.raw() => *mut c_void));
        let mut mapped = Mapped {
            data: ptr::null_mut(),
            pitch: 0,
            depth_pitch: 0,
        };
        check(
            "Map",
            call!(context, 14, (
                copy.raw() => *mut c_void, 0 => u32, READ => u32, 0 => u32,
                &mut mapped => *mut Mapped,
            ) -> i32),
        )?;
        print!("{name}:");
        for (x, y) in [(4, 4), (40, 4), (4, 60), (60, 60), (32, 36)] {
            let at = y * mapped.pitch as usize + x * 4;
            let [blue, green, red, alpha] = *mapped.data.add(at).cast::<[u8; 4]>();
            let [red, green, blue, alpha] =
                [red, green, blue, alpha].map(|part| (part as u32 + 8) / 16);
            print!(" {red}.{green}.{blue}/{alpha}");
        }
        println!();
        call!(context, 15, (copy.raw() => *mut c_void, 0 => u32));
    }
    Ok(())
}

pub unsafe fn run() -> Result {
    const RENDER_TARGET: u32 = 0x20;
    const SHADER: u32 = 8;
    const STAGING: u32 = 3;
    const CPU_READ: u32 = 0x20000;
    /// `D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW`.
    const TARGET: u32 = 3;
    type Create = unsafe extern "system" fn(u32, *const Id, *const c_void, *mut *mut c_void) -> i32;
    unsafe {
        let (renderer, _) = Renderer::new(None)?;
        let description = Texture {
            size: [SIDE; 2],
            levels: 1,
            count: 1,
            format: B8G8R8A8,
            samples: [1, 0],
            usage: 0,
            binding: RENDER_TARGET | SHADER,
            access: 0,
            others: 0,
        };
        let drawn = renderer.texture(&description)?;
        let copy = renderer.texture(&Texture {
            usage: STAGING,
            binding: 0,
            access: CPU_READ,
            ..description
        })?;
        renderer.draw(&drawn, 0.0, [SIDE; 2])?;
        show(&renderer, "solo Direct3D", &drawn, &copy)?;

        let create = transmute::<*const c_void, Create>(library("d2d1.dll", c"D2D1CreateFactory")?);
        let factory = Object::create("D2D1CreateFactory", |target| {
            create(0, &FACTORY, ptr::null(), target)
        })?;
        let surface = ask(&drawn, &SURFACE)?;
        // `D2D1_RENDER_TARGET_PROPERTIES`
        let properties = [0, 0, PREMULTIPLIED, 0, 0, 0, 0];
        let target = Object::create("CreateDxgiSurfaceRenderTarget", |made| {
            call!(factory, 15, (
                surface.raw() => *mut c_void, &properties => *const [u32; 7],
                made => *mut *mut c_void,
            ) -> i32)
        })?;
        paint(&target, [1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 16.0, 16.0])?;
        show(&renderer, "con un sitio de Direct2D", &drawn, &copy)?;

        let device = ask(&renderer.device, &DEVICE)?;
        let device = Object::create(
            "CreateDevice",
            |made| call!(factory, 17, (device.raw() => *mut c_void, made => *mut *mut c_void) -> i32),
        )?;
        let context = Object::create(
            "CreateDeviceContext",
            |made| call!(device, 4, (0 => u32, made => *mut *mut c_void) -> i32),
        )?;
        let properties = Properties {
            format: [B8G8R8A8, PREMULTIPLIED],
            dpi: [96.0; 2],
            options: TARGET,
            color: ptr::null(),
        };
        let image = Object::create("CreateBitmapFromDxgiSurface", |made| {
            call!(context, 62, (
                surface.raw() => *mut c_void, &properties => *const Properties,
                made => *mut *mut c_void,
            ) -> i32)
        })?;
        call!(context, 74, (image.raw() => *mut c_void));
        paint(&context, [0.0, 1.0, 0.0, 0.5], [32.0, 0.0, 64.0, 64.0])?;
        show(&renderer, "con un contexto", &drawn, &copy)?;

        // Direct3D ve lo de Direct2D, y al revés.
        renderer.draw(&drawn, 0.0, [SIDE; 2])?;
        paint(&context, [0.0, 0.0, 1.0, 0.5], [0.0, 48.0, 64.0, 64.0])?;
        show(&renderer, "otra vez", &drawn, &copy)?;
    }
    Ok(())
}
