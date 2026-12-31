//! `winget`, which in windrost is Pinget. Everything is passed to it as is, and one difference is
//! fixed: the Windows one reports through its code that it has found nothing, and Pinget only
//! writes it. There are programs, such as Rustyard, that look at the code to know whether something
//! is installed.

use crate::{Result, failure};
use std::io::{self, ErrorKind, IsTerminal, Read, Write};
use std::process::{Command, Stdio};

/// `APPINSTALLER_CLI_ERROR_NO_APPLICATIONS_FOUND`.
const NOTHING_FOUND: u32 = 0x8A15_0014;
/// What Pinget writes then, in `list` and in `search`.
const MESSAGES: [&str; 2] = [
    "No installed package found matching input criteria.",
    "No package matched the supplied query.",
];

/// Returns the whole code, which in `winget` does not fit in a byte.
pub fn run(arguments: &[String]) -> Result<u32> {
    let mut command = Command::new("pinget");
    command.args(arguments);
    let order = arguments.iter().find(|argument| !argument.starts_with('-'));
    let looks = order.is_some_and(|order| ["list", "ls", "search", "find"].contains(&&**order));
    // On the console it is left to Pinget, which adjusts the columns to what fits.
    let watched = looks && !io::stdout().is_terminal();
    if watched {
        command.stdout(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        ErrorKind::NotFound => failure(
            1,
            "falta pinget, que viene con windrost: gestor install pinget",
        ),
        _ => failure(1, format_args!("no se puede abrir pinget: {error}")),
    })?;
    let mut written = Vec::new();
    if let Some(mut output) = child.stdout.take() {
        let mut part = [0; 4096];
        while let Ok(length @ 1..) = output.read(&mut part) {
            written.extend(&part[..length]);
            // If nobody reads it any more, the code still counts.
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
