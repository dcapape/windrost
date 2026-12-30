//! `cargo xtask adapter`: takes a real USB adapter from this Windows, plugs it into a temporary
//! machine and shows what mi-os does with it. It is given back at the end, also if it goes wrong.

use crate::{
    BOOT_TIMEOUT, MEMORY_MEGABYTES, PROFILE, PROGRAMS_DONE, Result, Scenario, build_all, firmware,
    root, run_temporary, vbox::Firmware, vbox::Vm,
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

fn watch(vm: &Vm, device: &str) -> Result {
    let result = wait(vm, READY, 3 * BOOT_TIMEOUT).and_then(|()| {
        let id = vm.take_usb(device)?;
        let result = wait(vm, PROGRAMS_DONE, Duration::from_secs(120));
        let returned = vm.return_usb(&id);
        result.and(returned)
    });
    let log = fs::read(vm.serial_log).unwrap_or_default();
    println!("{}", String::from_utf8_lossy(&log));
    result
}

pub fn run(device: &str) -> Result {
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
        |vm| watch(vm, device),
    )
}
