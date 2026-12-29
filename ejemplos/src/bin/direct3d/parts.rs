//! A window that is shown by parts, as programs that draw with the CPU do: they send Direct3D 11
//! only what has changed.

use super::com::{Object, call, check};
use super::once::Renderer;
use super::{Handle, Result, create_window, next_size};
use std::ffi::c_void;
use std::ptr;
use std::time::Duration;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, context: Handle) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
}

/// `DXGI_PRESENT_PARAMETERS`.
#[repr(C)]
struct Changes {
    count: u32,
    areas: *const [i32; 4],
    scroll: *const c_void,
    offset: *const c_void,
}

const SIDE: usize = 24;
const SQUARES: usize = 10;
const BACKGROUND: u32 = 0xFF20_4060;
const SQUARE: u32 = 0xFFE0_A020;

/// Where each square goes: left, top, right and bottom.
fn square(index: usize) -> [usize; 4] {
    let (x, y) = (16 + index * 32, 16 + index * 20);
    [x, y, x + SIDE, y + SIDE]
}

pub unsafe fn run() -> Result {
    /// `IID_ID3D11Texture2D` and `IID_IDXGISwapChain1`.
    const TEXTURE: [u32; 4] = [0x6F15_AAF2, 0x4E89_D208, 0x9548_B49A, 0x9C4F_D335];
    const CHAIN_1: [u32; 4] = [0x790A_45F7, 0x4876_0D42, 0x550A_3A98, 0xAAF4_E6CF];
    unsafe {
        let window = create_window([400, 300], true)?;
        let (renderer, chain) = Renderer::new(Some(window))?;
        let chain = chain.ok_or("no hay cadena de imágenes")?;
        let chain = Object::create("QueryInterface", |target| {
            call!(chain, 0, (
                &CHAIN_1 => *const [u32; 4], target => *mut *mut c_void,
            ) -> i32)
        })?;
        let [width, height] = next_size(window).ok_or("la ventana se ha cerrado")?;
        let [width, height] = [width as usize, height as usize];
        let mut picture = vec![BACKGROUND; width * height];

        // An image has what has changed since it was last shown: the last two parts.
        let show = |picture: &[u32], parts: &[[usize; 4]], changed: Option<[usize; 4]>| {
            let image = Object::create("GetBuffer", |target| {
                call!(chain, 9, (
                    0 => u32, &TEXTURE => *const [u32; 4], target => *mut *mut c_void,
                ) -> i32)
            })?;
            for &[left, top, right, bottom] in parts {
                let area = [left, top, 0, right, bottom, 1].map(|side| side as u32);
                // UpdateSubresource
                call!(renderer.context, 48, (
                    image.raw() => *mut c_void, 0 => u32, &area => *const [u32; 6],
                    &picture[top * width + left] => *const u32, width as u32 * 4 => u32, 0 => u32,
                ));
            }
            let changed = changed.map(|part| part.map(|side| side as i32));
            let changes = Changes {
                count: changed.is_some() as u32,
                areas: changed.as_ref().map_or(ptr::null(), ptr::from_ref),
                scroll: ptr::null(),
                offset: ptr::null(),
            };
            check(
                "Present1",
                call!(chain, 22, (1 => u32, 0 => u32, &changes => *const Changes) -> i32),
            )
        };

        let whole = [0, 0, width, height];
        show(&picture, &[whole], None)?;
        for index in 0..SQUARES {
            let part = square(index);
            let [left, top, right, bottom] = part;
            for row in picture.chunks_mut(width).take(bottom).skip(top) {
                row[left..right].fill(SQUARE);
            }
            let last = if index == 0 { whole } else { square(index - 1) };
            show(&picture, &[last, part], Some(part))?;
        }
        std::thread::sleep(Duration::from_millis(500));

        let context = GetDC(window);
        let is = |x: usize, y: usize, color: u32| {
            // In the window, red goes in the lowest byte.
            GetPixel(context, x as i32, y as i32) == (color << 8).swap_bytes()
        };
        let good = (0..SQUARES)
            .filter(|&index| {
                let [left, top, right, _] = square(index);
                is(left + 2, top + 2, SQUARE) && is(right + 2, top + 2, BACKGROUND)
            })
            .count();
        ReleaseDC(window, context);
        println!("por trozos: {good} de {SQUARES} en pantalla");
    }
    Ok(())
}
