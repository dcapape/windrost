//! `winget`, que en mi-os es Pinget. Se le pasa todo tal cual, y se arregla una diferencia: el
//! de Windows avisa con el código de que no ha encontrado nada, y Pinget solo lo escribe. Hay
//! programas, como Rustyard, que miran el código para saber si algo está instalado.

use crate::{Result, failure};
use std::io::{self, ErrorKind, IsTerminal, Read, Write};
use std::process::{Command, Stdio};

/// `APPINSTALLER_CLI_ERROR_NO_APPLICATIONS_FOUND`.
const NOTHING_FOUND: u32 = 0x8A15_0014;
/// Lo que escribe Pinget entonces, en `list` y en `search`.
const MESSAGES: [&str; 2] = [
    "No installed package found matching input criteria.",
    "No package matched the supplied query.",
];

/// Devuelve el código entero, que en `winget` no cabe en un byte.
pub fn run(arguments: &[String]) -> Result<u32> {
    let mut command = Command::new("pinget");
    command.args(arguments);
    let order = arguments.iter().find(|argument| !argument.starts_with('-'));
    let looks = order.is_some_and(|order| ["list", "ls", "search", "find"].contains(&&**order));
    // En la consola se le deja a él, que ajusta las columnas a lo que cabe.
    let watched = looks && !io::stdout().is_terminal();
    if watched {
        command.stdout(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        ErrorKind::NotFound => failure(
            1,
            "falta pinget, que viene con mi-os: gestor instalar pinget",
        ),
        _ => failure(1, format_args!("no se puede abrir pinget: {error}")),
    })?;
    let mut written = Vec::new();
    if let Some(mut output) = child.stdout.take() {
        let mut part = [0; 4096];
        while let Ok(length @ 1..) = output.read(&mut part) {
            written.extend(&part[..length]);
            // Si ya nadie lo lee, el código sigue contando.
            let _ = io::stdout().write_all(&part[..length]);
        }
        let _ = io::stdout().flush();
    }
    let code = child.wait()?.code().unwrap_or(1) as u32;
    let nothing = || {
        let written = String::from_utf8_lossy(&written);
        written
            .lines()
            .any(|line| MESSAGES.contains(&line.trim_end()))
    };
    Ok(if code == 0 && nothing() {
        NOTHING_FOUND
    } else {
        code
    })
}
