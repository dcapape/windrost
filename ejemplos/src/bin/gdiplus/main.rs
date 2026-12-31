//! Draws, measures texts and opens and saves images with `gdiplus.dll`, like SumatraPDF.
//!
//! `gdiplus.exe more [dll]` goes through the rest of the functions, and its reply is compared with
//! the one saved from Windows.
//!
//! `gdiplus.exe <carpeta> [dll]` uses the windrost fonts found in that folder. It only writes what
//! must give exactly the same on Windows and on windrost: smoothed edges and fractional sizes change a
//! little, and for those it only checks that they are close.

use std::ffi::c_void;
use std::process::ExitCode;
use std::sync::OnceLock;
use std::{env, fs, mem, ptr};

type Object = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Object;
    fn GetProcAddress(module: Object, name: *const u8) -> *const c_void;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: Object) -> Object;
    fn SelectObject(context: Object, object: Object) -> Object;
    fn GetPixel(context: Object, x: i32, y: i32) -> u32;
    fn SetPixel(context: Object, x: i32, y: i32, color: u32) -> u32;
    fn GetRgnBox(region: Object, rect: *mut [i32; 4]) -> i32;
}

#[macro_use]
mod macros {
    /// Calls a GDI+ function and gives its reply.
    macro_rules! call {
        ($name:ident $(, $kind:ty: $value:expr)* $(,)?) => {{
            type Function = unsafe extern "system" fn($($kind),*) -> i32;
            let function: Function = std::mem::transmute(crate::function(stringify!($name)));
            function($($value),*)
        }};
    }

    /// The same, if it has to go well.
    macro_rules! run {
        ($name:ident $($rest:tt)*) => {{
            let status = call!($name $($rest)*);
            assert!(status == 0, "{}: {status}", stringify!($name));
        }};
    }

    /// The same, for those that give something in the last pointer.
    macro_rules! get {
        ($result:ty, $name:ident $(, $kind:ty: $value:expr)* $(,)?) => {{
            let mut result: $result = std::mem::zeroed();
            run!($name $(, $kind: $value)*, *mut $result: &mut result);
            result
        }};
    }
}

mod brushes;
mod effects;
mod images;
mod metafiles;
mod paths;
mod pens;
mod saving;

mod states;

type Point = [f32; 2];
type Rect = [f32; 4];

static LIBRARY: OnceLock<usize> = OnceLock::new();

fn function(name: &str) -> *const c_void {
    let module = *LIBRARY.get().expect("sin DLL") as Object;
    // SAFETY: the name ends in zero.
    let found = unsafe { GetProcAddress(module, format!("{name}\0").as_ptr()) };
    assert!(!found.is_null(), "falta {name}");
    found
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const ARGB: i32 = 0x26_200A;
const RGB_24: i32 = 0x2_1808;
const RED: u32 = 0xFFFF_0000;

unsafe fn bitmap(width: i32, height: i32, format: i32) -> Object {
    unsafe {
        get!(Object, GdipCreateBitmapFromScan0, i32: width, i32: height, i32: 0, i32: format,
            Object: ptr::null_mut())
    }
}

unsafe fn pixel(image: Object, x: i32, y: i32) -> u32 {
    unsafe { get!(u32, GdipBitmapGetPixel, Object: image, i32: x, i32: y) }
}

unsafe fn brush(color: u32) -> Object {
    unsafe { get!(Object, GdipCreateSolidFill, u32: color) }
}

unsafe fn pen(color: u32, width: f32) -> Object {
    unsafe { get!(Object, GdipCreatePen1, u32: color, f32: width, i32: 0) }
}

unsafe fn size(image: Object) -> (u32, u32) {
    unsafe {
        (
            get!(u32, GdipGetImageWidth, Object: image),
            get!(u32, GdipGetImageHeight, Object: image),
        )
    }
}

/// A drawing in letters: each pixel, according to how much it covers.
unsafe fn show(image: Object) {
    unsafe {
        let (width, height) = size(image);
        for y in 0..height as i32 {
            let row = (0..width as i32).map(|x| match pixel(image, x, y) >> 24 {
                0 => '.',
                255 => '#',
                _ => '+',
            });
            println!("  |{}", row.collect::<String>());
        }
    }
}

unsafe fn sketch(name: &str, side: i32, paint: impl FnOnce(Object)) {
    unsafe {
        let image = bitmap(side, side, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        paint(graphics);
        println!("{name}");
        show(image);
        run!(GdipDeleteGraphics, Object: graphics);
        run!(GdipDisposeImage, Object: image);
    }
}

unsafe fn shapes() {
    unsafe {
        let red = brush(RED);
        sketch("rectángulos", 12, |graphics| {
            run!(GdipFillRectangle, Object: graphics, Object: red, f32: 1.5, f32: 1.0, f32: 4.0,
                f32: 4.0);
            run!(GdipDrawRectangle, Object: graphics, Object: pen(RED, 1.0), f32: 6.0, f32: 6.0,
                f32: 4.0, f32: 4.0);
        });
        sketch("líneas", 12, |graphics| {
            let line = |pen: Object, points: [f32; 4]| {
                let [a, b, c, d] = points;
                run!(GdipDrawLine, Object: graphics, Object: pen, f32: a, f32: b, f32: c, f32: d);
            };
            line(pen(RED, 1.0), [1.0, 1.0, 9.0, 4.0]);
            line(pen(RED, 2.0), [1.0, 8.0, 9.0, 8.0]);
            let dotted = pen(RED, 1.0);
            run!(GdipSetPenDashStyle, Object: dotted, i32: 1);
            line(dotted, [0.0, 10.0, 11.0, 10.0]);
        });
        sketch("girado un cuarto de vuelta", 10, |graphics| {
            run!(GdipTranslateWorldTransform, Object: graphics, f32: 8.0, f32: 1.0, i32: 0);
            run!(GdipRotateWorldTransform, Object: graphics, f32: 90.0, i32: 0);
            run!(GdipFillRectangleI, Object: graphics, Object: red, i32: 0, i32: 0, i32: 6,
                i32: 3);
        });
        sketch("recorte", 12, |graphics| {
            run!(GdipSetClipRectI, Object: graphics, i32: 1, i32: 1, i32: 6, i32: 6, i32: 0);
            let saved = get!(u32, GdipSaveGraphics, Object: graphics);
            run!(GdipSetClipRectI, Object: graphics, i32: 4, i32: 4, i32: 7, i32: 7, i32: 3);
            run!(GdipFillRectangleI, Object: graphics, Object: red, i32: 0, i32: 0, i32: 12,
                i32: 12);
            run!(GdipRestoreGraphics, Object: graphics, u32: saved);
            let bounds = get!([f32; 4], GdipGetClipBounds, Object: graphics);
            println!("recorte recuperado: {bounds:?}");
        });
        sketch("camino con hueco", 12, |graphics| {
            let path = get!(Object, GdipCreatePath, i32: 0);
            run!(GdipAddPathRectangleI, Object: path, i32: 1, i32: 1, i32: 10, i32: 10);
            run!(GdipAddPathRectangleI, Object: path, i32: 4, i32: 4, i32: 3, i32: 4);
            run!(GdipFillPath, Object: graphics, Object: red, Object: path);
            println!("puntos: {}", get!(i32, GdipGetPointCount, Object: path));
        });

        // Smoothed, in a place where the result is exact.
        let image = bitmap(8, 8, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        run!(GdipSetSmoothingMode, Object: graphics, i32: 4);
        run!(GdipFillRectangle, Object: graphics, Object: red, f32: 2.0, f32: 2.0, f32: 4.0,
            f32: 4.0);
        let line: Vec<u32> = (0..8).map(|x| pixel(image, x, 2) >> 24).collect();
        println!("borde suavizado: {line:?} {:#x}", pixel(image, 4, 4));
        run!(GdipGraphicsClear, Object: graphics, u32: 0x80FF_0000);
        run!(GdipSetSmoothingMode, Object: graphics, i32: 0);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(0x8000_00FF), i32: 0, i32: 0,
            i32: 4, i32: 4);
        println!("mezcla: {:#x}", pixel(image, 1, 1));
        run!(GdipSetCompositingMode, Object: graphics, i32: 1);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(0x4000_00FF), i32: 0, i32: 0,
            i32: 4, i32: 4);
        println!("sustituye: {:#x}", pixel(image, 1, 1));

        // GDI draws on the image through a borrowed context.
        let context = get!(Object, GdipGetDC, Object: graphics);
        let busy = call!(GdipFillRectangleI, Object: graphics, Object: red, i32: 0, i32: 0,
            i32: 1, i32: 1);
        SetPixel(context, 5, 5, 0x00_FF00);
        run!(GdipReleaseDC, Object: graphics, Object: context);
        println!("prestado: {busy} {:#x}", pixel(image, 5, 5));
    }
}

unsafe fn regions() {
    unsafe {
        let image = bitmap(8, 8, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        for mode in 0..6 {
            let make = |rect: [i32; 4]| get!(Object, GdipCreateRegionRectI, *const [i32; 4]: &rect);
            let (one, other) = (make([5, 5, 30, 30]), make([20, 15, 30, 30]));
            run!(GdipCombineRegionRegion, Object: one, Object: other, i32: mode);
            let mut bounds = [0f32; 4];
            run!(GdipGetRegionBounds, Object: one, Object: graphics, *mut [f32; 4]: &mut bounds);
            let handle = {
                let mut handle: Object = ptr::null_mut();
                run!(GdipGetRegionHRgn, Object: one, Object: graphics, *mut Object: &mut handle);
                handle
            };
            let mut rect = [0; 4];
            let kind = GetRgnBox(handle, &mut rect);
            println!("región {mode}: {bounds:?}, de GDI {kind} {rect:?}");
        }
        let whole = get!(Object, GdipCreateRegion);
        let mut answer = 0;
        run!(GdipIsInfiniteRegion, Object: whole, Object: graphics, *mut i32: &mut answer);
        println!("sin límites: {answer}");
    }
}

unsafe fn matrices() {
    unsafe {
        let matrix = get!(Object, GdipCreateMatrix2, f32: 2.0, f32: 0.0, f32: 0.0, f32: 4.0,
            f32: 3.0, f32: 5.0);
        let elements = |matrix: Object| get!([f32; 6], GdipGetMatrixElements, Object: matrix);
        run!(GdipTranslateMatrix, Object: matrix, f32: 1.0, f32: 1.0, i32: 0);
        println!("matriz movida antes: {:?}", elements(matrix));
        run!(GdipScaleMatrix, Object: matrix, f32: 0.5, f32: 2.0, i32: 1);
        println!("y escalada después: {:?}", elements(matrix));
        run!(GdipInvertMatrix, Object: matrix);
        println!("al revés: {:?}", elements(matrix));
        let mut points = [[1.0f32, 2.0], [-4.0, 8.0]];
        run!(GdipTransformMatrixPoints, Object: matrix, *mut [f32; 2]: points.as_mut_ptr(),
            i32: 2);
        println!("puntos: {points:?}");
    }
}

/// The windrost fonts, taken from their files.
unsafe fn collection(folder: &str) -> Object {
    unsafe {
        let collection = get!(Object, GdipNewPrivateFontCollection);
        for file in ["selawk.ttf", "selawkb.ttf", "Cousine-Regular.ttf"] {
            let path = wide(&format!("{folder}\\{file}"));
            run!(GdipPrivateAddFontFile, Object: collection, *const u16: path.as_ptr());
        }
        let count = get!(i32, GdipGetFontCollectionFamilyCount, Object: collection);
        println!("familias: {count}");
        collection
    }
}

unsafe fn texts(folder: &str) {
    unsafe {
        let collection = collection(folder);
        let family = |name: &str| {
            let name = wide(name);
            get!(Object, GdipCreateFontFamilyFromName, *const u16: name.as_ptr(),
                Object: collection)
        };
        let mut missing: Object = ptr::null_mut();
        let name = wide("No existe");
        let status = call!(GdipCreateFontFamilyFromName, *const u16: name.as_ptr(),
            Object: collection, *mut Object: &mut missing);
        println!("familia que no está: {status}");
        let image = bitmap(200, 60, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: image);
        let tight = get!(Object, GdipStringFormatGetGenericTypographic);
        for (name, size) in [("Selawik", 16.0), ("Selawik", 12.0), ("Cousine", 15.0)] {
            let family = family(name);
            let measure = |of: &str| -> u16 {
                let mut value = 0u16;
                type Function = unsafe extern "system" fn(Object, i32, *mut u16) -> i32;
                let function: Function = mem::transmute(function(of));
                assert!(function(family, 0, &mut value) == 0, "{of}");
                value
            };
            println!(
                "{name} {size}: {} {} {} {}",
                measure("GdipGetEmHeight"),
                measure("GdipGetCellAscent"),
                measure("GdipGetCellDescent"),
                measure("GdipGetLineSpacing"),
            );
            let font = get!(Object, GdipCreateFont, Object: family, f32: size, i32: 0, i32: 2);
            for text in ["Hola", "Hola que tal, mundo", "a  ", "una\ndos", ""] {
                for (kind, format) in [("ajustado", tight), ("normal", ptr::null_mut())] {
                    let units = wide(text);
                    let (area, mut bounds) = ([0f32; 4], [0f32; 4]);
                    let (mut fitted, mut lines) = (0, 0);
                    run!(GdipMeasureString, Object: graphics, *const u16: units.as_ptr(),
                        i32: -1, Object: font, *const [f32; 4]: &area, Object: format,
                        *mut [f32; 4]: &mut bounds, *mut i32: &mut fitted,
                        *mut i32: &mut lines);
                    let [_, _, width, height] = bounds;
                    println!("  {text:?} {kind}: {width:.1} {height:.1}, {fitted} en {lines}");
                }
            }
            let format = get!(Object, GdipCloneStringFormat, Object: tight);
            let ranges = [[0, 4], [5, 3], [9, 3]];
            run!(GdipSetStringFormatMeasurableCharacterRanges, Object: format, i32: 3,
                *const [i32; 2]: ranges.as_ptr());
            let regions: Vec<Object> = (0..3).map(|_| get!(Object, GdipCreateRegion)).collect();
            let (units, area) = (wide("Hola que tal, mundo"), [0f32; 4]);
            run!(GdipMeasureCharacterRanges, Object: graphics, *const u16: units.as_ptr(),
                i32: -1, Object: font, *const [f32; 4]: &area, Object: format, i32: 3,
                *const Object: regions.as_ptr());
            for region in regions {
                let mut bounds = [0f32; 4];
                run!(GdipGetRegionBounds, Object: region, Object: graphics,
                    *mut [f32; 4]: &mut bounds);
                println!("  trozo {:?}", bounds.map(f32::round));
            }
            run!(GdipGraphicsClear, Object: graphics, u32: 0);
            run!(GdipDrawString, Object: graphics, *const u16: units.as_ptr(), i32: -1,
                Object: font, *const [f32; 4]: &area, Object: tight, Object: brush(RED));
            let columns: Vec<i32> = (0..200)
                .filter(|&x| (0..60).any(|y| pixel(image, x, y) >> 24 > 128))
                .collect();
            let is_right = columns.first().is_some_and(|&x| x < 4) && columns.len() > 60;
            println!("  se dibuja: {is_right}");
        }
    }
}

/// Scale without smoothing, flip and read the pixels in another format.
unsafe fn images() {
    #[repr(C)]
    struct Data {
        width: u32,
        height: u32,
        stride: i32,
        format: i32,
        start: *mut u8,
        reserved: u64,
    }
    unsafe {
        let small = bitmap(3, 2, ARGB);
        for y in 0..2 {
            for x in 0..3 {
                let color = 0xFF00_0000 | (x as u32) << 20 | (y as u32) << 12 | 0x55;
                run!(GdipBitmapSetPixel, Object: small, i32: x, i32: y, u32: color);
            }
        }
        for kind in 0..8 {
            let copy = get!(Object, GdipCloneImage, Object: small);
            run!(GdipImageRotateFlip, Object: copy, i32: kind);
            let (width, height) = size(copy);
            let colors: Vec<String> = (0..height as i32)
                .flat_map(|y| (0..width as i32).map(move |x| (x, y)))
                .map(|(x, y)| format!("{:06x}", pixel(copy, x, y) & 0xFF_FFFF))
                .collect();
            println!("vuelta {kind}: {width}x{height} {}", colors.join(" "));
        }
        let large = bitmap(6, 4, ARGB);
        let graphics = get!(Object, GdipGetImageGraphicsContext, Object: large);
        run!(GdipSetInterpolationMode, Object: graphics, i32: 5);
        run!(GdipSetPixelOffsetMode, Object: graphics, i32: 4);
        run!(GdipDrawImageRectI, Object: graphics, Object: small, i32: 0, i32: 0, i32: 6,
            i32: 4);
        let line: Vec<String> = (0..6)
            .map(|x| format!("{:x}", pixel(large, x, 3)))
            .collect();
        println!("al doble: {}", line.join(" "));

        let mut data: Data = mem::zeroed();
        let rect = [1, 0, 2, 2];
        run!(GdipBitmapLockBits, Object: small, *const [i32; 4]: &rect, u32: 3, i32: RGB_24,
            *mut Data: &mut data);
        let bytes = std::slice::from_raw_parts_mut(data.start, data.stride as usize * 2);
        println!(
            "bloqueada: {}x{}, {} por fila, {:#x}, {:x?}",
            data.width,
            data.height,
            data.stride,
            data.format,
            &bytes[..6]
        );
        bytes[0] = 0xEE;
        run!(GdipBitmapUnlockBits, Object: small, *mut Data: &mut data);
        println!("cambiada: {:#x}", pixel(small, 1, 0));

        // To GDI and back, with a background where it is transparent.
        let faint = bitmap(2, 1, ARGB);
        run!(GdipBitmapSetPixel, Object: faint, i32: 0, i32: 0, u32: 0xFF10_2030);
        let mut handle: Object = ptr::null_mut();
        run!(GdipCreateHBITMAPFromBitmap, Object: faint, *mut Object: &mut handle,
            u32: 0xFFFF_FFFF);
        let context = CreateCompatibleDC(ptr::null_mut());
        SelectObject(context, handle);
        println!(
            "en GDI: {:#x} {:#x}",
            GetPixel(context, 0, 0),
            GetPixel(context, 1, 0)
        );
        let graphics = get!(Object, GdipCreateFromHDC, Object: context);
        run!(GdipFillRectangleI, Object: graphics, Object: brush(RED), i32: 1, i32: 0, i32: 1,
            i32: 1);
        run!(GdipDeleteGraphics, Object: graphics);
        println!("dibujado en GDI: {:#x}", GetPixel(context, 1, 0));
    }
}

/// An `IStream` that keeps in memory what is written, and gives it from wherever it is told.
#[repr(C)]
struct Memory {
    table: *const [*const c_void; 14],
    data: Vec<u8>,
    at: usize,
}

mod stream {
    use super::*;

    unsafe extern "system" fn query(
        this: *mut Memory,
        interface: *const u32,
        target: *mut Object,
    ) -> i32 {
        /// `IUnknown` and `IStream`, by the beginning of their identifier.
        const KNOWN: [u32; 2] = [0, 0xC];
        const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
        unsafe {
            let is_known = KNOWN.contains(&*interface);
            *target = if is_known {
                this.cast()
            } else {
                ptr::null_mut()
            };
            if is_known { 0 } else { NO_INTERFACE }
        }
    }

    unsafe extern "system" fn count(_: *mut Memory) -> u32 {
        1
    }

    unsafe extern "system" fn read(
        this: *mut Memory,
        target: *mut u8,
        size: u32,
        done: *mut u32,
    ) -> i32 {
        unsafe {
            let this = &mut *this;
            let rest = &this.data[this.at..];
            let count = rest.len().min(size as usize);
            target.copy_from_nonoverlapping(rest.as_ptr(), count);
            this.at += count;
            if !done.is_null() {
                *done = count as u32;
            }
            (count < size as usize) as i32
        }
    }

    unsafe extern "system" fn write(
        this: *mut Memory,
        data: *const u8,
        size: u32,
        done: *mut u32,
    ) -> i32 {
        unsafe {
            let this = &mut *this;
            let end = this.at + size as usize;
            if this.data.len() < end {
                this.data.resize(end, 0);
            }
            this.data[this.at..end]
                .copy_from_slice(std::slice::from_raw_parts(data, size as usize));
            this.at = end;
            if !done.is_null() {
                *done = size;
            }
        }
        0
    }

    unsafe extern "system" fn seek(this: *mut Memory, by: i64, from: u32, now: *mut u64) -> i32 {
        unsafe {
            let this = &mut *this;
            let start = match from {
                0 => 0,
                1 => this.at,
                _ => this.data.len(),
            };
            this.at = (start as i64 + by) as usize;
            if !now.is_null() {
                *now = this.at as u64;
            }
        }
        0
    }

    /// The rest is not needed, and it replies that it does not have it.
    unsafe extern "system" fn nothing() -> i32 {
        const NOT_IMPLEMENTED: i32 = 0x8000_4001_u32 as i32;
        NOT_IMPLEMENTED
    }

    /// `STATSTG`: 80 bytes, with the size at 16.
    unsafe extern "system" fn describe(this: *mut Memory, target: *mut u64, _: u32) -> i32 {
        unsafe {
            target.write_bytes(0, 10);
            /// `STGTY_STREAM`.
            const STREAM: u64 = 2;
            *target.add(1) = STREAM;
            *target.add(2) = (*this).data.len() as u64;
        }
        0
    }

    unsafe extern "system" fn resize(this: *mut Memory, size: u64) -> i32 {
        unsafe { (&mut *this).data.resize(size as usize, 0) };
        0
    }

    /// Passes on some bytes to another stream.
    unsafe extern "system" fn pass(
        this: *mut Memory,
        target: *mut *const [*const c_void; 5],
        size: u64,
        read: *mut u64,
        written: *mut u64,
    ) -> i32 {
        type Write = unsafe extern "system" fn(Object, *const u8, u32, *mut u32) -> i32;
        unsafe {
            let this = &mut *this;
            let rest = &this.data[this.at..];
            let count = rest.len().min(size as usize);
            let write: Write = mem::transmute((**target)[4]);
            let mut done = 0;
            let status = write(target.cast(), rest.as_ptr(), count as u32, &mut done);
            this.at += count;
            for place in [read, written] {
                if !place.is_null() {
                    *place = count as u64;
                }
            }
            status
        }
    }

    unsafe extern "system" fn commit(_: *mut Memory, _: u32) -> i32 {
        0
    }

    /// Another one with the same, starting from the same place.
    unsafe extern "system" fn copy(this: *mut Memory, target: *mut *mut Memory) -> i32 {
        unsafe {
            let other = new((*this).data.clone());
            (*other).at = (*this).at;
            *target = other;
        }
        0
    }

    pub fn new(data: Vec<u8>) -> *mut Memory {
        let nothing = nothing as *const c_void;
        let mut table = [nothing; 14];
        table[0] = query as *const c_void;
        table[1] = count as *const c_void;
        table[2] = count as *const c_void;
        table[3] = read as *const c_void;
        table[4] = write as *const c_void;
        table[5] = seek as *const c_void;
        table[6] = resize as *const c_void;
        table[7] = pass as *const c_void;
        table[8] = commit as *const c_void;
        table[12] = describe as *const c_void;
        table[13] = copy as *const c_void;
        let table = Box::leak(Box::new(table));
        Box::into_raw(Box::new(Memory { table, data, at: 0 }))
    }
}

/// A 2 by 1 GIF with two frames: red and blue, and then blue and red.
const GIF: [u8; 73] = [
    b'G', b'I', b'F', b'8', b'9', b'a', 2, 0, 1, 0, 0x80, 0, 0, 255, 0, 0, 0, 0, 255, //
    0x21, 0xFF, 11, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 3, 1, 5, 0,
    0, //
    0x21, 0xF9, 4, 0, 10, 0, 0, 0, 0x2C, 0, 0, 0, 0, 2, 0, 1, 0, 0, //
    // The codes, three bits each: clear, 0, 1 and end.
    2, 2, 0x44, 0x0A, 0, //
    0x21, 0xF9, 4, 0, 20, 0, 0, 0, 0x2C, 0, 0, 0,
];
const GIF_END: [u8; 12] = [0, 2, 0, 1, 0, 0, 2, 2, 0x0C, 0x0A, 0, 0x3B];

const TIME: [u8; 16] = [
    0x6D, 0xBD, 0xED, 0x6A, 0xB5, 0x3F, 0x8A, 0x41, 0x83, 0xA6, 0x7F, 0x45, 0x22, 0x9D, 0xC8, 0x72,
];

/// The `CLSID` of the formats only changes in one byte.
const fn encoder(number: u8) -> [u8; 16] {
    [
        number, 0xF4, 0x7C, 0x55, 0x04, 0x1A, 0xD3, 0x11, 0x9A, 0x73, 0, 0, 0xF8, 0x1E, 0xF3, 0x2E,
    ]
}

unsafe fn files() {
    unsafe {
        let image = bitmap(5, 4, ARGB);
        for at in 0..20 {
            let color = (0x1000_0000 * (at as u32 % 16)) | (0x0A_1405 * at as u32);
            run!(GdipBitmapSetPixel, Object: image, i32: at % 5, i32: at / 5, u32: color);
        }
        run!(GdipBitmapSetResolution, Object: image, f32: 200.0, f32: 100.0);
        let folder = env::temp_dir();
        for (name, number) in [("png", 6), ("bmp", 0)] {
            let class = encoder(number);
            let path = folder.join(format!("mi-os-gdiplus.{name}"));
            let wide = wide(path.to_str().expect("ruta rara"));
            run!(GdipSaveImageToFile, Object: image, *const u16: wide.as_ptr(),
                *const [u8; 16]: &class, Object: ptr::null_mut());
            let stream = stream::new(fs::read(&path).expect("no se guardó"));
            let again = get!(Object, GdipCreateBitmapFromStream, *mut Memory: stream);
            let same = (0..20).filter(|at| {
                let (x, y) = (at % 5, at / 5);
                let (one, other) = (pixel(image, x, y), pixel(again, x, y));
                // What is fully transparent has no color.
                one == other || one >> 24 == 0 && other >> 24 == 0
            });
            let across = get!(f32, GdipGetImageHorizontalResolution, Object: again);
            let down = get!(f32, GdipGetImageVerticalResolution, Object: again);
            if name == "png" {
                println!(
                    "{name}: {} iguales, {across:.0} {down:.0} ppp",
                    same.count()
                );
            } else {
                // The Windows one saves the opacity, but does not read it.
                println!("{name}: {:?}, {across:.0} {down:.0} ppp", size(again));
            }
            run!(GdipDisposeImage, Object: again);
            let _ = fs::remove_file(path);
        }
        let stream = stream::new(Vec::new());
        run!(GdipSaveImageToStream, Object: image, *mut Memory: stream,
            *const [u8; 16]: &encoder(6), Object: ptr::null_mut());
        println!("a una corriente: {:x?}", &(&(*stream).data)[..8]);

        let gif = stream::new([&GIF[..], &GIF_END[..]].concat());
        let moving = get!(Object, GdipCreateBitmapFromStream, *mut Memory: gif);
        let mut count = 0;
        run!(GdipImageGetFrameCount, Object: moving, *const [u8; 16]: &TIME,
            *mut u32: &mut count);
        for frame in 0..=count {
            let status = call!(GdipImageSelectActiveFrame, Object: moving,
                *const [u8; 16]: &TIME, u32: frame);
            println!(
                "cuadro {frame} de {count}: {status} {:#x} {:#x}",
                pixel(moving, 0, 0),
                pixel(moving, 1, 0)
            );
        }
        for id in [0x5100u32, 0x5101, 0x112] {
            let mut size = 0u32;
            let status = call!(GdipGetPropertyItemSize, Object: moving, u32: id,
                *mut u32: &mut size);
            if status != 0 {
                println!("propiedad {id:#x}: {status}");
                continue;
            }
            let mut item = vec![0u64; size.div_ceil(8) as usize];
            run!(GdipGetPropertyItem, Object: moving, u32: id, u32: size,
                *mut u64: item.as_mut_ptr());
            let value = std::slice::from_raw_parts(item[2] as *const u8, size as usize - 24);
            println!("propiedad {id:#x}: {} {value:?}", item[1] & 0xFFFF);
        }
        let mut broken: Object = ptr::null_mut();
        let status = call!(GdipCreateBitmapFromStream,
            *mut Memory: stream::new(b"esto no es una imagen".to_vec()),
            *mut Object: &mut broken);
        println!("lo que no es una imagen: {status}");
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let folder = arguments
        .first()
        .map_or(r"C:\Windows\Fonts", String::as_str);
    let library = arguments.get(1).map_or("gdiplus.dll", String::as_str);
    let fonts = arguments.get(2).map_or(r"C:\Windows\Fonts", String::as_str);
    // SAFETY: the calls carry the arguments stated in the GDI+ documentation.
    unsafe {
        let module = LoadLibraryW(wide(library).as_ptr());
        if module.is_null() {
            println!("no se puede cargar {library}");
            return ExitCode::FAILURE;
        }
        LIBRARY.get_or_init(|| module as usize);
        #[repr(C)]
        struct Input {
            version: u32,
            debug: u64,
            flags: [i32; 2],
        }
        let input = Input {
            version: 1,
            debug: 0,
            flags: [0; 2],
        };
        let mut token = 0u64;
        run!(GdiplusStartup, *mut u64: &mut token, *const Input: &input,
            Object: ptr::null_mut());
        if folder == "more" {
            brushes::lines();
            brushes::centered();
            brushes::textures();
            brushes::hatches();
            paths::curves();
            paths::parts();
            let fonts = collection(fonts);
            paths::changes(fonts);
            paths::shapes();
            pens::caps();
            pens::dashes();
            pens::compounds();
            pens::customs();
            pens::matrices();
            states::regions();
            states::clips();
            states::containers();
            states::others();
            states::letters(fonts);
            images::attributes();
            images::pieces();
            images::histograms();
            images::palettes();
            effects::parameters();
            effects::colors();
            effects::shapes();
            saving::parameters();
            saving::formats();
            saving::options_used();
            saving::pages();
            metafiles::plain_ones();
            metafiles::recorded_ones();
            metafiles::plus_ones();
            println!("gdiplus: hecho");
            return ExitCode::SUCCESS;
        }
        shapes();
        regions();
        matrices();
        texts(folder);
        images();
        files();
    }
    println!("gdiplus: hecho");
    ExitCode::SUCCESS
}
