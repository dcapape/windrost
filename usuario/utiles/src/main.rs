//! `utiles.exe`: the commands that on Windows are programs of their own and deal with text, files
//! and the system: `findstr`, `xcopy`, `robocopy`… Those of the network are in `redes.exe`.
//!
//! As with `ordenes.exe`, in `C:\Windows\System32` there is a copy of `lanzador.exe` for each name,
//! which gives it as the first argument. Those of `sort` and `timeout` are in a folder that only
//! `cmd` looks at, because elsewhere those names are the Unix ones. Unlike the rest of windrost, they
//! write in English and with the words of Windows: there are scripts that look for them.

mod attributes;
mod auditpol;
mod certificates;
mod certutil;
mod compare;
mod console;
mod findstr;
mod forfiles;
mod format;
mod icacls;
mod net;
mod net_accounts;
mod net_folders;
mod pnputil;
mod protection;
mod robocopy;
mod sc;
mod schtasks;
mod secedit;
mod setx;
mod sfc;
mod sort;
mod system;
mod takeown;
mod tree;
mod wevtutil;
mod xcopy;

use ordenes::{Result, failure, help, report};
use std::env;
use std::process::ExitCode;

fn run(order: &str, arguments: &[String]) -> Result<u8> {
    let action = match order {
        "attrib" => attributes::run,
        "auditpol" => auditpol::run,
        "certutil" => certutil::run,
        "chcp" => console::chcp,
        "choice" => console::choice,
        "clip" => console::clip,
        "fc" => compare::run,
        "findstr" => findstr::run,
        "forfiles" => forfiles::run,
        "format" => format::run,
        "help" => help::run,
        "icacls" => icacls::run,
        "net" => net::run,
        "pnputil" => pnputil::run,
        "robocopy" => robocopy::run,
        "sc" => sc::run,
        "schtasks" => schtasks::run,
        "secedit" => secedit::run,
        "setx" => setx::run,
        "sfc" => sfc::run,
        "sort" => sort::run,
        "systeminfo" => system::run,
        "takeown" => takeown::run,
        "timeout" => console::timeout,
        "tree" => tree::run,
        "wevtutil" => wevtutil::run,
        "eventcreate" => wevtutil::create,
        "xcopy" => xcopy::run,
        _ => {
            return Err(failure(
                1,
                format!("{order} is not a command of utiles.exe"),
            ));
        }
    };
    if arguments.iter().any(|argument| argument == "/?") && help::show(order) {
        return Ok(0);
    }
    action(arguments)
}

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let mut next = || Some(arguments.next()?.to_string_lossy().into_owned());
    let order = next().unwrap_or_default().to_lowercase();
    let arguments: Vec<String> = std::iter::from_fn(next).collect();
    report(run(&order, &arguments)).into()
}
