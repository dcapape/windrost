//! `gdiplus.dll` of windrost (GDI+): fills, strokes, text and images with antialiased edges, in a GDI
//! context, in a bitmap or in a metafile.
//!
//! It has all the documented functions. The colors always have 8 bits per channel: the formats of 48
//! and 64 bits are missing, and so are 16-bit grays. It reads PNG, JPEG, GIF, BMP, TIFF, icons and
//! metafiles, and saves all of them but icons.
//!
//! C++ programs do not call these functions by hand, but from the classes in `gdiplus.h`, which
//! only store the pointer they are given here.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

extern crate alloc;

mod attributes;
mod bitmap;
mod brush;
mod caps;
mod codec;
mod container;
mod convert;
mod curves;
mod decode;
mod driver;
mod effects;
mod faces;
mod fax;
#[path = "../../gdi32/src/folder.rs"]
mod folder;
mod font;
mod format;
mod gdi;
mod gif;
mod gradient;
mod graphics;
mod icon;
mod jpeg;
mod matrix;
mod metafile;
mod objects;
#[path = "../../dwrite/src/raster.rs"]
#[allow(dead_code)]
mod outline;
mod pages;
mod path;
mod pen;
mod player;
#[path = "../../user32/src/png.rs"]
mod png;
mod properties;
mod raster;
mod recorder;
mod records;
mod region;
mod sample;
mod saving;
mod scans;
mod startup;
mod stream;
mod string;
mod stroke;
mod surface;
#[path = "../../dwrite/src/text.rs"]
#[allow(dead_code)]
mod text;
mod texture;
#[path = "../../dwrite/src/thick.rs"]
mod thick;
mod tiff;
mod walk;
mod warp;

use alloc::boxed::Box;

comun::runtime!();

/// What `text::give`, which belongs to `dwrite.dll`, answers.
const S_OK: i32 = 0;
const NO_ROOM: i32 = 0x8007_007A_u32 as i32;

/// The GDI+ `Status` values used here, without the one for success.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum Failure {
    Generic = 1,
    InvalidParameter = 2,
    OutOfMemory = 3,
    /// Someone else has the pixels: the program, or a GDI context.
    Busy = 4,
    InsufficientBuffer = 5,
    NotImplemented = 6,
    Win32 = 7,
    WrongState = 8,
    /// The program has asked to stop.
    Aborted = 9,
    FileNotFound = 10,
    UnknownImageFormat = 13,
    FontFamilyNotFound = 14,
    PropertyNotFound = 19,
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

/// Exports GDI+ functions, which can fail inside with `?`.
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

    /// The smallest one that has all those points inside.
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

impl From<Point> for WholePoint {
    fn from(point: Point) -> Self {
        Self {
            x: matrix::round(point.x),
            y: matrix::round(point.y),
        }
    }
}

impl Point {
    /// To the nearest whole numbers.
    pub fn rounded(self) -> WholePoint {
        self.into()
    }
}

impl Rect {
    /// To the nearest whole numbers, each of the four.
    pub fn rounded(self) -> WholeRect {
        WholeRect {
            x: matrix::round(self.x),
            y: matrix::round(self.y),
            width: matrix::round(self.width),
            height: matrix::round(self.height),
        }
    }
}

/// What is behind a pointer given by the program.
unsafe fn at<'a, T>(pointer: *mut T) -> Result<&'a mut T> {
    unsafe { pointer.as_mut() }.ok_or(Failure::InvalidParameter)
}

/// Writes an answer where the program has asked.
unsafe fn put<T>(target: *mut T, value: T) -> Result {
    if target.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe { target.write_unaligned(value) };
    Ok(())
}

/// Gives a newly made object, which the program will delete.
unsafe fn give<T>(target: *mut *mut T, value: T) -> Result {
    if target.is_null() {
        return Err(Failure::InvalidParameter);
    }
    unsafe { target.write(Box::into_raw(Box::new(value))) };
    Ok(())
}

/// Deletes one of those that were given.
unsafe fn discard<T>(object: *mut T) -> Result {
    if object.is_null() {
        return Err(Failure::InvalidParameter);
    }
    drop(unsafe { Box::from_raw(object) });
    Ok(())
}

/// A list given by the program.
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
