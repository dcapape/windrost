//! Direct3D surfaces (`IDXGISurface`). The pixels are kept in memory, like those of the other
//! images: they are brought before using them and taken back when drawing ends.

use crate::bitmap;
use crate::object::method;
use crate::owned::{Owned, ask};
use crate::types::{Format, Pixels};
use alloc::vec::Vec;
use core::ptr;
use tiny_skia::Pixmap;

const TEXTURE: u128 = 0x6F15AAF2_D208_4E89_9AB4_489535D34F9C;
pub const SURFACE: u128 = 0xCAFCB56C_6AC3_4889_BF47_9E23BBD260EC;
pub const DXGI_DEVICE: u128 = 0x54EC77FA_1377_44E6_8C32_88FD5F44C84C;

/// `D3D11_TEXTURE2D_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Description {
    size: Pixels,
    levels: u32,
    count: u32,
    kind: u32,
    samples: [u32; 2],
    usage: u32,
    binding: u32,
    access: u32,
    others: u32,
}

/// `D3D11_MAPPED_SUBRESOURCE`.
#[repr(C)]
struct Mapped {
    data: *const u8,
    pitch: u32,
    depth_pitch: u32,
}

const SHADER: u32 = 8;
const TARGET: u32 = 32;

pub struct Texture {
    pub surface: Owned,
    texture: Owned,
    device: Owned,
    /// The immediate context, which the copies go through.
    context: Owned,
    description: Description,
}

type Get = unsafe extern "system" fn(u64, *mut u64);
type Describe = unsafe extern "system" fn(u64, *mut Description);
type Create = unsafe extern "system" fn(u64, *const Description, u64, *mut u64) -> i32;
type Copy = unsafe extern "system" fn(u64, u64, u64);
type Map = unsafe extern "system" fn(u64, u64, u32, u32, u32, *mut Mapped) -> i32;
type Unmap = unsafe extern "system" fn(u64, u64, u32);
type Update = unsafe extern "system" fn(u64, u64, u32, u64, *const u8, u32, u32);

impl Texture {
    pub unsafe fn new(surface: u64) -> Option<Self> {
        // SAFETY: the caller guarantees it; the other objects come from Direct3D.
        unsafe {
            let texture = ask(surface, TEXTURE)?;
            let mut description = Description::default();
            method::<Describe>(texture.0, 10)(texture.0, &mut description);
            let (mut device, mut context) = (0, 0);
            method::<Get>(texture.0, 3)(texture.0, &mut device);
            let device = Owned(device);
            method::<Get>(device.0, 40)(device.0, &mut context);
            Some(Self {
                surface: Owned::new(surface),
                texture,
                device,
                context: Owned(context),
                description,
            })
        }
    }

    pub fn size(&self) -> Pixels {
        self.description.size
    }

    pub fn kind(&self) -> u32 {
        self.description.kind
    }

    /// `D2D1_BITMAP_OPTIONS`, depending on what the program made it for.
    pub fn options(&self) -> u32 {
        let has = |flag: u32| self.description.binding & flag != 0;
        let target = if has(TARGET) { bitmap::TARGET } else { 0 };
        let hidden = if has(SHADER) { 0 } else { bitmap::CANNOT_DRAW };
        // One that is good for nothing can only be copied.
        if target == 0 { 0 } else { target | hidden }
    }

    /// Brings the pixels.
    pub fn pull(&self, pixels: &mut Pixmap, format: Format) -> Option<()> {
        const READ: u32 = 1;
        const STAGING: u32 = 3;
        const CPU_READ: u32 = 0x20000;
        let description = Description {
            usage: STAGING,
            binding: 0,
            access: CPU_READ,
            others: 0,
            ..self.description
        };
        // SAFETY: they are live Direct3D objects, and the pixels are read while they are at hand.
        unsafe {
            let (mut copy, context) = (0, self.context.0);
            let create = method::<Create>(self.device.0, 5);
            if create(self.device.0, &description, 0, &mut copy) < 0 {
                return None;
            }
            let copy = Owned(copy);
            method::<Copy>(context, 47)(context, copy.0, self.texture.0);
            let mut mapped = Mapped {
                data: ptr::null(),
                pitch: 0,
                depth_pitch: 0,
            };
            if method::<Map>(context, 14)(context, copy.0, 0, READ, 0, &mut mapped) < 0 {
                return None;
            }
            let whole = bitmap::whole(self.size());
            bitmap::load(pixels, &whole, mapped.data, mapped.pitch as usize, format);
            method::<Unmap>(context, 15)(context, copy.0, 0);
        }
        Some(())
    }

    /// Takes the pixels back.
    pub fn push(&self, pixels: &Pixmap, format: Format) {
        let (data, pitch): (Vec<u8>, u32) = bitmap::stored(pixels, self.size(), format);
        let context = self.context.0;
        // SAFETY: the pixels are of that size and last for the whole call.
        unsafe {
            let update = method::<Update>(context, 48);
            update(context, self.texture.0, 0, 0, data.as_ptr(), pitch, 0);
        }
    }
}
