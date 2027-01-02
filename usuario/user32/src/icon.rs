//! Icons, pointers and images from the resources.

use crate::native::*;
use crate::text::{is_number, units, wide};
use crate::window::with;
use crate::{Bool, FALSE, TRUE, png, pointers};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::pointer;
use comun::user::Lock;
use core::sync::atomic::Ordering::Relaxed;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindResourceW(module: u64, name: u64, kind: u64) -> u64;
    fn LoadResource(module: u64, resource: u64) -> u64;
    fn SizeofResource(module: u64, resource: u64) -> u32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    compression: u32,
    image_size: u32,
    resolution: [i32; 2],
    used: u32,
    important: u32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        context: u64,
        info: *const Header,
        usage: u32,
        bits: *mut *mut u32,
        section: u64,
        offset: u32,
    ) -> u64;
    fn CreateDIBitmap(
        context: u64,
        header: *const Header,
        flags: u32,
        bits: *const u8,
        info: *const Header,
        usage: u32,
    ) -> u64;
    fn GetDIBits(
        context: u64,
        bitmap: u64,
        start: u32,
        count: u32,
        bits: *mut u32,
        info: *mut Header,
        usage: u32,
    ) -> i32;
    fn CreateBitmap(width: i32, height: i32, planes: u32, depth: u32, bits: *const u8) -> u64;
    fn GetObjectW(object: u64, size: i32, target: *mut u8) -> i32;
    fn GdiAlphaBlend(
        context: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        function: u32,
    ) -> Bool;
}

/// Data of a resource of a module.
pub unsafe fn resource(module: u64, kind: u64, name: u64) -> Option<&'static [u8]> {
    unsafe {
        let found = FindResourceW(module, name, kind);
        if found == 0 {
            return None;
        }
        let data = LoadResource(module, found) as *const u8;
        let size = SizeofResource(module, found) as usize;
        Some(core::slice::from_raw_parts(data, size))
    }
}

struct Icon {
    width: i32,
    height: i32,
    /// With the color already multiplied by the opacity.
    pixels: Vec<u32>,
    hot: (i32, i32),
    is_icon: bool,
    /// If it is animated, and then `pixels` is the first image.
    moving: Option<Moving>,
    /// If a program made it from two bitmaps, what they had, to give it back.
    given: Option<Given>,
}

#[derive(Clone)]
struct Given {
    colors: Vec<u32>,
    /// What cannot be seen of the icon.
    mask: Vec<bool>,
}

#[derive(Clone)]
struct Moving {
    /// All the images, one after another.
    pixels: Vec<u32>,
    /// Which image goes in each step, and how many milliseconds it lasts.
    steps: Vec<[u32; 2]>,
}

static ICONS: Lock<Vec<Option<Arc<Icon>>>> = Lock::new(Vec::new());
const FIRST_ICON: u64 = 0x2_0000;

fn add(icon: Icon) -> u64 {
    let mut icons = ICONS.lock();
    let at = icons.iter().position(Option::is_none).unwrap_or_else(|| {
        icons.push(None);
        icons.len() - 1
    });
    icons[at] = Some(Arc::new(icon));
    FIRST_ICON + at as u64 * 4
}

fn find(handle: u64) -> Option<Arc<Icon>> {
    let at = handle.checked_sub(FIRST_ICON)? / 4;
    ICONS.lock().get(at as usize)?.clone()
}

const FIRST_CURSOR: u64 = 0x1_0000;

/// Handle of one of the system pointers.
pub const fn cursor(shape: u32) -> u64 {
    FIRST_CURSOR + shape as u64
}

/// Shape with which the kernel draws it.
pub fn shape(cursor: u64) -> u32 {
    match cursor.wrapping_sub(FIRST_CURSOR) as u32 {
        _ if cursor == 0 => cursor::NONE,
        shape @ 1..=cursor::LAST if cursor < FIRST_ICON => shape,
        _ => cursor::ARROW,
    }
}

/// One of the system pointers as an image, to draw it in a window of about that size. It is always the
/// shape of the system, even if there is a picture in its place: that one only the kernel has.
fn system_pointer(handle: u64, size: i32) -> Option<Arc<Icon>> {
    const USUAL: i32 = 32;
    const OPAQUE: u32 = 0xFF00_0000;
    let kind = u32::try_from(handle.checked_sub(FIRST_CURSOR)?).ok()?;
    let (hot, rows) = pointer::shape(kind)?;
    let size = if size > 0 { size.min(256) } else { USUAL };
    let times = (size / pointer::SIDE).max(1);
    let side = pointer::SIDE * times;
    let look = pointers::look();
    let points = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
    let pixels = points.map(|at| match pointer::enlarged(rows, at, times) {
        b'#' => OPAQUE | look.line,
        b'.' => OPAQUE | look.fill,
        _ => 0,
    });
    Some(Arc::new(Icon {
        width: side,
        height: side,
        pixels: pixels.collect(),
        hot: (hot.0 * times, hot.1 * times),
        is_icon: false,
        moving: None,
        given: None,
    }))
}

/// Sets a drawing of a program as the pointer. Answers whether it was one.
pub fn show_as_pointer(handle: u64) -> bool {
    ask_with_image(handle, operation::CURSOR_IMAGE, 0)
}

/// And in the place of one of those of the system.
pub fn show_as_system_pointer(handle: u64, shape: u32) -> bool {
    ask_with_image(handle, operation::SYSTEM_CURSOR, shape)
}

fn ask_with_image(handle: u64, what: u32, shape: u32) -> bool {
    let Some(icon) = find(handle) else {
        return false;
    };
    let pair = |(low, high): (i32, i32)| (high as u32 as u64) << 32 | low as u32 as u64;
    let (size, hot) = (pair((icon.width, icon.height)), pair(icon.hot));
    let frames: [u64; 3];
    let values = match &icon.moving {
        None => [icon.pixels.as_ptr() as u64, size, hot, 0],
        Some(moving) => {
            let count = moving.pixels.len() / icon.pixels.len();
            let steps = &moving.steps;
            frames = [count as u64, steps.as_ptr() as u64, steps.len() as u64];
            let frames = &raw const frames as u64;
            [moving.pixels.as_ptr() as u64, size, hot, frames]
        }
    };
    request(what, shape.into(), values).is_ok()
}

/// Interprets an icon stored as a BMP without a file header: the colors and, after them, a one-bit
/// mask with the transparent parts.
fn decode(data: &[u8], hot: (i32, i32), is_icon: bool) -> Option<Icon> {
    // The large ones are usually PNG.
    if data.starts_with(&png::SIGNATURE) {
        /// The longest side allowed.
        const LARGEST: usize = 1024;
        let (width, height, pixels) = png::decode(data, LARGEST)?;
        return Some(Icon {
            width: width as i32,
            height: height as i32,
            pixels: pixels.into_iter().map(multiplied).collect(),
            hot,
            is_icon,
            moving: None,
            given: None,
        });
    }
    let word =
        |at: usize| -> Option<u32> { Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?)) };
    let size = word(0)? as usize;
    let (width, height) = (word(4)? as usize, word(8)? as usize / 2);
    let depth = (word(12)? >> 16) as usize;
    if size < 40 || !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let colors = match (depth, word(32)? as usize) {
        (1 | 4 | 8, 0) => 1 << depth,
        (1 | 4 | 8, used) => used.min(1 << depth),
        (24 | 32, _) => 0,
        _ => return None,
    };
    let stride = |depth: usize| (width * depth).div_ceil(32) * 4;
    let color_bits = size + colors * 4;
    let mask_bits = color_bits + stride(depth) * height;
    let color = |x: usize, y: usize| -> Option<u32> {
        let row = color_bits + (height - 1 - y) * stride(depth);
        Some(match depth {
            32 => word(row + x * 4)?,
            24 => {
                let bytes = data.get(row + x * 3..row + x * 3 + 3)?;
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
            }
            _ => {
                let byte = *data.get(row + x * depth / 8)? as usize;
                let shift = 8 - depth - x * depth % 8;
                word(size + (byte >> shift & ((1 << depth) - 1)) * 4)? & 0xFF_FFFF
            }
        })
    };
    let masked = |x: usize, y: usize| {
        let row = mask_bits + (height - 1 - y) * stride(1);
        data.get(row + x / 8)
            .is_some_and(|byte| byte >> (7 - x % 8) & 1 != 0)
    };
    let points = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let has_alpha = depth == 32 && points().any(|(x, y)| color(x, y).is_some_and(|c| c >> 24 != 0));
    let mut pixels = Vec::with_capacity(width * height);
    for (x, y) in points() {
        let color = color(x, y)?;
        pixels.push(match has_alpha {
            true => multiplied(color),
            false if masked(x, y) => 0,
            false => color | 0xFF00_0000,
        });
    }
    Some(Icon {
        width: width as i32,
        height: height as i32,
        pixels,
        hot,
        is_icon,
        moving: None,
        given: None,
    })
}

/// The color, multiplied by its own opacity.
fn multiplied(color: u32) -> u32 {
    let alpha = color >> 24;
    let part = |shift: u32| ((color >> shift & 0xFF) * alpha / 255) << shift;
    alpha << 24 | part(16) | part(8) | part(0)
}

/// The other way around.
fn divided(color: u32) -> u32 {
    let alpha = color >> 24;
    if alpha == 0 {
        return 0;
    }
    let part = |shift: u32| (((color >> shift & 0xFF) * 255 + alpha / 2) / alpha).min(255) << shift;
    alpha << 24 | part(16) | part(8) | part(0)
}

/// Of the images in a group, the one that best serves a size.
unsafe fn load_group(module: u64, name: u64, size: i32, is_icon: bool) -> u64 {
    const CURSOR: u64 = 1;
    const ICON: u64 = 3;
    const TO_GROUP: u64 = 11;
    let kind = if is_icon { ICON } else { CURSOR };
    /// Animated ones do not go in groups.
    const ANIMATED_CURSOR: u64 = 21;
    const ANIMATED_ICON: u64 = 22;
    let Some(group) = (unsafe { resource(module, kind + TO_GROUP, name) }) else {
        let kind = if is_icon {
            ANIMATED_ICON
        } else {
            ANIMATED_CURSOR
        };
        let data = unsafe { resource(module, kind, name) };
        return data.map_or(0, |data| from_file(data, size, is_icon));
    };
    from_group(group, size, is_icon, |number| unsafe {
        resource(module, kind, number as u64).map(<[u8]>::to_vec)
    })
}

/// The same, with the group already read and a function that reads each image.
pub fn from_group(
    group: &[u8],
    size: i32,
    is_icon: bool,
    load: impl Fn(u16) -> Option<Vec<u8>>,
) -> u64 {
    let mut choices: Vec<(i32, u16, u16)> = Vec::new();
    for entry in group.get(6..).unwrap_or(&[]).as_chunks::<14>().0 {
        let half = |at: usize| u16::from_le_bytes([entry[at], entry[at + 1]]);
        let width = match is_icon {
            true if entry[0] == 0 => 256,
            true => entry[0] as i32,
            false => half(0) as i32,
        };
        choices.push((width, half(6), half(12)));
    }
    // First those that need no enlarging, from the closest to the least close.
    choices.sort_by_key(|&(width, depth, _)| {
        (
            (width < size) as i32,
            (width - size).abs(),
            u16::MAX - depth,
        )
    });
    for (_, _, number) in choices {
        let Some(data) = load(number) else {
            continue;
        };
        let mut data = &data[..];
        let mut hot = (0, 0);
        if !is_icon && let Some((spot, rest)) = data.split_first_chunk::<4>() {
            hot = (
                u16::from_le_bytes([spot[0], spot[1]]) as i32,
                u16::from_le_bytes([spot[2], spot[3]]) as i32,
            );
            data = rest;
        }
        if let Some(icon) = decode(data, hot, is_icon) {
            return add(icon);
        }
    }
    0
}

/// Icon of the programs that bring none: a window.
fn default_icon() -> u64 {
    static DEFAULT: Lock<u64> = Lock::new(0);
    let mut default = DEFAULT.lock();
    if *default == 0 {
        const SIZE: i32 = 32;
        let mut pixels = Vec::new();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let edge = |x: i32| !(4..=27).contains(&x);
                pixels.push(match (x, y) {
                    _ if !(3..29).contains(&x) || !(5..27).contains(&y) => 0,
                    (_, 5..=10) => 0xFF00_78D7,
                    _ if edge(x) || y > 25 => 0xFF69_6969,
                    _ => 0xFFFF_FFFF,
                });
            }
        }
        *default = add(Icon {
            width: SIZE,
            height: SIZE,
            pixels,
            hot: (0, 0),
            is_icon: true,
            moving: None,
            given: None,
        });
    }
    *default
}

/// The system icons: error, question, warning, information and the shield. The rest are that of any
/// program.
fn system_icon(name: u64) -> u64 {
    const FIRST: u64 = 32513;
    const COUNT: usize = 6;
    static DRAWN: Lock<[u64; COUNT]> = Lock::new([0; COUNT]);
    let Some(at) = name.checked_sub(FIRST).filter(|&at| at < COUNT as u64) else {
        return default_icon();
    };
    let kind = match at {
        0 => Sign::Wrong,
        1 => Sign::Question,
        2 => Sign::Warning,
        3 => Sign::Note,
        5 => Sign::Shield,
        _ => return default_icon(),
    };
    let mut drawn = DRAWN.lock();
    let place = &mut drawn[at as usize];
    if *place == 0 {
        *place = add(draw_sign(kind));
    }
    *place
}

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Wrong,
    Question,
    Warning,
    Note,
    Shield,
}

/// Draws one at 32×32, with smoothed edges.
fn draw_sign(sign: Sign) -> Icon {
    const SIZE: i32 = 32;
    /// Points examined along each side of a pixel.
    const PARTS: i32 = 4;
    let mut pixels = Vec::with_capacity((SIZE * SIZE) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            // How many fall on each color.
            let mut sum = [0u32; 4];
            for part in 0..PARTS * PARTS {
                // In eighths of a pixel, and in the middle of its part.
                let px = 8 * x + 2 * (part % PARTS) + 1;
                let py = 8 * y + 2 * (part / PARTS) + 1;
                let color = sign_color(sign, px, py);
                for (at, total) in sum.iter_mut().enumerate() {
                    *total += color >> (8 * at) & 0xFF;
                }
            }
            let count = (PARTS * PARTS) as u32;
            let color = sum.iter().enumerate();
            pixels.push(color.fold(0, |all, (at, total)| all | (total / count) << (8 * at)));
        }
    }
    Icon {
        width: SIZE,
        height: SIZE,
        pixels,
        hot: (0, 0),
        is_icon: true,
        moving: None,
        given: None,
    }
}

/// Color of a point, given in eighths of a pixel. Outside the drawing, nothing.
fn sign_color(sign: Sign, x: i32, y: i32) -> u32 {
    const RED: u32 = 0xFFE8_1123;
    const BLUE: u32 = 0xFF00_78D7;
    const YELLOW: u32 = 0xFFFF_B900;
    const WHITE: u32 = 0xFFFF_FFFF;
    const BLACK: u32 = 0xFF00_0000;
    const MIDDLE: i32 = 128;
    let (dx, dy) = (x - MIDDLE, y - MIDDLE);
    let is_in_circle = dx * dx + dy * dy <= 120 * 120;
    let dot = |cy: i32, radius: i32| dx * dx + (y - cy) * (y - cy) <= radius * radius;
    let bar = |top: i32, bottom: i32| dx.abs() <= 10 && (top..=bottom).contains(&y);
    match sign {
        Sign::Warning => {
            // The triangle widens one pixel for every two it goes down.
            if !(12..=236).contains(&y) || dx.abs() > (y - 12) * 118 / 224 {
                return 0;
            }
            match bar(92, 172) || dot(200, 13) {
                true => BLACK,
                false => YELLOW,
            }
        }
        Sign::Shield => {
            // Straight sides down to the middle, and pointed at the bottom.
            let half = match y {
                16..=120 => 92,
                121..=240 => {
                    let down = y - 120;
                    92 - 92 * down * down / (120 * 120)
                }
                _ => return 0,
            };
            if dx.abs() > half {
                return 0;
            }
            match (dx < 0) == (y < 116) {
                true => BLUE,
                false => YELLOW,
            }
        }
        _ if !is_in_circle => 0,
        Sign::Wrong => {
            let is_near = |across: i32| across.abs() <= 14;
            let is_inside = dx.abs().max(dy.abs()) <= 48;
            match is_inside && (is_near(dx - dy) || is_near(dx + dy)) {
                true => WHITE,
                false => RED,
            }
        }
        Sign::Question => {
            // A hook open at the bottom left, the stem and the dot.
            let from = y - 92;
            let far = dx * dx + from * from;
            let is_hook = (26 * 26..=46 * 46).contains(&far) && (from <= 0 || dx > 0 && from <= dx);
            let is_tail = dx.abs() <= 10 && (118..=152).contains(&y)
                || (0..=32).contains(&dx) && from > dx && (from + dx - 46).abs() <= 16;
            match is_hook || is_tail || dot(186, 13) {
                true => WHITE,
                false => BLUE,
            }
        }
        Sign::Note => match bar(108, 188) || dot(74, 13) {
            true => WHITE,
            false => BLUE,
        },
    }
}

/// Icon of a window, whether its own or that of its class.
pub fn of_window(window: u64, big: bool) -> u64 {
    with(window, |window| {
        let class = &window.class;
        let (small_icon, big_icon) = (class.small_icon.load(Relaxed), class.icon.load(Relaxed));
        let choices = match big {
            true => [window.icons[1], big_icon, window.icons[0], small_icon],
            false => [window.icons[0], window.icons[1], small_icon, big_icon],
        };
        choices.into_iter().find(|&icon| icon != 0)
    })
    .flatten()
    .unwrap_or_else(default_icon)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorW(module: u64, name: u64) -> u64 {
    if module != 0 {
        return unsafe { load_group(module, name, 32, false) };
    }
    let shape = match name {
        32512 => cursor::ARROW,
        32513 => cursor::TEXT,
        32514 | 32650 => cursor::WAIT,
        32515 => cursor::CROSS,
        32642 => cursor::SIZE_NWSE,
        32643 => cursor::SIZE_NESW,
        32644 => cursor::SIZE_WE,
        32645 => cursor::SIZE_NS,
        32646 => cursor::SIZE_ALL,
        32648 => cursor::NO,
        32649 => cursor::HAND,
        32516 | 32631 | 32651 => cursor::ARROW,
        _ => {
            set_error(1814); // ERROR_RESOURCE_NAME_NOT_FOUND
            return 0;
        }
    };
    cursor(shape)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadCursorA(module: u64, name: u64) -> u64 {
    if is_number(name) {
        return unsafe { LoadCursorW(module, name) };
    }
    let name = unsafe { wide(name as *const u8) };
    unsafe { LoadCursorW(module, name.as_ptr() as u64) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconW(module: u64, name: u64) -> u64 {
    match module {
        0 => system_icon(name),
        _ => unsafe { load_group(module, name, 32, true) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconA(module: u64, name: u64) -> u64 {
    if is_number(name) {
        return unsafe { LoadIconW(module, name) };
    }
    let name = unsafe { wide(name as *const u8) };
    unsafe { LoadIconW(module, name.as_ptr() as u64) }
}

/// The BMP without a file header (`CF_DIB`) of a bitmap, with 32 bits per pixel.
pub fn packed(bitmap: u64) -> Option<Vec<u8>> {
    // SAFETY: the function checks that it is a bitmap.
    let (width, height, pixels) = unsafe { read_bitmap(bitmap) }?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let header: [u32; 10] = [
        size_of::<Header>() as u32,
        width as u32,
        height as u32,
        1 | 32 << 16,
        0,
        pixels.len() as u32 * 4,
        0,
        0,
        0,
        0,
    ];
    // The usual order is from bottom to top.
    let rows = pixels.chunks_exact(width as usize).rev().flatten();
    let all = header.iter().chain(rows);
    Some(all.flat_map(|unit| unit.to_le_bytes()).collect())
}

/// The other way around.
pub fn unpacked(data: &[u8]) -> u64 {
    // SAFETY: the function checks that everything that the header says is there.
    unsafe { bitmap_from(data, None, false) }
}

/// Creates the bitmap described by a BMP without a file header.
unsafe fn bitmap_from(data: &[u8], bits: Option<usize>, section: bool) -> u64 {
    if data.len() < size_of::<Header>() {
        return 0;
    }
    let info = data.as_ptr().cast::<Header>();
    let header = unsafe { info.read_unaligned() };
    let colors = match (header.depth, header.used) {
        (1..=8, 0) => 1 << header.depth,
        (_, used) => used as usize,
    };
    let masks = if header.compression == 3 && header.size == 40 {
        12
    } else {
        0
    };
    let start = bits.unwrap_or(header.size as usize + masks + colors * 4);
    let Some(source) = data.get(start..) else {
        return 0;
    };
    let stride = (header.width as usize * header.depth as usize).div_ceil(32) * 4;
    let size = stride * header.height.unsigned_abs() as usize;
    if source.len() < size {
        return 0;
    }
    unsafe {
        if section {
            let mut target = core::ptr::null_mut();
            let bitmap = CreateDIBSection(0, info, 0, &mut target, 0, 0);
            if bitmap != 0 {
                core::ptr::copy_nonoverlapping(source.as_ptr(), target.cast(), size);
            }
            return bitmap;
        }
        const INITIALIZE: u32 = 4;
        let screen = crate::paint::GetDC(0);
        let bitmap = CreateDIBitmap(screen, info, INITIALIZE, source.as_ptr(), info, 0);
        crate::paint::ReleaseDC(0, screen);
        bitmap
    }
}

pub unsafe fn read_file(name: &[u16]) -> Option<Vec<u8>> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: u64,
            creation: u32,
            flags: u32,
            template: u64,
        ) -> u64;
        fn GetFileSize(file: u64, high: *mut u32) -> u32;
        fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> Bool;
        fn CloseHandle(handle: u64) -> Bool;
    }
    const READ: u32 = 0x8000_0000;
    const OPEN_EXISTING: u32 = 3;
    const MAXIMUM: u32 = 64 << 20;
    let name: Vec<u16> = name.iter().copied().chain([0]).collect();
    unsafe {
        let file = CreateFileW(name.as_ptr(), READ, 1, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let size = GetFileSize(file, core::ptr::null_mut());
        let mut data = alloc::vec![0; size.min(MAXIMUM) as usize];
        let mut read = 0;
        ReadFile(file, data.as_mut_ptr(), data.len() as u32, &mut read, 0);
        CloseHandle(file);
        data.truncate(read as usize);
        Some(data)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadImageW(
    module: u64,
    name: u64,
    kind: u32,
    width: i32,
    height: i32,
    flags: u32,
) -> u64 {
    const BITMAP: u32 = 0;
    const ICON: u32 = 1;
    const FROM_FILE: u32 = 0x10;
    const DEFAULT_SIZE: u32 = 0x40;
    const SECTION: u32 = 0x2000;
    let size = match width.max(height) {
        0 if flags & DEFAULT_SIZE != 0 => 32,
        0 => 256,
        size => size,
    };
    if flags & FROM_FILE != 0 {
        let name = unsafe { units(name as *const u16) };
        let Some(data) = (unsafe { read_file(name) }) else {
            return 0;
        };
        if kind == BITMAP {
            // After the file header, of 14 bytes, comes the same.
            let start = data
                .get(10..14)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
            return match (start, data.get(14..)) {
                (Some(start), Some(rest)) => {
                    let start = (start as usize).saturating_sub(14);
                    unsafe { bitmap_from(rest, Some(start), flags & SECTION != 0) }
                }
                _ => 0,
            };
        }
        return from_file(&data, size, kind == ICON);
    }
    match kind {
        BITMAP => {
            let data = unsafe { resource(module, 2, name) };
            data.map_or(0, |data| unsafe {
                bitmap_from(data, None, flags & SECTION != 0)
            })
        }
        ICON if module == 0 => system_icon(name),
        ICON => unsafe { load_group(module, name, size, true) },
        _ if module == 0 => unsafe { LoadCursorW(0, name) },
        _ => unsafe { load_group(module, name, size, false) },
    }
}

/// An animated pointer (`.ani`): a RIFF file, that is, chunks with their name and size, with a
/// whole `.cur` for each image, the order in which they go and how long each one lasts.
fn animated(data: &[u8], size: i32, is_icon: bool) -> Option<Icon> {
    /// Times are in sixtieths of a second.
    const PER_SECOND: u32 = 60;
    const MOST: usize = 1024;
    let mut rest = data
        .strip_prefix(b"RIFF")?
        .get(4..)?
        .strip_prefix(b"ACON")?;
    let numbers = |data: &[u8]| -> Vec<u32> {
        let words = data.as_chunks::<4>().0.iter().take(MOST);
        words.map(|&word| u32::from_le_bytes(word)).collect()
    };
    let (mut header, mut rates, mut order) = (Vec::new(), Vec::new(), Vec::new());
    let mut frames: Vec<Icon> = Vec::new();
    while let Some((kind, after)) = rest.split_first_chunk::<4>()
        && let Some((length, after)) = after.split_first_chunk::<4>()
    {
        // What follows the name of the list is more chunks.
        if kind == b"LIST" && after.starts_with(b"fram") {
            rest = &after[4..];
            continue;
        }
        let length = u32::from_le_bytes(*length) as usize;
        let body = &after[..length.min(after.len())];
        match kind {
            b"anih" => header = numbers(body),
            b"rate" => rates = numbers(body),
            b"seq " => order = numbers(body),
            b"icon" if frames.len() < MOST => frames.extend(best_image(body, size, is_icon)),
            _ => {}
        }
        // Those of odd size carry an extra byte.
        let next = length.checked_next_multiple_of(2)?;
        rest = after.get(next..).unwrap_or(&[]);
    }
    let first = frames.first()?;
    let (width, height, hot) = (first.width, first.height, first.hot);
    frames.retain(|frame| (frame.width, frame.height) == (width, height));
    if order.is_empty() {
        order = (0..frames.len() as u32).collect();
    }
    let usual = header.get(7).copied().unwrap_or(0);
    let steps = order.iter().enumerate().map(|(step, &frame)| {
        let time = rates.get(step).copied().unwrap_or(usual).clamp(1, 60_000);
        [frame.min(frames.len() as u32 - 1), time * 1000 / PER_SECOND]
    });
    let steps: Vec<[u32; 2]> = steps.collect();
    let pixels: Vec<u32> = frames.into_iter().flat_map(|frame| frame.pixels).collect();
    let area = (width * height) as usize;
    let start = steps[0][0] as usize * area;
    Some(Icon {
        width,
        height,
        pixels: pixels[start..start + area].to_vec(),
        hot,
        is_icon,
        moving: (steps.len() > 1).then_some(Moving { pixels, steps }),
        given: None,
    })
}

/// An `.ico`, `.cur` or `.ani` file.
pub fn from_file(data: &[u8], size: i32, is_icon: bool) -> u64 {
    let icon = match data.starts_with(b"RIFF") {
        true => animated(data, size, is_icon),
        false => best_image(data, size, is_icon),
    };
    icon.map_or(0, add)
}

/// Of the images in an `.ico` or a `.cur`, the one that best serves a size.
fn best_image(data: &[u8], size: i32, is_icon: bool) -> Option<Icon> {
    let mut choices: Vec<(i32, [u8; 16])> = Vec::new();
    let count = data.get(4).copied().unwrap_or(0) as usize;
    let entries = data.get(6..).unwrap_or(&[]).as_chunks::<16>().0;
    for entry in entries.iter().take(count) {
        let width = if entry[0] == 0 { 256 } else { entry[0] as i32 };
        choices.push((width, *entry));
    }
    choices.sort_by_key(|&(width, _)| ((width < size) as i32, (width - size).abs()));
    choices.into_iter().find_map(|(_, entry)| {
        let word = |at: usize| {
            u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
        };
        let hot = (word(4) as u16 as i32, (word(4) >> 16) as i32);
        let image = data.get(word(12) as usize..).unwrap_or(&[]);
        decode(image, if is_icon { (0, 0) } else { hot }, is_icon)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadImageA(
    module: u64,
    name: u64,
    kind: u32,
    width: i32,
    height: i32,
    flags: u32,
) -> u64 {
    if is_number(name) {
        return unsafe { LoadImageW(module, name, kind, width, height, flags) };
    }
    let name = unsafe { wide(name as *const u8) };
    unsafe { LoadImageW(module, name.as_ptr() as u64, kind, width, height, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadBitmapW(module: u64, name: u64) -> u64 {
    unsafe { LoadImageW(module, name, 0, 0, 0, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconFromResourceEx(
    data: *const u8,
    size: u32,
    is_icon: Bool,
    _: u32,
    _: i32,
    _: i32,
    _: u32,
) -> u64 {
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    if data.starts_with(b"RIFF") {
        return from_file(data, 32, is_icon != 0);
    }
    let (data, hot) = match (is_icon, data.split_first_chunk::<4>()) {
        (FALSE, Some((spot, rest))) => (rest, (spot[0] as i32, spot[2] as i32)),
        _ => (data, (0, 0)),
    };
    decode(data, hot, is_icon != 0).map_or(0, add)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconFromResource(
    data: *const u8,
    size: u32,
    is_icon: Bool,
    version: u32,
) -> u64 {
    unsafe { CreateIconFromResourceEx(data, size, is_icon, version, 0, 0, 0) }
}

/// `ICONINFO`.
#[repr(C)]
#[derive(Default)]
pub struct IconInfo {
    is_icon: Bool,
    hot_x: u32,
    hot_y: u32,
    mask: u64,
    color: u64,
}

impl IconInfo {
    pub fn cursor((hot_x, hot_y): (u32, u32), mask: u64, color: u64) -> Self {
        Self {
            is_icon: FALSE,
            hot_x,
            hot_y,
            mask,
            color,
        }
    }
}

pub fn size_of_bitmap(bitmap: u64) -> Option<(i32, i32)> {
    describe(bitmap).map(|description| (description.width, description.height))
}

/// `BITMAP`.
#[repr(C)]
#[derive(Default)]
struct Description {
    kind: i32,
    width: i32,
    height: i32,
    stride: i32,
    planes: u16,
    depth: u16,
    bits: u64,
}

fn describe(bitmap: u64) -> Option<Description> {
    let mut description = Description::default();
    let size = size_of::<Description>() as i32;
    let target = (&raw mut description).cast();
    // SAFETY: the destination has the stated size.
    (unsafe { GetObjectW(bitmap, size, target) } != 0).then_some(description)
}

/// Size and pixels of a bitmap, from top to bottom.
unsafe fn read_bitmap(bitmap: u64) -> Option<(i32, i32, Vec<u32>)> {
    let (width, height) = size_of_bitmap(bitmap)?;
    let mut header = Header {
        size: size_of::<Header>() as u32,
        width,
        height: -height,
        planes: 1,
        depth: 32,
        ..Header::default()
    };
    let mut pixels = alloc::vec![0; (width * height) as usize];
    let bits = pixels.as_mut_ptr();
    unsafe { GetDIBits(0, bitmap, 0, height as u32, bits, &mut header, 0) };
    Some((width, height, pixels))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIconIndirect(info: *const IconInfo) -> u64 {
    let info = unsafe { &*info };
    let Some((mask_width, mask_height, mask)) = (unsafe { read_bitmap(info.mask) }) else {
        return 0;
    };
    let color = unsafe { read_bitmap(info.color) };
    // Without colors, the mask carries after it a second half that gives them.
    let (width, height, colors) = match color {
        Some(color) => color,
        None => {
            let half = (mask_width * mask_height / 2) as usize;
            (mask_width, mask_height / 2, mask[half..].to_vec())
        }
    };
    let has_alpha = colors.iter().any(|color| color >> 24 != 0);
    let pixels = colors.iter().enumerate().map(|(at, &color)| {
        let hidden = mask.get(at).is_some_and(|mask| mask & 0xFF_FFFF != 0);
        match (has_alpha, hidden) {
            (true, _) => multiplied(color),
            (false, true) => 0,
            (false, false) => color | 0xFF00_0000,
        }
    });
    let pixels = pixels.collect();
    let hidden = |at: usize| mask.get(at).is_some_and(|mask| mask & 0xFF_FFFF != 0);
    let given = Given {
        mask: (0..colors.len()).map(hidden).collect(),
        colors,
    };
    add(Icon {
        width,
        height,
        pixels,
        hot: (info.hot_x as i32, info.hot_y as i32),
        is_icon: info.is_icon != 0,
        moving: None,
        given: Some(given),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateIcon(
    _: u64,
    width: i32,
    height: i32,
    planes: u8,
    depth: u8,
    mask: *const u8,
    color: *const u8,
) -> u64 {
    unsafe {
        let info = IconInfo {
            is_icon: TRUE,
            hot_x: 0,
            hot_y: 0,
            mask: CreateBitmap(width, height, 1, 1, mask),
            color: CreateBitmap(width, height, planes as u32, depth as u32, color),
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(info.mask);
        DeleteObject(info.color);
        icon
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIconInfo(icon: u64, target: *mut IconInfo) -> Bool {
    let Some(icon) = find(icon) else {
        return FALSE;
    };
    let stride = (icon.width as usize).div_ceil(16) * 2;
    let mut mask = alloc::vec![0u8; stride * icon.height as usize];
    for (at, pixel) in icon.pixels.iter().enumerate() {
        let hidden = match &icon.given {
            Some(given) => given.mask.get(at).copied().unwrap_or(false),
            None => pixel >> 24 == 0,
        };
        if hidden {
            let (x, y) = (at % icon.width as usize, at / icon.width as usize);
            mask[y * stride + x / 8] |= 0x80 >> (x % 8);
        }
    }
    // Programs expect the color without multiplying.
    let colors = match &icon.given {
        Some(given) => given.colors.clone(),
        None => icon.pixels.iter().copied().map(divided).collect(),
    };
    let pixels = colors.as_ptr().cast();
    unsafe {
        *target = IconInfo {
            is_icon: icon.is_icon as Bool,
            hot_x: icon.hot.0 as u32,
            hot_y: icon.hot.1 as u32,
            mask: CreateBitmap(icon.width, icon.height, 1, 1, mask.as_ptr()),
            color: CreateBitmap(icon.width, icon.height, 1, 32, pixels),
        }
    };
    TRUE
}

/// `ICONINFOEXW`: the same between its size and the file it came from, which is not remembered.
#[repr(C)]
pub struct IconInfoEx {
    size: u32,
    is_icon: Bool,
    hot_x: u32,
    hot_y: u32,
    mask: u64,
    color: u64,
    number: u16,
    module: [u16; 260],
    name: [u16; 260],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIconInfoExW(icon: u64, target: *mut IconInfoEx) -> Bool {
    let target = unsafe { &mut *target };
    if target.size as usize != size_of::<IconInfoEx>() {
        return FALSE;
    }
    let mut info = IconInfo::default();
    if unsafe { GetIconInfo(icon, &mut info) } == FALSE {
        return FALSE;
    }
    (target.is_icon, target.hot_x, target.hot_y) = (info.is_icon, info.hot_x, info.hot_y);
    (target.mask, target.color, target.number) = (info.mask, info.color, 0);
    (target.module[0], target.name[0]) = (0, 0);
    TRUE
}

/// Its size and its pixels, to make the same one in another process.
pub fn picture(icon: u64) -> Option<(i32, i32, Vec<u32>)> {
    let icon = find(icon)?;
    let count = icon.width as usize * icon.height as usize;
    Some((icon.width, icon.height, icon.pixels.get(..count)?.to_vec()))
}

pub fn from_picture(width: i32, height: i32, pixels: Vec<u32>) -> u64 {
    add(Icon {
        width,
        height,
        pixels,
        hot: (width / 2, height / 2),
        is_icon: true,
        moving: None,
        given: None,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyIcon(icon: u64) -> Bool {
    if icon == default_icon() || icon < FIRST_ICON {
        return TRUE;
    }
    let at = (icon - FIRST_ICON) / 4;
    let removed = ICONS.lock().get_mut(at as usize).and_then(Option::take);
    removed.is_some() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyCursor(cursor: u64) -> Bool {
    DestroyIcon(cursor)
}

#[unsafe(no_mangle)]
pub extern "system" fn CopyIcon(icon: u64) -> u64 {
    match find(icon) {
        Some(icon) => add(Icon {
            width: icon.width,
            height: icon.height,
            pixels: icon.pixels.clone(),
            hot: icon.hot,
            is_icon: icon.is_icon,
            moving: icon.moving.clone(),
            given: icon.given.clone(),
        }),
        None => icon,
    }
}

/// How the size is changed. It is what Windows does depending on what changes.
#[derive(Clone, Copy)]
enum Scaling {
    /// The pixel that falls at the center of each one.
    Nearest,
    /// When enlarging, or shrinking by less than half: blends the two closest ones.
    Mixed,
    /// Exactly to half: the average of every four.
    Halved,
}

impl Scaling {
    fn new(sides: [(usize, usize); 2]) -> Self {
        if sides.iter().all(|&(from, to)| from == to * 2) {
            Self::Halved
        } else if sides.iter().all(|&(from, to)| from > 1 && from < to * 2) {
            Self::Mixed
        } else {
            Self::Nearest
        }
    }

    /// Which pixels each one comes from on a side that goes from measuring `from` to measuring
    /// `to`, and how much each one counts.
    fn parts(self, (from, to): (usize, usize)) -> Vec<Vec<(usize, u64)>> {
        let part = |at: usize| match self {
            Self::Nearest => alloc::vec![((at * 2 + 1) * from / (to * 2), 1)],
            Self::Halved => alloc::vec![(at * 2, 1), (at * 2 + 1, 1)],
            Self::Mixed => {
                let (steps, whole) = (at * (from - 1), (to - 1).max(1));
                let (first, rest) = (steps / whole, (steps % whole) as u64);
                let parts = [(first, whole as u64 - rest), (first + 1, rest)];
                parts.into_iter().filter(|part| part.1 != 0).collect()
            }
        };
        (0..to).map(part).collect()
    }
}

/// Changes the size of an image.
fn resize(pixels: &[u32], from: (i32, i32), to: (i32, i32)) -> Vec<u32> {
    if from == to {
        return pixels.to_vec();
    }
    if from.0 < 1 || from.1 < 1 {
        return alloc::vec![0; (to.0 * to.1) as usize];
    }
    let sides = [(from.0, to.0), (from.1, to.1)];
    let sides = sides.map(|(from, to)| (from as usize, to as usize));
    let scaling = Scaling::new(sides);
    let [columns, rows] = sides.map(|side| scaling.parts(side));
    let mut resized = Vec::with_capacity(columns.len() * rows.len());
    for row in &rows {
        for column in &columns {
            let (mut sums, mut total) = ([0u64; 4], 0);
            for &(y, tall) in row {
                for &(x, wide) in column {
                    let pixel = pixels[y * from.0 as usize + x].to_le_bytes();
                    let weight = tall * wide;
                    total += weight;
                    for (sum, part) in sums.iter_mut().zip(pixel) {
                        *sum += part as u64 * weight;
                    }
                }
            }
            resized.push(u32::from_le_bytes(sums.map(|sum| (sum / total) as u8)));
        }
    }
    resized
}

/// A bitmap with those pixels, which go from top to bottom. With `section`, the program can see its
/// own, which go from bottom to top.
unsafe fn make_bitmap(
    pixels: &[u32],
    (width, height): (i32, i32),
    mono: bool,
    section: bool,
) -> u64 {
    #[repr(C)]
    struct Info {
        header: Header,
        colors: [u32; 2],
    }
    let depth = if mono { 1 } else { 32 };
    // Rows go in multiples of four bytes in a section, and of two outside one.
    let unit = if section { 4 } else { 2 };
    let stride = (width as usize * depth as usize).div_ceil(unit * 8) * unit;
    let mut data = alloc::vec![0u8; stride * height as usize];
    for (at, &pixel) in pixels.iter().enumerate() {
        let (x, y) = (at % width as usize, at / width as usize);
        let y = if section { height as usize - 1 - y } else { y };
        let line = &mut data[y * stride..][..stride];
        match mono {
            true if pixel & 0x80_8080 == 0x80_8080 => line[x / 8] |= 0x80 >> (x % 8),
            true => {}
            false => line[x * 4..][..4].copy_from_slice(&pixel.to_le_bytes()),
        }
    }
    // SAFETY: `data` has all the rows, and the section has the same size.
    unsafe {
        if !section {
            return CreateBitmap(width, height, 1, depth, data.as_ptr());
        }
        let info = Info {
            header: Header {
                size: size_of::<Header>() as u32,
                width,
                height,
                planes: 1,
                depth: depth as u16,
                ..Header::default()
            },
            colors: [0, 0xFF_FFFF],
        };
        let mut target = core::ptr::null_mut();
        let bitmap = CreateDIBSection(0, &info.header, 0, &mut target, 0, 0);
        if !target.is_null() {
            target
                .cast::<u8>()
                .copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        bitmap
    }
}

/// An image to draw on, from top to bottom, which is deleted when it is dropped.
pub struct Canvas {
    pub context: u64,
    pub pixels: *mut u32,
    pub width: i32,
    pub height: i32,
    bitmap: u64,
    before: u64,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let header = Header {
            size: size_of::<Header>() as u32,
            width,
            height: -height,
            planes: 1,
            depth: 32,
            ..Header::default()
        };
        let mut pixels = core::ptr::null_mut();
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            let bitmap = CreateDIBSection(0, &header, 0, &mut pixels, 0, 0);
            if bitmap == 0 || pixels.is_null() {
                return None;
            }
            let context = CreateCompatibleDC(0);
            let before = SelectObject(context, bitmap);
            Some(Self {
                context,
                pixels,
                width,
                height,
                bitmap,
                before,
            })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: they belong to this object.
        unsafe {
            SelectObject(self.context, self.before);
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

/// Copies an image, with another size if needed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyImage(
    image: u64,
    kind: u32,
    width: i32,
    height: i32,
    flags: u32,
) -> u64 {
    const BITMAP: u32 = 0;
    const CURSOR: u32 = 2;
    const MONOCHROME: u32 = 1;
    const RETURN_ORIGINAL: u32 = 4;
    const DELETE_ORIGINAL: u32 = 8;
    const DEFAULT_SIZE: u32 = 0x40;
    const SECTION: u32 = 0x2000;
    if kind > CURSOR || width < 0 || height < 0 {
        set_error(error::INVALID_PARAMETER);
        return 0;
    }
    let choose = |asked: i32, own: i32| match asked {
        0 if flags & DEFAULT_SIZE != 0 && kind != BITMAP => 32,
        0 => own,
        asked => asked,
    };
    if kind == BITMAP {
        // SAFETY: it is a handle; if it is not valid, there are no pixels.
        let source = describe(image).zip(unsafe { read_bitmap(image) });
        let Some((description, (own_width, own_height, pixels))) = source else {
            set_error(error::INVALID_HANDLE);
            return 0;
        };
        let size = (choose(width, own_width), choose(height, own_height));
        let pixels = resize(&pixels, (own_width, own_height), size);
        let mono = description.depth == 1 || flags & MONOCHROME != 0;
        // SAFETY: there are as many pixels as the size says.
        let copy = unsafe { make_bitmap(&pixels, size, mono, flags & SECTION != 0) };
        if copy != 0 && flags & DELETE_ORIGINAL != 0 {
            // SAFETY: it was requested by the program, which is its owner.
            unsafe { DeleteObject(image) };
        }
        return copy;
    }
    let Some(icon) = find(image) else {
        // Those of the system are not copied: they are always the same ones.
        return CopyIcon(image);
    };
    let size = (choose(width, icon.width), choose(height, icon.height));
    let own = (icon.width, icon.height);
    if size == own && flags & RETURN_ORIGINAL != 0 {
        return image;
    }
    let copy = add(Icon {
        width: size.0,
        height: size.1,
        pixels: resize(&icon.pixels, own, size),
        hot: (icon.hot.0 * size.0 / own.0, icon.hot.1 * size.1 / own.1),
        is_icon: icon.is_icon,
        moving: icon.moving.as_ref().map(|moving| Moving {
            pixels: {
                let frames = moving.pixels.chunks((own.0 * own.1) as usize);
                frames.flat_map(|frame| resize(frame, own, size)).collect()
            },
            steps: moving.steps.clone(),
        }),
        given: None,
    });
    if flags & DELETE_ORIGINAL != 0 {
        DestroyIcon(image);
    }
    copy
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawIconEx(
    context: u64,
    x: i32,
    y: i32,
    icon: u64,
    width: i32,
    height: i32,
    step: u32,
    brush: u64,
    flags: u32,
) -> Bool {
    const DEFAULT_SIZE: u32 = 8;
    /// Opacity of each pixel, with the color already multiplied.
    const BLEND: u32 = 0x01FF_0000;
    let Some(icon) = find(icon).or_else(|| system_pointer(icon, width.max(height))) else {
        return FALSE;
    };
    let choose = |size: i32, own: i32| match size {
        0 if flags & DEFAULT_SIZE != 0 => 32,
        0 => own,
        size => size,
    };
    let (width, height) = (choose(width, icon.width), choose(height, icon.height));
    let mut pixels = &icon.pixels[..];
    if let Some(moving) = &icon.moving {
        let Some([frame, _]) = moving.steps.get(step as usize) else {
            return FALSE;
        };
        let start = *frame as usize * pixels.len();
        pixels = &moving.pixels[start..start + pixels.len()];
    }
    let pixels = pixels.as_ptr().cast();
    unsafe {
        if brush != 0 {
            let area = Rect::sized(x, y, width, height);
            crate::graphics::FillRect(context, &area, brush);
        }
        let bitmap = CreateBitmap(icon.width, icon.height, 1, 32, pixels);
        let source = CreateCompatibleDC(0);
        SelectObject(source, bitmap);
        let (own_width, own_height) = (icon.width, icon.height);
        GdiAlphaBlend(
            context, x, y, width, height, source, 0, 0, own_width, own_height, BLEND,
        );
        DeleteDC(source);
        DeleteObject(bitmap);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawIcon(context: u64, x: i32, y: i32, icon: u64) -> Bool {
    unsafe { DrawIconEx(context, x, y, icon, 32, 32, 0, 0, 3) }
}
