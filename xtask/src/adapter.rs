//! `cargo xtask adapter`: takes a real USB adapter from this Windows, plugs it into a temporary
//! machine and shows what windrost does with it. It is given back at the end, also if it goes wrong.

use crate::{
    BOOT_TIMEOUT, MEMORY_MEGABYTES, PROFILE, PROGRAMS_DONE, Result, Scenario, build_all, firmware,
    root, run_temporary, vbox::Firmware, vbox::Vm, vbox::hub_of,
};
use std::time::{Duration, Instant};
use std::{fs, thread};

pub const NAME: &str = "adapter";
/// What the program says when it is waiting for it.
const READY: &str = "enchufa el adaptador.";

fn wait(vm: &Vm, text: &str, longest: Duration) -> Result {
    let start = Instant::now();
    loop {
        let log = fs::read(vm.serial_log).unwrap_or_default();
        if String::from_utf8_lossy(&log).contains(text) {
            return Ok(());
        }
        if let Some(crash) = vm.crash()? {
            return Err(format!("the machine has crashed: {crash}").into());
        }
        if start.elapsed() > longest {
            return Err(format!("«{text}» does not arrive").into());
        }
        thread::sleep(Duration::from_millis(200));
    }
}

/// Whether Windows has it again. If it does not, says what to do.
fn is_back(device: &str, hub: &str) -> Result {
    const LONGEST: Duration = Duration::from_secs(30);
    let start = Instant::now();
    while start.elapsed() < LONGEST {
        if hub_of(device)?.is_some() {
            println!("Windows has {device} again");
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err(format!(
        "Windows does not have {device} yet: close all of VirtualBox and restart its hub as \
         administrator:\npnputil /restart-device \"{hub}\""
    )
    .into())
}

fn watch(vm: &Vm, device: &str, hub: &str) -> Result {
    let result = wait(vm, READY, 3 * BOOT_TIMEOUT).and_then(|()| {
        let id = vm.take_usb(device)?;
        let result = wait(vm, PROGRAMS_DONE, Duration::from_secs(120));
        let returned = vm.return_usb(&id).and_then(|()| is_back(device, hub));
        result.and(returned)
    });
    let log = fs::read(vm.serial_log).unwrap_or_default();
    println!("{}", String::from_utf8_lossy(&log));
    result
}

pub fn run(device: &str) -> Result {
    let hub = hub_of(device)?.ok_or_else(|| format!("Windows does not have {device}"))?;
    PROFILE.get_or_init(|| "quick");
    let mut build = build_all()?;
    build.files.extend(firmware()?);
    let scenario = Scenario {
        name: NAME,
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\bluetooth.exe adapter",
        disk: true,
        network: false,
        keys: &[],
        expected: &[],
    };
    let target = root().join("target/adapter");
    fs::create_dir_all(&target)?;
    run_temporary(
        &scenario,
        &build,
        &target,
        MEMORY_MEGABYTES,
        None,
        None,
        |vm| watch(vm, device, &hub),
    )
}
