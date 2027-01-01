//! Test of the drivers of devices: `edu_driver` drives the `edu` of QEMU. It installs drivers and
//! loads code in the kernel, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

use ordenes::devices::{self, Sheet, Value, key};
use ordenes::drivers::{self, State};
use ordenes::registry::{Path as Key, READ, units};
use ordenes::services::Manager;
use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{fs, thread};

const fn order(number: u32, method: u32) -> u32 {
    0x22 << 16 | number << 2 | method
}
const INFORMATION: u32 = order(0x800, 0);
const FACTORIAL: u32 = order(0x801, 0);
const COPY: u32 = order(0x802, 0);
const SEND: u32 = order(0x803, 1);
const FETCH: u32 = order(0x804, 2);

const INVALID: usize = usize::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: usize,
    ) -> usize;
    fn CloseHandle(handle: usize) -> i32;
    fn DeviceIoControl(
        handle: usize,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn GetLastError() -> u32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What a call of Windows says with a zero.
fn last(result: i32) -> u32 {
    // SAFETY: it has no requirements.
    let error = unsafe { GetLastError() };
    if result != 0 { 0 } else { error }
}

struct Device(usize);

impl Device {
    fn open(path: &str) -> Result<Self, u32> {
        const EXISTING: u32 = 3;
        const READ_AND_WRITE: u32 = 0xC000_0000;
        let path = wide(path);
        // SAFETY: the name ends in a null.
        let handle =
            unsafe { CreateFileW(path.as_ptr(), READ_AND_WRITE, 3, null(), EXISTING, 0, 0) };
        match handle {
            INVALID => Err(last(0)),
            _ => Ok(Self(handle)),
        }
    }

    fn ask(&self, code: u32, input: &[u8], output: &mut [u8]) -> (u32, usize) {
        let mut returned = 0;
        // SAFETY: the sizes are those of the blocks.
        let result = unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                output.as_mut_ptr().cast(),
                output.len() as u32,
                &mut returned,
                null_mut(),
            )
        };
        (last(result), returned as usize)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { CloseHandle(self.0) };
    }
}

/// What the driver does with the device.
fn use_it(device: &Device) {
    let mut output = [0u8; 512];
    let (error, count) = device.ask(INFORMATION, &[], &mut output);
    check("information", (error, count > 16), (0, true));
    let number = |at: usize| u32::from_le_bytes(output[at * 4..][..4].try_into().unwrap());
    check("the registers", number(0), 0x0100_00ED);
    check("the interface of the bus", number(2), 0x11E8_1234);
    check("the setting of its key", number(3), 1234);
    let text: Vec<u16> = output[16..count.max(16)]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let text = String::from_utf16_lossy(&text);
    let is_whole = text.starts_with(r"PCI\VEN_1234&DEV_11E8&SUBSYS_") && text.ends_with("\0\0");
    check("the hardware IDs", is_whole, true);

    let mut result = [0u8; 4];
    let found = device.ask(FACTORIAL, &10u32.to_le_bytes(), &mut result);
    check("with an interrupt", found, (0, 4));
    check("the factorial", u32::from_le_bytes(result), 3_628_800);

    let data: Vec<u8> = (0..4096u32).map(|n| (n * 7 >> 3) as u8).collect();
    let mut back = vec![0u8; 4096];
    let found = device.ask(COPY, &data, &mut back);
    check(
        "the memory in a row",
        (found, back == data),
        ((0, 4096), true),
    );

    // Not aligned, so that it has two pieces.
    let mut source = vec![0u8; 8192];
    source[100..4196].copy_from_slice(&data);
    let found = device.ask(SEND, &[], &mut source[100..4196]);
    check("straight from the program", found, (0, 4096));
    let mut target = vec![0u8; 8192];
    let found = device.ask(FETCH, &[], &mut target[2100..6196]);
    check("straight to the program", found, (0, 4096));
    let is_alone = target[..2100]
        .iter()
        .chain(&target[6196..])
        .all(|&byte| byte == 0);
    check(
        "what has arrived",
        (&target[2100..6196] == data, is_alone),
        (true, true),
    );

    let (_, _) = device.ask(INFORMATION, &[], &mut output);
    // The factorial, two of `COPY`, and one for each piece, which can be together.
    check("how many have arrived", output[4] >= 5, true);
}

// --- Installing it ---

const FOLDER: &str = r"C:\Pruebas\edu";
const INF: &str = r"C:\Pruebas\edu\edu_driver.inf";
const SERVICE: &str = "windrost_edu";
const NO_DRIVER: u32 = 28;
const CLASS: &str = "{d5c36a3e-0b0e-4b6e-9c5a-1f2e6e0b7a41}";
/// That of the driver.
static INTERFACE: devices::Guid = devices::Guid(
    0x8C2B_1E5A,
    0x6D0F,
    0x4C37,
    [0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1],
);

/// The path to open it. Empty if there is none.
fn path_of(id: &str) -> String {
    devices::interface(id, &INTERFACE).unwrap_or_default()
}

fn find() -> devices::Device {
    let all = devices::list(false).into_iter();
    let mut all = all.filter(|one| one.id.starts_with(r"PCI\VEN_1234&DEV_11E8&"));
    all.next()
        .expect("QEMU has to be opened with `-device edu`")
}

fn check_state(what: &str, problem: u32) {
    check(what, find().problem, problem);
    check(
        "whether it can be opened",
        path_of(&find().id).is_empty(),
        problem != 0,
    );
}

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
        use_it(&Device::open(&path_of(&id)).expect("it works"));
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
    use_it(&device);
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
    use_it(&Device::open(&path_of(&id)).expect("it works"));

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
    println!("edu: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
