//! Las órdenes de Windows que no son un programa aparte (`dir`, `copy`, `cls`…) o que
//! mi-os llama de otra manera, y alguna propia, como `autoria`. Las usan `ordenes.exe` y `cmd.exe`.
//!
//! Admiten las opciones de Windows (`/s`, `/q`) y terminan con sus mismos códigos.

pub mod authors;
mod files;
pub mod folders;
mod processes;
pub mod regfile;
pub mod registry;
pub mod winget;
pub mod words;

use std::fmt;
use std::fs::File;
use std::io::{self, IsTerminal, Read, Write};
use std::mem::ManuallyDrop;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::process::Command;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn GetConsoleMode(console: usize, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: usize, mode: u32) -> i32;
}

/// Escribe una línea. Si nadie la va a leer, como en `dir | head -1`, no hay más que hacer.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => { $crate::print(format_args!("{}\r\n", format_args!($($arg)*))) };
}

pub fn print(text: fmt::Arguments) {
    let mut output = io::stdout();
    if output
        .write_all(text.to_string().as_bytes())
        .and_then(|()| output.flush())
        .is_err()
    {
        std::process::exit(1);
    }
}

/// Lo que falla y el código con el que termina la orden.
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

/// Pregunta algo y devuelve la primera letra de la respuesta, en mayúscula. Si no hay quien
/// conteste, es que no.
fn ask(question: &str) -> char {
    ask_letter(&format!("{question} "))
}

/// Lo mismo, sin añadir un espacio a la pregunta.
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

/// Lee una línea sin su final, o `None` si ya no hay más. No lee nada de lo que venga
/// después: puede ser para el siguiente programa.
pub fn read_line() -> Option<String> {
    let input = io::stdin();
    let mut line = Vec::new();
    if input.is_terminal() {
        let mut text = String::new();
        input.read_line(&mut text).ok()?;
        line = text.into_bytes();
    } else {
        // SAFETY: es la entrada del proceso, que no se cierra al acabar.
        let mut file = ManuallyDrop::new(unsafe { File::from_raw_handle(input.as_raw_handle()) });
        let mut byte = [0];
        while !line.ends_with(b"\n") && file.read(&mut byte).is_ok_and(|count| count > 0) {
            line.push(byte[0]);
        }
    }
    if line.is_empty() {
        return None;
    }
    let line = String::from_utf8_lossy(&line);
    Some(line.trim_end_matches(['\r', '\n']).to_owned())
}

/// Borra la pantalla y lo que se haya ido por arriba.
fn clear() {
    const PROCESSED: u32 = 1;
    const TERMINAL: u32 = 4;
    let mut mode = 0;
    // SAFETY: el puntero es válido durante la llamada. Si la salida no es una consola, no
    // hacen nada.
    let output = unsafe {
        let output = GetStdHandle(-11_i32 as u32);
        // Sin pedirlo, la consola enseñaría estos códigos tal cual.
        if GetConsoleMode(output, &mut mode) != 0 {
            SetConsoleMode(output, mode | PROCESSED | TERMINAL);
        }
        output
    };
    print(format_args!("\x1b[H\x1b[2J\x1b[3J"));
    if mode != 0 {
        // SAFETY: la deja como estaba.
        unsafe { SetConsoleMode(output, mode) };
    }
}

/// Un nombre de Windows para una app del gestor: la primera de `apps`, cada una con su
/// programa, que esté instalada.
fn open(name: &str, apps: &[(&str, &str)], arguments: &[String]) -> Result<u8> {
    for (_, program) in apps {
        match Command::new(program).args(arguments).status() {
            Ok(status) => return Ok(status.code().unwrap_or(1) as u8),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("no se puede abrir {program}: {error}").into()),
        }
    }
    let app = apps[0].0;
    Err(format!("en mi-os, {name} abre {app}, que no está instalada: gestor instalar {app}").into())
}

/// Hace una orden y devuelve su código.
pub fn run(order: &str, arguments: &[String]) -> Result<u8> {
    match order {
        "autoria" => authors::list(arguments)?,
        // Hacia un archivo, Windows escribe un salto de página.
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
        "taskkill" => processes::kill(arguments)?,
        "tasklist" => processes::list(arguments)?,
        "taskmgr" => {
            return open(
                order,
                &[
                    ("taskman", "taskman"),
                    // El que viene con mi-os, que no está en el `PATH`.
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
            say!("mi-os {own} [Versión {major}.{minor}.{build}]");
        }
        "where" => files::find(arguments)?,
        _ => return Err(format!("«{order}» no es una orden de ordenes.exe").into()),
    }
    Ok(0)
}

/// Enseña el fallo, si lo hay, y devuelve el código.
pub fn report(result: Result<u8>) -> u8 {
    result.unwrap_or_else(|failure| {
        if !failure.text.is_empty() {
            let _ = write!(io::stderr(), "{}\r\n", failure.text);
        }
        failure.code
    })
}
