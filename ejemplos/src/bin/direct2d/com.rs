//! Calls to the objects of `d2d1.dll`, by the number of each function.

use std::ffi::c_void;
use std::sync::OnceLock;

pub type Object = u64;
pub type Point = [f32; 2];
pub type Rect = [f32; 4];
pub type Matrix = [f32; 6];
pub type Color = [f32; 4];

pub const SAME: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// A point passed by value.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Spot(pub f32, pub f32);

/// A size in pixels, also passed by value.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pixels(pub u32, pub u32);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> *const c_void;
}

/// Calls function number `$index` of an object.
macro_rules! call {
    ($object:expr, $index:expr $(, $kind:ty: $value:expr)* => $result:ty) => {{
        type Function = unsafe extern "system" fn(u64 $(, $kind)*) -> $result;
        let object: u64 = $object;
        let table = *(object as *const *const *const std::ffi::c_void);
        let function: Function = std::mem::transmute(*table.add($index));
        function(object $(, $value)*)
    }};
}

/// The same, for those that give an object in the last pointer.
macro_rules! make {
    ($object:expr, $index:expr $(, $kind:ty: $value:expr)*) => {{
        let mut made = 0;
        let status = call!($object, $index $(, $kind: $value)*, *mut u64: &mut made => i32);
        assert!(status >= 0 && made != 0, "función {}: {status:#x}", $index);
        made
    }};
}
pub(crate) use {call, make};

pub fn release(object: Object) -> u32 {
    // SAFETY: it is an object with a reference of ours.
    unsafe { call!(object, 2 => u32) }
}

/// An identifier, written as a number.
pub fn id(number: u128) -> [u8; 16] {
    let mut bytes = number.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

/// The Direct2D ones only differ in the first number.
pub fn own_id(number: u32) -> [u8; 16] {
    id((number as u128) << 96 | 0x12E2_11DC_9FED_0011_43A0_55F9)
}

/// Another interface of an object.
pub fn ask(object: Object, id: &[u8; 16]) -> Result<Object, i32> {
    let mut found = 0;
    // SAFETY: the pointers last for the whole call.
    let status = unsafe { call!(object, 0, *const [u8; 16]: id, *mut u64: &mut found => i32) };
    if status < 0 { Err(status) } else { Ok(found) }
}

fn library(name: &str) -> u64 {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: the name ends in a null.
    let library = unsafe { LoadLibraryW(name.as_ptr()) };
    assert!(library != 0, "falta la DLL");
    library
}

/// The DLL being tested: the system one, or the one specified.
pub static LIBRARY: OnceLock<String> = OnceLock::new();

/// A function of `d2d1.dll`, by its number.
pub fn numbered(number: usize) -> *const c_void {
    let name = LIBRARY.get().map_or("d2d1.dll", |name| name);
    // SAFETY: a small number is not read as a name.
    let found = unsafe { GetProcAddress(library(name), number as *const u8) };
    assert!(!found.is_null(), "falta la función {number}");
    found
}

pub fn factory() -> Object {
    type Create = unsafe extern "system" fn(u32, *const [u8; 16], u64, *mut u64) -> i32;
    let wanted = id(0x06152247_6F50_465A_9245_118BFD3B6007);
    let mut factory = 0;
    // SAFETY: it is `D2D1CreateFactory`, and the pointers last for the whole call.
    let status = unsafe {
        let create: Create = std::mem::transmute(numbered(1));
        create(0, &wanted, 0, &mut factory)
    };
    assert!(status == 0, "fábrica: {status:#x}");
    factory
}

/// The font factory of `dwrite.dll`.
pub fn letters() -> Object {
    type Create = unsafe extern "system" fn(u32, *const [u8; 16], *mut u64) -> i32;
    let wanted = id(0xB859EE5A_D838_4B5B_A2E8_1ADC7D93DB48);
    let mut factory = 0;
    // SAFETY: it is `DWriteCreateFactory`, and the pointers last for the whole call.
    let status = unsafe {
        let name = c"DWriteCreateFactory".as_ptr().cast();
        let create: Create = std::mem::transmute(GetProcAddress(library("dwrite.dll"), name));
        create(0, &wanted, &mut factory)
    };
    assert!(status == 0, "letras: {status:#x}");
    factory
}

/// With few decimals, so that both calculations give the same.
pub fn short<const N: usize>(values: [f32; N]) -> [f32; N] {
    values.map(|value| (value * 10.0).round() / 10.0 + 0.0)
}
