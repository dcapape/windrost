//! Image lists. Each image is stored with its opacity in each pixel, and the bitmaps that some
//! programs request are made separately.

use crate::base::read_text;
use crate::draw::{DEFAULT_COLOR, NO_COLOR, theme};
use crate::image_list::{new_handle, release};
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

#[derive(Clone)]
pub struct List {
    width: i32,
    height: i32,
    flags: u32,
    back: u32,
    /// The pixels of each one, already multiplied by their opacity.
    images: Vec<Vec<u32>>,
    /// Which image each of those put on top of another is.
    overlays: [i32; 16],
    /// All in one column: colors and mask. They are rebuilt if something changes.
    strips: Option<(u64, u64)>,
}

/// Each one by the address of its object.
static LISTS: Lock<BTreeMap<u64, List>> = Lock::new(BTreeMap::new());

mod ilc {
    pub const MASK: u32 = 1;
}

fn with<T>(list: u64, action: impl FnOnce(&mut List) -> T) -> Option<T> {
    LISTS.lock().get_mut(&list).map(action)
}

/// Like `with`, for whatever changes the images.
fn change<T>(list: u64, action: impl FnOnce(&mut List) -> T) -> Option<T> {
    with(list, |list| {
        list.forget_strips();
        action(list)
    })
}

fn add_list(list: List) -> u64 {
    let handle = new_handle();
    LISTS.lock().insert(handle, list);
    handle
}

/// Multiplies the colors by the opacity.
pub fn multiplied(color: u32) -> u32 {
    let alpha = color >> 24;
    let part = |shift: u32| (((color >> shift & 0xFF) * alpha + 127) / 255) << shift;
    alpha << 24 | part(16) | part(8) | part(0)
}

/// Size and pixels of a bitmap, from top to bottom, with red in the middle.
pub fn read_bitmap(bitmap: u64) -> Option<(i32, i32, Vec<u32>, u16)> {
    // `BITMAP`: type, width, height, bytes per row, planes and bits per pixel.
    let mut data = [0i32; 8];
    // SAFETY: the 32 bytes stated fit.
    if unsafe { GetObjectW(bitmap, 32, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let (width, height) = (data[1], data[2].abs());
    let depth = (data[4] >> 16) as u16;
    let mut header = BitmapHeader {
        size: size_of::<BitmapHeader>() as u32,
        width,
        height: -height,
        planes: 1,
        depth: 32,
        ..BitmapHeader::default()
    };
    let mut pixels = alloc::vec![0u32; (width * height) as usize];
    // SAFETY: all the rows fit.
    unsafe {
        GetDIBits(
            0,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr(),
            &mut header,
            0,
        )
    };
    if depth != 32 {
        pixels.iter_mut().for_each(|pixel| *pixel &= 0xFF_FFFF);
    }
    Some((width, height, pixels, depth))
}

impl List {
    fn count(&self) -> i32 {
        self.images.len() as i32
    }

    fn forget_strips(&mut self) {
        if let Some((colors, mask)) = self.strips.take() {
            // SAFETY: `strips` created them.
            unsafe {
                DeleteObject(colors);
                DeleteObject(mask);
            }
        }
    }

    fn strips(&mut self) -> (u64, u64) {
        if let Some(strips) = self.strips {
            return strips;
        }
        let (width, height) = (self.width, self.height * self.count().max(1));
        let mut pixels: Vec<u32> = self.images.concat();
        pixels.resize((width * height) as usize, 0);
        let stride = (width as usize).div_ceil(16) * 2;
        let mut mask = alloc::vec![0u8; stride * height as usize];
        for (at, pixel) in pixels.iter().enumerate() {
            if pixel >> 24 == 0 {
                let (x, y) = (at % width as usize, at / width as usize);
                mask[y * stride + x / 8] |= 0x80 >> (x % 8);
            }
        }
        // SAFETY: the data measure what is stated.
        let strips = unsafe {
            (
                CreateBitmap(width, height, 1, 32, pixels.as_ptr().cast()),
                CreateBitmap(width, height, 1, 1, mask.as_ptr()),
            )
        };
        self.strips = Some(strips);
        strips
    }

    /// Cuts a bitmap into images of the list's width.
    fn cut(&self, (width, height, pixels): &(i32, i32, Vec<u32>)) -> Vec<Vec<u32>> {
        let count = width / self.width.max(1);
        let image = |at: i32| {
            let mut image = Vec::with_capacity((self.width * self.height) as usize);
            for y in 0..self.height {
                for x in 0..self.width {
                    let source = (y * width + at * self.width + x) as usize;
                    image.push(if y < *height { pixels[source] } else { 0 });
                }
            }
            image
        };
        (0..count).map(image).collect()
    }

    /// An icon at the list's size.
    fn pixels_of(&self, icon: u64) -> Option<Vec<u32>> {
        let mut info = IconInfo::default();
        // SAFETY: the pointer is valid, and the bitmaps it gives are ours.
        let (colors, mask) = unsafe {
            if GetIconInfo(icon, &mut info) == 0 {
                return None;
            }
            let read = (read_bitmap(info.color), read_bitmap(info.mask));
            DeleteObject(info.color);
            DeleteObject(info.mask);
            read
        };
        let (width, height, pixels, _) = colors?;
        let has_alpha = pixels.iter().any(|pixel| pixel >> 24 != 0);
        let pixel = |x: i32, y: i32| {
            let at = (y * width + x) as usize;
            let color = pixels[at];
            if has_alpha {
                // The images of the list are multiplied.
                let alpha = color >> 24;
                let part = |shift: u32| ((color >> shift & 0xFF) * alpha / 255) << shift;
                return alpha << 24 | part(16) | part(8) | part(0);
            }
            let hidden = mask
                .as_ref()
                .and_then(|(.., mask, _)| mask.get(at))
                .is_some_and(|mask| mask & 0xFF_FFFF != 0);
            if hidden { 0 } else { color | 0xFF00_0000 }
        };
        Some(resize(width, height, self.width, self.height, pixel))
    }

    fn put(&mut self, at: i32, image: Vec<u32>) -> i32 {
        if at == -1 {
            self.images.push(image);
            return self.count() - 1;
        }
        match self.images.get_mut(at as usize) {
            Some(old) => {
                *old = image;
                at
            }
            None => -1,
        }
    }
}

/// Changes the size by averaging what falls in each pixel.
fn resize(
    width: i32,
    height: i32,
    new_width: i32,
    new_height: i32,
    pixel: impl Fn(i32, i32) -> u32,
) -> Vec<u32> {
    let mut out = Vec::with_capacity((new_width * new_height) as usize);
    for y in 0..new_height {
        for x in 0..new_width {
            let first = (x * width / new_width, y * height / new_height);
            let last = (
                ((x + 1) * width / new_width).max(first.0 + 1),
                ((y + 1) * height / new_height).max(first.1 + 1),
            );
            let mut total = [0u32; 4];
            let mut count = 0;
            for (x, y) in (first.1..last.1).flat_map(|y| (first.0..last.0).map(move |x| (x, y))) {
                let color = pixel(x, y);
                for (part, total) in total.iter_mut().enumerate() {
                    *total += color >> (8 * part) & 0xFF;
                }
                count += 1;
            }
            let [b, g, r, a] = total.map(|part| part / count);
            out.push(a << 24 | r << 16 | g << 8 | b);
        }
    }
    out
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Create(w: i32, h: i32, flags: u32, _: i32, _: i32) -> u64 {
    if w <= 0 || h <= 0 {
        return 0;
    }
    add_list(List {
        width: w,
        height: h,
        flags,
        back: NO_COLOR,
        images: Vec::new(),
        overlays: [-1; 16],
        strips: None,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Destroy(list: u64) -> Bool {
    let exists = LISTS.lock().contains_key(&list);
    if exists {
        // SAFETY: it is a list, which has at least this reference.
        unsafe { release(list) };
    }
    exists as Bool
}

/// Deletes the images of a list to which no reference is left.
pub fn forget(list: u64) {
    let removed = LISTS.lock().remove(&list);
    if let Some(mut list) = removed {
        list.forget_strips();
    }
}

/// The image that is put on top with a number, or -1. `None` if there cannot be that many.
pub fn overlay_of(list: u64, overlay: i32) -> Option<i32> {
    with(list, |list| {
        let overlays = list.overlays.get(usize::try_from(overlay).ok()?);
        overlays.copied().filter(|_| overlay > 0)
    })
    .flatten()
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Duplicate(list: u64) -> u64 {
    let copy = with(list, |list| List {
        strips: None,
        images: list.images.clone(),
        ..*list
    });
    copy.map_or(0, add_list)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_GetImageCount(list: u64) -> i32 {
    with(list, |list| list.count()).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetImageCount(list: u64, count: u32) -> Bool {
    const MOST: u32 = 1 << 20;
    if count > MOST {
        return FALSE;
    }
    let done = change(list, |list| {
        let empty = alloc::vec![0; (list.width * list.height) as usize];
        list.images.resize(count as usize, empty);
    });
    done.is_some() as Bool
}

/// Width and height of the images of a list, if it exists.
pub fn size_of_images(list: u64) -> Option<(i32, i32)> {
    with(list, |list| (list.width, list.height))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_GetIconSize(
    list: u64,
    width: *mut i32,
    height: *mut i32,
) -> Bool {
    let Some((w, h)) = size_of_images(list) else {
        return FALSE;
    };
    if width.is_null() || height.is_null() {
        return FALSE;
    }
    unsafe { (*width, *height) = (w, h) };
    TRUE
}

/// Changes the size, and thereby empties it.
#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetIconSize(list: u64, width: i32, height: i32) -> Bool {
    if width <= 0 || height <= 0 {
        return FALSE;
    }
    let done = change(list, |list| {
        (list.width, list.height) = (width, height);
        list.images.clear();
    });
    done.is_some() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Add(list: u64, image: u64, mask: u64) -> i32 {
    let Some((width, height, mut pixels, _)) = read_bitmap(image) else {
        return -1;
    };
    let mask = match mask {
        0 => None,
        mask => read_bitmap(mask),
    };
    let has_alpha = pixels.iter().any(|pixel| pixel >> 24 != 0);
    for (at, pixel) in pixels.iter_mut().enumerate() {
        let hidden = mask
            .as_ref()
            .and_then(|(.., mask, _)| mask.get(at))
            .is_some_and(|mask| mask & 0xFF_FFFF != 0);
        *pixel = match (hidden, has_alpha) {
            (_, true) => multiplied(*pixel),
            (true, false) => 0,
            (false, false) => *pixel | 0xFF00_0000,
        };
    }
    change(list, |list| {
        let first = list.count();
        let cut = list.cut(&(width, height, pixels));
        list.images.extend(cut);
        first
    })
    .unwrap_or(-1)
}

/// A Windows color, with blue in the high bits, as a bitmap stores it.
pub const fn swapped(color: u32) -> u32 {
    (color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_AddMasked(list: u64, image: u64, color: u32) -> i32 {
    let Some((width, height, mut pixels, _)) = read_bitmap(image) else {
        return -1;
    };
    let hidden = match color {
        DEFAULT_COLOR => pixels.first().map_or(0, |pixel| pixel & 0xFF_FFFF),
        color => swapped(color),
    };
    let has_mask = with(list, |list| list.flags & ilc::MASK != 0) == Some(true);
    for pixel in &mut pixels {
        *pixel = match pixel_is(*pixel, hidden) && has_mask {
            true => 0,
            false => *pixel | 0xFF00_0000,
        };
    }
    change(list, |list| {
        let first = list.count();
        let cut = list.cut(&(width, height, pixels));
        list.images.extend(cut);
        first
    })
    .unwrap_or(-1)
}

const fn pixel_is(pixel: u32, color: u32) -> bool {
    pixel & 0xFF_FFFF == color
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Replace(list: u64, at: i32, image: u64, mask: u64) -> Bool {
    let first = ImageList_Add(list, image, mask);
    if first < 0 {
        return FALSE;
    }
    change(list, |list| {
        let new = list.images[first as usize].clone();
        list.images.truncate(first as usize);
        (at >= 0 && list.put(at, new) >= 0) as Bool
    })
    .unwrap_or(FALSE)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_ReplaceIcon(list: u64, at: i32, icon: u64) -> i32 {
    change(list, |list| match list.pixels_of(icon) {
        Some(image) if at >= -1 => list.put(at, image),
        _ => -1,
    })
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_AddIcon(list: u64, icon: u64) -> i32 {
    ImageList_ReplaceIcon(list, -1, icon)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Remove(list: u64, at: i32) -> Bool {
    change(list, |list| match at {
        -1 => {
            list.images.clear();
            TRUE
        }
        at if (0..list.count()).contains(&at) => {
            list.images.remove(at as usize);
            TRUE
        }
        _ => FALSE,
    })
    .unwrap_or(FALSE)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Copy(
    target: u64,
    to: i32,
    source: u64,
    from: i32,
    flags: u32,
) -> Bool {
    const SWAP: u32 = 1;
    let image =
        |list: u64, at: i32| with(list, |list| list.images.get(at as usize).cloned()).flatten();
    let (Some(new), Some(old)) = (image(source, from), image(target, to)) else {
        return FALSE;
    };
    change(target, |list| list.put(to, new));
    if flags & SWAP != 0 {
        change(source, |list| list.put(from, old));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetBkColor(list: u64, color: u32) -> u32 {
    with(list, |list| core::mem::replace(&mut list.back, color)).unwrap_or(NO_COLOR)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_GetBkColor(list: u64) -> u32 {
    with(list, |list| list.back).unwrap_or(NO_COLOR)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetOverlayImage(list: u64, image: i32, overlay: i32) -> Bool {
    with(list, |list| match list.overlays.get_mut(overlay as usize) {
        Some(place) if overlay > 0 => {
            *place = image;
            TRUE
        }
        _ => FALSE,
    })
    .unwrap_or(FALSE)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_GetFlags(list: u64) -> u32 {
    with(list, |list| list.flags).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_SetFlags(list: u64, flags: u32) -> u32 {
    with(list, |list| core::mem::replace(&mut list.flags, flags)).unwrap_or(0)
}

/// `IMAGEINFO`.
#[repr(C)]
pub struct ImageInfo {
    image: u64,
    mask: u64,
    unused: [i32; 2],
    area: Rect,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_GetImageInfo(
    list: u64,
    at: i32,
    info: *mut ImageInfo,
) -> Bool {
    let found = with(list, |list| {
        (0..list.count()).contains(&at).then(|| {
            let (image, mask) = list.strips();
            ImageInfo {
                image,
                mask,
                unused: [0; 2],
                area: Rect::sized(0, at * list.height, list.width, list.height),
            }
        })
    });
    match found.flatten() {
        Some(found) => {
            unsafe { *info = found };
            TRUE
        }
        None => FALSE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_GetImageRect(list: u64, at: i32, area: *mut Rect) -> Bool {
    let mut info = core::mem::MaybeUninit::uninit();
    let found = unsafe { ImageList_GetImageInfo(list, at, info.as_mut_ptr()) };
    if found != 0 {
        unsafe { *area = info.assume_init().area };
    }
    found
}

/// Drawing styles.
pub mod ild {
    pub const TRANSPARENT: u32 = 1;
    pub const BLEND_QUARTER: u32 = 2;
    pub const BLEND_HALF: u32 = 4;
    pub const MASK: u32 = 0x10;
    pub const OVERLAY: u32 = 0xF00;
    pub const SCALE: u32 = 0x2000;
}

/// `IMAGELISTDRAWPARAMS`.
#[repr(C)]
#[derive(Default)]
pub struct Drawing {
    size: u32,
    list: u64,
    at: i32,
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_x: i32,
    source_y: i32,
    back: u32,
    fore: u32,
    style: u32,
    operation: u32,
    state: u32,
    alpha: u32,
    effect: u32,
}

/// Blends a pixel with a color, according to how many eighths of it are requested.
fn blended(pixel: u32, color: u32, eighths: u32) -> u32 {
    let alpha = pixel >> 24;
    let color = multiplied(alpha << 24 | swapped(color));
    let part = |shift: u32| {
        let (one, other) = (pixel >> shift & 0xFF, color >> shift & 0xFF);
        ((one * (8 - eighths) + other * eighths) / 8) << shift
    };
    alpha << 24 | part(16) | part(8) | part(0)
}

fn grayed(pixel: u32) -> u32 {
    let (r, g, b) = (pixel >> 16 & 0xFF, pixel >> 8 & 0xFF, pixel & 0xFF);
    let gray = (r * 77 + g * 151 + b * 28) / 256;
    pixel & 0xFF00_0000 | gray << 16 | gray << 8 | gray
}

/// Puts pixels with opacity in a context.
pub fn blit(context: u64, area: &Rect, pixels: &[u32], width: i32, height: i32, opacity: u32) {
    // SAFETY: the pixels measure what is stated, and what is created is deleted here.
    unsafe {
        let bitmap = CreateBitmap(width, height, 1, 32, pixels.as_ptr().cast());
        let source = CreateCompatibleDC(0);
        let old = SelectObject(source, bitmap);
        const PER_PIXEL: u32 = 0x0100_0000;
        GdiAlphaBlend(
            context,
            area.left,
            area.top,
            area.width(),
            area.height(),
            source,
            0,
            0,
            width,
            height,
            PER_PIXEL | opacity << 16,
        );
        SelectObject(source, old);
        DeleteDC(source);
        DeleteObject(bitmap);
    }
}

/// The pixels of a drawing made separately, to flip it. They have no transparency.
pub fn rendered(area: &Rect, font: u64, draw: impl FnOnce(u64)) -> Vec<u32> {
    const TRANSPARENT: i32 = 1;
    let (width, height) = (area.width().max(1), area.height().max(1));
    let mut pixels = alloc::vec![0u32; (width * height) as usize];
    let mut header = BitmapHeader {
        size: size_of::<BitmapHeader>() as u32,
        width,
        // From top to bottom.
        height: -height,
        planes: 1,
        depth: 32,
        ..BitmapHeader::default()
    };
    // SAFETY: all the rows fit, and what is created is deleted here.
    unsafe {
        let bitmap = CreateBitmap(width, height, 1, 32, core::ptr::null());
        let context = CreateCompatibleDC(0);
        let old = SelectObject(context, bitmap);
        let saved = SaveDC(context);
        SelectObject(context, crate::draw::font_or_default(font));
        SetBkMode(context, TRANSPARENT);
        draw(context);
        RestoreDC(context, saved);
        SelectObject(context, old);
        let target = pixels.as_mut_ptr().cast();
        GetDIBits(context, bitmap, 0, height as u32, target, &mut header, 0);
        DeleteDC(context);
        DeleteObject(bitmap);
    }
    pixels.iter_mut().for_each(|pixel| *pixel |= 0xFF00_0000);
    pixels
}

fn draw(asked: &Drawing) -> Bool {
    const SATURATE: u32 = 4;
    const ALPHA: u32 = 8;
    let found = with(asked.list, |list| {
        let image = list.images.get(usize::try_from(asked.at).ok()?)?.clone();
        let overlay = list.overlays[(asked.style & ild::OVERLAY) as usize >> 8];
        let overlay = match asked.style & ild::OVERLAY {
            0 => None,
            // If none has been chosen, the image is drawn alone.
            _ => usize::try_from(overlay)
                .ok()
                .and_then(|at| list.images.get(at))
                .cloned(),
        };
        Some((image, overlay, list.width, list.height, list.back))
    });
    let Some((mut image, overlay, width, height, own_back)) = found.flatten() else {
        return FALSE;
    };
    // Only what is inside the image.
    let is_scaled = asked.style & ild::SCALE != 0;
    let (left, top) = (asked.source_x.max(0), asked.source_y.max(0));
    let shown = |wanted: i32, room: i32| match wanted == 0 || is_scaled {
        true => room,
        false => wanted.min(room),
    };
    let source = (
        shown(asked.width, width.saturating_sub(left)),
        shown(asked.height, height.saturating_sub(top)),
    );
    if source.0 <= 0 || source.1 <= 0 {
        return FALSE;
    }
    let target = match asked.style & ild::SCALE {
        0 => source,
        _ => (
            if asked.width == 0 { width } else { asked.width },
            if asked.height == 0 {
                height
            } else {
                asked.height
            },
        ),
    };
    let area = Rect::sized(asked.x, asked.y, target.0, target.1);
    if asked.style & ild::MASK != 0 {
        // Black where there is image and white where there is not.
        image.iter_mut().for_each(|pixel| {
            *pixel = if *pixel >> 24 == 0 {
                0xFFFF_FFFF
            } else {
                0xFF00_0000
            }
        });
    } else {
        let back = match asked.back {
            DEFAULT_COLOR => own_back,
            back => back,
        };
        if back != NO_COLOR && asked.style & ild::TRANSPARENT == 0 {
            crate::draw::fill(asked.context, &area, back);
        }
        if let Some(overlay) = overlay {
            for (under, over) in image.iter_mut().zip(overlay) {
                let left = 255 - (over >> 24);
                let part = |shift: u32| {
                    ((over >> shift & 0xFF) + (*under >> shift & 0xFF) * left / 255) << shift
                };
                *under = part(24) | part(16) | part(8) | part(0);
            }
        }
        let eighths = match asked.style & (ild::BLEND_QUARTER | ild::BLEND_HALF) {
            0 => 0,
            ild::BLEND_QUARTER => 2,
            _ => 4,
        };
        if eighths > 0 && asked.fore != NO_COLOR {
            let color = match asked.fore {
                DEFAULT_COLOR => theme::accent(),
                color => color,
            };
            for pixel in &mut image {
                *pixel = blended(*pixel, color, eighths);
            }
        }
        if asked.state & SATURATE != 0 {
            image.iter_mut().for_each(|pixel| *pixel = grayed(*pixel));
        }
    }
    let mut part = Vec::with_capacity((source.0 * source.1).max(0) as usize);
    for y in 0..source.1 {
        for x in 0..source.0 {
            part.push(image[((y + top) * width + x + left) as usize]);
        }
    }
    let opacity = if asked.state & ALPHA != 0 {
        asked.alpha & 0xFF
    } else {
        255
    };
    blit(asked.context, &area, &part, source.0, source.1, opacity);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Draw(
    list: u64,
    at: i32,
    context: u64,
    x: i32,
    y: i32,
    style: u32,
) -> Bool {
    draw(&Drawing {
        list,
        at,
        context,
        x,
        y,
        back: DEFAULT_COLOR,
        fore: DEFAULT_COLOR,
        style,
        ..Drawing::default()
    })
}

/// An image that cannot be used: in gray and almost transparent.
pub fn draw_disabled(list: u64, at: i32, context: u64, x: i32, y: i32) {
    draw(&Drawing {
        list,
        at,
        context,
        x,
        y,
        back: NO_COLOR,
        fore: NO_COLOR,
        style: ild::TRANSPARENT,
        state: 4 | 8,
        alpha: 100,
        ..Drawing::default()
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn ImageList_DrawEx(
    list: u64,
    at: i32,
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    back: u32,
    fore: u32,
    style: u32,
) -> Bool {
    draw(&Drawing {
        list,
        at,
        context,
        x,
        y,
        width,
        height,
        back,
        fore,
        style,
        ..Drawing::default()
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_DrawIndirect(asked: *const Drawing) -> Bool {
    if asked.is_null() {
        return FALSE;
    }
    unsafe { draw_from((*asked).list, asked) }
}

pub unsafe fn draw_from(list: u64, asked: *const Drawing) -> Bool {
    // Older programs give the structure without its last three fields.
    const OLD_SIZE: usize = core::mem::offset_of!(Drawing, state);
    let mut own = Drawing::default();
    // SAFETY: it starts with its size, and only what it says it measures is copied.
    unsafe {
        if ((*asked).size as usize) < OLD_SIZE {
            return FALSE;
        }
        let size = ((*asked).size as usize).min(size_of::<Drawing>());
        (&raw mut own)
            .cast::<u8>()
            .copy_from_nonoverlapping(asked.cast(), size);
    }
    own.list = list;
    draw(&own)
}

/// An image as an icon, which is deleted by whoever requests it.
#[unsafe(no_mangle)]
pub extern "system" fn ImageList_GetIcon(list: u64, at: i32, _: u32) -> u64 {
    let image = with(list, |list| {
        let image = list.images.get(usize::try_from(at).ok()?)?.clone();
        Some((image, list.width, list.height))
    });
    match image.flatten() {
        Some((image, width, height)) => icon_from(&image, width, height),
        None => 0,
    }
}

fn icon_from(image: &[u32], width: i32, height: i32) -> u64 {
    // `CreateIconIndirect` expects the colors unmultiplied.
    let plain = |pixel: &u32| match pixel >> 24 {
        0 => 0,
        alpha => {
            let part = |shift: u32| ((pixel >> shift & 0xFF) * 255 / alpha).min(255) << shift;
            alpha << 24 | part(16) | part(8) | part(0)
        }
    };
    let pixels: Vec<u32> = image.iter().map(plain).collect();
    let stride = (width as usize).div_ceil(16) * 2;
    let mut mask = alloc::vec![0u8; stride * height as usize];
    for (at, pixel) in pixels.iter().enumerate() {
        if pixel >> 24 == 0 {
            let (x, y) = (at % width as usize, at / width as usize);
            mask[y * stride + x / 8] |= 0x80 >> (x % 8);
        }
    }
    // SAFETY: the data measure what is stated, and the bitmaps are deleted here.
    unsafe {
        let info = IconInfo {
            is_icon: TRUE,
            hot_x: 0,
            hot_y: 0,
            mask: CreateBitmap(width, height, 1, 1, mask.as_ptr()),
            color: CreateBitmap(width, height, 1, 32, pixels.as_ptr().cast()),
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(info.mask);
        DeleteObject(info.color);
        icon
    }
}

/// Joins two images in a new list, the second one shifted.
#[unsafe(no_mangle)]
pub extern "system" fn ImageList_Merge(
    first: u64,
    first_at: i32,
    second: u64,
    second_at: i32,
    dx: i32,
    dy: i32,
) -> u64 {
    let image = |list: u64, at: i32| {
        with(list, |list| {
            let image = list.images.get(usize::try_from(at).ok()?)?.clone();
            Some((image, list.width, list.height))
        })
        .flatten()
    };
    let (Some(one), Some(two)) = (image(first, first_at), image(second, second_at)) else {
        return 0;
    };
    let (left, top) = (dx.min(0), dy.min(0));
    let width = one.1.max(dx + two.1) - left;
    let height = one.2.max(dy + two.2) - top;
    let mut pixels = alloc::vec![0u32; (width * height) as usize];
    for ((image, w, _), x, y) in [(&one, -left, -top), (&two, dx - left, dy - top)] {
        for (at, &pixel) in image.iter().enumerate() {
            let at = at as i32;
            if pixel >> 24 != 0 {
                pixels[((y + at / w) * width + x + at % w) as usize] = pixel;
            }
        }
    }
    let list = ImageList_Create(width, height, 0x21, 1, 1);
    change(list, |list| list.images.push(pixels));
    list
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_LoadImageW(
    module: u64,
    name: u64,
    width: i32,
    _grow: i32,
    mask: u32,
    kind: u32,
    flags: u32,
) -> u64 {
    const BITMAP: u32 = 0;
    const AS_SECTION: u32 = 0x2000;
    unsafe {
        let image = LoadImageW(module, name, kind, 0, 0, flags | AS_SECTION);
        if image == 0 {
            return 0;
        }
        if kind != BITMAP {
            let list = ImageList_Create(width.max(1), width.max(1), 0x21, 1, 1);
            ImageList_AddIcon(list, image);
            const IS_SHARED: u32 = 0x8000;
            if flags & IS_SHARED == 0 {
                DestroyIcon(image);
            }
            return list;
        }
        let height = read_bitmap(image).map_or(0, |bitmap| bitmap.1);
        let width = if width == 0 { height } else { width };
        let list = ImageList_Create(width, height, 0x21, 1, 1);
        match mask {
            NO_COLOR => ImageList_Add(list, image, 0),
            mask => ImageList_AddMasked(list, image, mask),
        };
        DeleteObject(image);
        list
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_LoadImageA(
    module: u64,
    name: u64,
    width: i32,
    grow: i32,
    mask: u32,
    kind: u32,
    flags: u32,
) -> u64 {
    unsafe {
        if name >> 16 == 0 {
            return ImageList_LoadImageW(module, name, width, grow, mask, kind, flags);
        }
        let mut name = read_text(name, true);
        name.push(0);
        ImageList_LoadImageW(module, name.as_ptr() as u64, width, grow, mask, kind, flags)
    }
}

/// Adds an image with its pixels already multiplied by the opacity.
pub fn append(list: u64, image: Vec<u32>) {
    change(list, |list| list.images.push(image));
}

/// The pixels of an image, to drag it.
pub fn pixels(list: u64, at: i32) -> Option<(Vec<u32>, i32, i32)> {
    with(list, |list| {
        let image = list.images.get(usize::try_from(at).ok()?)?.clone();
        Some((image, list.width, list.height))
    })
    .flatten()
}

// Icons at a size.

unsafe fn load_icon(module: u64, name: u64, width: i32, height: i32, icon: *mut u64) -> i32 {
    const ICON: u32 = 1;
    const SHARED: u32 = 0x8000;
    const NOT_FOUND: i32 = 0x8007_0716_u32 as i32;
    unsafe {
        *icon = match module {
            // Those of the system are only given by this function.
            0 => LoadIconW(0, name),
            _ => LoadImageW(module, name, ICON, width, height, 0),
        };
        if *icon == 0 && module != 0 {
            *icon = LoadImageW(module, name, ICON, width, height, SHARED);
        }
        if *icon == 0 { NOT_FOUND } else { 0 }
    }
}

pub unsafe extern "system" fn LoadIconMetric(
    module: u64,
    name: u64,
    metric: i32,
    icon: *mut u64,
) -> i32 {
    let side = if metric == 0 { 16 } else { 32 };
    unsafe { load_icon(module, name, side, side, icon) }
}

pub unsafe extern "system" fn LoadIconWithScaleDown(
    module: u64,
    name: u64,
    width: i32,
    height: i32,
    icon: *mut u64,
) -> i32 {
    unsafe { load_icon(module, name, width, height, icon) }
}

comun::numbered! {
    LoadIconMetric: LoadIconMetric = 380;
    LoadIconWithScaleDown: LoadIconWithScaleDown = 381;
}
