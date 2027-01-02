//! `drvinst.exe`: gives a driver to the devices that have none, from the catalogue on the Internet, without
//! asking anything. `services.exe` opens it when one appears. In Windows, the program with this name also
//! installs the drivers of what is plugged in.
//!
//! Only those that windrost signs are installed: nobody has asked for them, and a driver can do anything. The
//! others of the catalogue, whoever signs them, are installed from the Device Manager.

#![windows_subsystem = "windows"]

#[allow(dead_code)]
#[path = "devices/online.rs"]
mod online;

use online::{Problem, Progress};
use ordenes::devices::{Device, list};
use ordenes::drivers;
use ordenes::line::function;
use ordenes::registry::{Path as Key, READ};
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::ptr::null;
use std::thread;
use std::time::Duration;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(security: *const u8, is_owner: i32, name: *const u16) -> usize;
    fn WaitForSingleObject(object: usize, milliseconds: u32) -> u32;
}

/// From here on, only those that windrost signs. Without being sure of that, nothing is installed.
fn only_own() -> bool {
    let Some(found) = function(c"kernel32.dll", c"MiosOnlyOwnDrivers") else {
        return false;
    };
    // SAFETY: it is of that type.
    unsafe { std::mem::transmute::<*const c_void, extern "system" fn(i32)>(found)(1) };
    true
}

/// `CM_PROB_FAILED_INSTALL`: it has no driver.
const NO_DRIVER: u32 = 28;

/// What Windows looks at: with a zero, nothing is looked for outside of the computer.
fn is_wanted() -> bool {
    let key = Key::parse(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\DriverSearching");
    let key = key.and_then(|key| key.open(READ).ok());
    let value = key.and_then(|key| key.value("SearchOrderConfig").ok());
    value.is_none_or(|value| value.data != 0u32.to_le_bytes())
}

fn without_driver() -> Vec<Device> {
    let mut all = list(false);
    all.retain(|one| one.is_present && one.problem == NO_DRIVER);
    all
}

/// The `.inf` of the package that is for that device.
fn install(id: &str, folder: &Path) -> Result<bool, u32> {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let is_inf = |path: &Path| {
        path.extension()
            .is_some_and(|end| end.eq_ignore_ascii_case("inf"))
    };
    let mut result = Err(drivers::FOR_NONE);
    for path in files.map(|one| one.path()).filter(|path| is_inf(path)) {
        result = drivers::update_with(0, id, &path.to_string_lossy());
        if result != Err(drivers::FOR_NONE) {
            break;
        }
    }
    result
}

/// Goes over all of them once. The error is that of the network, and then it is worth trying later.
fn look(tried: &mut HashSet<String>) -> Result<(), Problem> {
    let pending = || without_driver().into_iter();
    if pending().all(|one| tried.contains(&one.id)) {
        return Ok(());
    }
    let progress = Progress::default();
    let catalogue = online::catalogue(&progress)?;
    for device in pending() {
        if tried.contains(&device.id) {
            continue;
        }
        match online::search_in(&catalogue, &device.id, &Progress::default()) {
            Err(Problem::Connection(code)) => return Err(Problem::Connection(code)),
            // Why it cannot be used is said by the Device Manager, when somebody looks there.
            Ok(Some(package)) => _ = install(&device.id, &package.folder()),
            Ok(None) | Err(_) => {}
        }
        tried.insert(device.id);
    }
    Ok(())
}

fn main() -> ExitCode {
    const FOREVER: u32 = u32::MAX;
    /// The network may take long to be there: with wifi, until somebody chooses one.
    const EVERY: Duration = Duration::from_secs(30);
    if !is_wanted() {
        return ExitCode::SUCCESS;
    }
    if !only_own() {
        return ExitCode::FAILURE;
    }
    let name: Vec<u16> = "Global\\windrost-drvinst\0".encode_utf16().collect();
    // SAFETY: the name ends in a null. It is let go of when the program ends.
    unsafe {
        let turn = CreateMutexW(null(), 0, name.as_ptr());
        WaitForSingleObject(turn, FOREVER);
    }
    let mut tried = HashSet::new();
    loop {
        match look(&mut tried) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(Problem::Connection(_)) => thread::sleep(EVERY),
            Err(_) => return ExitCode::FAILURE,
        }
    }
}
