//! Mailslots.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMailslotW(name: *const u16, largest: u32, ms: u32, security: u64) -> u64;
    fn GetMailslotInfo(
        slot: u64,
        largest: *mut u32,
        next: *mut u32,
        count: *mut u32,
        ms: *mut u32,
    ) -> i32;
    fn SetMailslotInfo(slot: u64, ms: u32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn ReadFile(file: u64, data: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn GetLastError() -> u32;
    fn GetTickCount64() -> u64;
    fn CancelIoEx(file: u64, overlapped: u64) -> i32;
}

const INVALID: u64 = u64::MAX;
const NO_MESSAGE: u32 = u32::MAX;
const FOREVER: u32 = u32::MAX;
const PENDING: u32 = 0x103;

struct Slot(u64);

impl Drop for Slot {
    fn drop(&mut self) {
        // SAFETY: it is one of ours.
        unsafe { CloseHandle(self.0) };
    }
}

fn error() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetLastError() }
}

fn create(name: &str, largest: u32, ms: u32) -> Slot {
    let mut units = [0; 40];
    wide(&mut units, name);
    // SAFETY: the name ends in a null.
    Slot(unsafe { CreateMailslotW(units.as_ptr(), largest, ms, 0) })
}

fn open(name: &str) -> Slot {
    const WRITE: u32 = 1 << 30;
    let mut units = [0; 40];
    wide(&mut units, name);
    // SAFETY: likewise.
    Slot(unsafe { CreateFileW(units.as_ptr(), WRITE, 1, 0, 3, 0, 0) })
}

fn read(slot: &Slot, size: u32) -> (Result<u32, u32>, [u8; 16]) {
    let (mut data, mut done) = ([0; 16], 0);
    // SAFETY: the pointers are valid during the call.
    let is_done = unsafe { ReadFile(slot.0, data.as_mut_ptr(), size, &mut done, 0) } != 0;
    (if is_done { Ok(done) } else { Err(error()) }, data)
}

fn write(slot: &Slot, text: &[u8]) -> Result<u32, u32> {
    let mut done = 0;
    // SAFETY: likewise.
    let size = text.len() as u32;
    match unsafe { WriteFile(slot.0, text.as_ptr(), size, &mut done, 0) } {
        0 => Err(error()),
        _ => Ok(done),
    }
}

fn information(slot: &Slot) -> [u32; 4] {
    let mut all = [0; 4];
    let [largest, next, count, ms] = &mut all;
    // SAFETY: the pointers are valid during the call.
    let is_done = unsafe { GetMailslotInfo(slot.0, largest, next, count, ms) };
    check!(is_done, 1);
    all
}

pub fn all() {
    const NAME: &str = r"\\.\mailslot\pruebas\uno";
    check!((open(NAME).0, error()), (INVALID, 2));
    let slot = create(NAME, 12, 0);
    check!(slot.0 != INVALID, true);
    check!((create(NAME, 0, 0).0, error()), (INVALID, 183));
    check!((create(r"C:\buzon", 0, 0).0, error()), (INVALID, 123));
    check!(information(&slot), [12, NO_MESSAGE, 0, 0]);
    check!(read(&slot, 16).0, Err(121));

    let sender = open(r"\\.\MAILSLOT\Pruebas\Uno");
    check!(write(&sender, b"hola"), Ok(4));
    check!(write(&sender, b"windrost"), Ok(8));
    check!(write(&sender, b"demasiado largo"), Err(87));
    check!(information(&slot), [12, 4, 2, 0]);
    check!(read(&slot, 3).0, Err(122));
    let (result, data) = read(&slot, 16);
    check!((result, &data[..4] == b"hola"), (Ok(4), true));
    check!(information(&slot), [12, 8, 1, 0]);
    check!(read(&slot, 8).0, Ok(8));
    check!(read(&sender, 8).0.is_err(), true);

    // SAFETY: it has no requirements.
    let now = || unsafe { GetTickCount64() };
    // SAFETY: the slot is ours.
    check!(unsafe { SetMailslotInfo(slot.0, 60) }, 1);
    check!(information(&slot)[3], 60);
    let start = now();
    check!(read(&slot, 16).0, Err(121));
    check!((50..1000).contains(&(now() - start)), true);

    // While it goes on with its work.
    let mut data = [0_u8; 16];
    let mut overlapped = [0_u64; 4];
    // SAFETY: the memory is not touched until it ends.
    let mut begin = |overlapped: &mut [u64; 4]| unsafe {
        *overlapped = [0; 4];
        let place = at(overlapped);
        let is_done = ReadFile(slot.0, data.as_mut_ptr(), 16, core::ptr::null_mut(), place);
        (is_done, error())
    };
    // SAFETY: the slot is ours.
    check!(unsafe { SetMailslotInfo(slot.0, FOREVER) }, 1);
    check!(information(&slot)[3], FOREVER);
    check!(begin(&mut overlapped), (0, 997));
    check!(overlapped[0] as u32, PENDING);
    check!(write(&sender, b"tarde"), Ok(5));
    check!((overlapped[0], overlapped[1]), (0, 5));
    check!(begin(&mut overlapped), (0, 997));
    // SAFETY: likewise.
    check!(unsafe { CancelIoEx(slot.0, at(&mut overlapped)) }, 1);
    check!(overlapped[0] as u32, 0xC000_0120);

    drop(slot);
    check!(write(&sender, b"nadie").is_err(), true);
    check!((open(NAME).0, error()), (INVALID, 2));

    // As `ntdll` gives it.
    let mut units = [0; 40];
    let mut name = wide(&mut units, r"\??\mailslot\dos");
    let mut attributes = attributes(&mut name);
    let (mut handle, mut io, mut wait) = (0_u64, [0_u64; 2], 0_i64);
    check!(
        number!(
            NtCreateMailslotFile,
            at(&mut handle),
            0x8010_0000_u32,
            at(&mut attributes),
            at(&mut io),
            0x20,
            0,
            0,
            at(&mut wait)
        ),
        0
    );
    let slot = Slot(handle);
    check!(read(&slot, 4).0, Err(121));
    check!(information(&slot), [0, NO_MESSAGE, 0, 0]);
}
