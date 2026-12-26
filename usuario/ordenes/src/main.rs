//! `ordenes.exe`: las órdenes de Windows que no son un programa aparte (`dir`, `copy`,
//! `cls`…) o que mi-os llama de otra manera. Su primer argumento es la orden: en
//! `C:\Windows\System32` hay una copia de `lanzador.exe` por cada nombre, que se lo pone.
//!
//! Admiten las opciones de Windows (`/s`, `/q`) y terminan con sus mismos códigos.

mod files;
mod folders;
mod processes;
mod words;

use std::io::{self, IsTerminal, Write};
use std::process::{Command, ExitCode};
use std::{env, fmt};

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

fn print(text: fmt::Arguments) {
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
struct Failure {
    text: String,
    code: u8,
}

impl<T: fmt::Display> From<T> for Failure {
    fn from(text: T) -> Self {
        Self {
            text: text.to_string(),
            code: 1,
        }
    }
}

type Result<T = ()> = std::result::Result<T, Failure>;

fn failure(code: u8, text: impl fmt::Display) -> Failure {
    let text = text.to_string();
    Failure { text, code }
}

/// Pregunta algo y devuelve la primera letra de la respuesta, en mayúscula. Si no hay quien
/// conteste, es que no.
fn ask(question: &str) -> char {
    print(format_args!("{question} "));
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    match answer.trim().chars().next() {
        Some('y' | 'Y') => 'S',
        Some(letter) => letter.to_ascii_uppercase(),
        None => 'N',
    }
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

/// Un nombre de Windows para una app del gestor.
fn open(name: &str, app: &str, program: &str, arguments: &[String]) -> Result<u8> {
    match Command::new(program).args(arguments).status() {
        Ok(status) => Ok(status.code().unwrap_or(1) as u8),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(format!(
            "en mi-os, {name} abre {app}, que no está instalada: gestor instalar {app}"
        )
        .into()),
        Err(error) => Err(format!("no se puede abrir {program}: {error}").into()),
    }
}

fn run(order: &str, arguments: &[String]) -> Result<u8> {
    match order {
        // Hacia un archivo, Windows escribe un salto de página.
        "cls" if !io::stdout().is_terminal() => print(format_args!("\x0c")),
        "cls" | "clear" | "limpiar" => clear(),
        "copy" => files::copy(arguments)?,
        "del" | "erase" => files::delete(arguments)?,
        "dir" => folders::list(arguments)?,
        "md" => folders::create(arguments)?,
        "move" => files::transfer(arguments)?,
        "notepad" => return open(order, "edit", "edit", arguments),
        "rd" => folders::remove(arguments)?,
        "ren" | "rename" => files::rename(arguments)?,
        "taskkill" => processes::kill(arguments)?,
        "tasklist" => processes::list(arguments)?,
        "taskmgr" => return open(order, "bottom", "btm", arguments),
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

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args_os()
        .skip(1)
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let (order, arguments) = match &arguments[..] {
        [order, arguments @ ..] => (order.to_lowercase(), arguments),
        [] => (String::new(), &[][..]),
    };
    match run(&order, arguments) {
        Ok(code) => code.into(),
        Err(failure) => {
            if !failure.text.is_empty() {
                let _ = write!(io::stderr(), "{}\r\n", failure.text);
            }
            failure.code.into()
        }
    }
}
