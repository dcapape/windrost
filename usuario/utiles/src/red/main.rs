//! `redes.exe`: `ping`, `tracert`, `nslookup`, `netstat`, `route` and `arp`. They are apart from
//! `utiles.exe` because they load the network DLLs. Each name is a copy of `lanzador.exe`, and they
//! write as on Windows.

mod names;
mod netstat;
mod nslookup;
mod ping;
mod route;

use ordenes::{Result, failure, help, report};
use std::env;
use std::process::ExitCode;

fn run(order: &str, arguments: &[String]) -> Result<u8> {
    let action = match order {
        "arp" => route::arp,
        "netstat" => netstat::run,
        "nslookup" => nslookup::run,
        "ping" => ping::ping,
        "route" => route::route,
        "tracert" => ping::tracert,
        _ => return Err(failure(1, format!("{order} is not a command of redes.exe"))),
    };
    let is_help = |argument: &String| argument == "/?" || argument == "-?";
    if arguments.iter().any(is_help) && help::show(order) {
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
