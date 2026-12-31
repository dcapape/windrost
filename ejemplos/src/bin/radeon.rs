//! The calls of DRM, with which RADV draws, and the memory of the card that a program sees. Only in
//! windrost, started with `radeon=pretend`: its card is made only of memory (`amdgpu/pretend.c`). Without
//! any card it says so and is fine.

use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::ExitCode;
use std::ptr::null_mut;

const NO_SUCH_DEVICE: u32 = 0xC000_000E;
const ITSELF: isize = -1;
const PAGE: usize = 4096;
/// Those of the driver start here.
const OWN: u32 = 0x90;
const GEM_CLOSE: u32 = 0x09;
const HANDLE_TO_FD: u32 = 0x2d;
const SYNCOBJ_CREATE: u32 = 0xBF;
const SYNCOBJ_HANDLE_TO_FD: u32 = 0xC1;
const SYNCOBJ_FD_TO_HANDLE: u32 = 0xC2;
const SYNCOBJ_WAIT: u32 = 0xC3;
const SYNCOBJ_SIGNAL: u32 = 0xC5;
/// Those of windrost.
const CLOSE_FILE: u32 = 0x100;
const MERGE_FILES: u32 = 0x101;
const EINVAL: u32 = 22;
const EBADF: u32 = 9;
const ENOENT: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct Create {
    size: u64,
    offset: u64,
    handle: u32,
    reserved: u32,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtClose(handle: isize) -> u32;
    fn NtControlDrm(drm: isize, number: u32, data: *mut c_void, size: u32, error: *mut u32) -> u32;
    fn NtMapDrm(drm: isize, offset: u64, size: u64, address: *mut *mut u8) -> u32;
    fn NtOpenDrm(drm: *mut isize) -> u32;
    fn NtUnmapViewOfSection(process: isize, address: *mut u8) -> u32;
}

type Result<T = ()> = std::result::Result<T, String>;

fn check(right: bool, what: &str) -> Result {
    if right { Ok(()) } else { Err(what.into()) }
}

struct Card(isize);

impl Card {
    fn call<T>(&self, number: u32, data: &mut T) -> Result<u32> {
        let mut error = 0;
        let size = size_of::<T>() as u32;
        let data = (&raw mut *data).cast();
        // SAFETY: the data is that of the call.
        match unsafe { NtControlDrm(self.0, number, data, size, &mut error) } {
            0 => Ok(error),
            status => Err(format!("call {number:#x}: {status:#x}")),
        }
    }

    fn create(&self, size: usize) -> Result<Create> {
        let mut request = Create {
            size: size as u64,
            ..Create::default()
        };
        let error = self.call(OWN, &mut request)?;
        check(error == 0, &format!("creating memory: error {error}"))?;
        Ok(request)
    }

    fn map(&self, memory: &Create) -> Result<&'static mut [u8]> {
        let mut address = null_mut();
        // SAFETY: the parameters are valid.
        let status = unsafe { NtMapDrm(self.0, memory.offset, memory.size, &mut address) };
        check(status == 0, &format!("showing memory: {status:#x}"))?;
        // SAFETY: nobody else uses it, and each part of the check removes it at the end.
        Ok(unsafe { std::slice::from_raw_parts_mut(address, memory.size as usize) })
    }

    fn move_away(&self, memory: &Create) -> Result {
        let mut request = [memory.handle, 0];
        let error = self.call(OWN + 1, &mut request)?;
        check(error == 0, &format!("moving memory: error {error}"))?;
        let pages = memory.size as usize / PAGE;
        check(request[1] as usize == pages, "not everything has moved")
    }

    /// What the card sees.
    fn look(&self, memory: &Create, offset: usize) -> Result<u32> {
        let mut request = [offset as u32, 0, memory.handle, 0];
        let error = self.call(OWN + 2, &mut request)?;
        check(error == 0, &format!("looking at memory: error {error}"))?;
        Ok(request[3])
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        // SAFETY: it is not used any more.
        unsafe { NtClose(self.0) };
    }
}

fn number(memory: &[u8], offset: usize) -> u32 {
    let bytes = memory[offset..offset + 4].try_into();
    u32::from_le_bytes(bytes.unwrap_or_default())
}

fn memory(card: &Card) -> Result {
    const PAGES: usize = 100;
    let created = card.create(PAGES * PAGE)?;
    let shown = card.map(&created)?;
    check(shown.iter().all(|&byte| byte == 0), "it is not empty")?;
    for round in 1..=5_u32 {
        for page in 0..PAGES {
            let value = round * 1000 + page as u32;
            shown[page * PAGE..page * PAGE + 4].copy_from_slice(&value.to_le_bytes());
        }
        // The driver takes it away, and gives it back somewhere else.
        card.move_away(&created)?;
        for page in 0..PAGES {
            let value = round * 1000 + page as u32;
            let seen = (
                card.look(&created, page * PAGE)?,
                number(shown, page * PAGE),
            );
            check(seen == (value, value), &format!("{value} is {seen:?}"))?;
        }
    }
    // From several threads while it moves.
    std::thread::scope(|scope| {
        let parts: Vec<_> = shown
            .chunks_mut(PAGES / 4 * PAGE)
            .map(|part| {
                scope.spawn(move || {
                    (0..200_u32).all(|round| {
                        part.iter_mut().step_by(PAGE).for_each(|b| *b = round as u8);
                        part.iter().step_by(PAGE).all(|&byte| byte == round as u8)
                    })
                })
            })
            .collect();
        for _ in 0..20 {
            card.move_away(&created)?;
        }
        let right = parts.into_iter().all(|part| part.join().unwrap_or(false));
        check(right, "something is lost while it moves")
    })?;
    // Two views of the same, one of which outlives the handle.
    let again = card.map(&created)?;
    shown[5] = 77;
    check(again[5] == 77, "the views are not of the same")?;
    // SAFETY: `shown` is not used any more.
    unsafe { NtUnmapViewOfSection(ITSELF, shown.as_mut_ptr()) };
    let error = card.call(GEM_CLOSE, &mut [created.handle, 0])?;
    check(error == 0, "the handle does not close")?;
    check(again[5] == 77, "closing the handle takes the memory away")?;
    // SAFETY: as above.
    unsafe { NtUnmapViewOfSection(ITSELF, again.as_mut_ptr()) };
    Ok(())
}

/// The kernel also reads and writes there.
fn files(card: &Card) -> Result {
    let created = card.create(20 * PAGE)?;
    let shown = card.map(&created)?;
    let text: Vec<u8> = (0..shown.len()).map(|at| (at / 7) as u8).collect();
    let path = std::env::temp_dir().join("radeon.bin");
    let mut run = || -> std::io::Result<bool> {
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)?;
        file.write_all(&text)?;
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(shown)?;
        Ok(*shown == *text)
    };
    let right = run().map_err(|error| error.to_string())?;
    let _ = std::fs::remove_file(&path);
    // SAFETY: it is not used any more.
    unsafe { NtUnmapViewOfSection(ITSELF, shown.as_mut_ptr()) };
    check(right, "the file has not arrived whole")
}

fn errors(card: &Card) -> Result {
    let error = card.call(OWN + 1, &mut [1234_u32, 0])?;
    check(error == ENOENT, &format!("a wrong handle gives {error}"))?;
    let error = card.call(OWN + 9, &mut 0_u64)?;
    check(
        error == EINVAL,
        &format!("a call that is not there gives {error}"),
    )?;
    let error = card.call(HANDLE_TO_FD, &mut [0_u32; 3])?;
    check(error == EINVAL, &format!("asking for a file gives {error}"))?;
    let mut address = null_mut();
    // SAFETY: the parameters are valid.
    let status = unsafe { NtMapDrm(card.0, 0x1234_5000, 4096, &mut address) };
    check(status != 0, "it shows what is not there")?;
    // Those that DRM solves by itself: a signal that nobody gives.
    let mut created = [0_u32; 2];
    let error = card.call(SYNCOBJ_CREATE, &mut created)?;
    check(error == 0, &format!("creating a signal gives {error}"))?;
    let handles = [created[0]];
    let mut wait = [handles.as_ptr() as u64, 0, 1, 0, 0];
    let error = card.call(SYNCOBJ_WAIT, &mut wait)?;
    check(error != 0, "a signal that nobody has given does not wait")
}

/// What is passed from one queue to another: a signal leaves as a file, is joined to another one and
/// comes back.
fn signals(card: &Card) -> Result {
    const ONLY_THE_SIGNAL: u32 = 1;
    let call = |number, data: &mut [u32; 4], size: usize| -> Result {
        let error = match size {
            1 => card.call(number, &mut data[0])?,
            2 => card.call(number, <&mut [u32; 2]>::try_from(&mut data[..2]).unwrap())?,
            3 => card.call(number, <&mut [u32; 3]>::try_from(&mut data[..3]).unwrap())?,
            _ => card.call(number, data)?,
        };
        check(error == 0, &format!("the call {number:#x} gives {error}"))
    };
    let mut files = [0; 4];
    for file in &mut files[..2] {
        let mut created = [0; 4];
        call(SYNCOBJ_CREATE, &mut created, 2)?;
        let handle = [created[0]];
        let address = handle.as_ptr() as u64;
        let mut signal = [address as u32, (address >> 32) as u32, 1, 0];
        call(SYNCOBJ_SIGNAL, &mut signal, 4)?;
        let mut leaving = [created[0], ONLY_THE_SIGNAL, 0, 0];
        call(SYNCOBJ_HANDLE_TO_FD, &mut leaving, 4)?;
        *file = leaving[2];
    }
    call(MERGE_FILES, &mut files, 3)?;
    let mut created = [0; 4];
    call(SYNCOBJ_CREATE, &mut created, 2)?;
    let mut entering = [created[0], ONLY_THE_SIGNAL, files[2], 0];
    call(SYNCOBJ_FD_TO_HANDLE, &mut entering, 4)?;
    for file in &mut files[..3] {
        check(card.call(CLOSE_FILE, file)? == 0, "a file does not close")?;
    }
    let again = card.call(CLOSE_FILE, &mut files[0])?;
    check(again == EBADF, "a file closes twice")?;
    let handles = [created[0]];
    let mut wait = [handles.as_ptr() as u64, 0, 1, 0, 0];
    let error = card.call(SYNCOBJ_WAIT, &mut wait)?;
    check(error == 0, &format!("the signal has not arrived: {error}"))
}

/// Another program cannot reach what this one has.
fn others(card: &Card) -> Result {
    let created = card.create(PAGE)?;
    let other = open()?.ok_or("the card is gone")?;
    let mut address = null_mut();
    // SAFETY: the parameters are valid.
    let status = unsafe { NtMapDrm(other.0, created.offset, created.size, &mut address) };
    check(status != 0, "it shows the memory of another one")?;
    let error = other.call(OWN + 1, &mut [created.handle, 0])?;
    check(error == ENOENT, "it accepts the handle of another one")
}

fn open() -> Result<Option<Card>> {
    let mut card = 0;
    // SAFETY: the parameter is valid.
    match unsafe { NtOpenDrm(&mut card) } {
        0 => Ok(Some(Card(card))),
        NO_SUCH_DEVICE => Ok(None),
        status => Err(format!("opening it: {status:#x}")),
    }
}

fn run() -> Result {
    let Some(card) = open()? else {
        println!("radeon: none");
        return Ok(());
    };
    memory(&card).map_err(|error| format!("memory: {error}"))?;
    files(&card).map_err(|error| format!("files: {error}"))?;
    errors(&card).map_err(|error| format!("errors: {error}"))?;
    signals(&card).map_err(|error| format!("signals: {error}"))?;
    others(&card).map_err(|error| format!("others: {error}"))?;
    // It is left with something shown, as programs do.
    let left = card.create(8 * PAGE)?;
    card.map(&left)?[0] = 1;
    std::mem::forget(card);
    println!("radeon: draws from programs");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("[ok] radeon");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("[fail] radeon: {error}");
            ExitCode::FAILURE
        }
    }
}
