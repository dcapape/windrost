//! The Windows commands that are not a separate program (`dir`, `copy`, `cls`…) or that windrost names
//! differently, and some of its own, such as `autoria`. They are used by `ordenes.exe` and
//! `cmd.exe`.
//!
//! They accept the Windows options (`/s`, `/q`) and end with the same codes.

pub mod accounts;
pub mod authors;
pub mod descriptor;
pub mod devices;
pub mod drivers;
pub mod elevation;
pub mod events;
mod files;
pub mod firewall;
pub mod folders;
pub mod help;
pub mod language;
pub mod line;
pub mod manager;
pub mod manifest;
pub mod net_api;
pub mod network;
pub mod pages;
pub mod processes;
pub mod regfile;
pub mod registry;
mod runas;
pub mod secret;
pub mod security_screen;
pub mod services;
pub mod sign_in;
mod sudo;
pub mod tasks;
pub mod who;
pub mod winget;
pub mod wlan;
pub mod words;

pub use processes::version;

use std::fmt;
use std::fs::File;
use std::io::{self, IsTerminal, Read};
use std::mem::ManuallyDrop;
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle};
use std::process::Command;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn GetConsoleMode(console: usize, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: usize, mode: u32) -> i32;
}

/// Writes a line. If nobody is going to read it, as in `dir | head -1`, there is nothing more to
/// do.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => { $crate::print(format_args!("{}\r\n", format_args!($($arg)*))) };
}

pub fn print(text: fmt::Arguments) {
    if pages::write(&mut io::stdout(), &text.to_string()).is_err() {
        std::process::exit(1);
    }
}

/// The output for bytes, which a console understands according to its code page.
pub fn raw_output() -> File {
    match io::stdout().as_handle().try_clone_to_owned() {
        Ok(handle) => handle.into(),
        Err(_) => std::process::exit(1),
    }
}

/// What fails and the code the command ends with.
pub struct Failure {
    pub text: String,
    pub code: u8,
}

impl<T: fmt::Display> From<T> for Failure {
    fn from(text: T) -> Self {
        Self {
            text: text.to_string(),
            code: 1,
        }
    }
}

pub type Result<T = ()> = std::result::Result<T, Failure>;

pub fn failure(code: u8, text: impl fmt::Display) -> Failure {
    let text = text.to_string();
    Failure { text, code }
}

/// Asks something and returns the first letter of the answer, in uppercase. If there is nobody to
/// answer, it is a no.
fn ask(question: &str) -> char {
    ask_letter(&format!("{question} "))
}

/// The same, without adding a space to the question.
pub fn ask_letter(question: &str) -> char {
    print(format_args!("{question}"));
    let answer = read_line().unwrap_or_default();
    match answer.trim().chars().next() {
        Some('y' | 'Y') => 'S',
        Some(letter) => letter.to_ascii_uppercase(),
        None => 'N',
    }
}

pub fn confirm(question: &str) -> bool {
    ask_letter(question) == 'S'
}

/// Reads a line without its ending, or `None` if there are no more. It reads nothing of what comes
/// after: it may be for the next program.
pub fn read_line() -> Option<String> {
    let input = io::stdin();
    let mut line = Vec::new();
    if input.is_terminal() {
        let mut text = String::new();
        input.read_line(&mut text).ok().filter(|&count| count > 0)?;
        return Some(text.trim_end_matches(['\r', '\n']).to_owned());
    } else {
        // SAFETY: it is the input of the process, which is not closed at the end.
        let mut file = ManuallyDrop::new(unsafe { File::from_raw_handle(input.as_raw_handle()) });
        let mut byte = [0];
        while !line.ends_with(b"\n") && file.read(&mut byte).is_ok_and(|count| count > 0) {
            line.push(byte[0]);
        }
    }
    if line.is_empty() {
        return None;
    }
    let line = pages::decode(&line);
    Some(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Clears the screen and whatever has scrolled off the top.
fn clear() {
    const PROCESSED: u32 = 1;
    const TERMINAL: u32 = 4;
    let mut mode = 0;
    // SAFETY: the pointer is valid during the call. If the output is not a console, they do
    // nothing.
    let output = unsafe {
        let output = GetStdHandle(-11_i32 as u32);
        // Without requesting it, the console would show these codes as is.
        if GetConsoleMode(output, &mut mode) != 0 {
            SetConsoleMode(output, mode | PROCESSED | TERMINAL);
        }
        output
    };
    print(format_args!("\x1b[H\x1b[2J\x1b[3J"));
    if mode != 0 {
        // SAFETY: it leaves it as it was.
        unsafe { SetConsoleMode(output, mode) };
    }
}

/// A Windows name for a `gestor` app: the first of `apps`, each with its program, that is
/// installed.
fn open(name: &str, apps: &[(&str, &str)], arguments: &[String]) -> Result<u8> {
    for (_, program) in apps {
        match Command::new(program).args(arguments).status() {
            Ok(status) => return Ok(status.code().unwrap_or(1) as u8),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("no se puede abrir {program}: {error}").into()),
        }
    }
    let app = apps[0].0;
    Err(
        format!("en windrost, {name} abre {app}, que no está instalada: gestor install {app}")
            .into(),
    )
}

/// Runs a command and returns its code.
pub fn run(order: &str, arguments: &[String]) -> Result<u8> {
    if arguments.iter().any(|argument| argument == "/?") && help::show(order) {
        return Ok(0);
    }
    match order {
        "autoria" => authors::list(arguments)?,
        // To a file, Windows writes a form feed.
        "cls" if !io::stdout().is_terminal() => print(format_args!("\x0c")),
        "cls" | "clear" | "limpiar" => clear(),
        "copy" => files::copy(arguments)?,
        "del" | "erase" => files::delete(arguments)?,
        "dir" => folders::list(arguments)?,
        "md" | "mkdir" => folders::create(arguments)?,
        "move" => files::transfer(arguments)?,
        "notepad" => {
            return open(
                order,
                &[("notepad0", "notepad0"), ("edit", "edit")],
                arguments,
            );
        }
        "rd" | "rmdir" => folders::remove(arguments)?,
        "ren" | "rename" => files::rename(arguments)?,
        "runas" => runas::run(arguments)?,
        "sudo" => return sudo::run(arguments),
        "taskkill" => processes::kill(arguments)?,
        "tasklist" => processes::list(arguments)?,
        "taskmgr" => {
            return open(
                order,
                &[
                    ("taskman", "taskman"),
                    // The one that comes with windrost, which is not in `PATH`.
                    ("taskman", r"C:\Windows\Taskman\taskman.exe"),
                    ("bottom", "btm"),
                ],
                arguments,
            );
        }
        "type" => files::show(arguments)?,
        "ver" => {
            let (major, minor, build) = processes::version();
            let own = env!("CARGO_PKG_VERSION");
            say!("");
            say!("windrost {own} [Versión {major}.{minor}.{build}]");
        }
        "where" => files::find(arguments)?,
        _ => return Err(format!("«{order}» no es una orden de ordenes.exe").into()),
    }
    Ok(0)
}

/// Shows the failure, if there is one, and returns the code.
pub fn report(result: Result<u8>) -> u8 {
    result.unwrap_or_else(|failure| {
        if !failure.text.is_empty() {
            let _ = pages::write(&mut io::stderr(), &format!("{}\r\n", failure.text));
        }
        failure.code
    })
}
