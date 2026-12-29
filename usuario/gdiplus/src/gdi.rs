//! What is asked of GDI: reading and writing the pixels of its contexts.

use crate::matrix::Matrix;
use crate::metafile::Place;
use crate::raster::Area;
use crate::scans::Scans;
use crate::{Failure, Result};
use alloc::vec::Vec;
use core::ptr;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn CreateDIBSection(
        context: u64,
        information: *const Header,
        usage: u32,
        bits: *mut *mut u8,
        section: u64,
        offset: u32,
    ) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn BitBlt(
        target: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    fn GetClipBox(context: u64, rect: *mut [i32; 4]) -> i32;
    fn GetDeviceCaps(context: u64, index: i32) -> i32;
    fn GetCurrentObject(context: u64, kind: u32) -> u64;
    fn GetObjectW(object: u64, size: i32, target: *mut u8) -> i32;
    fn GetDIBits(
        context: u64,
        bitmap: u64,
        start: u32,
        lines: u32,
        bits: *mut u8,
        information: *mut Header,
        usage: u32,
    ) -> i32;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64;
    fn CombineRgn(target: u64, one: u64, other: u64, mode: i32) -> i32;
    fn GetRegionData(region: u64, size: u32, data: *mut u32) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(window: u64) -> u64;
    fn ReleaseDC(window: u64, context: u64) -> i32;
}

/// The context of a window, or that of the screen.
pub unsafe fn window(window: u64) -> Result<u64> {
    match unsafe { GetDC(window) } {
        0 => Err(Failure::InvalidParameter),
        context => Ok(context),
    }
}

pub unsafe fn leave(window: u64, context: u64) {
    unsafe { ReleaseDC(window, context) };
}

const SOURCE_COPY: u32 = 0xCC_0020;

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Default)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    density: [i32; 2],
    colors: [u32; 2],
}

impl Header {
    /// 32-bit, with the first row at the top.
    fn new(width: i32, height: i32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            width,
            height: -height,
            planes: 1,
            bits: 32,
            ..Self::default()
        }
    }
}

/// A 32-bit GDI bitmap, and where its pixels are.
pub fn bitmap(width: i32, height: i32) -> Result<(u64, *mut u8)> {
    let mut bits = ptr::null_mut();
    let header = Header::new(width, height);
    // SAFETY: the pointers are valid during the call.
    let bitmap = unsafe { CreateDIBSection(0, &header, 0, &mut bits, 0, 0) };
    match bitmap {
        0 => Err(Failure::Win32),
        _ => Ok((bitmap, bits)),
    }
}

/// A memory context with its bitmap.
pub struct Canvas {
    pub context: u64,
    bitmap: u64,
    before: u64,
    pub bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let (bitmap, bits) = bitmap(width, height)?;
        // SAFETY: the bitmap is ours.
        unsafe {
            let context = CreateCompatibleDC(0);
            Ok(Self {
                context,
                bitmap,
                before: SelectObject(context, bitmap),
                bits,
                width,
                height,
            })
        }
    }

    /// Brings a piece of another context to its corner.
    pub unsafe fn take(&self, context: u64, area: &Area) {
        let (width, height) = (area.width() as i32, area.bottom - area.top);
        unsafe {
            BitBlt(
                self.context,
                0,
                0,
                width,
                height,
                context,
                area.left,
                area.top,
                SOURCE_COPY,
            )
        };
    }

    /// Returns it to its place.
    pub unsafe fn give_back(&self, context: u64, area: &Area) {
        let (width, height) = (area.width() as i32, area.bottom - area.top);
        unsafe {
            BitBlt(
                context,
                area.left,
                area.top,
                width,
                height,
                self.context,
                0,
                0,
                SOURCE_COPY,
            )
        };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: everything was created in `new`.
        unsafe {
            SelectObject(self.context, self.before);
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

/// What can be touched of a context.
pub unsafe fn limits(context: u64) -> Area {
    let mut rect = [0; 4];
    unsafe { GetClipBox(context, &mut rect) };
    let [left, top, right, bottom] = rect;
    Area {
        left,
        top,
        right,
        bottom,
    }
}

/// Dots per inch.
pub unsafe fn density(context: u64) -> f32 {
    const ACROSS: i32 = 88;
    match unsafe { GetDeviceCaps(context, ACROSS) } {
        0 => 96.0,
        density => density as f32,
    }
}

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogicalFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub is_italic: u8,
    pub is_underlined: u8,
    pub is_struck: u8,
    pub charset: u8,
    pub precisions: [u8; 4],
    pub name: [u16; 32],
}

/// The font a context has selected.
pub unsafe fn font(context: u64) -> Result<LogicalFont> {
    const FONT: u32 = 6;
    let mut font = core::mem::MaybeUninit::<LogicalFont>::zeroed();
    let size = size_of::<LogicalFont>() as i32;
    unsafe {
        let object = GetCurrentObject(context, FONT);
        match GetObjectW(object, size, font.as_mut_ptr().cast()) {
            0 => Err(Failure::InvalidParameter),
            _ => Ok(font.assume_init()),
        }
    }
}

/// The pixels of a GDI bitmap: width, height and colors.
pub unsafe fn pixels(bitmap: u64) -> Result<(i32, i32, alloc::vec::Vec<u32>)> {
    /// `BITMAP`.
    #[repr(C)]
    #[derive(Default)]
    struct Bitmap {
        kind: i32,
        width: i32,
        height: i32,
        stride: i32,
        planes: u16,
        bits: u16,
        data: u64,
    }
    let mut size = Bitmap::default();
    let length = size_of::<Bitmap>() as i32;
    unsafe {
        if GetObjectW(bitmap, length, (&raw mut size).cast()) == 0 || size.width <= 0 {
            return Err(Failure::InvalidParameter);
        }
        let (width, height) = (size.width, size.height.abs());
        let mut colors = crate::codec::room(width as usize * height as usize)?;
        let mut header = Header::new(width, height);
        let context = CreateCompatibleDC(0);
        let lines = GetDIBits(
            context,
            bitmap,
            0,
            height as u32,
            colors.as_mut_ptr().cast(),
            &mut header,
            0,
        );
        DeleteDC(context);
        match lines {
            0 => Err(Failure::Win32),
            _ => Ok((width, height, colors)),
        }
    }
}

/// A GDI region made of rectangles.
pub fn region(areas: impl Iterator<Item = Area>) -> Result<u64> {
    const OR: i32 = 2;
    // SAFETY: the regions are ours.
    unsafe {
        let whole = CreateRectRgn(0, 0, 0, 0);
        if whole == 0 {
            return Err(Failure::Win32);
        }
        for area in areas {
            let part = CreateRectRgn(area.left, area.top, area.right, area.bottom);
            CombineRgn(whole, whole, part, OR);
            DeleteObject(part);
        }
        Ok(whole)
    }
}

/// The rectangles of a GDI region.
pub unsafe fn areas(region: u64) -> Result<Vec<Area>> {
    /// What `RGNDATAHEADER` measures, in numbers.
    const HEADER: usize = 8;
    // SAFETY: without a place to write, it only says what it needs.
    let size = unsafe { GetRegionData(region, 0, ptr::null_mut()) };
    if size == 0 {
        return Err(Failure::InvalidParameter);
    }
    let mut data = alloc::vec![0u32; size as usize / 4];
    // SAFETY: it fits.
    unsafe { GetRegionData(region, size, data.as_mut_ptr()) };
    let (rects, _) = data.get(HEADER..).unwrap_or_default().as_chunks::<4>();
    let area = |edges: &[u32; 4]| {
        let [left, top, right, bottom] = edges.map(|edge| edge as i32);
        Area {
            left,
            top,
            right,
            bottom,
        }
    };
    Ok(rects.iter().map(area).collect())
}

// --- Metafiles ---

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64;
    fn GetEnhMetaFileBits(metafile: u64, size: u32, target: *mut u8) -> u32;
    fn DeleteEnhMetaFile(metafile: u64) -> i32;
    fn PlayEnhMetaFile(context: u64, metafile: u64, area: *const [i32; 4]) -> i32;
    fn CreateEnhMetaFileW(
        reference: u64,
        name: *const u16,
        frame: *const [i32; 4],
        description: *const u16,
    ) -> u64;
    fn CloseEnhMetaFile(context: u64) -> u64;
    fn GdiComment(context: u64, size: u32, data: *const u8) -> i32;
    fn SetMetaFileBitsEx(size: u32, data: *const u8) -> u64;
    fn GetMetaFileBitsEx(metafile: u64, size: u32, target: *mut u8) -> u32;
    fn DeleteMetaFile(metafile: u64) -> i32;
    fn PlayMetaFile(context: u64, metafile: u64) -> i32;
    fn SetWinMetaFileBits(
        size: u32,
        data: *const u8,
        reference: u64,
        picture: *const Picture,
    ) -> u64;
    fn GetWinMetaFileBits(
        metafile: u64,
        size: u32,
        target: *mut u8,
        mode: i32,
        reference: u64,
    ) -> u32;
    fn SaveDC(context: u64) -> i32;
    fn RestoreDC(context: u64, saved: i32) -> i32;
    fn SetGraphicsMode(context: u64, mode: i32) -> i32;
    fn SetWorldTransform(context: u64, matrix: *const [f32; 6]) -> i32;
    fn ModifyWorldTransform(context: u64, matrix: *const [f32; 6], mode: u32) -> i32;
    fn SetMapMode(context: u64, mode: i32) -> i32;
    fn SetWindowOrgEx(context: u64, x: i32, y: i32, before: *mut [i32; 2]) -> i32;
    fn SetWindowExtEx(context: u64, x: i32, y: i32, before: *mut [i32; 2]) -> i32;
    fn SetViewportOrgEx(context: u64, x: i32, y: i32, before: *mut [i32; 2]) -> i32;
    fn SetViewportExtEx(context: u64, x: i32, y: i32, before: *mut [i32; 2]) -> i32;
    fn SelectClipRgn(context: u64, region: u64) -> i32;
    fn SetPolyFillMode(context: u64, mode: i32) -> i32;
    fn PolyPolygon(context: u64, points: *const [i32; 2], counts: *const i32, count: i32) -> i32;
    fn CreateSolidBrush(color: u32) -> u64;
    fn GetStockObject(which: i32) -> u64;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, operation: u32) -> i32;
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
    ) -> i32;
    fn GdiFlush() -> i32;
}

/// `METAFILEPICT`: how an old one is seen, and its size in hundredths of a millimeter.
#[repr(C)]
struct Picture {
    mode: i32,
    size: [i32; 2],
    metafile: u64,
}

/// `MM_ANISOTROPIC`: each direction has its own scale.
const FREE: i32 = 8;
/// `GM_ADVANCED`, the one that admits turns.
const ADVANCED: i32 = 2;

/// A GDI metafile, new or old, that is deleted at the end.
pub struct Handle {
    own: u64,
    is_new: bool,
}

impl Handle {
    pub fn new(own: u64, is_new: bool) -> Self {
        Self { own, is_new }
    }

    /// Now it belongs to someone else.
    pub fn give(self) -> u64 {
        core::mem::ManuallyDrop::new(self).own
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours.
        unsafe {
            match self.is_new {
                true => DeleteEnhMetaFile(self.own),
                false => DeleteMetaFile(self.own),
            }
        };
    }
}

pub fn enhanced(data: &[u8]) -> Result<Handle> {
    // SAFETY: it only reads the data.
    match unsafe { SetEnhMetaFileBits(data.len() as u32, data.as_ptr()) } {
        0 => Err(Failure::Generic),
        own => Ok(Handle::new(own, true)),
    }
}

/// First it is asked how much there is, and then for the data.
fn filled(give: impl Fn(u32, *mut u8) -> u32) -> Result<Vec<u8>> {
    let size = give(0, ptr::null_mut());
    if size == 0 {
        return Err(Failure::InvalidParameter);
    }
    let mut data = alloc::vec![0; size as usize];
    let done = give(size, data.as_mut_ptr());
    data.truncate(done as usize);
    Ok(data)
}

pub fn bytes_of(handle: u64, is_new: bool) -> Result<Vec<u8>> {
    // SAFETY: at most it writes what fits.
    filled(|size, target| unsafe {
        match is_new {
            true => GetEnhMetaFileBits(handle, size, target),
            false => GetMetaFileBitsEx(handle, size, target),
        }
    })
}

/// A new one with the drawing of an old one, which can say its place.
pub fn modern(data: &[u8], place: Option<&Place>) -> Result<Vec<u8>> {
    let picture = place.map(|place| {
        let (size, _) = place.size();
        Picture {
            mode: FREE,
            size,
            metafile: 0,
        }
    });
    let picture = picture.as_ref().map_or(ptr::null(), ptr::from_ref);
    // SAFETY: it only reads the data.
    let own = unsafe { SetWinMetaFileBits(data.len() as u32, data.as_ptr(), 0, picture) };
    if own == 0 {
        return Err(Failure::Generic);
    }
    let own = Handle::new(own, true);
    bytes_of(own.own, true)
}

/// The other way around: the data of an old one.
pub fn old_fashioned(handle: u64, mode: i32) -> Result<Vec<u8>> {
    with_screen(|screen| {
        // SAFETY: at most it writes what fits.
        filled(|size, target| unsafe { GetWinMetaFileBits(handle, size, target, mode, screen) })
    })
}

/// Does something with the context of the screen.
pub fn with_screen<T>(action: impl FnOnce(u64) -> Result<T>) -> Result<T> {
    // SAFETY: it is returned at the end.
    unsafe {
        let screen = window(0)?;
        let answer = action(screen);
        leave(0, screen);
        answer
    }
}

/// Repeats a metafile inside a rectangle of a context.
pub fn play(context: u64, data: &[u8], place: Option<&Place>, area: crate::WholeRect) -> Result {
    let crate::WholeRect {
        x,
        y,
        width,
        height,
    } = area;
    // SAFETY: the metafile is ours, and the context is left as it was.
    unsafe {
        let Some(place) = place else {
            let own = enhanced(data)?;
            PlayEnhMetaFile(context, own.own, &[x, y, x + width - 1, y + height - 1]);
            return Ok(());
        };
        let own = SetMetaFileBitsEx(data.len() as u32, data.as_ptr());
        if own == 0 {
            return Err(Failure::Generic);
        }
        let own = Handle::new(own, false);
        let [left, top, right, bottom] = { place.edges }.map(|edge| edge as i32);
        let none = ptr::null_mut();
        SaveDC(context);
        SetMapMode(context, FREE);
        SetWindowOrgEx(context, left, top, none);
        SetWindowExtEx(context, right - left, bottom - top, none);
        SetViewportOrgEx(context, x, y, none);
        SetViewportExtEx(context, width, height, none);
        PlayMetaFile(context, own.own);
        RestoreDC(context, -1);
    }
    Ok(())
}

/// How a metafile is seen in some pixels, with its opacity. GDI knows nothing about it, so it is
/// drawn over black and over white, and what changes from one to the other is what can be seen
/// through it.
pub fn seen(
    data: &[u8],
    place: Option<&Place>,
    bounds: crate::Rect,
    view: &Matrix,
    area: &Area,
) -> Result<Vec<u32>> {
    let (width, height) = (area.width() as i32, area.bottom - area.top);
    let canvas = Canvas::new(width, height)?;
    let count = width as usize * height as usize;
    let moved = view.then(&Matrix::moving(-area.left as f32, -area.top as f32));
    let corner = |x: f32, y: f32| moved.apply(crate::Point::new(x, y)).rounded();
    let [_, b, c, ..] = view.0;
    let target = if b == 0.0 && c == 0.0 {
        let (from, to) = (
            corner(bounds.x, bounds.y),
            corner(bounds.right() - 1.0, bounds.bottom() - 1.0),
        );
        crate::WholeRect {
            x: from.x,
            y: from.y,
            width: to.x - from.x + 1,
            height: to.y - from.y + 1,
        }
    } else {
        // SAFETY: the context is ours.
        unsafe {
            SetGraphicsMode(canvas.context, ADVANCED);
            SetWorldTransform(canvas.context, &moved.0);
        }
        bounds.rounded()
    };
    // SAFETY: the canvas has all those pixels.
    let pixels = unsafe { core::slice::from_raw_parts_mut(canvas.bits.cast::<u32>(), count) };
    let mut over = |back: u32| -> Result<Vec<u32>> {
        pixels.fill(back);
        play(canvas.context, data, place, target)?;
        // SAFETY: it only waits.
        unsafe { GdiFlush() };
        Ok(pixels.to_vec())
    };
    let (black, white) = (over(0)?, over(0xFF_FFFF)?);
    let colors = black.iter().zip(&white).map(|(&black, &white)| {
        let [_, red, green, blue] = black.to_be_bytes();
        let [_, r, g, b] = white.to_be_bytes();
        let through = [(r, red), (g, green), (b, blue)];
        let through = through.map(|(white, black)| white.saturating_sub(black));
        let alpha = 255 - through.into_iter().max().unwrap_or(0);
        let [red, green, blue] = [red, green, blue].map(|part| part.min(alpha));
        crate::surface::divide(u32::from_be_bytes([alpha, red, green, blue]))
    });
    Ok(colors.collect())
}

/// The measurements of a context: its dots per inch according to its size, and those it says.
pub fn dots(context: u64) -> Result<([f32; 2], [i32; 2])> {
    /// `HORZSIZE`, `HORZRES` and `LOGPIXELSX`, and the ones that go down.
    const ACROSS: [i32; 3] = [4, 8, 88];
    const DOWN: [i32; 3] = [6, 10, 90];
    // SAFETY: it only asks.
    let [across, down] =
        [ACROSS, DOWN].map(|which| which.map(|which| unsafe { GetDeviceCaps(context, which) }));
    let dots = |[millimeters, pixels, _]: [i32; 3]| pixels as f32 / (millimeters as f32 / 25.4);
    match across[0] <= 0 || down[0] <= 0 {
        true => Err(Failure::InvalidParameter),
        false => Ok(([dots(across), dots(down)], [across[2], down[2]])),
    }
}

/// The size of a context, in pixels.
pub fn size(context: u64) -> (i32, i32) {
    // SAFETY: it only asks.
    unsafe { (GetDeviceCaps(context, 8), GetDeviceCaps(context, 10)) }
}

/// Starts recording. The frame is in hundredths of a millimeter.
pub fn record(reference: u64, frame: Option<[i32; 4]>, text: &[u16]) -> Result<u64> {
    let frame = frame.as_ref().map_or(ptr::null(), ptr::from_ref);
    let text = if text.is_empty() {
        ptr::null()
    } else {
        text.as_ptr()
    };
    // SAFETY: the text ends in two zeros.
    match unsafe { CreateEnhMetaFileW(reference, ptr::null(), frame, text) } {
        0 => Err(Failure::InvalidParameter),
        context => Ok(context),
    }
}

/// Finishes recording, and gives the file.
pub fn close(context: u64) -> Result<Vec<u8>> {
    // SAFETY: the context is the one it was started with.
    match unsafe { CloseEnhMetaFile(context) } {
        0 => Err(Failure::Win32),
        own => bytes_of(Handle::new(own, true).own, true),
    }
}

pub fn comment(context: u64, data: &[u8]) -> Result {
    // SAFETY: it only reads the data.
    match unsafe { GdiComment(context, data.len() as u32, data.as_ptr()) } {
        0 => Err(Failure::Win32),
        _ => Ok(()),
    }
}

pub fn save(context: u64) {
    // SAFETY: the context is ours.
    unsafe { SaveDC(context) };
}

pub fn restore(context: u64) {
    // SAFETY: the same.
    unsafe { RestoreDC(context, -1) };
}

/// Tells a metafile that something has been drawn there, without drawing anything.
pub fn touch(context: u64, area: &Area) {
    const NOTHING: u32 = 0xAA_0029;
    let (width, height) = (area.width() as i32, area.bottom - area.top);
    // SAFETY: the context is ours.
    unsafe { PatBlt(context, area.left, area.top, width, height, NOTHING) };
}

/// Fills some polygons with a color. Their points keep sixteenths of a pixel.
pub fn polygons(
    context: u64,
    polygons: &[Vec<crate::Point>],
    is_winding: bool,
    color: u32,
    clip: Option<&Scans>,
) -> Result {
    const FINE: f32 = 16.0;
    /// `MWT_LEFTMULTIPLY` and `NULL_PEN`.
    const FIRST: u32 = 2;
    const NO_PEN: i32 = 8;
    let polygons = || polygons.iter().filter(|polygon| polygon.len() > 1);
    let points: Vec<[i32; 2]> = polygons()
        .flatten()
        .map(|point| [point.x, point.y].map(|value| crate::matrix::round(value * FINE)))
        .collect();
    let counts: Vec<i32> = polygons().map(|polygon| polygon.len() as i32).collect();
    if counts.is_empty() {
        return Ok(());
    }
    let clip = clip.map(|clip| region(clip.areas())).transpose()?;
    let [_, red, green, blue] = color.to_be_bytes();
    // SAFETY: what is created here is deleted here, and the context is left as it was.
    unsafe {
        SaveDC(context);
        if let Some(clip) = clip {
            SelectClipRgn(context, clip);
            DeleteObject(clip);
        }
        SetGraphicsMode(context, ADVANCED);
        let small = [1.0 / FINE, 0.0, 0.0, 1.0 / FINE, 0.0, 0.0];
        ModifyWorldTransform(context, &small, FIRST);
        SetPolyFillMode(context, 1 + is_winding as i32);
        let brush = CreateSolidBrush(u32::from_le_bytes([red, green, blue, 0]));
        SelectObject(context, brush);
        SelectObject(context, GetStockObject(NO_PEN));
        PolyPolygon(
            context,
            points.as_ptr(),
            counts.as_ptr(),
            counts.len() as i32,
        );
        RestoreDC(context, -1);
        DeleteObject(brush);
    }
    Ok(())
}

/// Puts some colors, multiplied by their opacity, on what there is.
pub fn blend(context: u64, area: &Area, colors: &[u32]) -> Result {
    /// `AC_SRC_ALPHA` with everything else opaque.
    const BY_PIXEL: u32 = 0x01FF_0000;
    let (width, height) = (area.width() as i32, area.bottom - area.top);
    let canvas = Canvas::new(width, height)?;
    let count = colors.len().min(width as usize * height as usize);
    // SAFETY: they fit in the canvas.
    unsafe {
        let target = canvas.bits.cast::<u32>();
        target.copy_from_nonoverlapping(colors.as_ptr(), count);
        GdiAlphaBlend(
            context,
            area.left,
            area.top,
            width,
            height,
            canvas.context,
            0,
            0,
            width,
            height,
            BY_PIXEL,
        );
    }
    Ok(())
}
