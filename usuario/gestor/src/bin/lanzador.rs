//! `lanzador.exe`: `gestor` puts a copy in its `bin` folder for each command, with the name of the
//! command, so that it can be found from anywhere. The end of the copy holds the program it opens
//! and, if needed, its first argument (`ls`). There are others in `C:\Windows\System32`, with the
//! names some commands have in Windows.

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

/// Keyboard interrupts are for the program being opened.
extern "system" fn ignore(_event: u32) -> i32 {
    1
}

/// Reports a failure, without mixing it with the output of the app.
fn complain(text: &str) {
    let text = alloc::format!("Error: {text}\r\n");
    // SAFETY: the text is valid during the call.
    unsafe {
        let errors = GetStdHandle(-12_i32 as u32);
        WriteFile(errors, text.as_ptr(), text.len() as u32, ptr::null_mut(), 0);
    }
}

fn run() -> Result<u32> {
    let own = system::read(&system::own_path())?;
    let target = shortcut::target(&own).ok_or("solo sirve copiado por el gestor de apps")?;
    // SAFETY: the function is always available.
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
            // What shells return when they cannot find a command.
            127
        }
    })
}
