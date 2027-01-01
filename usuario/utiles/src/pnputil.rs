//! `pnputil`: the store of drivers and the devices, with the options of Windows. Those of before
//! Windows 10 (`-i -a`, `-e`, `-d`) are also understood.

use inf::Inf;
use ordenes::devices::{self, Device, Sheet, class_name, key, problem};
use ordenes::drivers::{self, State};
use ordenes::registry::{Path as Key, READ, units, until_null};
use ordenes::{Failure, Result, failure, say};
use std::path::{Path, PathBuf};

const DATABASE: &str = r"HKLM\SYSTEM\DriverDatabase\DriverInfFiles";

fn words(code: u32) -> String {
    match code {
        drivers::ALREADY_BEST => "The best driver is already installed.".into(),
        drivers::FOR_NONE => "No such device exists.".into(),
        drivers::NO_DRIVER => "There are no compatible drivers for this device.".into(),
        drivers::NOT_DISABLEABLE => "The device cannot be disabled.".into(),
        drivers::IN_USE => {
            "One or more devices are presently installed using the specified INF.".into()
        }
        drivers::BUSY => "The device is in use.".into(),
        0xE000_0100 => "The style of the INF is different than what was requested.".into(),
        0xE000_0219 => "The INF does not install a service for the device.".into(),
        0xE000_022D => "The INF is not for this version of Windows.".into(),
        drivers::NOT_SIGNED => {
            "The third-party INF does not contain digital signature information.".into()
        }
        drivers::CHANGED => {
            "The hash for the file is not present in the specified catalog file.".into()
        }
        drivers::NOT_TRUSTED => {
            "The publisher of an Authenticode(tm) signed catalog is not trusted.".into()
        }
        code => crate::sc::words(code),
    }
}

fn because(what: &str, code: u32) -> Failure {
    const NEEDS_ADMINISTRATOR: u32 = 5;
    // The code of the command is a byte, and those of the drivers do not fit.
    let exit = u8::try_from(code).unwrap_or(1).max(1);
    let hint = match code {
        NEEDS_ADMINISTRATOR => " Run it as an administrator.",
        _ => "",
    };
    failure(exit, format!("{what}: {}{hint}", words(code)))
}

pub fn run(arguments: &[String]) -> Result<u8> {
    say!("Microsoft PnP Utility\r\n");
    let is_option = |one: &str| one.starts_with(['/', '-']);
    let mut options: Vec<String> = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    for argument in arguments {
        match is_option(argument) {
            true => options.push(argument[1..].to_lowercase()),
            false => rest.push(argument),
        }
    }
    let has = |names: &[&str]| options.iter().any(|one| names.contains(&one.as_str()));
    let known = [
        "add-driver",
        "a",
        "install",
        "i",
        "subdirs",
        "delete-driver",
        "d",
        "uninstall",
        "force",
        "f",
        "enum-drivers",
        "e",
        "enum-devices",
        "connected",
        "disconnected",
        "class",
        "problem",
        "instanceid",
        "disable-device",
        "enable-device",
        "restart-device",
        "remove-device",
        "scan-devices",
        "reboot",
    ];
    if let Some(other) = options.iter().find(|one| !known.contains(&one.as_str())) {
        return Err(failure(87, format!("Invalid option: /{other}")));
    }
    let one = || -> Result<&str> {
        match rest[..] {
            [one] => Ok(one),
            _ => Err(failure(87, "The parameter is incorrect.")),
        }
    };
    if has(&["add-driver", "a"]) {
        add(one()?, has(&["subdirs"]), has(&["install", "i"]))
    } else if has(&["delete-driver", "d"]) {
        // As in Windows, with `/uninstall` first the devices are left without it.
        drivers::remove(one()?, has(&["uninstall", "force", "f"]))
            .map_err(|code| because("Failed to delete driver package", code))?;
        say!("Driver package deleted successfully.");
        Ok(0)
    } else if has(&["enum-drivers", "e"]) {
        list_drivers()
    } else if has(&["enum-devices"]) {
        let wanted = Wanted {
            class: has(&["class"]).then(one).transpose()?,
            id: has(&["instanceid"]).then(one).transpose()?,
            has_problem: has(&["problem"]),
            is_connected: match (has(&["connected"]), has(&["disconnected"])) {
                (true, false) => Some(true),
                (false, true) => Some(false),
                _ => None,
            },
        };
        list_devices(&wanted)
    } else if has(&["scan-devices"]) {
        drivers::scan().map_err(|code| because("Failed to scan for devices", code))?;
        say!("Scan complete.");
        Ok(0)
    } else if has(&["disable-device"]) {
        change(one()?, "disable", |id| drivers::change(id, State::Disabled))
    } else if has(&["enable-device"]) {
        change(one()?, "enable", |id| drivers::change(id, State::Enabled))
    } else if has(&["restart-device"]) {
        change(one()?, "restart", |id| {
            drivers::change(id, State::Restarted)
        })
    } else if has(&["remove-device"]) {
        change(one()?, "remove", |id| drivers::uninstall(0, id).map(|_| ()))
    } else {
        ordenes::help::show("pnputil");
        Ok(0)
    }
}

fn change(
    id: &str,
    what: &str,
    action: impl Fn(&str) -> std::result::Result<(), u32>,
) -> Result<u8> {
    action(id).map_err(|code| because(&format!("Failed to {what} device"), code))?;
    let past = if what.ends_with('e') { "d" } else { "ed" };
    say!("Device {what}{past} successfully.");
    Ok(0)
}

// --- The drivers ---

/// The files that a path with asterisks says. `is_deep`: also in the folders inside.
fn matching(path: &str, is_deep: bool) -> Vec<PathBuf> {
    let path = Path::new(path);
    let pattern = path.file_name().unwrap_or_default().to_string_lossy();
    if !pattern.contains(['*', '?']) {
        return vec![path.into()];
    }
    let folder = path.parent().filter(|one| !one.as_os_str().is_empty());
    let mut folders = vec![folder.unwrap_or(Path::new(".")).to_owned()];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for one in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = one.path();
            let extension = path.extension().unwrap_or_default();
            if path.is_dir() {
                folders.extend(is_deep.then_some(path));
            } else if extension.eq_ignore_ascii_case("inf") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn add(path: &str, is_deep: bool, installs: bool) -> Result<u8> {
    let all = matching(path, is_deep);
    let (mut added, mut last) = (0, 0);
    for path in &all {
        let whole = std::path::absolute(path).unwrap_or(path.clone());
        let whole = whole.to_string_lossy();
        say!(
            "Adding driver package:  {}",
            path.file_name().unwrap_or_default().display()
        );
        match drivers::add(&whole) {
            Ok(name) => {
                added += 1;
                say!("Driver package added successfully.\r\nPublished Name:         {name}");
            }
            Err(code) => {
                last = code;
                say!("Failed to add driver package: {}", words(code));
                continue;
            }
        }
        if installs {
            match drivers::install(0, &whole) {
                Ok(_) => say!("Driver package installed on matching devices."),
                Err(drivers::ALREADY_BEST) => {
                    say!("Driver package is up-to-date on matching devices.");
                }
                Err(code) => {
                    last = code;
                    say!("Failed to install driver package: {}", words(code));
                }
            }
        }
        say!("");
    }
    say!(
        "Total driver packages:  {}\r\nAdded driver packages:  {added}",
        all.len()
    );
    Ok(match last {
        0 => u8::from(all.is_empty()),
        code => u8::try_from(code).unwrap_or(1).max(1),
    })
}

fn list_drivers() -> Result<u8> {
    let names = Key::parse(DATABASE).and_then(|key| key.open(READ).ok());
    let mut names = names
        .and_then(|key| key.children().ok())
        .unwrap_or_default();
    names.sort_by_key(|name| (name.len(), name.clone()));
    names.retain(|name| name.to_lowercase().starts_with("oem"));
    if names.is_empty() {
        say!("No published driver packages were found on the system.");
        return Ok(0);
    }
    for name in names {
        let Ok(data) = std::fs::read(format!(r"C:\Windows\INF\{name}")) else {
            continue;
        };
        const ENGLISH: u16 = 0x409;
        let inf = Inf::read(&data, ENGLISH);
        let (date, version) = inf.version();
        let own = Key::parse(DATABASE).and_then(|key| key.child(&name).open(READ).ok());
        let own = own.and_then(|key| key.value("Active").ok());
        let own = own
            .map(|value| until_null(&units(&value.data)))
            .unwrap_or_default();
        let original = own.split("_amd64_").next().unwrap_or_default();
        say!("Published Name:     {name}\r\nOriginal Name:      {original}");
        say!(
            "Provider Name:      {}\r\nClass Name:         {}",
            inf.provider(),
            inf.class()
        );
        say!("Class GUID:         {}", inf.class_id().to_lowercase());
        say!("Driver Version:     {date} {version}");
        match drivers::signer(&name) {
            Ok(signer) => say!("Signer Name:        {signer}\r\n"),
            Err(_) => say!("Signer Name:        Not digitally signed\r\n"),
        }
    }
    Ok(0)
}

// --- The devices ---

struct Wanted<'a> {
    /// Its name or its number.
    class: Option<&'a str>,
    id: Option<&'a str>,
    has_problem: bool,
    is_connected: Option<bool>,
}

impl Wanted<'_> {
    fn is_it(&self, device: &Device) -> bool {
        let class = device.class.as_ref();
        let is_class = self.class.is_none_or(|wanted| {
            let number = class.map(|class| class.to_string()).unwrap_or_default();
            [number, class_name(class)]
                .iter()
                .any(|one| one.eq_ignore_ascii_case(wanted))
        });
        is_class
            && self.id.is_none_or(|id| device.id.eq_ignore_ascii_case(id))
            && (!self.has_problem || device.is_present && device.problem != 0)
            && self
                .is_connected
                .is_none_or(|is_connected| device.is_present == is_connected)
    }
}

fn state(device: &Device) -> &'static str {
    match device.problem {
        _ if !device.is_present => "Disconnected",
        0 => "Started",
        problem::DISABLED => "Disabled",
        _ => "Problem",
    }
}

fn list_devices(wanted: &Wanted) -> Result<u8> {
    let all = devices::list(true);
    let mut all = all.iter().filter(|device| wanted.is_it(device)).peekable();
    if all.peek().is_none() {
        say!("No devices were found on the system.");
    }
    for device in all {
        let sheet = Sheet::open(&device.id);
        say!("Instance ID:                {}", device.id);
        say!("Device Description:         {}", device.name);
        if let Some(class) = &device.class {
            say!("Class Name:                 {}", class_name(Some(class)));
            say!("Class GUID:                 {class}");
        }
        say!("Manufacturer Name:          {}", sheet.text(&key::MAKER));
        say!("Status:                     {}", state(device));
        if device.is_present && device.problem != 0 {
            say!("Problem Code:               {0} (0x{0:X})", device.problem);
        }
        let driver = sheet.text(&key::DRIVER_FILE);
        if !driver.is_empty() {
            say!("Driver Name:                {driver}");
        }
        say!("");
    }
    Ok(0)
}
