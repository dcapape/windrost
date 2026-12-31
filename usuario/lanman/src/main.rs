//! `lanman.exe`: sharing files with other computers, with SMB. It is two services, each one in its
//! own process: `LanmanWorkstation`, for the folders of others, and `LanmanServer`, for those of
//! this computer. `services.exe` opens them with the name of the one that they are.

#![windows_subsystem = "windows"]

mod client;
mod names;
mod native;
mod remote;
mod secrets;
mod server;
mod service;

use std::process::ExitCode;

fn main() -> ExitCode {
    const INVALID_PARAMETER: u32 = 87;
    let which = std::env::args().nth(1).unwrap_or_default();
    let done = match which.as_str() {
        "workstation" => service::run("LanmanWorkstation", client::start, || {}),
        "server" => service::run("LanmanServer", server::start, server::stop),
        _ => Err(INVALID_PARAMETER),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
