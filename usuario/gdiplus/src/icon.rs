//! Images that come from Windows or go to it: icons, resources and those of a window.

use crate::bitmap::{Header, Image, from_information};
use crate::graphics::Graphics;
use crate::metafile::Flat;
use crate::raster::Area;
use crate::sample;
use crate::surface::{self, ARGB, OVER, multiply};
use crate::{Failure, Point, Result, api, at, discard, gdi, give, put};
use core::ptr;

#[repr(C)]
#[derive(Default)]
struct IconInfo {
    is_icon: i32,
    x: u32,
    y: u32,
    mask: u64,
    color: u64,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateIconIndirect(info: *const IconInfo) -> u64;
    fn GetIconInfo(icon: u64, info: *mut IconInfo) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateBitmap(width: i32, height: i32, planes: u32, bits: u32, data: *const u8) -> u64;
    fn CreateHalftonePalette(context: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindResourceW(module: u64, name: *const u16, kind: usize) -> u64;
    fn LoadResource(module: u64, resource: u64) -> u64;
    fn LockResource(data: u64) -> *mut u8;
}

/// An image ready to be drawn many times.
pub struct Cached(Image);

/// The pixels that are not opaque go in the mask: they are not visible where opacity is ignored.
unsafe fn icon(image: &Image) -> Result<u64> {
    let (width, height) = (image.width, image.height);
    let stride = (width as usize).div_ceil(16) * 2;
    let mut mask = alloc::vec![0u8; stride * height as usize];
    let (color, bits) = gdi::bitmap(width, height)?;
    for y in 0..height as usize {
        for (x, color) in image.row(y as i32).enumerate() {
            if color >> 24 != 255 {
                mask[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
            // SAFETY: the bitmap has that size.
            unsafe {
                bits.cast::<u32>()
                    .add(y * width as usize + x)
                    .write(multiply(color))
            };
        }
    }
    // SAFETY: the bitmaps are ours, and the icon takes a copy.
    unsafe {
        let info = IconInfo {
            is_icon: 1,
            x: width as u32 / 2,
            y: height as u32 / 2,
            mask: CreateBitmap(width, height, 1, 1, mask.as_ptr()),
            color,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(info.mask);
        DeleteObject(info.color);
        match icon {
            0 => Err(Failure::Win32),
            _ => Ok(icon),
        }
    }
}

unsafe fn from_icon(icon: u64) -> Result<Image> {
    let mut info = IconInfo::default();
    // SAFETY: the bitmaps it gives are ours.
    unsafe {
        if GetIconInfo(icon, &mut info) == 0 {
            return Err(Failure::InvalidParameter);
        }
        let mask = gdi::pixels(info.mask);
        let color = match info.color {
            0 => Err(Failure::InvalidParameter),
            color => gdi::pixels(color),
        };
        DeleteObject(info.mask);
        DeleteObject(info.color);
        let (width, height, mask) = mask?;
        // Without colors, those of an icon of two are below the mask.
        let (height, colors) = match color {
            Ok((_, height, colors)) => (height, colors),
            Err(_) => (height / 2, mask[(width * (height / 2)) as usize..].to_vec()),
        };
        let seen = mask.iter().zip(&colors);
        let colors: alloc::vec::Vec<u32> = seen
            .map(|(mask, color)| match mask & 0xFF_FFFF {
                0 => color | 0xFF00_0000,
                _ => 0,
            })
            .collect();
        Image::from_colors(width, height, ARGB, &colors)
    }
}

impl Graphics {
    /// Puts it where the program says, without stretching it.
    pub fn place(&mut self, image: &Image, x: i32, y: i32) -> Result {
        if self.is_recording() {
            let bounds = image.bounds();
            let (x, y) = (x as f32, y as f32);
            let target = crate::Rect { x, y, ..bounds };
            return sample::draw(self, image, sample::in_rect(target), bounds, None);
        }
        let view = self.view();
        let [a, b, c, d, ..] = view.0;
        if [a, b, c, d] != [1.0, 0.0, 0.0, 1.0] {
            return Err(Failure::WrongState);
        }
        let corner = view.apply(Point::new(x as f32, y as f32)).rounded();
        let area = Area {
            left: corner.x,
            top: corner.y,
            right: corner.x + image.width,
            bottom: corner.y + image.height,
        };
        self.draw(area, |surface, state, area| {
            let mut mask = alloc::vec![0; area.width()];
            for y in area.top..area.bottom {
                mask.fill(255);
                state.clip.clip(y, area.left, &mut mask);
                let color = |x: usize| image.get(area.left - corner.x + x as i32, y - corner.y);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, &mask, OVER, color) };
            }
        })
    }
}

api! {
    fn GdipCreateCachedBitmap(
        image: *mut Image, graphics: *mut Graphics, target: *mut *mut Cached,
    ) {
        at(graphics)?;
        let image = at(image)?;
        let whole = image.area().rect().rounded();
        give(target, Cached(image.copy(whole, surface::PREMULTIPLIED)?))?;
    }

    fn GdipDeleteCachedBitmap(image: *mut Cached) {
        discard(image)?;
    }

    fn GdipDrawCachedBitmap(graphics: *mut Graphics, image: *mut Cached, x: i32, y: i32) {
        at(graphics)?.place(&at(image)?.0, x, y)?;
    }

    fn GdipCreateHICONFromBitmap(image: *mut Image, target: *mut u64) {
        put(target, icon(&*Flat::new(at(image)?)?)?)?;
    }

    fn GdipCreateBitmapFromHICON(icon: u64, target: *mut *mut Image) {
        give(target, from_icon(icon)?)?;
    }

    fn GdipCreateBitmapFromResource(module: u64, name: *const u16, target: *mut *mut Image) {
        /// `RT_BITMAP`.
        const BITMAP: usize = 2;
        let resource = FindResourceW(module, name, BITMAP);
        let data = match resource {
            0 => ptr::null_mut(),
            _ => LockResource(LoadResource(module, resource)),
        };
        let header = data.cast::<Header>().as_ref().ok_or(Failure::InvalidParameter)?;
        give(target, from_information(header, data.add(header.before_pixels()))?)?;
    }

    /// There are no DirectDraw surfaces here.
    fn GdipCreateBitmapFromDirectDrawSurface(surface: *mut u8, _target: *mut *mut Image) {
        at(surface)?;
        Err(Failure::NotImplemented)?;
    }

    /// They are looked at only by whoever has an image that takes a long time to draw.
    fn GdipImageSetAbort(image: *mut Image, _abort: u64) {
        at(image)?;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GdipCreateHalftonePalette() -> u64 {
    // SAFETY: without a context, it is that of the screen.
    unsafe { CreateHalftonePalette(0) }
}
