//! Test of the drivers: loading and unloading `test_driver.sys` as a service, and what a program can
//! ask of it. It writes in the registry and loads code in the kernel, so it is only for windrost: it
//! must never be among the ones that are compared with Windows.

use ordenes::registry::{DWORD, Path, READ, SZ, WRITE, text_data};
use ordenes::services::{Change, Manager, Service, stop};
use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{fs, thread};

const STOPPED: u32 = 1;
const STOPPING: u32 = 3;
const RUNNING: u32 = 4;
const LIMIT: Duration = Duration::from_secs(30);
const NAME: &str = "WindrostTest";
const FILE: &str = r"C:\Pruebas\test_driver.dll";
const DEVICE: &str = r"\\.\WindrostTest";

const READ_IT: u32 = 0x8000_0000;
const WRITE_IT: u32 = 0x4000_0000;
const OVERLAPPED: u32 = 0x4000_0000;
const INVALID: usize = usize::MAX;

const IO_PENDING: u32 = 997;
const MORE_DATA: u32 = 234;

/// The orders of the driver, as it has them.
const fn order(number: u32, method: u32, access: u32) -> u32 {
    0x22 << 16 | access << 14 | number << 2 | method
}
const REVERSE: u32 = order(0x800, 0, 0);
const ADD: u32 = order(0x801, 1, 0);
const FILL: u32 = order(0x801, 2, 0);
const COPY: u32 = order(0x802, 3, 0);
const WAIT: u32 = order(0x803, 0, 0);
const RELEASE: u32 = order(0x804, 0, 0);
const DELAY: u32 = order(0x805, 0, 0);
const CHECK: u32 = order(0x806, 0, 0);
const GREETING: u32 = order(0x807, 0, 0);
const PROTECTED: u32 = order(0x808, 0, 2);
const WARN: u32 = order(0x809, 0, 0);
const COUNTS: u32 = order(0x80A, 0, 0);

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    status: u64,
    information: u64,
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
    fn ReadFile(
        handle: usize,
        target: *mut u8,
        size: u32,
        count: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        handle: usize,
        source: *const u8,
        size: u32,
        count: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn GetOverlappedResult(
        handle: usize,
        overlapped: *mut Overlapped,
        count: *mut u32,
        wait: i32,
    ) -> i32;
    fn CancelIoEx(handle: usize, overlapped: *mut Overlapped) -> i32;
    fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16) -> usize;
    fn CreateIoCompletionPort(file: usize, port: usize, key: usize, threads: u32) -> usize;
    fn GetQueuedCompletionStatus(
        port: usize,
        count: *mut u32,
        key: *mut usize,
        overlapped: *mut *mut Overlapped,
        ms: u32,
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

fn error<T>(result: Result<T, u32>) -> u32 {
    result.err().unwrap_or(0)
}

/// What a call of Windows says with a zero.
fn last(result: i32) -> Result<(), u32> {
    // SAFETY: it has no requirements.
    let error = unsafe { GetLastError() };
    if result != 0 { Ok(()) } else { Err(error) }
}

/// The device, open.
struct Device(usize);

impl Device {
    fn open(access: u32, flags: u32) -> Result<Self, u32> {
        const EXISTING: u32 = 3;
        let path = wide(DEVICE);
        // SAFETY: the name ends in a null.
        let handle = unsafe { CreateFileW(path.as_ptr(), access, 3, null(), EXISTING, flags, 0) };
        last((handle != INVALID).into()).map(|()| Self(handle))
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
        (error(last(result)), returned as usize)
    }

    /// Leaves it pending. Both blocks have to last until it ends.
    unsafe fn begin(
        &self,
        code: u32,
        input: &u32,
        output: &mut u64,
        overlapped: &mut Overlapped,
    ) -> u32 {
        // SAFETY: the sizes are those of the blocks.
        error(last(unsafe {
            DeviceIoControl(
                self.0,
                code,
                (&raw const *input).cast(),
                4,
                (&raw mut *output).cast(),
                8,
                null_mut(),
                overlapped,
            )
        }))
    }

    fn result(&self, overlapped: &mut Overlapped) -> (u32, u32) {
        let mut count = 0;
        // SAFETY: the operation is one of this file.
        let result = unsafe { GetOverlappedResult(self.0, overlapped, &mut count, 1) };
        (error(last(result)), count)
    }

    fn write(&self, text: &[u8]) -> (u32, u32) {
        let (mut count, size) = (0, text.len() as u32);
        // SAFETY: the size is that of the block.
        let result = unsafe { WriteFile(self.0, text.as_ptr(), size, &mut count, null_mut()) };
        (error(last(result)), count)
    }

    fn read(&self, target: &mut [u8], offset: u64) -> (u32, u32) {
        let mut overlapped = Overlapped {
            offset,
            ..Overlapped::default()
        };
        let (mut count, size) = (0, target.len() as u32);
        let target = target.as_mut_ptr();
        // SAFETY: the size is that of the block.
        let result = unsafe { ReadFile(self.0, target, size, &mut count, &mut overlapped) };
        (error(last(result)), count)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { CloseHandle(self.0) };
    }
}

fn state_of(service: &Service) -> u32 {
    service.status().map_or(0, |status| status.state)
}

fn wait_for(service: &Service, state: u32) -> u32 {
    let start = Instant::now();
    while state_of(service) != state && start.elapsed() < LIMIT {
        thread::sleep(Duration::from_millis(50));
    }
    state_of(service)
}

fn run(program: &str, arguments: &[&str]) -> (String, i32) {
    let output = Command::new(program).args(arguments).output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (text, output.status.code().unwrap_or(-1))
}

fn parameters() -> Path {
    let key = format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{NAME}\Parameters");
    Path::parse(&key).unwrap()
}

fn set_parameter(name: &str, value: Option<u32>) {
    let (key, _) = parameters().create(READ | WRITE).unwrap();
    match value {
        Some(value) => key.set(name, DWORD, &value.to_le_bytes()).unwrap(),
        None => key.delete_value(name).unwrap(),
    }
}

fn new(path: &str) -> Change {
    Change {
        kind: Some(1),
        start: Some(3),
        path: Some(path.into()),
        ..Change::default()
    }
}

/// What a program asks one thing at a time.
fn one_by_one(device: &Device) {
    let mut output = [0u8; 16];
    let found = device.ask(REVERSE, b"windrost", &mut output);
    check(
        "buffered",
        (found, &output[..8]),
        ((0, 8), &b"tsordniw"[..]),
    );

    let mut big = vec![1u8; 10_000];
    let found = device.ask(ADD, &[2], &mut big[1..]);
    check("it reads the memory", found, (0, 9_999));
    let is_same = big[0] == 1 && big[1..].iter().all(|&byte| byte == 1);
    check("which it does not change", is_same, true);
    let found = device.ask(FILL, &[2], &mut big[1..]);
    check("it writes in the memory", found, (0, 9_999));
    let is_same = big[0] == 1 && big[1..].iter().all(|&byte| byte == 3);
    check("all of it", is_same, true);

    let found = device.ask(COPY, b"as it is", &mut output);
    check("neither", (found, &output[..8]), ((0, 8), &b"as it is"[..]));
    let mut returned = 7;
    // SAFETY: the address is not good, and the driver has to notice.
    let result = unsafe {
        let (bad, target) = (0x10 as *const c_void, output.as_mut_ptr().cast());
        DeviceIoControl(device.0, COPY, bad, 8, target, 8, &mut returned, null_mut())
    };
    check("bad address", (error(last(result)), returned), (998, 0));

    let mut greeting = [0u8; 64];
    let (error, count) = device.ask(GREETING, &[], &mut greeting);
    let text = text_data("Hello, ñandú");
    let is_same = greeting[..count] == text[..text.len() - 2];
    check("the greeting of its key", (error, is_same), (0, true));

    check(
        "a warning",
        device.ask(WARN, &[], &mut output),
        (MORE_DATA, 4),
    );
    check("its data", &output[..4], b"more");
    check(
        "unknown order",
        device.ask(order(0x900, 0, 0), &[], &mut []),
        (1, 0),
    );
    check("allowed order", device.ask(PROTECTED, &[], &mut []), (0, 0));
    let reader = Device::open(READ_IT, 0).unwrap();
    check("only reading", reader.ask(PROTECTED, &[], &mut []), (5, 0));

    let start = Instant::now();
    let found = device.ask(DELAY, &300u32.to_le_bytes(), &mut []);
    // The information is the IRQL where it ended.
    check("waiting for the driver", found, (0, 2));
    check(
        "it has waited",
        start.elapsed() >= Duration::from_millis(280),
        true,
    );

    check("write", device.write(b"some text"), (0, 9));
    let mut back = [0u8; 32];
    check("read", device.read(&mut back, 5), (0, 4));
    check("what is read", &back[..4], b"text");
    check("end", device.read(&mut back, 9).0, 38);
}

/// Several at once.
fn pending() {
    let device = Device::open(READ_IT | WRITE_IT, OVERLAPPED).unwrap();
    let input = 200u32;
    let mut outputs = [0u64; 3];
    // SAFETY: it has no requirements.
    let events = [0; 3].map(|_: u32| unsafe { CreateEventW(null(), 1, 0, null()) });
    let mut all = events.map(|event| Overlapped {
        event,
        ..Overlapped::default()
    });
    for (output, overlapped) in outputs.iter_mut().zip(&mut all) {
        // SAFETY: they last until the end of the function, where they have already ended.
        let begun = unsafe { device.begin(WAIT, &input, output, overlapped) };
        check("pending", begun, IO_PENDING);
    }
    let [first, second, third] = &mut all;
    // SAFETY: it is one of this file.
    let result = unsafe { CancelIoEx(device.0, second) };
    check("cancel", error(last(result)), 0);
    check("cancelled", device.result(second), (995, 0));
    let mut release = Overlapped::default();
    // SAFETY: as above.
    let mut none = 0;
    let begun = unsafe { device.begin(RELEASE, &input, &mut none, &mut release) };
    check("release", (begun, release.information), (0, 2));
    check("the first one", device.result(first), (0, 8));
    check("the last one", device.result(third), (0, 8));
    check("their numbers", outputs, [1, 0, 2]);

    // SAFETY: the port and the file are open.
    let port = unsafe { CreateIoCompletionPort(device.0, 0, 77, 0) };
    let mut delayed = Overlapped::default();
    // SAFETY: as above.
    let begun = unsafe { device.begin(DELAY, &input, &mut none, &mut delayed) };
    check("with a port", begun, IO_PENDING);
    let (mut count, mut key, mut which) = (0, 0, null_mut());
    // SAFETY: the pointers are valid during the call.
    let result = unsafe { GetQueuedCompletionStatus(port, &mut count, &mut key, &mut which, 5000) };
    check("notified", (error(last(result)), count, key), (0, 2, 77));
    check("which one", which == &raw mut delayed, true);

    // Closing the file ends what was left: the driver is told.
    let (mut left, mut output) = (Overlapped::default(), 0);
    // SAFETY: closing waits for it.
    unsafe { device.begin(WAIT, &input, &mut output, &mut left) };
    // SAFETY: it is one of this file.
    unsafe { CancelIoEx(device.0, null_mut()) };
    check("cancel all", device.result(&mut left), (995, 0));
    for handle in events.into_iter().chain([port]) {
        // SAFETY: they are its own.
        unsafe { CloseHandle(handle) };
    }
}

fn own_checks(device: &Device) {
    let mut output = vec![0u8; 4096];
    let (error, count) = device.ask(CHECK, &[], &mut output);
    check("the checks of the driver", error, 0);
    if count >= 8 {
        let number = |at| u32::from_le_bytes(output[at..at + 4].try_into().unwrap());
        let text = String::from_utf8_lossy(&output[8..count]);
        println!("the driver has checked {} things", number(4));
        check("what is wrong in the driver", (number(0), &*text), (0, ""));
    }
}

fn life(manager: &Manager) {
    if let Ok(old) = manager.service(NAME, EVERYTHING) {
        let _ = stop(manager, NAME, LIMIT);
        let _ = old.delete();
    }
    let service = manager.create(NAME, &new(FILE)).unwrap();
    let configuration = service.configuration().unwrap();
    check("its kind", configuration.kind, 1);
    check("its path", configuration.path, format!(r"\??\{FILE}"));
    check("no account", configuration.account, String::new());
    let (key, _) = parameters().create(READ | WRITE).unwrap();
    key.set("Greeting", SZ, &text_data("Hello, ñandú")).unwrap();
    drop(key);

    check("without it", error(Device::open(READ_IT, 0)), 2);
    set_parameter("Fail", Some(1));
    // `STATUS_DEVICE_NOT_READY`.
    check("it does not want to", error(service.start(&[])), 21);
    check("it stays stopped", state_of(&service), STOPPED);
    set_parameter("Fail", None);

    check("start", error(service.start(&[])), 0);
    check("running", state_of(&service), RUNNING);
    check("start again", error(service.start(&[])), 1056);
    let device = Device::open(READ_IT | WRITE_IT, 0).unwrap();
    one_by_one(&device);
    pending();
    own_checks(&device);
    let mut counts = [0u8; 8];
    device.ask(COUNTS, &[], &mut counts);
    // Those of `one_by_one` and `pending`, and the one that the driver opens.
    check("open files", counts, [1, 0, 0, 0, 3, 0, 0, 0]);

    check("pause", error(service.control(2)), 1052);
    check("stop with a file open", error(service.control(1)), 0);
    check("stopping", state_of(&service), STOPPING);
    check("no more files", Device::open(READ_IT, 0).is_err(), true);
    check("the open one goes on", device.write(b"x"), (0, 1));
    drop(device);
    check("stopped at last", wait_for(&service, STOPPED), STOPPED);
    check("stop again", error(service.control(1)), 1062);

    for _ in 0..20 {
        let result = service.start(&[]).and_then(|()| service.control(1));
        if result.is_err() {
            check("many times", error(result), 0);
        }
    }
    check("after many times", state_of(&service), STOPPED);
    let (text, code) = run("sc", &["query", NAME]);
    check(
        "sc query",
        (text.contains("KERNEL_DRIVER"), code),
        (true, 0),
    );
    let (_, code) = run("net", &["start", NAME]);
    check("net start", (code, state_of(&service)), (0, RUNNING));
    let (_, code) = run("sc", &["stop", NAME]);
    check("sc stop", (code, wait_for(&service, STOPPED)), (0, STOPPED));

    set_parameter("Stay", Some(1));
    check("one that stays", error(service.start(&[])), 0);
    check("it cannot stop", error(service.control(1)), 1052);
    check("it is running", state_of(&service), RUNNING);
    check("delete", error(service.delete()), 0);
}

/// Files that are not drivers, or that this kernel cannot load.
fn bad_ones(manager: &Manager) {
    let folder = std::env::temp_dir();
    let text = folder.join("text.sys");
    fs::write(&text, "this is not a driver").unwrap();
    for (what, path, expected) in [
        ("missing file", r"C:\Pruebas\missing.sys".into(), 2),
        ("not a program", text.display().to_string(), 193),
        // It asks for functions of `kernel32.dll`, which the kernel does not have.
        ("a program", r"C:\Pruebas\drivers.exe".into(), 0),
    ] {
        let service = manager.create("WindrostBad", &new(&path)).unwrap();
        let found = error(service.start(&[]));
        if expected == 0 {
            println!("{what}: {found}");
            check(what, found != 0, true);
        } else {
            check(what, found, expected);
        }
        check("still stopped", state_of(&service), STOPPED);
        check("it is deleted", error(service.delete()), 0);
    }
    let _ = fs::remove_file(text);
}

const EVERYTHING: u32 = 0xF_01FF;
const ALL_MANAGER: u32 = 0xF_003F;

/// The first time it leaves a driver that starts on its own and restarts, and the second one it
/// looks at whether it is there.
fn restart(manager: &Manager) -> ExitCode {
    let name = NAME;
    let change = Change {
        start: Some(1),
        ..new(FILE)
    };
    match manager.create(name, &change) {
        Ok(service) => {
            check("start", error(service.start(&[])), 0);
            run("shutdown", &["/r", "/t", "0"]);
            thread::sleep(LIMIT);
            println!("WRONG: it does not restart");
        }
        Err(1073) => {
            let service = manager.service(name, EVERYTHING).unwrap();
            let state = wait_for(&service, RUNNING);
            check("it is loaded on its own", state, RUNNING);
            check("its device", error(Device::open(READ_IT, 0)), 0);
            check("stop", error(stop(manager, name, LIMIT)), 0);
            check("delete", error(service.delete()), 0);
            println!("drivers: {} wrong", WRONG.load(Relaxed));
            run("shutdown", &["/s", "/t", "0"]);
            thread::sleep(LIMIT);
        }
        Err(error) => check("creating it", error, 0),
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let manager = match Manager::open(ALL_MANAGER) {
        Ok(manager) => manager,
        Err(error) => {
            println!("WRONG: the manager does not open: {error}");
            return ExitCode::FAILURE;
        }
    };
    if std::env::args().nth(1).as_deref() == Some("restart") {
        return restart(&manager);
    }
    bad_ones(&manager);
    life(&manager);
    println!("drivers: {} wrong", WRONG.load(Relaxed));
    ExitCode::from(WRONG.load(Relaxed).min(200) as u8)
}
