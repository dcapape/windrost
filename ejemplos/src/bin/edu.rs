//! Test of the drivers of devices: `edu_driver` drives the `edu` of QEMU. It installs drivers and
//! loads code in the kernel, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

#[path = "../edu_device.rs"]
mod edu_device;
#[path = "../messages.rs"]
mod messages;

use edu_device::*;
use ordenes::devices::{self, Sheet, Value, key};
use ordenes::drivers::{self, State};
use ordenes::registry::{Path as Key, READ, units};
use ordenes::services::Manager;
use std::process::{Command, ExitCode};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{fs, thread};

// --- Installing it ---

const FOLDER: &str = r"C:\Pruebas\edu";
const INF: &str = r"C:\Pruebas\edu\edu_driver.inf";
const SERVICE: &str = "windrost_edu";
const CLASS: &str = "{d5c36a3e-0b0e-4b6e-9c5a-1f2e6e0b7a41}";
fn registry_text(path: &str, name: &str) -> String {
    let key = Key::parse(path).and_then(|key| key.open(READ).ok());
    let value = key.and_then(|key| key.value(name).ok());
    value.map_or(String::new(), |value| {
        String::from_utf16_lossy(&units(&value.data)).replace('\0', "|")
    })
}

/// What Windows says that is installed.
fn check_installed(id: &str) {
    let sheet = Sheet::open(id);
    let device = find();
    check(
        "the name",
        ["Dispositivo educativo", "Educational device"].contains(&device.name.as_str()),
        true,
    );
    let class = device.class.as_ref();
    check(
        "the class",
        devices::class_name(class),
        "WindrostTests".into(),
    );
    let words = devices::class_words(class);
    check(
        "its description",
        ["Dispositivos de prueba", "Test devices"].contains(&words.as_str()),
        true,
    );
    for (what, key, expected) in [
        ("the service", key::SERVICE, SERVICE),
        ("the provider", key::DRIVER_PROVIDER, "windrost"),
        ("the version", key::DRIVER_VERSION, "1.2.3.4"),
        ("the section", key::DRIVER_SECTION, "Edu"),
        ("the ID", key::DRIVER_MATCH, r"PCI\VEN_1234&DEV_11E8"),
    ] {
        check(what, sheet.text(&key).as_str(), expected);
    }
    // 31 December 2026.
    let date = Some(Value::Time(134_431_488_000_000_000));
    check("the date", sheet.get(&key::DRIVER_DATE), date);
    let key = sheet.text(&key::DRIVER_KEY);
    check("the key", key.starts_with(CLASS) && key.len() == 43, true);
    let several = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{id}\Device Parameters");
    let several = registry_text(&several, "Several");
    check("what is of the device", several.as_str(), "one|two||");
    let manager = Manager::open(1).unwrap();
    let service = manager
        .service(SERVICE, 1)
        .unwrap()
        .configuration()
        .unwrap();
    let path = service.path.to_lowercase();
    check("its file", path.ends_with(r"\drivers\edu_driver.sys"), true);
}

fn pnputil(arguments: &[&str]) -> (Option<i32>, String) {
    let output = Command::new("pnputil").args(arguments).output();
    let output = output.expect("there is a `pnputil`");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), text)
}

fn has_service() -> bool {
    Manager::open(1).unwrap().service(SERVICE, 1).is_ok()
}

fn main() -> ExitCode {
    const NOT_FOUND: u32 = 2;
    let id = find().id;
    println!("{id}");
    // `services.exe` starts the drivers. When the computer is turned on it opens on its own, but with
    // `run=` it does when someone asks it for something.
    has_service();
    // The second time that the computer starts: it is as it was left.
    if !find().class.is_none() {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) {
            if find().problem == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        println!("after {} ms", start.elapsed().as_millis());
        check_state("it has started on its own", 0);
        check_installed(&id);
        use_it(&Device::open(&path_of(&id)).expect("it works"), true);
        check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    }
    // What is in the store is installed when the computer starts: that has to have ended.
    let known = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{id}");
    for _ in 0..200 {
        if !registry_text(&known, "HardwareID").is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    check_state("without a driver", NO_DRIVER);
    let result = drivers::change(&id, State::Disabled);
    check("disabling it", result, Err(drivers::NOT_DISABLEABLE));
    let result = drivers::update(0, &id);
    check("looking for one", result, Err(drivers::NO_DRIVER));
    let result = drivers::install(0, r"C:\Pruebas\nothing.inf");
    check("one that is not there", result, Err(NOT_FOUND));

    // From before.
    _ = fs::remove_dir_all(FOLDER);
    _ = fs::create_dir_all(FOLDER);
    fs::write(INF, include_str!("../../edu_driver/edu_driver.inf")).unwrap();
    check("without its file", drivers::add(INF), Err(NOT_FOUND));
    let driver = format!(r"{FOLDER}\edu_driver.dll");
    fs::copy(r"C:\Pruebas\edu_driver.dll", driver).unwrap();
    check("adding it", drivers::add(INF), Ok("oem0.inf".into()));
    check("adding it again", drivers::add(INF), Ok("oem0.inf".into()));
    check_state("only added", NO_DRIVER);
    check("installing it", drivers::update(0, &id), Ok(false));
    check_state("installed", 0);
    check_installed(&id);
    let best = Err(drivers::ALREADY_BEST);
    check("again", drivers::update(0, &id), best);
    check(
        "again, from its folder",
        drivers::update_with(0, &id, INF),
        best,
    );

    let device = Device::open(&path_of(&id)).expect("it works");
    use_it(&device, true);
    let result = drivers::change(&id, State::Disabled);
    check("disabling it while it is open", result, Err(drivers::BUSY));
    check_state("it goes on", 0);
    drop(device);
    let result = drivers::change(&id, State::Disabled);
    check("disabling it once closed", result, Ok(()));
    check_state("disabled", 22);
    check("looking again", drivers::scan(), Ok(()));
    check_state("still disabled", 22);
    let result = drivers::change(&id, State::Enabled);
    check("enabling it", result, Ok(()));
    check_state("enabled", 0);
    let result = drivers::change(&id, State::Restarted);
    check("restarting it", result, Ok(()));
    use_it(&Device::open(&path_of(&id)).expect("it works"), true);

    use_line(&id);

    let (code, text) = pnputil(&["/enum-drivers"]);
    check(
        "listing the drivers",
        (code, text.contains("oem0.inf")),
        (Some(0), true),
    );
    let (code, text) = pnputil(&["/enum-devices", "/instanceid", &id]);
    check(
        "listing the device",
        (code, text.contains("Started")),
        (Some(0), true),
    );
    let result = drivers::remove("oem0.inf", false);
    check("removing it while it is used", result, Err(drivers::IN_USE));
    check("uninstalling it", drivers::uninstall(0, &id), Ok(false));
    check_state("uninstalled", NO_DRIVER);
    check("its service", has_service(), true);
    check(
        "from its folder",
        drivers::update_with(0, &id, INF),
        Ok(false),
    );
    check_state("installed again", 0);
    let (code, _) = pnputil(&["/delete-driver", "oem0.inf", "/uninstall"]);
    check("deleting it", code, Some(0));
    check_state("deleted", NO_DRIVER);
    check("its service", has_service(), false);
    let (_, text) = pnputil(&["/enum-drivers"]);
    check("there are none", text.contains("oem0.inf"), false);
    let (code, _) = pnputil(&["/add-driver", INF, "/install"]);
    check("with the command", code, Some(0));
    check_state("and it stays", 0);
    messages::test();
    println!("edu: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
