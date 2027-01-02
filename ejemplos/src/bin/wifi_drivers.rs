//! Test of the drivers of the wifi cards, which come with windrost as files of their own: that all of them
//! can be loaded, that none is without its card, and with a made-up one (`wifi_test_driver`), that
//! its networks arrive and that it comes and goes. It installs drivers and loads code in the kernel, so
//! it is only for windrost: it must never be among the ones that are compared with Windows.

#[allow(dead_code, reason = "the tests of `edu` use the rest")]
#[path = "../driver_question.rs"]
mod driver_question;
#[allow(dead_code, reason = "the tests of `edu` use the rest")]
#[path = "../edu_device.rs"]
mod edu_device;

use edu_device::{WRONG, check};
use ordenes::devices::{self, Device};
use ordenes::drivers::{self, State};
use ordenes::services::{Change, Manager, stop};
use ordenes::wlan::Card;
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{fs, thread};

const BUILT_IN: &str = r"C:\Windows\System32\DriverStore\InBox";
const LOADED_FROM: &str = r"C:\Windows\System32\drivers";
const COUNT: usize = 12;
const LIMIT: Duration = Duration::from_secs(30);
const STOPPED: u32 = 1;
const RUNNING: u32 = 4;
const ALL_MANAGER: u32 = 0xF_003F;
const EVERYTHING: u32 = 0xF_01FF;
const DENIED: u32 = 5;
const NOT_THERE: u32 = 1060;

const DEVICE: &str = r"PCI\VEN_1000&DEV_0030";
const FOLDER: &str = r"C:\Pruebas\wifi";
const NAME: &str = "wifi_test_driver";

fn wait(is_so: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_so() {
        if start.elapsed() > LIMIT {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

fn find() -> Option<Device> {
    let mut all = devices::list(false).into_iter();
    all.find(|one| one.id.starts_with(DEVICE))
}

/// Those that some device has needed: their file is where it is loaded from.
fn installed(names: &[String]) -> Vec<&String> {
    let is_there = |name: &&String| fs::exists(format!(r"{LOADED_FROM}\{name}.sys")).unwrap();
    names.iter().filter(is_there).collect()
}

fn state(manager: &Manager, name: &str) -> Result<u32, u32> {
    let service = manager.service(name, EVERYTHING);
    let status = service.and_then(|service| service.status());
    status.map(|status| status.state)
}

/// Each one starts and ends as a service, without any device.
fn load_all(manager: &Manager, names: &[String]) {
    for name in names {
        let own = format!("test_{name}");
        let new = Change {
            kind: Some(1),
            start: Some(3),
            path: Some(format!(r"\??\{BUILT_IN}\{name}\{name}.sys")),
            ..Change::default()
        };
        let service = manager.create(&own, &new).unwrap();
        check(&format!("{name} starts"), service.start(&[]).is_ok(), true);
        check("it is running", state(manager, &own), Ok(RUNNING));
        check("it ends", stop(manager, &own, LIMIT).is_ok(), true);
        check("it is stopped", state(manager, &own), Ok(STOPPED));
        check("it is deleted", service.delete().is_ok(), true);
    }
}

fn made_up(manager: &Manager, names: &[String]) {
    check(
        "the card has no driver",
        find().is_some_and(|one| one.problem != 0),
        true,
    );
    check("there is no wifi", Card::open().is_err(), true);
    _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).unwrap();
    let inf = format!(r"{FOLDER}\{NAME}.inf");
    fs::write(
        &inf,
        include_str!("../../wifi_test_driver/wifi_test_driver.inf"),
    )
    .unwrap();
    let file = format!("{NAME}.dll");
    fs::copy(format!(r"C:\Pruebas\{file}"), format!(r"{FOLDER}\{file}")).unwrap();
    driver_question::answer();
    check("installing it", drivers::install(0, &inf), Ok(false));
    check("it works", find().map(|one| one.problem), Some(0));
    check("there is wifi", wait(|| Card::open().is_ok()), true);
    let networks = || {
        Card::open()
            .and_then(|card| card.points())
            .map_or(0, |all| all.len())
    };
    let heard = || {
        // Without saved networks, nobody looks for them until asked.
        _ = Card::open().and_then(|card| card.scan());
        _ = wait(|| networks() == 3);
        networks()
    };
    check("its networks arrive", heard(), 3);
    check("only its driver", installed(names), Vec::<&String>::new());
    let id = find().map(|one| one.id).unwrap_or_default();
    for turn in 1..=3 {
        println!("turn {turn}");
        check(
            "disabling it",
            drivers::change(&id, State::Disabled),
            Ok(()),
        );
        check("without wifi", wait(|| Card::open().is_err()), true);
        check(
            "its driver is not loaded",
            state(manager, NAME),
            Ok(STOPPED),
        );
        check("enabling it", drivers::change(&id, State::Enabled), Ok(()));
        check("with wifi again", wait(|| Card::open().is_ok()), true);
        check("with its networks", heard(), 3);
    }
    check("uninstalling it", drivers::uninstall(0, &id), Ok(false));
    check("there is none left", wait(|| Card::open().is_err()), true);
}

fn main() -> ExitCode {
    let manager = Manager::open(ALL_MANAGER).unwrap();
    let inside = fs::read_dir(BUILT_IN).unwrap();
    let mut names: Vec<String> = inside
        .map(|one| one.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    check("they come with the system", names.len(), COUNT);
    check(
        "none is installed",
        installed(&names),
        Vec::<&String>::new(),
    );
    for name in &names {
        check("nor loaded", state(&manager, name), Err(NOT_THERE));
    }
    let own = format!("{}.inf", names[0]);
    check(
        "they are not taken out",
        drivers::remove(&own, true),
        Err(DENIED),
    );
    load_all(&manager, &names);
    made_up(&manager, &names);
    println!("wifi drivers: {} wrong", WRONG.load(Relaxed));
    ExitCode::from(WRONG.load(Relaxed).min(200) as u8)
}
