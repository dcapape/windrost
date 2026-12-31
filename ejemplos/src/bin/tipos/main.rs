//! Type libraries. With `read` and a file, it writes everything the `oleaut32` functions say about
//! it, to compare it with Windows; it registers nothing. With `create`, it makes one with a bit of
//! everything, and with `call`, it uses objects by the name of their functions. With `all`, it does
//! everything in sequence. `images` and `values` test the rest in `oleaut32`: `OleLoadPicture`, the
//! Visual Basic formats and the conversions.

mod create;
mod images;
mod invoke;
mod read;
mod values;

pub use std::ptr::{null, null_mut};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysFreeString(text: *const u16);
    fn SysStringLen(text: *const u16) -> u32;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A COM string, which is freed when read.
pub(crate) unsafe fn take(text: *const u16) -> Option<String> {
    if text.is_null() {
        return None;
    }
    unsafe {
        let length = SysStringLen(text) as usize;
        let read = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        SysFreeString(text);
        Some(read)
    }
}

/// A function of a COM object, by its place in the table. The caller says which one it is.
pub(crate) unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    unsafe { std::mem::transmute_copy(&*(*(object as *const *const u64)).add(index)) }
}

/// Calls a function of a COM object in which everything is numbers or addresses.
#[macro_export]
macro_rules! call {
    ($object:expr, $index:expr $(, $argument:expr)*) => {{
        type Function = unsafe extern "system" fn(u64 $(, $crate::call!(@kind $argument))*) -> i32;
        let object: u64 = $object;
        $crate::method::<Function>(object, $index)(object $(, $crate::number($argument))*)
    }};
    (@kind $argument:expr) => { u64 };
}

/// What can be an argument of a COM function.
pub trait Argument {
    fn number(self) -> u64;
}

macro_rules! numbers {
    ($($kind:ty)*) => { $(impl Argument for $kind {
        fn number(self) -> u64 {
            self as u64
        }
    })* };
}

numbers! { u8 u16 u32 u64 i32 usize }

impl<T> Argument for &mut T {
    fn number(self) -> u64 {
        &raw mut *self as u64
    }
}

impl<T> Argument for *const T {
    fn number(self) -> u64 {
        self as u64
    }
}

pub fn number(argument: impl Argument) -> u64 {
    argument.number()
}

pub(crate) unsafe fn release(object: u64) {
    unsafe { call!(object, 2) };
}

/// Reads a field of a structure.
pub(crate) unsafe fn field<T: Copy>(address: u64, at: usize) -> T {
    unsafe { ((address as usize + at) as *const T).read_unaligned() }
}

/// The language of numbers and dates: that of the United States, which is the one windrost uses.
pub const ENGLISH: u32 = 0x409;

/// Everything, which is what is compared with what Windows answers.
unsafe fn everything() {
    let file = std::env::temp_dir().join("tipos.tlb");
    let file = file.to_string_lossy();
    unsafe {
        create::run(&file);
        read::run(&file);
        invoke::run(&file);
        images::run();
        values::run();
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // SAFETY: each part meets the requirements of the functions it calls.
    unsafe {
        match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["read", files @ ..] => files.iter().for_each(|file| read::run(file)),
            ["create", file] => create::run(file),
            ["call", file] => invoke::run(file),
            ["all"] => everything(),
            ["images"] => images::run(),
            ["values"] => values::run(),
            ["styles"] => values::run_local(),
            _ => println!(
                "Uso: tipos.exe all | read <archivos> | create <archivo> | call <archivo> | images | values | styles"
            ),
        }
    }
}
