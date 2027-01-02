//! Test of the drivers of devices: `edu_driver` drives the `edu` of QEMU. It installs drivers and
//! loads code in the kernel, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

#[path = "../driver_question.rs"]
mod driver_question;
#[path = "../edu_device.rs"]
mod edu_device;
#[path = "../messages.rs"]
mod messages;
#[allow(dead_code)]
#[path = "../../../usuario/mmc/src/devices/online.rs"]
mod online;

use edu_device::*;
use inf::catalogue::{self, Entry};
use online::{Problem, Progress};
use ordenes::devices::{self, Sheet, Value, key};
use ordenes::drivers::{self, Available, State};
use ordenes::line::function;
use ordenes::registry::{Path as Key, READ, SZ, WRITE, text_data, units};
use ordenes::services::Manager;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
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

/// What is not signed fails instead of being asked.
fn set_silent(is_silent: bool) {
    type Function = unsafe extern "system" fn(i32) -> i32;
    let function = function(c"setupapi.dll", c"SetupSetNonInteractiveMode").unwrap();
    // SAFETY: it is that function.
    unsafe { std::mem::transmute::<_, Function>(function)(is_silent.into()) };
}

/// A newer one takes its place, it goes back to the one before, and each one is chosen from the list.
/// It ends as it starts.
fn change_driver(id: &str) {
    const NEWER: &str = r"C:\Pruebas\edu\newer";
    let version = || Sheet::open(id).text(&key::DRIVER_VERSION);
    let none = Err(drivers::ALREADY_BEST);
    let result = drivers::roll_back(0, id);
    check("there is none before", result, none);
    _ = fs::create_dir_all(NEWER);
    let inf = format!(r"{NEWER}\edu_driver.inf");
    let text = include_str!("../../edu_driver/edu_driver.inf");
    let text = text.replace("12/31/2026,1.2.3.4", "01/01/2027,2.0.0.7");
    fs::write(&inf, text).unwrap();
    let from = format!(r"{FOLDER}\edu_driver.dll");
    fs::copy(from, format!(r"{NEWER}\edu_driver.dll")).unwrap();
    // It is there, but it is not the one of these files.
    fs::write(format!(r"{NEWER}\edu_driver.cat"), "nothing").unwrap();
    check(
        "a false catalog",
        drivers::signer(&inf),
        Err(drivers::CHANGED),
    );
    let result = drivers::update_with(0, id, &inf);
    check("a newer one", result, Ok(false));
    check("its version", version().as_str(), "2.0.0.7");
    check_state("it works", 0);

    let available = Available::of(id).expect("there is a list");
    let all: Vec<_> = available
        .drivers
        .iter()
        .map(|one| {
            let name = one.inf.rsplit('\\').next().unwrap_or_default();
            (one.version.as_str(), name.to_owned(), one.provider.as_str())
        })
        .collect();
    let expected = [("2.0.0.7", "oem1.inf"), ("1.2.3.4", "oem0.inf")];
    let expected = expected.map(|(version, name)| (version, name.to_owned(), "windrost"));
    check("the list", all, expected.to_vec());
    // 31 December 2026.
    check(
        "its date",
        available.drivers[1].date,
        134_431_488_000_000_000,
    );

    driver_question::asked();
    driver_question::say(false);
    let result = drivers::roll_back(0, id);
    check("not going back", result, Err(drivers::CANCELLED));
    check("its version", version().as_str(), "2.0.0.7");
    driver_question::say(true);
    check("going back", drivers::roll_back(0, id), Ok(false));
    check("its version", version().as_str(), "1.2.3.4");
    check("asking first", driver_question::asked(), 2);
    check_state("it works", 0);
    check("only once", drivers::roll_back(0, id), none);

    for (what, at, expected) in [
        ("the newer one", 0, "2.0.0.7"),
        ("the older one", 1, "1.2.3.4"),
    ] {
        let result = available.install(0, at);
        check(what, result, Ok(false));
        check("its version", version().as_str(), expected);
        check_state("it works", 0);
    }
    check("they are not asked for", driver_question::asked(), 0);
    let result = drivers::remove("oem1.inf", false);
    check("removing the one before", result, Ok(()));
    let result = drivers::roll_back(0, id);
    check("there is none to go back to", result, none);
}

fn pnputil(arguments: &[&str]) -> (Option<i32>, String) {
    let output = Command::new("pnputil").args(arguments).output();
    let output = output.expect("there is a `pnputil`");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), text)
}

/// A catalogue that is in this same program, with a package that is not in this computer.
fn look_online(id: &str) {
    const ZIP: &str = r"C:\Pruebas\edu\edu_driver.zip";
    const HARDWARE: &str = r"PCI\VEN_1234&DEV_11E8";
    let status = Command::new("tar")
        .args(["-a", "-c", "-f", ZIP, "-C", FOLDER])
        .args(["edu_driver.inf", "edu_driver.dll"])
        .status();
    check("the package", status.is_ok_and(|one| one.success()), true);
    let package = fs::read(ZIP).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let good = Entry {
        id: HARDWARE.into(),
        date: "12/31/2026".into(),
        version: "1.2.3.4".into(),
        size: package.len() as u64,
        hash: Sha256::digest(&package).into(),
        address: format!("{server}/edu.zip"),
        since: env!("CARGO_PKG_VERSION").into(),
    };
    let index = |change: &dyn Fn(&mut Entry)| {
        let mut entry = good.clone();
        change(&mut entry);
        catalogue::write(&[entry]).into_bytes()
    };
    let pages = [
        ("/edu.zip", package.clone()),
        ("/good", index(&|_| {})),
        (
            "/another",
            index(&|one| one.id = r"PCI\VEN_1234&DEV_0001".into()),
        ),
        ("/hash", index(&|one| one.hash[31] ^= 1)),
        ("/short", index(&|one| one.size -= 1)),
        ("/long", index(&|one| one.size += 1)),
        ("/missing", index(&|one| one.address += "x")),
        (
            "/far",
            index(&|one| one.address = "http://10.0.2.2/a".into()),
        ),
        ("/wrong", index(&|one| one.since = "soon".into())),
        ("/later", index(&|one| one.since = "99.1.2".into())),
        ("/page", b"<html></html>".to_vec()),
    ];
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let first = lines.next().and_then(Result::ok).unwrap_or_default();
            for line in lines.map_while(Result::ok) {
                if line.is_empty() {
                    break;
                }
            }
            let path = first.split(' ').nth(1).unwrap_or_default();
            let page = pages.iter().find(|one| one.0 == path);
            let (status, data) = match page {
                Some((_, data)) => ("200 OK", &data[..]),
                None => ("404 Not Found", &b"nothing"[..]),
            };
            let length = data.len();
            _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            _ = stream.write_all(data);
        }
    });

    let key = Key::parse(r"HKLM\SOFTWARE\windrost\Drivers").unwrap();
    let (key, _) = key.create(WRITE).unwrap();
    let look = |page: &str| {
        let address = text_data(&format!("{server}{page}"));
        key.set("Catalog", SZ, &address).unwrap();
        online::search(id, &Progress::default())
    };
    for (page, expected) in [
        ("/nothing", Problem::Status(404)),
        ("/page", Problem::NoCatalogue),
        ("/hash", Problem::Changed),
        ("/short", Problem::Changed),
        ("/long", Problem::Changed),
        ("/missing", Problem::Status(404)),
        ("/later", Problem::Later([99, 1, 2, 0])),
    ] {
        check(page, look(page).err(), Some(expected));
    }
    // For another device, or what is not right.
    for page in ["/another", "/far", "/wrong"] {
        check(page, look(page).map(|one| one.is_none()), Ok(true));
    }
    let stopped = Progress::default();
    stopped.stop();
    let result = online::search(id, &stopped).err();
    check("stopping it", result, Some(Problem::Cancelled));

    let found = look("/good").expect("it is there").expect("it is good");
    let folder = found.folder();
    let inf = folder.join("edu_driver.inf");
    driver_question::asked();
    let result = drivers::update_with(0, id, &inf.to_string_lossy());
    check("installing it from the catalogue", result, Ok(false));
    check("it has been asked", driver_question::asked(), 1);
    check_state("it works", 0);
    drop(found);
    check("nothing is left", folder.exists(), false);
    check(
        "it already has it",
        look("/good").map(|one| one.is_none()),
        Ok(true),
    );
    check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    check_state("without a driver, before looking on its own", NO_DRIVER);
    // On its own, one that is not signed is not installed, and nothing is asked.
    look("/good").expect("it is there");
    driver_question::asked();
    let ended = std::process::Command::new(r"C:\Windows\System32\drvinst.exe").status();
    check(
        "looking on its own",
        ended.map(|one| one.success()).ok(),
        Some(true),
    );
    check("nothing is asked", driver_question::asked(), 0);
    check_state(
        "one that is not signed is not installed on its own",
        NO_DRIVER,
    );
    let found = look("/good").expect("it is there").expect("it is good");
    let inf = found.folder().join("edu_driver.inf");
    let result = drivers::update_with(0, id, &inf.to_string_lossy());
    check("somebody can install it", result, Ok(false));
    drop(found);
    _ = key.delete_value("Catalog");
    check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    check_state("without a driver again", NO_DRIVER);
}

fn has_service() -> bool {
    Manager::open(1).unwrap().service(SERVICE, 1).is_ok()
}

fn main() -> ExitCode {
    driver_question::answer();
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
    check("not signed", drivers::signer(INF), Err(drivers::NOT_SIGNED));
    set_silent(true);
    let result = drivers::add(INF);
    check("without asking", result, Err(drivers::NOT_SIGNED));
    set_silent(false);
    check("nobody has been asked", driver_question::asked(), 0);
    driver_question::say(false);
    let result = drivers::add(INF);
    check("saying no", result, Err(drivers::CANCELLED));
    check("it has been asked", driver_question::asked(), 1);
    let result = drivers::signer("oem0.inf");
    check("it is not in the store", result, Err(NOT_FOUND));
    driver_question::say(true);
    check("adding it", drivers::add(INF), Ok("oem0.inf".into()));
    check("it has been asked again", driver_question::asked(), 1);
    check("adding it again", drivers::add(INF), Ok("oem0.inf".into()));
    check("only the first time", driver_question::asked(), 0);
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

    // Another device, with an ID that is also of this one or without any.
    for other in devices::list(false).iter().filter(|one| one.id != id) {
        let result = drivers::update_with(0, &other.id, INF);
        check("it is not for the others", result, Err(drivers::FOR_NONE));
    }

    change_driver(&id);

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
    look_online(&id);
    let (code, _) = pnputil(&["/add-driver", INF, "/install"]);
    check("with the command", code, Some(0));
    check_state("and it stays", 0);
    messages::test();
    println!("edu: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
