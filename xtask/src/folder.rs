//! `cargo xtask probar`: mete una carpeta de este Windows en una máquina temporal, sin
//! red, y ejecuta uno de sus programas. Sirve para ver hasta dónde llega un programa que
//! no está en el gestor. Tras cada paso guarda una captura en `target/probar`.

use crate::{
    BOOT_TIMEOUT, DIRECT3D, Installed, MEMORY_MEGABYTES, PROGRAMS_DONE, Result, Scenario,
    build_all, graphics, read, root, run_temporary, vbox::Firmware, vbox::Vm,
};
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Lo que se espera tras cada paso antes de la captura.
const PAUSE: Duration = Duration::from_secs(3);
/// Y tras arrancar el programa, que puede tener mucho que cargar.
const START_PAUSE: Duration = Duration::from_secs(8);

fn add(files: &mut Vec<Installed>, folder: &Path, destination: &str) -> Result {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("hay un nombre que no es Unicode")?;
        let destination = format!("{destination}\\{name}");
        if entry.file_type()?.is_dir() {
            add(files, &entry.path(), &destination)?;
        } else {
            files.push(Installed {
                data: read(&entry.path())?,
                destination,
            });
        }
    }
    Ok(())
}

fn watch(vm: &Vm, command: &str, steps: &[&str]) -> Result {
    let log = || String::from_utf8_lossy(&fs::read(vm.serial_log).unwrap_or_default()).into_owned();
    let start = Instant::now();
    while !log().contains(&format!("> {command}")) {
        if start.elapsed() > 2 * BOOT_TIMEOUT {
            return Err(format!("no arranca:\n{}", log()).into());
        }
        thread::sleep(Duration::from_millis(200));
    }
    let wait = |time: Duration| {
        let start = Instant::now();
        while start.elapsed() < time && !log().contains(PROGRAMS_DONE) {
            thread::sleep(Duration::from_millis(100));
        }
    };
    wait(START_PAUSE);
    vm.screenshot(&vm.folder.join("paso-0.png"))?;
    for (index, step) in steps.iter().enumerate() {
        if log().contains(PROGRAMS_DONE) || vm.crash()?.is_some() {
            break;
        }
        vm.type_keys(step)?;
        wait(PAUSE);
        vm.screenshot(&vm.folder.join(format!("paso-{}.png", index + 1)))?;
    }
    println!("{}", log());
    Ok(())
}

/// `command` empieza por la ruta del programa dentro de la carpeta.
pub fn run(folder: &str, command: &str, steps: &[&str]) -> Result {
    let folder = Path::new(folder);
    let mut build = build_all()?;
    add(&mut build.files, folder, r"C:\Apps\probar")?;
    build.files.extend(graphics(DIRECT3D)?);
    let command = format!(r"C:\Apps\probar\{command}");
    let line = format!("ejecutar={command}");
    let scenario = Scenario {
        name: "probar",
        firmware: Firmware::Bios,
        command_line: &line,
        disk: true,
        network: false,
        keys: &[],
        expected: &[],
    };
    let target = root().join("target/probar");
    fs::create_dir_all(&target)?;
    run_temporary(&scenario, &build, &target, MEMORY_MEGABYTES, None, |vm| {
        watch(vm, &command, steps)
    })
}
