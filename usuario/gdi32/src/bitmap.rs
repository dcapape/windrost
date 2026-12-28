//! Bitmaps, our own or in the program's memory.

use crate::objects::{Object, table};
use crate::{INVALID_PARAMETER, Point, fail};
use alloc::vec::Vec;
use comun::window::Rect;
use core::ops::Deref;

const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;

/// Where some pixels are and what they are like.
#[derive(Clone)]
pub struct Surface {
    pub width: i32,
    pub height: i32,
    pub depth: u32,
    pub stride: usize,
    /// The first row in memory is the top one.
    pub top_down: bool,
    data: *mut u8,
    /// Colors of the formats of up to 8 bits. Empty in the one-bit ones that use those of the
    /// context.
    palette: Vec<u32>,
    /// Bits of each color, if they are not the usual ones.
    masks: Option<[u32; 3]>,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MapViewOfFile(section: u64, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn UnmapViewOfFile(address: *const u8) -> i32;
}

/// Where the memory of the pixels comes from.
enum Storage {
    Own {
        _pixels: Vec<u64>,
    },
    /// A part of a section given by the program.
    Section {
        view: *mut u8,
        section: u64,
        offset: u32,
    },
}

impl Drop for Storage {
    fn drop(&mut self) {
        if let Self::Section { view, .. } = *self {
            // SAFETY: it is a mapping of our own, and the bitmap no longer exists.
            unsafe { UnmapViewOfFile(view) };
        }
    }
}

pub struct Bitmap {
    surface: Surface,
    storage: Storage,
    /// `CreateDIBSection` created it, so the program sees the pixels.
    shared: bool,
    /// `SetBitmapDimensionEx`: it is only stored.
    pub dimension: Point,
}

impl Deref for Bitmap {
    type Target = Surface;
    fn deref(&self) -> &Surface {
        &self.surface
    }
}

const fn dib_stride(width: i32, depth: u32) -> usize {
    (width as usize * depth as usize).div_ceil(32) * 4
}

/// Takes a color from the bits of a mask to 8, or the other way around.
fn unpack(value: u32, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let bits = (mask >> shift).trailing_ones();
    let level = (value & mask) >> shift;
    if bits >= 8 {
        return level >> (bits - 8);
    }
    // Repeats the bits until all eight are filled.
    (0..8u32.div_ceil(bits) as i32).fold(0, |all, at| {
        let place = 8 - bits as i32 * (at + 1);
        all | if place >= 0 {
            level << place
        } else {
            level >> -place
        }
    })
}

fn pack(level: u32, mask: u32) -> u32 {
    if mask == 0 {
        return 0;
    }
    let bits = (mask >> mask.trailing_zeros()).trailing_ones().min(8);
    (level >> (8 - bits)) << mask.trailing_zeros()
}

impl Surface {
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn pixels(&self) -> *mut u8 {
        self.data
    }

    pub fn is_mono(&self) -> bool {
        self.depth == 1 && self.palette.is_empty()
    }

    fn row(&self, y: i32) -> *mut u8 {
        let row = if self.top_down {
            y
        } else {
            self.height - 1 - y
        };
        // SAFETY: the caller asks for a row that exists.
        unsafe { self.data.add(row as usize * self.stride) }
    }

    /// A row of a 32-bit format without unusual masks.
    pub fn direct(&self, y: i32) -> Option<*mut u32> {
        (self.depth == 32 && self.masks.is_none()).then(|| self.row(y).cast())
    }

    fn masks(&self) -> [u32; 3] {
        self.masks.unwrap_or(match self.depth {
            16 => [0x7C00, 0x3E0, 0x1F],
            _ => [0xFF_0000, 0xFF00, 0xFF],
        })
    }

    /// A pixel, which must exist. For one-bit ones without colors it gives 0 or 1.
    pub fn read(&self, x: i32, y: i32) -> u32 {
        let (row, x) = (self.row(y), x as usize);
        // SAFETY: the pixel is inside.
        unsafe {
            let raw = match self.depth {
                32 => row.cast::<u32>().add(x).read_unaligned(),
                24 => {
                    let [b, g, r] = row.add(x * 3).cast::<[u8; 3]>().read();
                    return u32::from_le_bytes([b, g, r, 0]);
                }
                16 => row.cast::<u16>().add(x).read_unaligned() as u32,
                depth => {
                    let per_byte = 8 / depth as usize;
                    let shift = (per_byte - 1 - x % per_byte) * depth as usize;
                    let index = *row.add(x / per_byte) >> shift & (0xFF >> (8 - depth)) as u8;
                    if self.palette.is_empty() {
                        return index as u32;
                    }
                    return self.palette.get(index as usize).copied().unwrap_or(0);
                }
            };
            if self.depth == 32 && self.masks.is_none() {
                return raw;
            }
            let [red, green, blue] = self.masks();
            unpack(raw, red) << 16 | unpack(raw, green) << 8 | unpack(raw, blue)
        }
    }

    pub fn write(&self, x: i32, y: i32, color: u32) {
        let (row, x) = (self.row(y), x as usize);
        let [red, green, blue] = self.masks();
        let packed = || {
            pack(color >> 16 & 0xFF, red)
                | pack(color >> 8 & 0xFF, green)
                | pack(color & 0xFF, blue)
        };
        // SAFETY: the pixel is inside.
        unsafe {
            match self.depth {
                32 if self.masks.is_none() => row.cast::<u32>().add(x).write_unaligned(color),
                32 => row.cast::<u32>().add(x).write_unaligned(packed()),
                24 => {
                    let [b, g, r, _] = color.to_le_bytes();
                    row.add(x * 3).cast::<[u8; 3]>().write([b, g, r]);
                }
                16 => row.cast::<u16>().add(x).write_unaligned(packed() as u16),
                depth => {
                    let index = match self.palette.is_empty() {
                        true => color & 1,
                        false => self.nearest(color),
                    };
                    let per_byte = 8 / depth as usize;
                    let shift = (per_byte - 1 - x % per_byte) * depth as usize;
                    let mask = ((0xFF >> (8 - depth)) as u8) << shift;
                    let byte = &mut *row.add(x / per_byte);
                    *byte = *byte & !mask | (index as u8) << shift & mask;
                }
            }
        }
    }

    fn nearest(&self, color: u32) -> u32 {
        let distance = |&other: &u32| -> i32 {
            let part = |shift: u32| (color >> shift & 0xFF) as i32 - (other >> shift & 0xFF) as i32;
            [16, 8, 0].map(|shift| part(shift).pow(2)).iter().sum()
        };
        let best = self
            .palette
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| distance(c));
        best.map_or(0, |(index, _)| index as u32)
    }

    pub fn read_all(&self) -> Vec<u32> {
        let rows = 0..self.height;
        rows.flat_map(|y| (0..self.width).map(move |x| self.read(x, y)))
            .collect()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct InfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    compression: u32,
    image_size: u32,
    x_per_meter: i32,
    y_per_meter: i32,
    used: u32,
    important: u32,
}

impl Bitmap {
    /// One of our own, which is not shared with the program.
    pub fn new(width: i32, height: i32, depth: u32) -> Option<Self> {
        // The rows of these end on 16 bits, not on 32.
        let stride = (width as usize * depth as usize).div_ceil(16) * 2;
        Self::allocate(Surface {
            width,
            height,
            depth,
            stride,
            top_down: true,
            data: core::ptr::null_mut(),
            palette: Vec::new(),
            masks: None,
        })
    }

    fn allocate(mut surface: Surface) -> Option<Self> {
        const MAXIMUM: usize = 1 << 30;
        let size = surface.stride.checked_mul(surface.height as usize)?;
        if size == 0 || size > MAXIMUM {
            return None;
        }
        let mut storage = Vec::new();
        storage.try_reserve_exact(size.div_ceil(8)).ok()?;
        storage.resize(size.div_ceil(8), 0u64);
        surface.data = storage.as_mut_ptr().cast();
        Some(Self {
            surface,
            storage: Storage::Own { _pixels: storage },
            shared: false,
            dimension: Point::default(),
        })
    }

    /// With the pixels in a section, from `offset`. It can be closed before the bitmap.
    fn in_section(mut surface: Surface, section: u64, offset: u32) -> Option<Self> {
        const WRITE: u32 = 2;
        /// A view can only start at a multiple of this.
        const STEP: u32 = 0x1_0000;
        let start = offset % STEP;
        let size = surface.stride.checked_mul(surface.height as usize)?;
        let whole = size.checked_add(start as usize)?;
        if size == 0 || !offset.is_multiple_of(4) {
            return None;
        }
        // SAFETY: if the section is not valid or is smaller, it gives null.
        let view = unsafe { MapViewOfFile(section, WRITE, 0, offset - start, whole) };
        if view.is_null() {
            return None;
        }
        surface.data = view.wrapping_add(start as usize);
        Some(Self {
            surface,
            storage: Storage::Section {
                view,
                section,
                offset,
            },
            shared: true,
            dimension: Point::default(),
        })
    }

    /// `BITMAP`, or `DIBSECTION` if it fits and is one.
    pub unsafe fn describe(&self, target: *mut u8, size: i32) -> i32 {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Description {
            kind: i32,
            width: i32,
            height: i32,
            stride: i32,
            planes: u16,
            depth: u16,
            bits: *mut u8,
        }
        #[repr(C)]
        struct Section {
            bitmap: Description,
            header: InfoHeader,
            masks: [u32; 3],
            section: u64,
            offset: u32,
        }
        const SHORT: i32 = size_of::<Description>() as i32;
        let bitmap = Description {
            kind: 0,
            width: self.width,
            height: self.height,
            stride: self.stride as i32,
            planes: 1,
            depth: self.depth as u16,
            bits: match self.shared {
                true => self.data,
                false => core::ptr::null_mut(),
            },
        };
        if target.is_null() {
            return SHORT;
        }
        if self.shared && size >= size_of::<Section>() as i32 {
            let (section, offset) = match self.storage {
                Storage::Own { .. } => (0, 0),
                Storage::Section {
                    section, offset, ..
                } => (section, offset),
            };
            let section = Section {
                bitmap,
                header: self.header(),
                masks: self.masks.unwrap_or_default(),
                section,
                offset,
            };
            unsafe { target.cast::<Section>().write_unaligned(section) };
            return size_of::<Section>() as i32;
        }
        if size < SHORT {
            return 0;
        }
        unsafe { target.cast::<Description>().write_unaligned(bitmap) };
        SHORT
    }

    fn header(&self) -> InfoHeader {
        InfoHeader {
            size: size_of::<InfoHeader>() as u32,
            width: self.width,
            height: self.height,
            planes: 1,
            depth: self.depth as u16,
            compression: match self.masks {
                Some(_) => BI_BITFIELDS,
                None => BI_RGB,
            },
            image_size: (dib_stride(self.width, self.depth) * self.height as usize) as u32,
            ..InfoHeader::default()
        }
    }
}

/// What the header and the colors of a `BITMAPINFO` take up: the pixels go after them.
pub unsafe fn bits_offset(info: *const InfoHeader) -> usize {
    // SAFETY: the caller guarantees it.
    let header = unsafe { info.read_unaligned() };
    let colors = match (header.used, header.depth) {
        (0, 1..=8) => 1 << header.depth,
        (used, _) => used.min(256) as usize,
    };
    let masks =
        header.compression == BI_BITFIELDS && header.size as usize == size_of::<InfoHeader>();
    header.size as usize + colors * 4 + if masks { 12 } else { 0 }
}

/// What the pixels of an uncompressed `BITMAPINFO` take up.
pub unsafe fn bits_size(info: *const InfoHeader) -> usize {
    // SAFETY: the caller guarantees it.
    let header = unsafe { info.read_unaligned() };
    let stride = dib_stride(header.width.max(0), header.depth as u32);
    stride * header.height.unsigned_abs() as usize
}

/// A bitmap with a copy of those pixels, or zero.
pub unsafe fn bitmap_of(info: *const InfoHeader, bits: *const u8) -> u64 {
    let Some(source) = (unsafe { dib(info, bits) }) else {
        return 0;
    };
    let Some(bitmap) = Bitmap::new(source.width, source.height, 32) else {
        return 0;
    };
    for y in 0..source.height {
        for x in 0..source.width {
            bitmap.write(x, y, source.read(x, y));
        }
    }
    table().add(Object::Bitmap(bitmap))
}

/// Some pixels as a 32-bit `BITMAPINFO`, with them after it.
pub fn packed(width: i32, height: i32, pixels: &[u32]) -> (InfoHeader, Vec<u8>) {
    let header = InfoHeader {
        size: size_of::<InfoHeader>() as u32,
        width,
        // The first row is the bottom one.
        height,
        planes: 1,
        depth: 32,
        image_size: pixels.len() as u32 * 4,
        ..InfoHeader::default()
    };
    let rows = pixels.chunks_exact(width.max(1) as usize).rev();
    let bytes = rows.flatten().flat_map(|pixel| pixel.to_le_bytes());
    (header, bytes.collect())
}

/// Interprets a `BITMAPINFO` and the pixels it describes.
pub unsafe fn dib(info: *const InfoHeader, bits: *const u8) -> Option<Surface> {
    const HEADER: u32 = size_of::<InfoHeader>() as u32;
    let header = unsafe { info.read_unaligned() };
    let depth = header.depth as u32;
    if header.size < HEADER
        || header.width <= 0
        || header.height == 0
        || header.height == i32::MIN
        || !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32)
        || !matches!(header.compression, BI_RGB | BI_BITFIELDS)
    {
        return None;
    }
    let after = unsafe { info.cast::<u8>().add(header.size as usize).cast::<u32>() };
    let masks = (header.compression == BI_BITFIELDS && matches!(depth, 16 | 32)).then(|| {
        // The long headers carry them inside, right after the short one.
        let masks = unsafe { info.cast::<u8>().add(HEADER as usize).cast::<[u32; 3]>() };
        unsafe { masks.read_unaligned() }
    });
    let usual = depth == 32 && masks == Some([0xFF_0000, 0xFF00, 0xFF]);
    let palette = match depth {
        1..=8 => {
            let count = match header.used {
                0 => 1 << depth,
                used => used.min(1 << depth),
            };
            let entry = |index| unsafe { after.add(index).read_unaligned() } & 0xFF_FFFF;
            (0..count as usize).map(entry).collect()
        }
        _ => Vec::new(),
    };
    Some(Surface {
        width: header.width,
        height: header.height.abs(),
        depth,
        stride: dib_stride(header.width, depth),
        top_down: header.height < 0,
        data: bits.cast_mut(),
        palette,
        masks: if usual { None } else { masks },
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBSection(
    _: u64,
    info: *const InfoHeader,
    _: u32,
    bits: *mut *mut u8,
    section: u64,
    offset: u32,
) -> u64 {
    let surface = unsafe { dib(info, core::ptr::null()) };
    let bitmap = surface.and_then(|surface| match section {
        0 => Bitmap::allocate(surface).map(|bitmap| Bitmap {
            shared: true,
            ..bitmap
        }),
        _ => Bitmap::in_section(surface, section, offset),
    });
    let Some(bitmap) = bitmap else {
        if !bits.is_null() {
            unsafe { *bits = core::ptr::null_mut() };
        }
        return fail(INVALID_PARAMETER) as u64;
    };
    if !bits.is_null() {
        unsafe { *bits = bitmap.data };
    }
    table().add(Object::Bitmap(bitmap))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCompatibleBitmap(context: u64, width: i32, height: i32) -> u64 {
    if width < 0 || height < 0 {
        return fail(INVALID_PARAMETER) as u64;
    }
    if width == 0 || height == 0 {
        return crate::objects::DEFAULT_BITMAP;
    }
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(crate::INVALID_HANDLE) as u64;
    };
    let (is_memory, bitmap) = (context.is_memory(), context.bitmap);
    let depth = match table.bitmap(bitmap) {
        Some(bitmap) if is_memory => bitmap.depth,
        _ => 32,
    };
    match Bitmap::new(width, height, depth) {
        Some(bitmap) => table.add(Object::Bitmap(bitmap)),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBitmap(
    width: i32,
    height: i32,
    planes: u32,
    depth: u32,
    bits: *const u8,
) -> u64 {
    let depth = planes * depth;
    if width <= 0 || height <= 0 || !matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) {
        return fail(INVALID_PARAMETER) as u64;
    }
    let Some(bitmap) = Bitmap::new(width, height, depth) else {
        return 0;
    };
    if !bits.is_null() {
        let size = bitmap.stride * height as usize;
        unsafe { core::ptr::copy_nonoverlapping(bits, bitmap.data, size) };
    }
    table().add(Object::Bitmap(bitmap))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBitmapIndirect(bitmap: *const u8) -> u64 {
    unsafe {
        let words = bitmap.cast::<i32>();
        let shorts = words.add(4).cast::<u16>();
        let bits = words.add(6).cast::<*const u8>().read_unaligned();
        CreateBitmap(
            words.add(1).read_unaligned(),
            words.add(2).read_unaligned(),
            shorts.read_unaligned() as u32,
            shorts.add(1).read_unaligned() as u32,
            bits,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBitmap(
    context: u64,
    header: *const InfoHeader,
    flags: u32,
    bits: *const u8,
    info: *const InfoHeader,
    usage: u32,
) -> u64 {
    const INITIALIZE: u32 = 4;
    let size = unsafe { header.read_unaligned() };
    let bitmap = CreateCompatibleBitmap(context, size.width, size.height.abs());
    if bitmap != 0 && flags & INITIALIZE != 0 {
        unsafe { SetDIBits(context, bitmap, 0, u32::MAX, bits, info, usage) };
    }
    bitmap
}

/// Rows of a whole image that correspond to the requested lines, which are counted from the bottom.
fn lines(height: i32, start: u32, count: u32) -> core::ops::Range<i32> {
    let start = start.min(height as u32) as i32;
    let end = (start as u32).saturating_add(count).min(height as u32) as i32;
    height - end..height - start
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBits(
    _: u64,
    bitmap: u64,
    start: u32,
    count: u32,
    bits: *const u8,
    info: *const InfoHeader,
    _: u32,
) -> i32 {
    let Some(mut source) = (unsafe { dib(info, bits) }) else {
        return 0;
    };
    let table = table();
    let Some(target) = table.bitmap(bitmap) else {
        return fail(crate::INVALID_HANDLE);
    };
    let rows = lines(source.height, start, count);
    let copied = rows.len() as i32;
    let first = rows.start;
    // Only the requested lines are in memory.
    source.height = copied;
    let offset = target.height - (first + copied) - start as i32;
    for y in 0..copied {
        let to = first + y + offset;
        if !(0..target.height).contains(&to) {
            continue;
        }
        for x in 0..source.width.min(target.width) {
            target.write(x, to, source.read(x, y));
        }
    }
    copied
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDIBits(
    _: u64,
    bitmap: u64,
    start: u32,
    count: u32,
    bits: *mut u8,
    info: *mut InfoHeader,
    _: u32,
) -> i32 {
    let table = table();
    let Some(source) = table.bitmap(bitmap) else {
        return fail(crate::INVALID_HANDLE);
    };
    let mut header = unsafe { info.read_unaligned() };
    if header.depth == 0 {
        // It only asks what it is like.
        header = source.header();
        unsafe { info.write_unaligned(header) };
        return 1;
    }
    header.image_size = (dib_stride(header.width, header.depth as u32)
        * header.height.unsigned_abs() as usize) as u32;
    unsafe { info.write_unaligned(header) };
    if header.depth <= 8 {
        // Grays, or the colors of the source if it has the same ones.
        let count = 1usize << header.depth;
        let colors = unsafe { info.cast::<u8>().add(header.size as usize).cast::<u32>() };
        for index in 0..count {
            let gray = (index * 255 / (count - 1)) as u32 * 0x01_0101;
            let color = match source.depth == header.depth as u32 {
                true => source.palette.get(index).copied().unwrap_or(gray),
                false => gray,
            };
            unsafe { colors.add(index).write_unaligned(color) };
        }
    }
    let Some(mut target) = (unsafe { dib(info, bits) }) else {
        return 0;
    };
    let rows = lines(target.height, start, count);
    let copied = rows.len() as i32;
    if bits.is_null() {
        return 1;
    }
    let from = source.height - target.height + rows.start;
    target.height = copied;
    for y in 0..copied {
        if !(0..source.height).contains(&(from + y)) {
            continue;
        }
        for x in 0..target.width.min(source.width) {
            let color = source.read(x, from + y);
            let is_mask = source.is_mono() && target.depth > 8;
            let color = if is_mask { color * 0xFF_FFFF } else { color };
            target.write(x, y, color);
        }
    }
    copied
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBitmapBits(bitmap: u64, count: i32, bits: *mut u8) -> i32 {
    let table = table();
    let Some(bitmap) = table.bitmap(bitmap) else {
        return 0;
    };
    let count = (count.max(0) as usize).min(bitmap.stride * bitmap.height as usize);
    unsafe { core::ptr::copy_nonoverlapping(bitmap.data, bits, count) };
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBitmapBits(bitmap: u64, count: u32, bits: *const u8) -> i32 {
    let table = table();
    let Some(bitmap) = table.bitmap(bitmap) else {
        return 0;
    };
    let count = (count as usize).min(bitmap.stride * bitmap.height as usize);
    unsafe { core::ptr::copy_nonoverlapping(bits, bitmap.data, count) };
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDIBColorTable(
    context: u64,
    start: u32,
    count: u32,
    colors: *mut u32,
) -> u32 {
    let mut table = table();
    let Some(bitmap) = table.context(context).map(|context| context.bitmap) else {
        return 0;
    };
    let palette = table.bitmap(bitmap).map_or(&[][..], |b| &b.palette);
    let wanted = palette.iter().skip(start as usize).take(count as usize);
    let mut given = 0;
    for &color in wanted {
        unsafe { *colors.add(given as usize) = color };
        given += 1;
    }
    given
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBColorTable(
    context: u64,
    start: u32,
    count: u32,
    colors: *const u32,
) -> u32 {
    let mut table = table();
    let Some(bitmap) = table.context(context).map(|context| context.bitmap) else {
        return 0;
    };
    let Some(Object::Bitmap(bitmap)) = table.get_mut(bitmap) else {
        return 0;
    };
    let entries = bitmap.surface.palette.iter_mut();
    let mut taken = 0;
    for entry in entries.skip(start as usize).take(count as usize) {
        *entry = unsafe { *colors.add(taken as usize) } & 0xFF_FFFF;
        taken += 1;
    }
    taken
}
