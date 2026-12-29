//! The triangle with Direct3D 11.

use super::com::{Object, call, check};
use super::{Handle, Result, describe, library, next_size};
use std::ffi::c_void;
use std::mem::transmute;
use std::ptr;

const R8G8B8A8: u32 = 28;
pub const B8G8R8A8: u32 = 87;

/// `D3D11_TEXTURE2D_DESC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Texture {
    pub size: [u32; 2],
    pub levels: u32,
    pub count: u32,
    pub format: u32,
    pub samples: [u32; 2],
    pub usage: u32,
    pub binding: u32,
    pub access: u32,
    pub others: u32,
}

/// `D3D11_BUFFER_DESC`.
#[repr(C)]
struct Buffer {
    size: u32,
    usage: u32,
    binding: u32,
    access: u32,
    others: u32,
    stride: u32,
}

/// `D3D11_VIEWPORT`.
#[repr(C)]
struct Viewport {
    origin: [f32; 2],
    size: [f32; 2],
    depth: [f32; 2],
}

/// `D3D11_MAPPED_SUBRESOURCE`.
#[repr(C)]
pub struct Mapped {
    pub data: *mut u8,
    pub pitch: u32,
    pub depth_pitch: u32,
}

/// `DXGI_SWAP_CHAIN_DESC`.
#[repr(C)]
struct SwapChain {
    size: [u32; 2],
    refresh: [u32; 2],
    format: u32,
    order: [u32; 2],
    samples: [u32; 2],
    usage: u32,
    count: u32,
    window: Handle,
    windowed: i32,
    effect: u32,
    flags: u32,
}

pub struct Renderer {
    pub device: Object,
    pub context: Object,
    vertices: Object,
    pixels: Object,
    /// The rotation and the scale, for the vertices.
    constants: Object,
}

impl Renderer {
    /// With a window, also the images that are shown in it.
    pub unsafe fn new(window: Option<Handle>) -> Result<(Self, Option<Object>)> {
        let shaders = [
            &include_bytes!("vertices.bin")[..],
            include_bytes!("pixeles.bin"),
        ];
        unsafe { Self::with(window, shaders) }
    }

    /// With other shaders, already compiled.
    pub unsafe fn with(
        window: Option<Handle>,
        shaders: [&[u8]; 2],
    ) -> Result<(Self, Option<Object>)> {
        const HARDWARE: u32 = 1;
        const BGRA: u32 = 0x20;
        const LEVELS: [u32; 2] = [0xB100, 0xB000];
        const SDK: u32 = 7;
        const RENDER_TARGET: u32 = 0x20;
        const FLIP_SEQUENTIAL: u32 = 3;
        const CONSTANTS: u32 = 4;
        type Create = unsafe extern "system" fn(
            *mut c_void,
            u32,
            Handle,
            u32,
            *const u32,
            u32,
            u32,
            *const SwapChain,
            *mut *mut c_void,
            *mut *mut c_void,
            *mut u32,
            *mut *mut c_void,
        ) -> i32;
        unsafe {
            let create = library("d3d11.dll", c"D3D11CreateDeviceAndSwapChain")?;
            let create = transmute::<*const c_void, Create>(create);
            let description = window.map(|window| SwapChain {
                size: [0; 2],
                refresh: [0; 2],
                format: B8G8R8A8,
                order: [0; 2],
                samples: [1, 0],
                usage: RENDER_TARGET,
                count: 2,
                window,
                windowed: 1,
                effect: FLIP_SEQUENTIAL,
                flags: 0,
            });
            let (mut chain, mut context, mut level) = (ptr::null_mut(), ptr::null_mut(), 0);
            let chain_target = match window {
                Some(_) => &raw mut chain,
                None => ptr::null_mut(),
            };
            let device = Object::create("D3D11CreateDeviceAndSwapChain", |target| {
                create(
                    ptr::null_mut(),
                    HARDWARE,
                    0,
                    BGRA,
                    LEVELS.as_ptr(),
                    LEVELS.len() as u32,
                    SDK,
                    description.as_ref().map_or(ptr::null(), ptr::from_ref),
                    chain_target,
                    target,
                    &mut level,
                    &mut context,
                )
            })?;
            let given = |object| {
                move |target: *mut *mut c_void| {
                    *target = object;
                    0
                }
            };
            let context = Object::create("el contexto", given(context))?;
            let chain = match window {
                Some(_) => Some(Object::create("la cadena de imágenes", given(chain))?),
                None => None,
            };
            println!("nivel: {}.{}", level >> 12, level >> 8 & 0xF);

            let shader = |what, index, code: &[u8]| {
                Object::create(what, |target| {
                    call!(device, index, (
                        code.as_ptr() => *const u8, code.len() => usize,
                        ptr::null_mut() => *mut c_void, target => *mut *mut c_void,
                    ) -> i32)
                })
            };
            let vertices = shader("CreateVertexShader", 12, shaders[0])?;
            let pixels = shader("CreatePixelShader", 15, shaders[1])?;
            let description = Buffer {
                size: size_of::<[f32; 4]>() as u32,
                usage: 0,
                binding: CONSTANTS,
                access: 0,
                others: 0,
                stride: 0,
            };
            let constants = Object::create("CreateBuffer", |target| {
                call!(device, 3, (
                    &description => *const Buffer, ptr::null() => *const c_void,
                    target => *mut *mut c_void,
                ) -> i32)
            })?;
            let renderer = Self {
                device,
                context,
                vertices,
                pixels,
                constants,
            };
            Ok((renderer, chain))
        }
    }

    pub unsafe fn texture(&self, description: &Texture) -> Result<Object> {
        unsafe {
            Object::create("CreateTexture2D", |target| {
                call!(self.device, 5, (
                    description => *const Texture, ptr::null() => *const c_void,
                    target => *mut *mut c_void,
                ) -> i32)
            })
        }
    }

    /// Draws the triangle rotated by an angle, without distorting it in an elongated image.
    pub unsafe fn draw(&self, image: &Object, angle: f32, size: [u32; 2]) -> Result {
        const TRIANGLES: u32 = 4;
        let [width, height] = size.map(|side| side as f32);
        let shortest = width.min(height);
        let constants = [
            angle.cos(),
            angle.sin(),
            shortest / width,
            shortest / height,
        ];
        let viewport = Viewport {
            origin: [0.0; 2],
            size: [width, height],
            depth: [0.0, 1.0],
        };
        let context = &self.context;
        unsafe {
            let view = Object::create("CreateRenderTargetView", |target| {
                call!(self.device, 9, (
                    image.raw() => *mut c_void, ptr::null() => *const c_void,
                    target => *mut *mut c_void,
                ) -> i32)
            })?;
            // UpdateSubresource
            call!(context, 48, (
                self.constants.raw() => *mut c_void, 0 => u32, ptr::null() => *const c_void,
                constants.as_ptr() => *const f32, 0 => u32, 0 => u32,
            ));
            // OMSetRenderTargets, ClearRenderTargetView and RSSetViewports
            call!(context, 33, (
                1 => u32, &view.raw() => *const *mut c_void, ptr::null_mut() => *mut c_void,
            ));
            call!(context, 50, (
                view.raw() => *mut c_void, &[0.0, 0.0, 0.2, 1.0] => *const [f32; 4],
            ));
            call!(context, 44, (1 => u32, &viewport => *const Viewport));
            // IASetPrimitiveTopology, VSSetConstantBuffers, VSSetShader and PSSetShader
            call!(context, 24, (TRIANGLES => u32));
            call!(context, 7, (
                0 => u32, 1 => u32, &self.constants.raw() => *const *mut c_void,
            ));
            for (index, shader) in [(11, &self.vertices), (9, &self.pixels)] {
                call!(context, index, (
                    shader.raw() => *mut c_void, ptr::null() => *const c_void, 0 => u32,
                ));
            }
            // Draw
            call!(context, 13, (3 => u32, 0 => u32));
        }
        Ok(())
    }
}

pub unsafe fn compare() -> Result {
    unsafe { picture(&Renderer::new(None)?.0) }
}

/// Draws the triangle in memory and shows it.
pub unsafe fn picture(renderer: &Renderer) -> Result {
    const SIDE: u32 = 64;
    const RENDER_TARGET: u32 = 0x20;
    const STAGING: u32 = 3;
    const CPU_READ: u32 = 0x20000;
    const READ: u32 = 1;
    unsafe {
        let description = Texture {
            size: [SIDE; 2],
            levels: 1,
            count: 1,
            format: R8G8B8A8,
            samples: [1, 0],
            usage: 0,
            binding: RENDER_TARGET,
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
        let context = &renderer.context;
        // CopyResource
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
        describe(SIDE as usize, |x, y| {
            let at = y * mapped.pitch as usize + x * 4;
            let [red, green, blue, _] = *mapped.data.add(at).cast::<[u8; 4]>();
            [red, green, blue]
        });
        call!(context, 15, (copy.raw() => *mut c_void, 0 => u32));
    }
    Ok(())
}

/// Draws in the window until it is closed.
pub unsafe fn show(window: Handle) -> Result {
    /// `IID_ID3D11Texture2D`.
    const TEXTURE: [u32; 4] = [0x6F15_AAF2, 0x4E89_D208, 0x9548_B49A, 0x9C4F_D335];
    unsafe {
        let (renderer, chain) = Renderer::new(Some(window))?;
        let chain = chain.ok_or("no hay cadena de imágenes")?;
        let mut current = [0; 2];
        let start = std::time::Instant::now();
        let mut frames = 0;
        while let Some(size) = next_size(window) {
            let changed = current != size;
            if changed {
                current = size;
                check(
                    "ResizeBuffers",
                    call!(chain, 13, (
                        0 => u32, size[0] => u32, size[1] => u32, 0 => u32, 0 => u32,
                    ) -> i32),
                )?;
            }
            let image = Object::create("GetBuffer", |target| {
                call!(chain, 9, (
                    0 => u32, &TEXTURE => *const [u32; 4], target => *mut *mut c_void,
                ) -> i32)
            })?;
            renderer.draw(&image, start.elapsed().as_secs_f32(), size)?;
            check("Present", call!(chain, 8, (0 => u32, 0 => u32) -> i32))?;
            frames += 1;
            if changed {
                println!("en pantalla: {}x{}", size[0], size[1]);
            }
        }
        let rate = frames as f32 / start.elapsed().as_secs_f32();
        println!("ventana cerrada: {frames} fotogramas, {rate:.1} por segundo");
    }
    Ok(())
}
