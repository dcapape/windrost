//! The actions of WiX that run a command without its window. Nearly every package has them in a 32-bit
//! DLL, also those of 64 bits, and windrost does not run those. What they do is in their documentation,
//! and it is only this: the command comes in a property or, if it was scheduled, in its data, and
//! what it writes goes to the log.

use crate::error;
use crate::session::{Moment, Work};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

pub struct Quiet {
    line: String,
    is_logged: bool,
}

/// Whether it is a library for 32 bits.
pub fn is_32_bits(data: &[u8]) -> bool {
    const HEADER_AT: usize = 0x3C;
    const I386: [u8; 2] = [0x4C, 0x01];
    let at = data.get(HEADER_AT..HEADER_AT + 4);
    let at = at.and_then(|at| at.try_into().ok()).map(u32::from_le_bytes);
    at.and_then(|at| data.get(at as usize + 4..at as usize + 6)) == Some(&I386)
}

/// What an action of those has to run.
pub fn find(entry: &str, work: &Work) -> Option<Quiet> {
    let (name, old) = match entry {
        "WixQuietExec" => ("WixQuietExecCmdLine", "QtExecCmdLine"),
        "WixQuietExec64" => ("WixQuietExec64CmdLine", "QtExec64CmdLine"),
        "CAQuietExec" => ("QtExecCmdLine", ""),
        "CAQuietExec64" => ("QtExec64CmdLine", ""),
        "WixSilentExec" => ("WixSilentExecCmdLine", ""),
        "WixSilentExec64" => ("WixSilentExec64CmdLine", ""),
        _ => return None,
    };
    let line = match work.moment {
        Moment::Now => [name, old].map(|name| work.state.get(name)),
        _ => [work.data.as_str(), ""],
    };
    Some(Quiet {
        line: line.into_iter().find(|line| !line.is_empty())?.into(),
        is_logged: !entry.starts_with("WixSilent"),
    })
}

/// Runs it until it ends. It gives its code, and what it has to say.
pub fn run(quiet: &Quiet) -> (u32, Vec<String>) {
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut log = vec![format!("  {}", quiet.line)];
    let Some((program, arguments)) = crate::engine::split_program(&quiet.line) else {
        return (error::INSTALL_FAILURE, log);
    };
    let mut command = Command::new(crate::engine::existing(program));
    command.raw_arg(arguments).creation_flags(NO_WINDOW);
    command.stdin(Stdio::null());
    let code = match command.output() {
        Ok(output) => {
            if quiet.is_logged {
                for text in [&output.stdout, &output.stderr] {
                    let text = String::from_utf8_lossy(text);
                    let lines = text.lines().filter(|line| !line.trim().is_empty());
                    log.extend(lines.map(|line| format!("    {line}")));
                }
            }
            match output.status.success() {
                true => error::SUCCESS,
                false => error::INSTALL_FAILURE,
            }
        }
        Err(problem) => {
            log.push(format!("    {problem}"));
            error::INSTALL_FAILURE
        }
    };
    (code, log)
}
