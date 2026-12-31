//! `sudo`: opens a program with the rights of an administrator, after asking the user. It has the
//! options of the one of Windows, except for `--inline`: any program can type in this console, and
//! it would be typing for one that can do everything.

use crate::elevation::{is_elevated, open, quoted, wait};
use crate::{Result, failure};

const USAGE: &str = "\
Usage: sudo [OPTIONS] [COMMANDLINE]...\r
\r
Options:\r
  -N, --new-window       Use a new window for the command (default).\r
  -D, --disable-input    Run in the current terminal, with input to the target application disabled\r
  -h, --help             Print help";

pub fn run(arguments: &[String]) -> Result<u8> {
    const CANCELLED: i32 = 1223;
    let mut in_this_console = false;
    let mut rest = arguments;
    while let Some((option, others)) = rest
        .split_first()
        .filter(|(first, _)| first.starts_with('-'))
    {
        match option.as_str() {
            "-N" | "--new-window" => in_this_console = false,
            "-D" | "--disable-input" => in_this_console = true,
            "-h" | "--help" => {
                crate::say!("{USAGE}");
                return Ok(0);
            }
            "--inline" => {
                let text = "Error: --inline is not supported: any program could type in this \
                    console. Use --disable-input";
                return Err(failure(1, text));
            }
            _ => {
                return Err(failure(
                    1,
                    format!("Error: unknown option {option}\r\n\r\n{USAGE}"),
                ));
            }
        }
        rest = others;
    }
    if rest.is_empty() {
        return Err(failure(1, USAGE));
    }
    let line: Vec<String> = rest.iter().map(|word| quoted(word)).collect();
    let process = open(&line.join(" "), in_this_console).map_err(|error| {
        failure(
            1,
            match error.raw_os_error() {
                Some(CANCELLED) => "Operation was cancelled by the user".into(),
                _ => format!("Error: {}", crate::line::explain(&error)),
            },
        )
    })?;
    // In its own window it is on its own, unless nothing had to be asked for.
    match in_this_console || is_elevated() {
        true => Ok(u8::try_from(wait(&process)).unwrap_or(1)),
        false => Ok(0),
    }
}
