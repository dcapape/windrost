//! What the tests of the two drivers of the `edu` of QEMU share: both are asked for the same.

use ordenes::devices;
use ordenes::drivers::{self, State};
use ordenes::registry::{Key, Path, READ, WRITE};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

pub const fn order(number: u32, method: u32) -> u32 {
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

pub static WRONG: AtomicU32 = AtomicU32::new(0);

pub fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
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

pub struct Device(usize);

impl Device {
    pub fn open(path: &str) -> Result<Self, u32> {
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

    pub fn ask(&self, code: u32, input: &[u8], output: &mut [u8]) -> (u32, usize) {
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

/// What the driver does with the device. Its interrupts can be that of its line, or messages (MSI).
pub fn use_it(device: &Device, has_messages: bool) {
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
    check("whether they are messages", output[5] != 0, has_messages);
}

/// The key where the system reads how a device interrupts.
fn interrupts_key(id: &str, key: &str) -> Result<Key, u32> {
    let path = format!(
        r"HKLM\SYSTEM\CurrentControlSet\Enum\{id}\Device Parameters\Interrupt Management\{key}"
    );
    let path = Path::parse(&path).ok_or(0u32)?;
    path.create(READ | WRITE).map(|(key, _)| key)
}

pub fn set_interrupts(id: &str, key: &str, name: &str, value: u32) {
    const DWORD: u32 = 4;
    let key = interrupts_key(id, key);
    let result = key.and_then(|key| key.set(name, DWORD, &value.to_le_bytes()));
    check("writing it in its key", result, Ok(()));
}

/// As if it had not been written: it stays there when the driver is removed.
pub fn forget_interrupts(id: &str, key: &str, name: &str) {
    let result = interrupts_key(id, key).and_then(|key| key.delete_value(name));
    check("removing it from its key", result, Ok(()));
}

pub const PROPERTIES: &str = "MessageSignaledInterruptProperties";

/// The same device without messages, and with them again.
pub fn use_line(id: &str) {
    for has_messages in [false, true] {
        set_interrupts(id, PROPERTIES, "MSISupported", has_messages.into());
        let result = drivers::change(id, State::Restarted);
        check("restarting it with the other", result, Ok(()));
        use_it(&Device::open(&path_of(id)).expect("it works"), has_messages);
    }
}

/// Waits until it is so, which has to be soon.
pub fn soon(is_so: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_so() {
        if start.elapsed() > Duration::from_secs(5) {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The one of QEMU that has several messages.
pub fn find_card() -> devices::Device {
    let all = devices::list(false).into_iter();
    let mut all = all.filter(|one| one.id.starts_with(r"PCI\VEN_8086&DEV_10C9&"));
    all.next()
        .expect("QEMU has to be opened with `-device igb`")
}

pub const NO_DRIVER: u32 = 28;
/// That of the driver.
static INTERFACE: devices::Guid = devices::Guid(
    0x8C2B_1E5A,
    0x6D0F,
    0x4C37,
    [0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1],
);

/// The path to open it. Empty if there is none.
pub fn path_of(id: &str) -> String {
    devices::interface(id, &INTERFACE).unwrap_or_default()
}

pub fn find() -> devices::Device {
    let all = devices::list(false).into_iter();
    let mut all = all.filter(|one| one.id.starts_with(r"PCI\VEN_1234&DEV_11E8&"));
    all.next()
        .expect("QEMU has to be opened with `-device edu`")
}

pub fn check_state(what: &str, problem: u32) {
    check(what, find().problem, problem);
    check(
        "whether it can be opened",
        path_of(&find().id).is_empty(),
        problem != 0,
    );
}
