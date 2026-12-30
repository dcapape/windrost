//! `cargo xtask try`: puts a folder from this Windows into a temporary machine, without a
//! network, and runs one of its programs. It shows how far a program that is not in the
//! manager gets. After each step it saves a screenshot in `target/try`.

use crate::{
    BOOT_TIMEOUT, DIRECT3D, Installed, MEMORY_MEGABYTES, OPENGL, PROGRAMS_DONE, Result, Scenario,
    build_all, read, root, run_temporary, vbox::Firmware, vbox::Vm,
};
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// What is expected after each step before the screenshot.
const PAUSE: Duration = Duration::from_secs(3);
/// And after starting the program, which may have a lot to load.
const START_PAUSE: Duration = Duration::from_secs(8);

fn add(files: &mut Vec<Installed>, folder: &Path, destination: &str) -> Result {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("a name is not Unicode")?;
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
            return Err(format!("does not boot:\n{}", log()).into());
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
    vm.screenshot(&vm.folder.join("step-0.png"))?;
    for (index, step) in steps.iter().enumerate() {
        if log().contains(PROGRAMS_DONE) || vm.crash()?.is_some() {
            break;
        }
        vm.type_keys(step)?;
        wait(PAUSE);
        vm.screenshot(&vm.folder.join(format!("step-{}.png", index + 1)))?;
    }
    println!("{}", log());
    Ok(())
}

/// `command` starts with the path of the program inside the folder.
pub fn run(folder: &str, command: &str, steps: &[&str]) -> Result {
    let folder = Path::new(folder);
    let mut build = build_all()?;
    add(&mut build.files, folder, r"C:\Pruebas\try")?;
    build.add_graphics(DIRECT3D)?;
    build.add_graphics(OPENGL)?;
    let command = format!(r"C:\Pruebas\try\{command}");
    let line = format!("run={command}");
    let scenario = Scenario {
        name: "try",
        firmware: Firmware::Bios,
        command_line: &line,
        disk: true,
        network: false,
        keys: &[],
        expected: &[],
    };
    let target = root().join("target/try");
    fs::create_dir_all(&target)?;
    run_temporary(
        &scenario,
        &build,
        &target,
        MEMORY_MEGABYTES,
        None,
        None,
        |vm| watch(vm, &command, steps),
    )
}
