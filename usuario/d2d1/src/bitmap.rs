//! Bitmaps (`ID2D1Bitmap`): always in memory, 32-bit and with the color already multiplied by the
//! opacity. `tiny-skia` puts red first, and Windows blue: here everything it is given has the two
//! swapped, and so it comes out the way GDI wants it.

use crate::error::{INVALID_CALL, TOO_BIG, UNSUPPORTED, WRONG_STATE};
use crate::object::{Object, Table, method, query};
use crate::owned::Owned;
use crate::surface::Texture;
use crate::types::{Area, BITMAP, BITMAP_1, Format, IMAGE, Pixels, RESOURCE, Size};
use crate::{E_INVALIDARG, NO_MEMORY, S_OK, blocks, formats, give, target};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use tiny_skia::Pixmap;

/// An image can belong at once to an `ID2D1Bitmap` and to the place being drawn on.
pub type Surface = Arc<Lock<Pixmap>>;

/// `D2D1_BITMAP_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Properties {
    pub format: Format,
    pub dpi: [f32; 2],
}

/// `D2D1_BITMAP_PROPERTIES1`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Whole {
    pub plain: Properties,
    pub options: u32,
    pub color: u64,
}

impl From<Properties> for Whole {
    fn from(plain: Properties) -> Self {
        Self {
            plain,
            options: 0,
            color: 0,
        }
    }
}

/// `D2D1_BITMAP_OPTIONS`: it can be drawn on, it cannot be drawn with, it can be read from the
/// program and it works for GDI.
pub const TARGET: u32 = 1;
pub const CANNOT_DRAW: u32 = 2;
const CPU_READ: u32 = 4;
pub const FOR_GDI: u32 = 8;

/// Not all of them go with all the others.
fn is_possible(options: u32) -> bool {
    const ALL: [u32; 6] = [
        0,
        TARGET,
        TARGET | CANNOT_DRAW,
        CANNOT_DRAW | CPU_READ,
        TARGET | FOR_GDI,
        TARGET | CANNOT_DRAW | FOR_GDI,
    ];
    ALL.contains(&options)
}

pub struct Data {
    factory: Owned,
    pub pixels: Surface,
    pub size: Pixels,
    pub format: Format,
    pub dpi: [f32; 2],
    pub options: u32,
    /// Its `ID2D1ColorContext`, which is kept and nothing more.
    color: Owned,
    /// The pixels the program is reading.
    mapped: Lock<Option<Vec<u8>>>,
    /// If they are those of a Direct3D surface.
    outside: Option<Texture>,
}

impl Data {
    /// Brings what is on its surface.
    pub fn refresh(&self) {
        if let Some(outside) = &self.outside {
            outside.pull(&mut self.pixels.lock(), self.format);
        }
    }

    /// Takes what has been drawn to its surface.
    pub fn send(&self) {
        if let Some(outside) = &self.outside {
            outside.push(&self.pixels.lock(), self.format);
        }
    }
}

pub type Bitmap = Object<Data>;

/// The maximum for each side.
pub const MOST: u32 = 16384;

static TABLE: Table<16> = Table([
    query_bitmap as *const (),
    Bitmap::add_reference as *const (),
    Bitmap::release as *const (),
    factory as *const (),
    size as *const (),
    pixel_size as *const (),
    format as *const (),
    dpi as *const (),
    copy_bitmap as *const (),
    copy_target as *const (),
    copy_memory as *const (),
    // ID2D1Bitmap1
    color as *const (),
    options as *const (),
    surface as *const (),
    map as *const (),
    unmap as *const (),
]);

/// Is it one of ours?
pub unsafe fn is_one(image: u64) -> bool {
    // SAFETY: the caller guarantees it.
    unsafe { Bitmap::is(image, &TABLE) }
}

pub fn whole(size: Pixels) -> Area {
    Area {
        left: 0,
        top: 0,
        right: size.width,
        bottom: size.height,
    }
}

/// The pixels of an empty image. With some side at zero, one that is not seen.
pub fn empty(size: Pixels) -> Result<Surface, i32> {
    if size.width > MOST || size.height > MOST {
        return Err(TOO_BIG);
    }
    let pixmap = Pixmap::new(size.width.max(1), size.height.max(1)).ok_or(NO_MEMORY)?;
    Ok(Arc::new(Lock::new(pixmap)))
}

/// Is that format supported? What is not stated is the usual.
pub fn is_known(format: Format) -> bool {
    let kinds = [Format::RGBA, Format::BGRA, Format::ALPHA_ONLY];
    kinds.contains(&format.kind) && format.alpha != Format::STRAIGHT && format.alpha <= 3
}

pub fn wrap(factory: &Owned, pixels: Surface, size: Pixels, format: Format, dpi: [f32; 2]) -> u64 {
    let given = Whole::from(Properties { format, dpi });
    // SAFETY: it carries no object.
    unsafe { made(factory, pixels, size, &given, None) }
}

unsafe fn made(
    factory: &Owned,
    pixels: Surface,
    size: Pixels,
    given: &Whole,
    outside: Option<Texture>,
) -> u64 {
    Bitmap::create(
        &TABLE,
        Data {
            factory: factory.clone(),
            pixels,
            size,
            format: given.plain.format,
            dpi: given
                .plain
                .dpi
                .map(|dpi| if dpi == 0.0 { 96.0 } else { dpi }),
            options: given.options,
            // SAFETY: the caller guarantees it.
            color: unsafe { Owned::new(given.color) },
            mapped: Lock::new(None),
            outside,
        },
    )
}

/// The bitmap of a Direct3D surface. What is not stated is whatever it has.
pub unsafe fn from_surface(
    factory: &Owned,
    surface: u64,
    given: Option<&Whole>,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let Some(texture) = (unsafe { Texture::new(surface) }) else {
        return E_INVALIDARG;
    };
    let mut own = given.copied().unwrap_or(Whole {
        plain: Properties {
            format: Format::default(),
            dpi: [96.0; 2],
        },
        options: texture.options(),
        color: 0,
    });
    let format = &mut own.plain.format;
    if format.kind == 0 {
        format.kind = texture.kind();
    }
    if format.alpha == 0 {
        format.alpha = Format::PREMULTIPLIED;
    }
    let is_compressed = blocks::size_of(format.kind).is_some();
    if is_compressed
        || format.kind != texture.kind()
        || !formats::is_usable(*format, own.options & TARGET != 0)
    {
        return UNSUPPORTED;
    }
    let size = texture.size();
    match empty(size) {
        Ok(pixels) => {
            // SAFETY: the caller guarantees it.
            unsafe { *target = made(factory, pixels, size, &own, Some(texture)) };
            S_OK
        }
        Err(status) => status,
    }
}

/// A new bitmap, with its pixels or empty.
pub unsafe fn create(
    factory: &Owned,
    size: Pixels,
    data: *const u8,
    pitch: u32,
    given: &Whole,
    target: *mut u64,
) -> i32 {
    let format = given.plain.format;
    if !formats::is_usable(format, given.options & TARGET != 0) {
        return UNSUPPORTED;
    }
    if !is_possible(given.options) || !fits_blocks(&whole(size), format) {
        return E_INVALIDARG;
    }
    let pixels = match empty(size) {
        Ok(pixels) => pixels,
        Err(TOO_BIG) => return E_INVALIDARG,
        Err(status) => return status,
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        if !data.is_null() {
            let whole = whole(size);
            load(&mut pixels.lock(), &whole, data, pitch as usize, format);
        }
        *target = made(factory, pixels, size, given, None);
    }
    S_OK
}

/// The pixels the way the program wants them, and what each row takes up.
pub fn stored(pixmap: &Pixmap, size: Pixels, format: Format) -> (Vec<u8>, u32) {
    let pitch = size.width as usize * formats::size_of(format.kind).unwrap_or(4);
    let mut data = alloc::vec![0; pitch * size.height as usize];
    if pitch != 0 {
        let rows = pixmap.data().chunks_exact(pixmap.width() as usize * 4);
        for (target, source) in data.chunks_exact_mut(pitch).zip(rows) {
            formats::store(format, source, target);
        }
    }
    (data, pitch as u32)
}

/// In the compressed ones, everything goes by whole blocks.
fn fits_blocks(area: &Area, format: Format) -> bool {
    let edges = [area.left, area.top, area.right, area.bottom];
    let is_whole = edges.iter().all(|edge| edge % blocks::SIDE as u32 == 0);
    is_whole || blocks::size_of(format.kind).is_none()
}

/// Opens some compressed blocks from the program.
unsafe fn load_blocks(
    pixmap: &mut Pixmap,
    area: &Area,
    data: *const u8,
    pitch: usize,
    format: Format,
    each: usize,
) {
    let width = pixmap.width() as usize;
    let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
    for (row, top) in (area.top as usize..area.bottom as usize)
        .step_by(blocks::SIDE)
        .enumerate()
    {
        let places = (area.left as usize..area.right as usize).step_by(blocks::SIDE);
        for (column, left) in places.enumerate() {
            // SAFETY: the caller guarantees it.
            let block =
                unsafe { core::slice::from_raw_parts(data.add(row * pitch + column * each), each) };
            for (at, mut pixel) in blocks::open(format.kind, block).into_iter().enumerate() {
                formats::settle(&mut pixel, format);
                let (x, y) = (left + at % blocks::SIDE, top + at / blocks::SIDE);
                pixels[y * width + x] = pixel;
            }
        }
    }
}

/// Copies some pixels from the program.
pub unsafe fn load(
    pixmap: &mut Pixmap,
    area: &Area,
    data: *const u8,
    pitch: usize,
    format: Format,
) {
    if let Some(each) = blocks::size_of(format.kind) {
        // SAFETY: the caller guarantees it.
        unsafe { load_blocks(pixmap, area, data, pitch, format, each) };
        return;
    }
    let row = pixmap.width() as usize * 4;
    let width = (area.right - area.left) as usize;
    for y in 0..(area.bottom - area.top) as usize {
        let start = (area.top as usize + y) * row + area.left as usize * 4;
        let target = &mut pixmap.data_mut()[start..start + width * 4];
        let each = formats::size_of(format.kind).unwrap_or(4);
        // SAFETY: the caller guarantees it.
        let source = unsafe { core::slice::from_raw_parts(data.add(y * pitch), width * each) };
        formats::load(format, source, target);
    }
}

/// Copies a piece of another bitmap. What does not fit is an error.
fn copy(
    this: &Data,
    place: Option<Pixels>,
    source: &Surface,
    source_size: Pixels,
    area: Option<Area>,
) -> i32 {
    let area = area.unwrap_or(whole(source_size));
    let place = place.unwrap_or_default();
    let is_bad = area.left > area.right
        || area.top > area.bottom
        || area.right > source_size.width
        || area.bottom > source_size.height
        || place.width as u64 + (area.right - area.left) as u64 > this.size.width as u64
        || place.height as u64 + (area.bottom - area.top) as u64 > this.size.height as u64;
    if is_bad {
        return E_INVALIDARG;
    }
    let width = (area.right - area.left) as usize * 4;
    // They are taken out first: both can be the same one.
    let mut rows = Vec::new();
    {
        let source = source.lock();
        let row = source.width() as usize * 4;
        for y in area.top..area.bottom {
            let start = y as usize * row + area.left as usize * 4;
            rows.extend_from_slice(&source.data()[start..start + width]);
        }
    }
    if width != 0 {
        let mut pixels = this.pixels.lock();
        let row = pixels.width() as usize * 4;
        for (y, from) in rows.chunks_exact(width).enumerate() {
            let start = (place.height as usize + y) * row + place.width as usize * 4;
            pixels.data_mut()[start..start + width].copy_from_slice(from);
        }
    }
    this.send();
    S_OK
}

unsafe extern "system" fn query_bitmap(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, IMAGE, BITMAP, BITMAP_1]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Bitmap::at(this).data.factory, target) }
}

/// What it measures in pixels, in the program's units.
pub fn in_units(size: Pixels, dpi: [f32; 2]) -> Size {
    Size {
        width: size.width as f32 * 96.0 / dpi[0],
        height: size.height as f32 * 96.0 / dpi[1],
    }
}

unsafe extern "system" fn size(this: u64, target: *mut Size) -> *mut Size {
    unsafe {
        let data = &Bitmap::at(this).data;
        *target = in_units(data.size, data.dpi);
    }
    target
}

unsafe extern "system" fn pixel_size(this: u64, target: *mut Pixels) -> *mut Pixels {
    unsafe { *target = Bitmap::at(this).data.size };
    target
}

unsafe extern "system" fn format(this: u64, target: *mut Format) -> *mut Format {
    unsafe { *target = Bitmap::at(this).data.format };
    target
}

unsafe extern "system" fn dpi(this: u64, x: *mut f32, y: *mut f32) {
    unsafe { [*x, *y] = Bitmap::at(this).data.dpi };
}

unsafe extern "system" fn copy_bitmap(
    this: u64,
    place: *const Pixels,
    source: u64,
    area: *const Area,
) -> i32 {
    if source == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let source = &Bitmap::at(source).data;
        let (place, area) = (place.as_ref().copied(), area.as_ref().copied());
        source.refresh();
        copy(
            &Bitmap::at(this).data,
            place,
            &source.pixels,
            source.size,
            area,
        )
    }
}

unsafe extern "system" fn copy_target(
    this: u64,
    place: *const Pixels,
    source: u64,
    area: *const Area,
) -> i32 {
    if source == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let (pixels, size) = target::surface(source);
        let (place, area) = (place.as_ref().copied(), area.as_ref().copied());
        copy(&Bitmap::at(this).data, place, &pixels, size, area)
    }
}

unsafe extern "system" fn copy_memory(
    this: u64,
    area: *const Area,
    data: *const u8,
    pitch: u32,
) -> i32 {
    unsafe {
        let own = &Bitmap::at(this).data;
        let whole = whole(own.size);
        let area = area.as_ref().copied().unwrap_or(whole);
        let is_bad = area.left > area.right
            || area.top > area.bottom
            || area.right > whole.right
            || area.bottom > whole.bottom;
        if is_bad || data.is_null() || !fits_blocks(&area, own.format) {
            return E_INVALIDARG;
        }
        load(
            &mut own.pixels.lock(),
            &area,
            data,
            pitch as usize,
            own.format,
        );
        own.send();
    }
    S_OK
}

// --- ID2D1Bitmap1 ---

unsafe extern "system" fn color(this: u64, target: *mut u64) {
    unsafe { give(&Bitmap::at(this).data.color, target) }
}

unsafe extern "system" fn options(this: u64) -> u32 {
    unsafe { Bitmap::at(this) }.data.options
}

unsafe extern "system" fn surface(this: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        match &Bitmap::at(this).data.outside {
            Some(outside) => give(&outside.surface, target),
            None => return INVALID_CALL,
        }
    }
    S_OK
}

/// `D2D1_MAPPED_RECT`.
#[repr(C)]
struct Mapped {
    pitch: u32,
    bits: *const u8,
}

unsafe extern "system" fn map(this: u64, how: u32, target: *mut Mapped) -> i32 {
    const READ: u32 = 1;
    unsafe {
        let own = &Bitmap::at(this).data;
        // The compressed ones are not kept as they came.
        let is_open = blocks::size_of(own.format.kind).is_some();
        if own.options & CPU_READ == 0 || how != READ || target.is_null() || is_open {
            return E_INVALIDARG;
        }
        let mut mapped = own.mapped.lock();
        if mapped.is_some() {
            return WRONG_STATE;
        }
        own.refresh();
        let (data, pitch) = stored(&own.pixels.lock(), own.size, own.format);
        let bits = mapped.insert(data).as_ptr();
        *target = Mapped { pitch, bits };
    }
    S_OK
}

unsafe extern "system" fn unmap(this: u64) -> i32 {
    match unsafe { Bitmap::at(this) }.data.mapped.lock().take() {
        Some(_) => S_OK,
        None => WRONG_STATE,
    }
}

/// The pixels of an `IWICBitmapSource`, which knows how to copy them.
pub unsafe fn from_wic(
    factory: &Owned,
    source: u64,
    given: Option<&Whole>,
    target: *mut u64,
) -> i32 {
    type GetSize = unsafe extern "system" fn(u64, *mut u32, *mut u32) -> i32;
    type GetFormat = unsafe extern "system" fn(u64, *mut [u8; 16]) -> i32;
    type Copy = unsafe extern "system" fn(u64, u64, u32, u32, *mut u8) -> i32;
    unsafe {
        let (mut size, mut id) = (Pixels::default(), [0; 16]);
        let status = method::<GetSize>(source, 3)(source, &mut size.width, &mut size.height);
        if status < 0 {
            return status;
        }
        let status = method::<GetFormat>(source, 4)(source, &mut id);
        if status < 0 {
            return status;
        }
        let Some(own) = wic_format(&id) else {
            return UNSUPPORTED;
        };
        let mut given = given.copied().unwrap_or(Whole::from(Properties {
            format: own,
            dpi: [96.0; 2],
        }));
        let format = &mut given.plain.format;
        if format.kind == 0 {
            format.kind = own.kind;
        }
        if format.alpha == 0 {
            format.alpha = own.alpha;
        }
        if format.kind != own.kind || size.width > MOST || size.height > MOST {
            return UNSUPPORTED;
        }
        let pitch = size.width * formats::size_of(own.kind).unwrap_or(4) as u32;
        let mut data = alloc::vec![0_u8; (pitch * size.height) as usize];
        let bytes = data.len() as u32;
        let status = method::<Copy>(source, 7)(source, 0, pitch, bytes, data.as_mut_ptr());
        if status < 0 {
            return status;
        }
        create(factory, size, data.as_ptr(), pitch, &given, target)
    }
}

/// The WIC formats that are valid, which only change in the last number.
pub fn wic_format(id: &[u8; 16]) -> Option<Format> {
    const START: u128 = 0x6FDDC324_4E03_4BFE_B185_3D77768DC900;
    // SAFETY: it is 16 bytes.
    let id = unsafe { crate::object::guid(id.as_ptr()) };
    let (kind, alpha) = match id.checked_sub(START)? {
        0x08 => (Format::ALPHA_ONLY, Format::PREMULTIPLIED),
        0x0E => (Format::BGRA, Format::IGNORED),
        0x10 => (Format::BGRA, Format::PREMULTIPLIED),
        _ => return None,
    };
    Some(Format { kind, alpha })
}
