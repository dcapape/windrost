//! `gdiplus.dll` de mi-os (GDI+): rellenos, trazos, letras e imágenes con los bordes
//! suavizados, en un contexto de GDI o en un mapa de bits.
//!
//! Tiene lo que usa SumatraPDF. Faltan los degradados, las texturas, las curvas que pasan por
//! puntos, los metarchivos y casi todas las tramas; de los formatos de imagen, lee PNG, JPEG,
//! GIF, BMP y TIFF, y guarda PNG y BMP.
//!
//! Los programas de C++ no llaman a estas funciones a mano, sino desde las clases de
//! `gdiplus.h`, que solo guardan el puntero que se les da aquí.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod bitmap;
mod brush;
mod codec;
mod decode;
#[path = "../../dwrite/src/fonts.rs"]
#[allow(dead_code)]
mod faces;
mod font;
mod format;
mod gdi;
mod gif;
mod graphics;
mod matrix;
#[path = "../../dwrite/src/raster.rs"]
#[allow(dead_code)]
mod outline;
mod path;
#[path = "../../user32/src/png.rs"]
mod png;
mod properties;
mod raster;
mod region;
mod sample;
mod startup;
mod stream;
mod string;
mod surface;
#[path = "../../dwrite/src/text.rs"]
#[allow(dead_code)]
mod text;
mod tiff;

use alloc::boxed::Box;

comun::runtime!();

/// Lo que contesta `text::give`, que es de `dwrite.dll`.
const S_OK: i32 = 0;
const NO_ROOM: i32 = 0x8007_007A_u32 as i32;

/// Los `Status` de GDI+ que se usan aquí, sin el de que todo ha ido bien.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Failure {
    Generic = 1,
    InvalidParameter = 2,
    OutOfMemory = 3,
    /// Los píxeles los tiene otro: el programa, o un contexto de GDI.
    Busy = 4,
    InsufficientBuffer = 5,
    NotImplemented = 6,
    Win32 = 7,
    WrongState = 8,
    FileNotFound = 10,
    UnknownImageFormat = 13,
    FontFamilyNotFound = 14,
    PropertyNotFound = 19,
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

/// Exporta funciones de GDI+, que dentro pueden fallar con `?`.
#[macro_export]
macro_rules! api {
    ($($(#[$note:meta])* fn $name:ident($($argument:ident: $kind:ty),* $(,)?) $body:block)*) => { $(
        $(#[$note])*
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: $kind),*) -> i32 {
            #[allow(clippy::redundant_closure_call, unused_unsafe)]
            let answer: $crate::Result = (|| unsafe {
                $body
                Ok(())
            })();
            match answer {
                Ok(()) => 0,
                Err(failure) => failure as i32,
            }
        }
    )* };
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// El menor que tiene dentro todos esos puntos.
    pub fn around(points: impl Iterator<Item = Point>) -> Self {
        let mut edges: Option<[f32; 4]> = None;
        for Point { x, y } in points {
            let [left, top, right, bottom] = edges.unwrap_or([x, y, x, y]);
            edges = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
        let [left, top, right, bottom] = edges.unwrap_or_default();
        Self::new(left, top, right - left, bottom - top)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WholePoint {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct WholeRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl From<WholePoint> for Point {
    fn from(point: WholePoint) -> Self {
        Self::new(point.x as f32, point.y as f32)
    }
}

impl From<WholeRect> for Rect {
    fn from(rect: WholeRect) -> Self {
        let WholeRect {
            x,
            y,
            width,
            height,
        } = rect;
        Self::new(x as f32, y as f32, width as f32, height as f32)
    }
}

/// Lo que hay detrás de un puntero que da el programa.
unsafe fn at<'a, T>(pointer: *mut T) -> Result<&'a mut T> {
    unsafe { pointer.as_mut() }.ok_or(Failure::InvalidParameter)
}

/// Escribe una respuesta donde ha pedido el programa.
unsafe fn put<T>(target: *mut T, value: T) -> Result {
    if target.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe { target.write_unaligned(value) };
    Ok(())
}

/// Da un objeto recién hecho, que borrará el programa.
unsafe fn give<T>(target: *mut *mut T, value: T) -> Result {
    if target.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe { target.write(Box::into_raw(Box::new(value))) };
    Ok(())
}

/// Borra uno de los que se dieron.
unsafe fn discard<T>(object: *mut T) -> Result {
    if object.is_null() {
        return Err(Failure::InvalidParameter);
    }
    drop(unsafe { Box::from_raw(object) });
    Ok(())
}

/// Una lista que da el programa.
unsafe fn list<'a, T>(data: *const T, count: i32) -> Result<&'a [T]> {
    if data.is_null() || count < 0 {
        return Err(Failure::InvalidParameter);
    }
    Ok(unsafe { core::slice::from_raw_parts(data, count as usize) })
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_gdiplus(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
