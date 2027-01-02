//! Test of the drivers of USB devices: `usb_driver`, and `usb_framework_driver`, which is made with KMDF,
//! drive two that only exist in `.github/usb_devices.py` (`boot.py --usb`): one of them whole, and the
//! other one a function of a device that has more. At the end, the programs use them on their own, with
//! WinUSB. It installs drivers and loads code in the kernel, so it is only for windrost: it must never be
//! among the ones that are compared with Windows.

#[allow(dead_code, reason = "the tests of `edu` use the rest")]
#[path = "../driver_question.rs"]
mod driver_question;
#[allow(dead_code, reason = "the tests of `edu` use the rest")]
#[path = "../edu_device.rs"]
mod edu_device;

use edu_device::{Device, NO_DRIVER, WRONG, check, order};
use ordenes::devices;
use ordenes::drivers::{self, State};
use ordenes::line::function;
use std::ffi::c_void;
use std::process::ExitCode;
use std::ptr::null;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{fs, thread};

const ABOUT: u32 = order(0x800, 0);
const ECHO: u32 = order(0x801, 0);
const LISTEN: u32 = order(0x802, 0);
const KEEP: u32 = order(0x803, 0);
const REFUSED: u32 = order(0x804, 0);
const RESTART: u32 = order(0x805, 0);
const RESET: u32 = order(0x806, 0);
const CHOOSE: u32 = order(0x807, 0);
const CYCLE: u32 = order(0x808, 0);

// Only of the one made with KMDF.
const TEXT: u32 = order(0x809, 0);
const ALWAYS: u32 = order(0x80A, 0);

/// The problem of one that its driver has not started.
const CANNOT_START: u32 = 10;

const WHOLE: &str = r"USB\VID_1209&PID_0004\";
const PARENT: &str = r"USB\VID_1209&PID_0005\";
const FUNCTION: &str = r"USB\VID_1209&PID_0005&MI_01\";
/// The one of the device that windrost uses.
const OTHER: &str = r"USB\VID_1209&PID_0005&MI_00\";

static INTERFACE: devices::Guid = devices::Guid(
    0x2F0A_7C31,
    0x4D5E,
    0x4B8B,
    [0xA1, 0xC6, 0x7E, 0x90, 0xD2, 0xB3, 0xF4, 0x15],
);

/// That of `only_winusb.inf`.
static OF_PROGRAMS: devices::Guid = devices::Guid(
    0x6E45_736A,
    0x2B1B,
    0x4078,
    [0xB7, 0x72, 0xB3, 0xAF, 0x2B, 0x6F, 0xDE, 0x1C],
);

/// One of the drivers.
struct Subject {
    name: &'static str,
    inf: &'static str,
    has_framework: bool,
}

const SUBJECTS: [Subject; 2] = [
    Subject {
        name: "usb_driver",
        inf: include_str!("../../usb_driver/usb_driver.inf"),
        has_framework: false,
    },
    Subject {
        name: "usb_framework_driver",
        inf: include_str!("../../usb_framework_driver/usb_framework_driver.inf"),
        has_framework: true,
    },
];

fn find(start: &str) -> Option<devices::Device> {
    let mut all = devices::list(false).into_iter();
    all.find(|one| one.id.starts_with(start))
}

fn problem(start: &str) -> Option<u32> {
    find(start).map(|one| one.problem)
}

fn path_of(start: &str, interface: &devices::Guid) -> String {
    let id = find(start).map(|one| one.id).unwrap_or_default();
    devices::interface(&id, interface).unwrap_or_default()
}

fn path(start: &str) -> String {
    path_of(start, &INTERFACE)
}

fn open(start: &str) -> Device {
    Device::open(&path(start)).expect("it can be opened")
}

/// Waits until it is so. What is plugged in is looked for every two seconds.
fn wait(is_so: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_so() {
        if start.elapsed() > Duration::from_secs(60) {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

// --- A request that waits ---

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: [usize; 2],
    offset: u64,
    event: usize,
}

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
    fn CreateMutexW(security: *const c_void, is_own: i32, name: *const u16) -> usize;
    fn ReleaseMutex(mutex: usize) -> i32;
    fn CreateEventW(security: *const c_void, manual: i32, initial: i32, name: *const u16) -> usize;
    fn DeviceIoControl(
        handle: usize,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        handle: usize,
        overlapped: *mut Overlapped,
        count: *mut u32,
        waits: i32,
    ) -> i32;
    fn CancelIoEx(handle: usize, overlapped: *mut Overlapped) -> i32;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
    fn GetLastError() -> u32;
}

/// It listens to what the device says, and nobody has told it anything.
struct Listening {
    handle: usize,
    overlapped: Box<Overlapped>,
    _room: Box<[u8; 512]>,
}

impl Listening {
    fn start(path: &str) -> Self {
        const READ_AND_WRITE: u32 = 0xC000_0000;
        const OVERLAPPED: u32 = 0x4000_0000;
        const PENDING: u32 = 997;
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut room = Box::new([0; 512]);
        // SAFETY: the blocks are in their own memory, and they last until the request ends.
        unsafe {
            let handle = CreateFileW(path.as_ptr(), READ_AND_WRITE, 3, null(), 3, OVERLAPPED, 0);
            let mut overlapped = Box::new(Overlapped {
                event: CreateEventW(null(), 1, 0, null()),
                ..Overlapped::default()
            });
            let target = room.as_mut_ptr().cast();
            let none = std::ptr::null_mut();
            let result = DeviceIoControl(
                handle,
                LISTEN,
                null(),
                0,
                target,
                512,
                none,
                &mut *overlapped,
            );
            check("it waits", (result, GetLastError()), (0, PENDING));
            Self {
                handle,
                overlapped,
                _room: room,
            }
        }
    }

    fn cancel(&mut self) {
        // SAFETY: it is that request.
        let result = unsafe { CancelIoEx(self.handle, &mut *self.overlapped) };
        check("cancelling it", result, 1);
    }

    /// How it ends, which has to be soon.
    fn end(mut self) -> u32 {
        const TEN_SECONDS: u32 = 10_000;
        let mut count = 0;
        // SAFETY: as above.
        unsafe {
            if WaitForSingleObject(self.overlapped.event, TEN_SECONDS) != 0 {
                check("it ends", false, true);
                // Its memory cannot be given back.
                std::mem::forget(self);
                return u32::MAX;
            }
            match GetOverlappedResult(self.handle, &mut *self.overlapped, &mut count, 1) {
                0 => GetLastError(),
                _ => 0,
            }
        }
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: they are its own.
        unsafe {
            CloseHandle(self.handle);
            CloseHandle(self.overlapped.event);
        }
    }
}

const ABORTED: u32 = 995;

// --- What is done with it ---

fn echo(what: &str, device: &Device, size: usize) {
    let data: Vec<u8> = (0..size).map(|n| ((n * 7) >> 3) as u8).collect();
    let mut back = vec![0; size];
    let result = device.ask(ECHO, &data, &mut back);
    check(what, (result, back == data), ((0, size), true));
}

/// What only the framework has: the texts of the device, and reading all the time.
fn use_framework(device: &Device, is_whole: bool) {
    let mut room = [0; 128];
    let (error, size) = device.ask(TEXT, &[], &mut room);
    let units = room[..size].as_chunks().0.iter();
    let units: Vec<u16> = units.map(|two| u16::from_le_bytes(*two)).collect();
    let name = match is_whole {
        true => "Dispositivo sin controlador",
        false => "Mezcla de pruebas",
    };
    check(
        "its name",
        (error, String::from_utf16_lossy(&units).as_str()),
        (0, name),
    );
    let product = if is_whole { 4 } else { 5 };
    let links = [r"\\.\UsbFramework0", r"\\.\UsbFramework1"];
    let all = links.iter().filter_map(|link| Device::open(link).ok());
    let mut products = all.map(|other| {
        let mut about = [0; 36];
        other.ask(ABOUT, &[], &mut about);
        about[10]
    });
    check("by its link", products.any(|one| one == product), true);
    let data: Vec<u8> = (0..5000u32).map(|n| ((n * 11) >> 2) as u8).collect();
    for what in ["reading all the time", "again"] {
        let mut back = vec![0; data.len()];
        let result = device.ask(ALWAYS, &data, &mut back);
        check(what, (result, back == data), ((0, data.len()), true));
        echo("after that", device, 700);
    }
}

fn use_it(subject: &Subject, start: &str) {
    let device = open(start);
    let is_whole = start == WHOLE;
    let mut about = [0; 36];
    check("what it is", device.ask(ABOUT, &[], &mut about), (0, 36));
    let product = u16::from_le_bytes([about[10], about[11]]);
    check("its product", product, if is_whole { 4 } else { 5 });
    check("it is fast", about[18], 1);
    check("its endpoints", about[19], 2);
    check("its interface", about[20], u8::from(!is_whole));
    check("those that it sees", about[21], 1);
    let number = |at: usize| u32::from_le_bytes(about[at..][..4].try_into().unwrap());
    check("the setting of its key", number(24), 4321);
    check("the bus counts the time", number(28), 1);
    check("its port", number(32), 3);

    echo("a little", &device, 5);
    echo("a packet", &device, 512);
    echo("a lot", &device, 100_000);

    let mut back = [0; 64];
    let result = device.ask(KEEP, b"windrost", &mut back);
    check(
        "what it keeps",
        (result, &back[..8]),
        ((0, 8), &b"windrost"[..]),
    );
    let result = device.ask(REFUSED, &[], &mut back[..8]);
    check("what it refuses", result, (0, 8));
    /// `USBD_STATUS_STALL_PID`.
    const STALL: [u8; 4] = 0xC000_0004u32.to_le_bytes();
    check("how it says it", &back[4..8], &STALL[..]);
    check("that it has failed", back[3] & 0xC0, 0xC0);
    echo("after that", &device, 300);

    let mut waiting = Listening::start(&path(start));
    thread::sleep(Duration::from_millis(200));
    waiting.cancel();
    check("it is cancelled", waiting.end(), ABORTED);
    echo("after cancelling", &device, 1000);
    let waiting = Listening::start(&path(start));
    thread::sleep(Duration::from_millis(200));
    check("starting again", device.ask(RESTART, &[], &mut []), (0, 0));
    check("the one that waited", waiting.end(), ABORTED);
    echo("after starting again", &device, 1000);
    check("choosing", device.ask(CHOOSE, &[], &mut []), (0, 0));
    echo("after choosing", &device, 1000);
    if subject.has_framework {
        use_framework(&device, is_whole);
    }
    if is_whole {
        check("resetting", device.ask(RESET, &[], &mut []), (0, 0));
        echo("after resetting", &device, 1000);
    }
}

/// What its `.inf` has left in the registry, as a program reads it.
fn setting_of(start: &str) -> Option<u32> {
    type Open = unsafe extern "system" fn(usize, *const devices::Info, u32, u32, u32, u32) -> usize;
    type Query =
        unsafe extern "system" fn(usize, *const u8, usize, *mut u32, *mut u32, *mut u32) -> i32;
    type Close = unsafe extern "system" fn(usize) -> i32;
    const GLOBAL: u32 = 1;
    const OF_DEVICE: u32 = 1;
    const QUERY_VALUE: u32 = 1;
    let (list, info) = devices::List::with(&find(start)?.id).ok()?;
    // SAFETY: they have these shapes, and the sizes are those of each thing.
    unsafe {
        let open = function(c"setupapi.dll", c"SetupDiOpenDevRegKey")?;
        let open = std::mem::transmute::<*const c_void, Open>(open);
        let query = function(c"advapi32.dll", c"RegQueryValueExA")?;
        let query = std::mem::transmute::<*const c_void, Query>(query);
        let close = function(c"advapi32.dll", c"RegCloseKey")?;
        let close = std::mem::transmute::<*const c_void, Close>(close);
        let key = open(list.0, &info, GLOBAL, 0, OF_DEVICE, QUERY_VALUE);
        if key == usize::MAX {
            return None;
        }
        let (mut kind, mut value, mut size) = (0, 0, 4);
        let name = c"Setting".as_ptr().cast();
        let code = query(key, name, 0, &mut kind, &mut value, &mut size);
        close(key);
        (code == 0).then_some(value)
    }
}

fn cycle() {
    let device = open(WHOLE);
    check("cycling", device.ask(CYCLE, &[], &mut []).0, 0);
    drop(device);
    // It says that it is done before it starts.
    thread::sleep(Duration::from_secs(1));
}

/// `services.exe` starts what is plugged in, and looks for it every two seconds. Here it finds it
/// without its driver twice in a row, although it has had it in between: it has to be started too.
fn cycle_as_before() {
    // Whoever changes the devices has it: meanwhile, `services.exe` sees them but cannot start them.
    let name: Vec<u16> = r"Global\windrost-devices"
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: the name ends in a null, and the handle is its own.
    let turn = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    check("the turn", unsafe { WaitForSingleObject(turn, 60_000) }, 0);
    cycle();
    thread::sleep(Duration::from_secs(4));
    check("it waits for its turn", problem(WHOLE), Some(CANNOT_START));
    let id = find(WHOLE).expect("it is there").id;
    let result = drivers::change(&id, State::Enabled);
    check("starting it", result, Ok(()));
    // SAFETY: as above.
    unsafe {
        ReleaseMutex(turn);
        CloseHandle(turn);
    }
    // It has nothing to do now, and will look again in two seconds.
    thread::sleep(Duration::from_secs(1));
    cycle();
}

fn round(subject: &Subject, turn: usize) {
    println!("--- {} ---", subject.name);
    let folder = format!(r"C:\Pruebas\{}", subject.name);
    _ = fs::create_dir_all(&folder);
    let inf = format!(r"{folder}\{}.inf", subject.name);
    fs::write(&inf, subject.inf).unwrap();
    let file = format!("{}.dll", subject.name);
    fs::copy(format!(r"C:\Pruebas\{file}"), format!(r"{folder}\{file}")).unwrap();

    for one in [WHOLE, FUNCTION] {
        check("without a driver", problem(one), Some(NO_DRIVER));
        check("it cannot be opened", path(one).as_str(), "");
    }
    check("the one of windrost", problem(OTHER), Some(0));
    check("installing it", drivers::install(0, &inf), Ok(false));
    for one in [WHOLE, FUNCTION] {
        check("its setting", setting_of(one), Some(4321));
        println!("{one}");
        check("installed", problem(one), Some(0));
        use_it(subject, one);
    }
    check("the one of windrost", problem(OTHER), Some(0));
    check("the one that has both", problem(PARENT), Some(0));

    for one in [WHOLE, FUNCTION] {
        println!("{one}");
        let id = find(one).expect("it is there").id;
        let device = open(one);
        let result = drivers::change(&id, State::Disabled);
        check("disabling it while it is open", result, Err(drivers::BUSY));
        echo("it goes on", &device, 10);
        drop(device);
        let result = drivers::change(&id, State::Disabled);
        check("disabling it", result, Ok(()));
        check("disabled", problem(one), Some(22));
        check("looking again", drivers::scan(), Ok(()));
        check("still disabled", problem(one), Some(22));
        let result = drivers::change(&id, State::Enabled);
        check("enabling it", result, Ok(()));
        check("enabled", problem(one), Some(0));
        let result = drivers::change(&id, State::Restarted);
        check("restarting it", result, Ok(()));
        echo("after restarting", &open(one), 1000);
    }

    println!("As if it was plugged in again.");
    cycle();
    check("it comes back", wait(|| problem(WHOLE) == Some(0)), true);
    echo("it works", &open(WHOLE), 1000);
    cycle_as_before();
    check("it comes back", wait(|| problem(WHOLE) == Some(0)), true);
    echo("it works", &open(WHOLE), 1000);

    let waiting = Listening::start(&path(WHOLE));
    println!("Quita el dispositivo {turn}.");
    let error = waiting.end();
    check(
        "the one that waited fails",
        ![0, u32::MAX].contains(&error),
        true,
    );
    check("it is gone", wait(|| problem(WHOLE).is_none()), true);
    check("the other one is not", problem(FUNCTION), Some(0));
    echo("it works", &open(FUNCTION), 1000);
    println!("Pon el dispositivo {turn}.");
    check("it comes back", wait(|| problem(WHOLE) == Some(0)), true);
    echo("it works", &open(WHOLE), 1000);

    remove();
}

/// The driver that they have goes away.
fn remove() {
    let name = find(WHOLE).and_then(|one| {
        let sheet = devices::Sheet::open(&one.id);
        Some(sheet.text(&devices::key::DRIVER_FILE)).filter(|name| !name.is_empty())
    });
    let result = drivers::remove(&name.expect("it has a driver"), true);
    check("removing it", result, Ok(()));
    for one in [WHOLE, FUNCTION] {
        check("without a driver", problem(one), Some(NO_DRIVER));
    }
}

// --- Without a driver of their own ---

#[link(name = "winusb", kind = "raw-dylib")]
unsafe extern "system" {
    fn WinUsb_Initialize(device: usize, target: *mut usize) -> i32;
    fn WinUsb_Free(handle: usize) -> i32;
    fn WinUsb_QueryInterfaceSettings(handle: usize, setting: u8, target: *mut [u8; 9]) -> i32;
    fn WinUsb_ReadPipe(
        handle: usize,
        pipe: u8,
        data: *mut u8,
        size: u32,
        moved: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WinUsb_WritePipe(
        handle: usize,
        pipe: u8,
        data: *const u8,
        size: u32,
        moved: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

/// A program uses it with `winusb.dll`. `meanwhile`: what is done while it has it open.
fn use_winusb(start: &str, meanwhile: impl FnOnce()) {
    const READ_AND_WRITE: u32 = 0xC000_0000;
    const OVERLAPPED: u32 = 0x4000_0000;
    let path = path_of(start, &OF_PROGRAMS);
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let none = std::ptr::null_mut();
    // SAFETY: the sizes are those of the buffers, and nothing is left waiting.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ_AND_WRITE, 3, null(), 3, OVERLAPPED, 0);
        check("it can be opened", file != usize::MAX, true);
        let (mut usb, mut moved, mut own) = (0, 0, [0; 9]);
        check("started", WinUsb_Initialize(file, &mut usb), 1);
        WinUsb_QueryInterfaceSettings(usb, 0, &mut own);
        let interface = u8::from(start == FUNCTION);
        check("its interface", (own[2], own[4]), (interface, 2));
        let (data, mut back) = (b"hola", [0; 512]);
        let done = WinUsb_WritePipe(usb, 2, data.as_ptr(), 4, &mut moved, none);
        check("sent", (done, moved), (1, 4));
        let done = WinUsb_ReadPipe(usb, 0x81, back.as_mut_ptr(), 512, &mut moved, none);
        check("back", (done, &back[..moved as usize]), (1, &data[..]));
        meanwhile();
        WinUsb_Free(usb);
        CloseHandle(file);
    }
}

fn with_winusb(turn: usize) {
    println!("--- WinUSB ---");
    let folder = r"C:\Pruebas\only_winusb";
    _ = fs::create_dir_all(folder);
    let inf = format!(r"{folder}\only_winusb.inf");
    fs::write(&inf, include_str!("../../usb_driver/only_winusb.inf")).unwrap();
    check("installing it", drivers::install(0, &inf), Ok(false));
    for one in [WHOLE, FUNCTION] {
        println!("{one}");
        check("installed", problem(one), Some(0));
        let id = find(one).expect("it is there").id;
        use_winusb(one, || {
            let result = drivers::change(&id, State::Disabled);
            check("disabling it while it is open", result, Err(drivers::BUSY));
        });
        let result = drivers::change(&id, State::Disabled);
        check("disabling it", result, Ok(()));
        check("disabled", problem(one), Some(22));
        check("without a name", path_of(one, &OF_PROGRAMS).as_str(), "");
        let result = drivers::change(&id, State::Enabled);
        check("enabling it", result, Ok(()));
        use_winusb(one, || ());
    }
    check("the one of windrost", problem(OTHER), Some(0));
    println!("Quita el dispositivo {turn}.");
    check("it is gone", wait(|| problem(WHOLE).is_none()), true);
    use_winusb(FUNCTION, || ());
    println!("Pon el dispositivo {turn}.");
    check("it comes back", wait(|| problem(WHOLE) == Some(0)), true);
    use_winusb(WHOLE, || ());
    remove();
    check("without a name", path_of(WHOLE, &OF_PROGRAMS).as_str(), "");
}

fn main() -> ExitCode {
    driver_question::answer();
    check(
        "they are there",
        wait(|| problem(WHOLE).is_some() && problem(FUNCTION).is_some()),
        true,
    );
    for (turn, subject) in (1..).zip(&SUBJECTS) {
        round(subject, turn);
    }
    with_winusb(SUBJECTS.len() + 1);
    println!("usb: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
