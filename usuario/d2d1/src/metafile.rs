//! Metafiles (`ID2D1GdiMetafile`): GDI drawings saved step by step. GDI is the one that draws them.

use crate::error::TOO_LARGE;
use crate::lazy::lazy;
use crate::object::{Object, Table, method, query, release};
use crate::owned::Owned;
use crate::picture::{Cells, Picture};
use crate::types::{GDI_METAFILE, GDI_METAFILE_1, GDI_METAFILE_SINK, RESOURCE, Rect};
use crate::{E_INVALIDARG, NO_MEMORY, S_OK, give};
use alloc::vec::Vec;
use comun::window::Rect as Area;

lazy! { c"gdi32.dll":
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn CreateDIBSection(
        context: u64, info: *const [u32; 11], colors: u32, bits: *mut *mut [u8; 4], file: u64, start: u32
    ) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64;
    fn DeleteEnhMetaFile(file: u64) -> i32;
    fn PlayEnhMetaFile(context: u64, file: u64, area: *const Area) -> i32;
    fn GdiFlush() -> i32;
}

const E_FAIL: i32 = 0x8000_4005_u32 as i32;

type Metafile = Object<(Owned, Vec<u8>)>;

static TABLE: Table<8> = Table([
    query_file as *const (),
    Metafile::add_reference as *const (),
    Metafile::release as *const (),
    factory as *const (),
    stream as *const (),
    bounds as *const (),
    dpi as *const (),
    bounds as *const (),
]);

/// Reads it whole. Whether it is one is only looked at when it is used.
pub unsafe fn create(factory: &Owned, source: u64, target: *mut u64) -> i32 {
    type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
    const PIECE: usize = 1 << 16;
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if source == 0 {
            return E_INVALIDARG;
        }
        let mut data = Vec::new();
        loop {
            let (start, mut count) = (data.len(), 0);
            data.resize(start + PIECE, 0);
            let place = data[start..].as_mut_ptr();
            let status = method::<Read>(source, 3)(source, place, PIECE as u32, &mut count);
            if status < 0 {
                return status;
            }
            data.truncate(start + (count as usize).min(PIECE));
            if count == 0 {
                break;
            }
        }
        *target = Metafile::create(&TABLE, (factory.clone(), data));
    }
    S_OK
}

fn word(data: &[u8], at: usize) -> Option<i32> {
    let bytes = data.get(at..at + 4)?;
    Some(i32::from_le_bytes(bytes.try_into().ok()?))
}

/// The data of a metafile, if it is one of these and is well made.
pub unsafe fn of<'a>(file: u64) -> Result<&'a [u8], i32> {
    const SIGNATURE: i32 = 0x464D_4520;
    // SAFETY: the caller guarantees it.
    unsafe {
        if !Metafile::is(file, &TABLE) {
            return Err(E_INVALIDARG);
        }
        let data = &Metafile::at(file).data.1;
        let is_right = word(data, 0) == Some(1) && word(data, 40) == Some(SIGNATURE);
        if is_right { Ok(data) } else { Err(E_FAIL) }
    }
}

/// The dots per inch of the screen it was made for.
fn dots(data: &[u8]) -> Option<[f32; 2]> {
    let [across, down, wide, high] = [72, 76, 80, 84].map(|at| word(data, at));
    let each = |pixels: i32, millimeters: i32| pixels as f32 / (millimeters.max(1) as f32 / 25.4);
    Some([each(across?, wide?), each(down?, high?)])
}

/// The size of its frame, in the pixels of that screen.
fn frame(data: &[u8]) -> Option<[f32; 2]> {
    /// The frame is in hundredths of a millimeter.
    const INCH: f32 = 2540.0;
    let [x, y] = dots(data)?;
    let side =
        |from: usize, to: usize| Some((word(data, to)?.wrapping_sub(word(data, from)?)) as f32);
    Some([side(24, 32)? * x / INCH, side(28, 36)? * y / INCH])
}

/// What it takes up. Wherever the frame is, it starts at the corner, and the last pixel also counts.
pub fn taken(data: &[u8]) -> Option<Rect> {
    let [width, height] = frame(data)?;
    Some(Rect {
        left: 0.0,
        top: 0.0,
        right: width + 1.0,
        bottom: height + 1.0,
    })
}

/// A piece of how it looks with that many pixels in each of its own. It is drawn over black and
/// over white, and what changes from one to the other is what can be seen through it.
pub fn render(data: &[u8], cells: Cells, scale: [f32; 2]) -> Result<Picture, i32> {
    const MOST: usize = 1 << 25;
    let [across, down] = frame(data).ok_or(E_FAIL)?;
    let (width, height) = (cells.width(), cells.height());
    if cells.is_empty() {
        return Ok(Picture::new(cells));
    }
    if width.saturating_mul(height) > MOST {
        return Err(TOO_LARGE);
    }
    let area = Area {
        left: -cells.left,
        top: -cells.top,
        right: libm::roundf(across * scale[0]) as i32 - cells.left,
        bottom: libm::roundf(down * scale[1]) as i32 - cells.top,
    };
    // `BITMAPINFOHEADER`, with the first row at the top.
    let mut info = [0_u32; 11];
    info[..4].copy_from_slice(&[
        40,
        width as u32,
        (height as u32).wrapping_neg(),
        32 << 16 | 1,
    ]);
    // SAFETY: the bitmap has the size requested, and everything made here is deleted here.
    unsafe {
        let mut bits = core::ptr::null_mut();
        let context = CreateCompatibleDC(0);
        let bitmap = CreateDIBSection(context, &info, 0, &mut bits, 0, 0);
        if bitmap == 0 || bits.is_null() {
            DeleteDC(context);
            return Err(NO_MEMORY);
        }
        let before = SelectObject(context, bitmap);
        let file = SetEnhMetaFileBits(data.len() as u32, data.as_ptr());
        let pixels = core::slice::from_raw_parts_mut(bits, width * height);
        let mut over = |back: u8| {
            pixels.fill([back, back, back, 0]);
            PlayEnhMetaFile(context, file, &area);
            GdiFlush();
            pixels.to_vec()
        };
        let (black, white) = (over(0), over(255));
        if file != 0 {
            DeleteEnhMetaFile(file);
        }
        SelectObject(context, before);
        DeleteObject(bitmap);
        DeleteDC(context);
        if file == 0 {
            return Err(E_FAIL);
        }
        let colors = black.iter().zip(&white).map(|(black, white)| {
            let seen = (0..3).map(|at| white[at].saturating_sub(black[at]));
            let alpha = 255 - seen.max().unwrap_or(0);
            let [blue, green, red, _] = black.map(|part| part.min(alpha) as f32 / 255.0);
            [red, green, blue, alpha as f32 / 255.0]
        });
        Ok(Picture {
            area: cells,
            data: colors.collect(),
        })
    }
}

unsafe extern "system" fn query_file(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, GDI_METAFILE, GDI_METAFILE_1]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&Metafile::at(this).data.0, target) }
}

/// An identifier as it is given to other objects.
pub fn bytes_of(number: u128) -> [u8; 16] {
    let mut bytes = number.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// Tells its records to an object of the program (`ID2D1GdiMetafileSink`).
unsafe extern "system" fn stream(this: u64, sink: u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const [u8; 16], *mut u64) -> i32;
    type Process = unsafe extern "system" fn(u64, u32, *const u8, u32) -> i32;
    /// The type and the size of each one, which count in the size but are not told.
    const HEAD: usize = 8;
    unsafe {
        let data = match of(this) {
            Ok(data) => data,
            Err(status) => return status,
        };
        if sink == 0 {
            return E_INVALIDARG;
        }
        let mut own = 0;
        let id = bytes_of(GDI_METAFILE_SINK);
        let status = method::<Query>(sink, 0)(sink, &id, &mut own);
        if status < 0 {
            return status;
        }
        let (mut rest, mut status) = (data, S_OK);
        while let (Some(kind), Some(size)) = (word(rest, 0), word(rest, 4)) {
            let size = size as usize;
            if size < HEAD || size > rest.len() {
                break;
            }
            let (record, next) = rest.split_at(size);
            let inside = &record[HEAD..];
            let process = method::<Process>(own, 3);
            status = process(own, kind as u32, inside.as_ptr(), inside.len() as u32);
            if status < 0 {
                break;
            }
            rest = next;
        }
        release(own);
        status
    }
}

unsafe extern "system" fn bounds(this: u64, target: *mut Rect) -> i32 {
    unsafe {
        match of(this).map(taken) {
            Ok(Some(taken)) => *target = taken,
            Ok(None) => return E_FAIL,
            Err(status) => return status,
        }
    }
    S_OK
}

unsafe extern "system" fn dpi(this: u64, x: *mut f32, y: *mut f32) -> i32 {
    unsafe {
        match of(this).map(dots) {
            Ok(Some(dots)) => [*x, *y] = dots,
            Ok(None) => return E_FAIL,
            Err(status) => return status,
        }
    }
    S_OK
}
