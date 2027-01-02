//! `cargo xtask survey`: installs apps in temporary machines, opens them, and keeps what they write and how
//! they look. `survey/prepare.py` leaves each one in a folder, with the orders in `orders.txt`; the
//! folder is a drive of the machine, so that the installers do not take up memory in the image.

use crate::{
    BOOT_TIMEOUT, Build, PROFILE, PROGRAMS_DONE, Result, Scenario, build_complete, read, root,
    run_temporary, vbox::Firmware, vbox::Vm,
};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Machines at once. `SURVEY_MACHINES` changes it.
const PARALLEL: usize = 2;
const SURVEY_MEMORY_MEGABYTES: u32 = 3072;
/// For everything about an app: installing it and opening it.
const TIMEOUT: Duration = Duration::from_secs(1200);
/// The name that `survey.exe` gives before waiting for the picture.
const PICTURE: &str = "[survey] picture ";
/// What the machines see it as, in `Scenario` and in `shared_folders`.
pub const FOLDER: &str = "app";
/// Where `survey.exe` goes. There is no room for it with the tests, which here are left out.
pub const PLACE: &str = r"C:\Pruebas\survey";

fn watch(vm: &Vm, folder: &Path) -> Result {
    let start = Instant::now();
    let mut pictures = 0;
    loop {
        thread::sleep(Duration::from_millis(400));
        let log = read(vm.serial_log).unwrap_or_default();
        let log = String::from_utf8_lossy(&log);
        let asked: Vec<&str> = log
            .lines()
            .filter_map(|line| line.trim().strip_prefix(PICTURE))
            .collect();
        for name in &asked[pictures.min(asked.len())..] {
            vm.screenshot(&folder.join(format!("{name}.png")))?;
        }
        pictures = asked.len().max(pictures);
        if log.contains("No se pueden instalar los archivos") {
            return Err("windrost is not installed: its disk fails".into());
        }
        if log.contains(PROGRAMS_DONE) {
            return Ok(());
        }
        if log.contains("PÁNICO") || vm.crash().is_ok_and(|state| state.is_some()) {
            return Err("windrost crashes".into());
        }
        if log.is_empty() && start.elapsed() > 2 * BOOT_TIMEOUT {
            return Err("windrost does not boot".into());
        }
        if start.elapsed() > TIMEOUT {
            return Err("it does not finish in time".into());
        }
    }
}

fn try_app(name: &str, build: &Build, logs: &Path) -> Result {
    let results = logs.join(name);
    fs::create_dir_all(&results)?;
    let scenario = Scenario {
        name: &format!("survey-{name}"),
        firmware: Firmware::Bios,
        command_line: r"run=C:\Pruebas\survey\survey.exe script E:\orders.txt",
        disk: true,
        network: true,
        keys: &[],
        expected: &[],
    };
    let ended = run_temporary(
        &scenario,
        build,
        logs,
        SURVEY_MEMORY_MEGABYTES,
        None,
        None,
        |vm| watch(vm, &results),
    );
    for (end, name) in [("log", "log.txt"), ("png", "end.png")] {
        let _ = fs::rename(
            logs.join(format!("{}.{end}", scenario.name)),
            results.join(name),
        );
    }
    let outcome = ended.as_ref().err().map(ToString::to_string);
    fs::write(results.join("end.txt"), outcome.unwrap_or("done".into()))?;
    ended
}

/// The folder that the machine of this test sees, if it is of a survey.
pub fn shared_folder(scenario: &str, logs: &Path) -> Option<PathBuf> {
    let name = scenario.strip_prefix("survey-")?;
    Some(logs.parent()?.join("apps").join(name).join("share"))
}

pub fn run(base: &Path, names: &[&str]) -> Result {
    PROFILE.get_or_init(|| "quick");
    let mut build = build_complete()?;
    let mine = format!("{PLACE}\\survey.exe");
    let program = build.files.iter().find(|file| file.destination == mine);
    let program = program.ok_or("survey.exe is not built")?.clone();
    build.remove_tests();
    build.files.push(program);
    let base = match base.is_absolute() {
        true => base.to_owned(),
        false => root().join(base),
    };
    let logs = base.join("logs");
    fs::create_dir_all(&logs)?;
    let names = Mutex::new(names.iter().copied());
    let machines = std::env::var("SURVEY_MACHINES").ok();
    let machines = machines
        .and_then(|text| text.parse().ok())
        .unwrap_or(PARALLEL);
    thread::scope(|s| {
        for _ in 0..machines {
            s.spawn(|| {
                loop {
                    let Some(name) = names.lock().unwrap().next() else {
                        break;
                    };
                    let start = Instant::now();
                    let ended = try_app(name, &build, &logs);
                    let seconds = start.elapsed().as_secs();
                    match ended {
                        Ok(()) => println!("[done] {name}, {seconds} s"),
                        Err(error) => println!("[fail] {name}, {seconds} s: {error}"),
                    }
                }
            });
        }
    });
    Ok(())
}
