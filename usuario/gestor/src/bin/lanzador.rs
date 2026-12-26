//! `lanzador.exe`: el gestor pone en `C:\Apps\bin` una copia por cada orden, con el
//! nombre de la orden, para que se encuentre desde cualquier sitio. Al final de la
//! copia va el programa que abre y, si hace falta, su primer argumento (`ls`). En
//! `C:\Windows\System32` hay otras, con los nombres que tienen en Windows algunas órdenes.

#![no_std]
#![no_main]

extern crate alloc;

#[path = "../shortcut.rs"]
mod shortcut;
#[path = "../system.rs"]
#[allow(dead_code)]
mod system;

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

comun::runtime!();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> u64;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
}

pub struct Error(String);

impl<T: core::fmt::Display> From<T> for Error {
    fn from(error: T) -> Self {
        Self(alloc::string::ToString::to_string(&error))
    }
}

pub type Result<T = ()> = core::result::Result<T, Error>;

pub fn reserve(size: usize) -> Result<Vec<u8>> {
    Ok(Vec::with_capacity(size))
}

/// Las interrupciones del teclado son para el programa que se abre.
extern "system" fn ignore(_event: u32) -> i32 {
    1
}

/// Avisa de un fallo, sin mezclarlo con la salida de la app.
fn complain(text: &str) {
    let text = alloc::format!("Error: {text}\r\n");
    // SAFETY: el texto es válido durante la llamada.
    unsafe {
        let errors = GetStdHandle(-12_i32 as u32);
        WriteFile(errors, text.as_ptr(), text.len() as u32, ptr::null_mut(), 0);
    }
}

fn run() -> Result<u32> {
    let own = system::read(&system::own_path())?;
    let target = shortcut::target(&own).ok_or("solo sirve copiado por el gestor de apps")?;
    // SAFETY: la función está siempre disponible.
    unsafe { SetConsoleCtrlHandler(ignore, 1) };
    let line = system::command_line();
    let (_, typed) = system::split_word(&line);
    let argument = target.argument.unwrap_or_default();
    system::run(
        &target.program,
        alloc::format!("{argument} {typed}").trim_start(),
    )
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    system::exit(match run() {
        Ok(code) => code,
        Err(error) => {
            complain(&error.0);
            // Lo que devuelven los intérpretes cuando no encuentran una orden.
            127
        }
    })
}
