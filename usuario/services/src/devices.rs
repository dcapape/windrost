//! What happens to the devices, for the event log: `Microsoft-Windows-Kernel-PnP/Configuration`. The
//! first time that there is one it is configured, and it is noted down in `Enum`, as in Windows; each
//! time that it appears, it starts or it does not.

use crate::events::log;
use ordenes::devices::{Device, Sheet, Value, key, list, outline};
use ordenes::events::messages::PNP;
use ordenes::events::{DEVICES, level};
use ordenes::line::function;
use ordenes::registry::{DWORD, MULTI_SZ, Path as Key, READ, SZ, WRITE, multi_data, text_data};
use std::collections::HashMap;
use std::ffi::c_void;
use std::process::Command;
use std::thread;
use std::time::Duration;

const KNOWN: &str = r"HKLM\SYSTEM\CurrentControlSet\Enum";

/// The problem of one that its driver has not started, or not yet.
const CANNOT_START: u32 = 10;

const CONFIGURED: u16 = 400;
const STARTED: u16 = 410;
const NOT_STARTED: u16 = 411;

/// What is wrong with a device that has no driver.
const NO_DRIVER: u32 = 28;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, target: *mut u64, size: u32, needed: *mut u32) -> i32;
}

/// A number of the kernel that is another one when something changes in the devices, and the letters of
/// the drives.
fn sign() -> (u64, u32) {
    let mut changes = 0;
    let size = size_of_val(&changes) as u32;
    // SAFETY: it has that size. If it fails, it is always zero.
    unsafe {
        let class = comun::nt::system::DEVICE_CHANGES;
        NtQuerySystemInformation(class, &mut changes, size, std::ptr::null_mut());
        (changes, GetLogicalDrives())
    }
}

/// Tells all the windows that something has changed (`WM_DEVICECHANGE`).
fn tell(before: u32, now: u32) {
    if let Some(tell) = function(c"user32.dll", c"MiosDevicesChanged") {
        type Tell = extern "system" fn(u32, u32);
        // SAFETY: it is of that type.
        let tell = unsafe { std::mem::transmute::<*const c_void, Tell>(tell) };
        // A window that does not answer does not delay the drivers.
        thread::spawn(move || tell(now & !before, before & !now));
    }
}

/// Looks every so often, and as soon as the kernel says that something has changed.
pub fn watch() {
    // The drivers that have been installed do not start by themselves.
    start(true);
    const EVERY: Duration = Duration::from_secs(2);
    const STEPS: u32 = 8;
    let mut before = Vec::new();
    let mut last = sign();
    let mut present: HashMap<String, u32> = HashMap::new();
    loop {
        let now = outline(false);
        // One without its driver may be as the last time and have been plugged in again meanwhile: whoever
        // starts them tells it from one whose driver has failed, which is left alone.
        let is_stopped = |one: &(u32, Option<(u32, u32)>)| {
            one.1.is_some_and(|(_, problem)| problem == CANNOT_START)
        };
        if now != before || now.iter().any(is_stopped) {
            // What has been plugged in may have a driver. What changes meanwhile, or because of this, is
            // looked at the next time.
            start(false);
        }
        if now != before {
            before = now;
            let all = list(false);
            for device in &all {
                if present.get(&device.id) != Some(&device.problem) {
                    note(device);
                }
            }
            let is_new = |one: &Device| !present.contains_key(&one.id);
            if all
                .iter()
                .any(|one| one.problem == NO_DRIVER && is_new(one))
            {
                find_drivers();
            }
            present = all.into_iter().map(|one| (one.id, one.problem)).collect();
        }
        for _ in 0..STEPS {
            thread::sleep(EVERY / STEPS);
            let sign = sign();
            if sign != last {
                tell(last.1, sign.1);
                last = sign;
                break;
            }
        }
    }
}

/// Starts those that have a driver of Windows, or only the new ones.
fn start(is_boot: bool) {
    if let Some(start) = function(c"kernel32.dll", c"MiosStartDevices") {
        // SAFETY: it is of that type.
        unsafe {
            std::mem::transmute::<*const c_void, extern "system" fn(i32)>(start)(is_boot.into());
        }
    }
}

/// Looks on the Internet for those that have none. It is another program, which waits for the network.
fn find_drivers() {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    // If it cannot be opened, they go on without one.
    _ = Command::new(format!(r"{system}\System32\drvinst.exe")).spawn();
}

fn number(value: u32) -> String {
    format!("0x{value:X}")
}

fn note(device: &Device) {
    let sheet = Sheet::open(&device.id);
    let class = device.class.unwrap_or_default().to_string();
    let driver = sheet.text(&key::DRIVER_FILE);
    let service = sheet.text(&key::SERVICE);
    if is_new(device, &sheet, &class) {
        let date = match sheet.get(&key::DRIVER_DATE) {
            Some(Value::Time(time)) => {
                let whole = ordenes::events::write_time(time);
                whole.split('T').next().unwrap_or_default().to_owned()
            }
            _ => String::new(),
        };
        let data = [
            ("DeviceInstanceId", device.id.as_str()),
            ("DriverName", &driver),
            ("ClassGuid", &class),
            ("DriverDate", &date),
            ("DriverVersion", &sheet.text(&key::DRIVER_VERSION)),
            ("DriverProvider", &sheet.text(&key::DRIVER_PROVIDER)),
            (
                "DriverInbox",
                if driver.is_empty() { "true" } else { "false" },
            ),
            ("DriverSection", &sheet.text(&key::DRIVER_SECTION)),
            ("DriverRank", "0x0"),
            ("MatchingDeviceId", &sheet.text(&key::DRIVER_MATCH)),
            ("OutrankedDrivers", ""),
            ("DeviceUpdated", "false"),
            ("Status", "0x0"),
            ("ParentDeviceInstanceId", &device.parent),
        ];
        log(DEVICES, PNP, CONFIGURED, level::INFORMATION, &data);
    }
    let problem = number(device.problem);
    let data = [
        ("DeviceInstanceId", device.id.as_str()),
        ("DriverName", &driver),
        ("ClassGuid", &class),
        ("ServiceName", &service),
        ("LowerFilters", ""),
        ("UpperFilters", ""),
        ("Problem", &problem),
        ("Status", "0x0"),
    ];
    match device.problem {
        // Without a driver there is nothing to start.
        0 if service.is_empty() => {}
        0 => log(DEVICES, PNP, STARTED, level::INFORMATION, &data[..6]),
        _ => log(DEVICES, PNP, NOT_STARTED, level::ERROR, &data),
    }
}

/// Whether there had never been one. What is known of it is written down again each time, except what
/// belongs to whoever installs, enables or disables its driver, who may have changed it since it was
/// looked at.
fn is_new(device: &Device, sheet: &Sheet, class: &str) -> bool {
    let parts = device.id.split('\\');
    let Some(key) = Key::parse(KNOWN).map(|key| parts.fold(key, |key, part| key.child(part)))
    else {
        return false;
    };
    let is_new = key.open(READ).is_err();
    let Ok((key, _)) = key.create(READ | WRITE) else {
        return false;
    };
    // If it cannot be written, there is nobody to tell.
    let put = |texts: &[(&str, String)]| {
        for (name, text) in texts.iter().filter(|(_, text)| !text.is_empty()) {
            _ = key.set(name, SZ, &text_data(text));
        }
    };
    put(&[
        ("FriendlyName", sheet.text(&key::NAME)),
        ("LocationInformation", sheet.text(&key::LOCATION)),
    ]);
    let is_installed = !sheet.text(&key::DRIVER_FILE).is_empty() || key.value("Driver").is_ok();
    if !is_installed {
        put(&[
            ("DeviceDesc", sheet.text(&key::DESCRIPTION)),
            ("Mfg", sheet.text(&key::MAKER)),
            ("Service", sheet.text(&key::SERVICE)),
            (
                "ClassGUID",
                device.class.map_or(String::new(), |_| class.into()),
            ),
        ]);
    }
    for (name, which) in [
        ("HardwareID", key::HARDWARE),
        ("CompatibleIDs", key::COMPATIBLE),
    ] {
        if let Some(Value::Texts(all)) = sheet.get(&which) {
            let data = multi_data(all.iter().map(String::as_str));
            _ = key.set(name, MULTI_SZ, &data);
        }
    }
    if let Some(Value::Number(value)) = sheet.get(&key::ABILITIES) {
        _ = key.set("Capabilities", DWORD, &value.to_le_bytes());
    }
    // Only the installed ones can be disabled.
    if key.value("ConfigFlags").is_err() {
        _ = key.set("ConfigFlags", DWORD, &0u32.to_le_bytes());
    }
    is_new
}
