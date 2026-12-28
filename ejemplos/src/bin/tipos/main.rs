//! Bibliotecas de tipos. Con `leer` y un archivo, escribe todo lo que dicen de él las
//! funciones de `oleaut32`, para compararlo con Windows; no registra nada. Con `crear`, hace
//! una con un poco de todo, y con `llamar`, usa objetos por el nombre de sus funciones.
//! Con `todo`, lo hace todo seguido.
//! `imagenes` y `valores` prueban lo demás que hay en `oleaut32`: `OleLoadPicture`, los
//! formatos de Visual Basic y las conversiones.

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

/// Un texto de los de COM, que se suelta al leerlo.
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

/// Una función de un objeto de COM, por su lugar en la tabla. Quien llama dice cuál es.
pub(crate) unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    const { assert!(size_of::<F>() == 8) };
    unsafe { std::mem::transmute_copy(&*(*(object as *const *const u64)).add(index)) }
}

/// Llama a una función de un objeto de COM en la que todo son números o direcciones.
#[macro_export]
macro_rules! call {
    ($object:expr, $index:expr $(, $argument:expr)*) => {{
        type Function = unsafe extern "system" fn(u64 $(, $crate::call!(@kind $argument))*) -> i32;
        let object: u64 = $object;
        $crate::method::<Function>(object, $index)(object $(, $crate::number($argument))*)
    }};
    (@kind $argument:expr) => { u64 };
}

/// Lo que vale como argumento de una función de COM.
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

/// Lee un campo de una estructura.
pub(crate) unsafe fn field<T: Copy>(address: u64, at: usize) -> T {
    unsafe { ((address as usize + at) as *const T).read_unaligned() }
}

/// El idioma de los números y las fechas: el de Estados Unidos, que es el de mi-os.
pub const ENGLISH: u32 = 0x409;

/// Todo, que es lo que se compara con lo que contesta Windows.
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
    // SAFETY: cada parte cumple lo que piden las funciones a las que llama.
    unsafe {
        match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["leer", files @ ..] => files.iter().for_each(|file| read::run(file)),
            ["crear", file] => create::run(file),
            ["llamar", file] => invoke::run(file),
            ["todo"] => everything(),
            ["imagenes"] => images::run(),
            ["valores"] => values::run(),
            ["estilos"] => values::run_local(),
            _ => println!(
                "Uso: tipos.exe todo | leer <archivos> | crear <archivo> | llamar <archivo> | imagenes | valores | estilos"
            ),
        }
    }
}
