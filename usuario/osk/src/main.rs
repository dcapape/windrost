//! `osk.exe`: the on-screen keyboard. It types in whatever window has the focus, which it never takes,
//! with the mouse or with the fingers. Opening it again closes the one that there is.

#![windows_subsystem = "windows"]
#![cfg_attr(not(windows), allow(unused))]

#[cfg(windows)]
mod system;
#[cfg(windows)]
mod window;

#[cfg(windows)]
ordenes::manifest!("manifest.xml");

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    ordenes::language::follow_user();
    match window::run() {
        true => std::process::ExitCode::SUCCESS,
        false => std::process::ExitCode::FAILURE,
    }
}

#[cfg(not(windows))]
fn main() {}
