//! What is known about an object: its state, its name and its type.

use crate::bridge::{is_key, key_name};
use crate::syscalls::NtQueryStateOfObject;
use alloc::vec;
use alloc::vec::Vec;
use comun::nt::{ClientId, Status, state};

/// The four numbers of the kernel, and its text.
fn ask(handle: u64, what: u32) -> Result<([u64; 4], Vec<u8>), Status> {
    let mut numbers = [0; 4];
    let mut text = vec![0; 256];
    loop {
        let mut needed = 0;
        let (at, size) = (text.as_mut_ptr(), text.len() as u32);
        // SAFETY: the kernel does not write beyond that size.
        let status =
            unsafe { NtQueryStateOfObject(handle, what, &mut numbers, at, size, &mut needed) };
        if status == Status::BUFFER_TOO_SMALL && needed > size {
            text.resize(needed as usize, 0);
            continue;
        }
        if status.is_failure() {
            return Err(status);
        }
        text.truncate(needed as usize);
        return Ok((numbers, text));
    }
}

/// Writes an answer of a fixed size.
///
/// # Safety
/// The pointers have to be those of a `NtQuery…`.
unsafe fn give(answer: &[u8], target: *mut u8, size: u32, needed: *mut u32) -> Status {
    if size as usize != answer.len() {
        return Status::INFO_LENGTH_MISMATCH;
    }
    unsafe {
        target.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
        if !needed.is_null() {
            *needed = answer.len() as u32;
        }
    }
    Status::SUCCESS
}

macro_rules! query {
    ($($name:ident($class:ident, $handle:ident) $body:block)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            $handle: u64,
            $class: u32,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> Status {
            let answer = || -> Result<Vec<u8>, Status> { $body };
            match answer() {
                Ok(answer) => unsafe { give(&answer, target, size, needed) },
                Err(status) => status,
            }
        }
    )* };
}

fn only_basic(class: u32) -> Result<(), Status> {
    match class {
        0 => Ok(()),
        _ => Err(Status::INVALID_INFO_CLASS),
    }
}

fn pair(first: u32, second: u32) -> Vec<u8> {
    [first.to_le_bytes(), second.to_le_bytes()].concat()
}

query! {
    // EVENT_BASIC_INFORMATION: the type and the state.
    NtQueryEvent(class, event) {
        only_basic(class)?;
        let [kind, state, ..] = ask(event, state::EVENT)?.0;
        Ok(pair(kind as u32, state as u32))
    }

    NtQuerySemaphore(class, semaphore) {
        only_basic(class)?;
        let [count, maximum, ..] = ask(semaphore, state::SEMAPHORE)?.0;
        Ok(pair(count as u32, maximum as u32))
    }

    // MUTANT_BASIC_INFORMATION, or who has it.
    NtQueryMutant(class, mutant) {
        const OWNER: u32 = 1;
        let [count, is_own, abandoned, owner] = ask(mutant, state::MUTANT)?.0;
        match class {
            0 => {
                let count = (count as u32).to_le_bytes();
                Ok([&count[..], &[is_own as u8, abandoned as u8, 0, 0]].concat())
            }
            OWNER => {
                let who = client(owner);
                Ok([who.process.to_le_bytes(), who.thread.to_le_bytes()].concat())
            }
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    // TIMER_BASIC_INFORMATION: what is left and the state.
    NtQueryTimer(class, timer) {
        only_basic(class)?;
        let [left, state, ..] = ask(timer, state::TIMER)?.0;
        Ok([left.to_le_bytes(), state.to_le_bytes()].concat())
    }
}

/// Which process a thread is of. Without a thread, all zeros.
fn client(thread: u64) -> ClientId {
    const QUERY_LIMITED: u32 = 0x800;
    let mut process = 0;
    let open = kernel32!("OpenThread" as fn(u32, i32, u32) -> u64);
    let of = kernel32!("GetProcessIdOfThread" as fn(u64) -> u32);
    let handle = match thread {
        0 => 0,
        _ => unsafe { open(QUERY_LIMITED, 0, thread as u32) },
    };
    if handle != 0 {
        process = unsafe { of(handle) } as u64;
        unsafe { crate::syscalls::NtClose(handle) };
    }
    ClientId { process, thread }
}

/// `SECTION_BASIC_INFORMATION`, or what the headers of its program say
/// (`SECTION_IMAGE_INFORMATION`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySection(
    section: u64,
    class: u32,
    target: *mut u8,
    size: u64,
    needed: *mut u64,
) -> Status {
    const BASIC: u32 = 0;
    const IMAGE: u32 = 1;
    let answer = match class {
        BASIC => ask(section, state::SECTION).map(|([attributes, size, ..], _)| {
            [0, attributes, size]
                .iter()
                .flat_map(|n| n.to_le_bytes())
                .collect()
        }),
        IMAGE => ask_headers(section).and_then(|headers| {
            image(&headers).ok_or(Status(0xC000_007B)) // INVALID_IMAGE_FORMAT
        }),
        _ => Err(Status::INVALID_INFO_CLASS),
    };
    let answer = match answer {
        Ok(answer) => answer,
        Err(status) => return status,
    };
    if size < answer.len() as u64 {
        return Status::INFO_LENGTH_MISMATCH;
    }
    let mut written = 0;
    let status = unsafe { give(&answer, target, answer.len() as u32, &mut written) };
    if !needed.is_null() {
        unsafe { *needed = written as u64 };
    }
    status
}

fn ask_headers(section: u64) -> Result<Vec<u8>, Status> {
    ask(section, state::IMAGE).map(|(_, headers)| headers)
}

/// `SECTION_IMAGE_INFORMATION`, of 64 bytes.
fn image(headers: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| {
        Some(u64::from_le_bytes(
            headers.get(at..at + 8)?.try_into().ok()?,
        ))
    };
    let int = |at: usize| {
        Some(u32::from_le_bytes(
            headers.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    let short = |at: usize| {
        Some(u16::from_le_bytes(
            headers.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    let signature = int(0x3C)? as usize;
    let optional = signature + 24;
    let entry = int(optional + 16)?;
    let mut data = Vec::with_capacity(64);
    // It is the preferred base plus the entry point: each process moves it to its own.
    data.extend((long(optional + 24)? + entry as u64).to_le_bytes());
    data.extend(0_u64.to_le_bytes());
    // What is reserved of the stack and what is given of it from the start.
    data.extend(long(optional + 72)?.to_le_bytes());
    data.extend(long(optional + 80)?.to_le_bytes());
    data.extend((short(optional + 68)? as u32).to_le_bytes());
    // The versions, of the subsystem with the smaller number first, and of the system.
    for at in [50, 48, 40, 42] {
        data.extend(short(optional + at)?.to_le_bytes());
    }
    data.extend(short(signature + 22)?.to_le_bytes());
    data.extend(short(optional + 70)?.to_le_bytes());
    data.extend(short(signature + 4)?.to_le_bytes());
    let has_code = int(optional + 4)? != 0 || entry != 0;
    data.extend([has_code as u8, 0]);
    data.extend(0_u32.to_le_bytes());
    data.extend(int(optional + 56)?.to_le_bytes());
    data.extend(int(optional + 64)?.to_le_bytes());
    Some(data)
}

/// The meaning of the generic rights, by the name of the type: reading, writing, executing and all.
fn generic(name: &[u8], all: u32) -> [u32; 4] {
    let is = |other: &str| {
        name.iter()
            .copied()
            .eq(other.encode_utf16().flat_map(u16::to_le_bytes))
    };
    let [read, write, execute] = match () {
        () if is("Process") => [0x2_0410, 0x2_0BEA, 0x12_1001],
        () if is("Thread") => [0x2_0048, 0x2_0437, 0x12_0800],
        () if is("Token") => [0x2_0008, 0x2_00E0, 0x2_0000],
        () if is("Mutant") => [0x2_0001, 0x2_0000, 0x12_0000],
        () if is("Job") => [0x2_0004, 0x2_000B, 0x12_0000],
        () if is("Section") => [0x2_0005, 0x2_0002, 0x2_0008],
        () if is("File") => [0x12_0089, 0x12_0116, 0x12_00A0],
        () => [0x2_0001, 0x2_0002, 0x12_0000],
    };
    [read, write, execute, all]
}

/// A `UNICODE_STRING` at the start, `middle` bytes and the text.
unsafe fn with_text(
    text: &[u8],
    middle: &[u8],
    target: *mut u8,
    needed: *mut u32,
    size: u32,
) -> Status {
    const STRING: usize = 16;
    let start = STRING + middle.len();
    // With nothing to say, there is no text at all.
    let total = match text.len() {
        0 => start,
        length => start + length + 2,
    };
    if !needed.is_null() {
        unsafe { *needed = total as u32 };
    }
    if (size as usize) < total {
        return Status::INFO_LENGTH_MISMATCH;
    }
    let mut data = Vec::with_capacity(total);
    let length = text.len() as u16;
    let maximum = (total - start) as u16;
    data.extend(length.to_le_bytes());
    data.extend(maximum.to_le_bytes());
    data.extend([0; 4]);
    let at = if text.is_empty() {
        0
    } else {
        target as u64 + start as u64
    };
    data.extend(at.to_le_bytes());
    data.extend(middle);
    data.extend(text);
    data.resize(total, 0);
    unsafe { target.copy_from_nonoverlapping(data.as_ptr(), total) };
    Status::SUCCESS
}

/// The kernel does not know the keys: `kernel32` does. How many handles each one has is not known.
fn ask_key(key: u64, is_type: bool) -> Result<([u64; 4], Vec<u8>), Status> {
    const ALL_ACCESS: u64 = 0xF_003F;
    let name = key_name(key)?;
    let text = match is_type {
        true => "Key".encode_utf16().collect(),
        false => name,
    };
    let text = text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let access = kernel32!("MiOsAccessOfKey" as fn(u64) -> u32);
    // SAFETY: it has no requirements.
    let access = if is_type {
        ALL_ACCESS
    } else {
        unsafe { access(key) }.into()
    };
    // Of the keys, only those of this program are known.
    let count = kernel32!("MiOsCountKeys" as fn() -> u32);
    let (second, third) = match is_type {
        true => {
            let count = unsafe { count() }.into();
            (count, count)
        }
        false => (1, 0),
    };
    Ok(([access, second, third, 0], text))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryObject(
    handle: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const NAME: u32 = 1;
    const TYPE: u32 = 2;
    const HANDLE_FLAGS: u32 = 4;
    let what = if class == TYPE {
        state::TYPE
    } else {
        state::OBJECT
    };
    if !matches!(class, BASIC | NAME | TYPE | HANDLE_FLAGS) {
        return Status::INVALID_INFO_CLASS;
    }
    let found = match is_key(handle) {
        true => ask_key(handle, class == TYPE),
        false => ask(handle, what),
    };
    let ([first, second, third, _], text) = match found {
        Ok(answer) => answer,
        Err(status) => return status,
    };
    match class {
        BASIC => {
            // OBJECT_BASIC_INFORMATION. The pointers are at least those of the handles.
            let name = if text.is_empty() {
                0
            } else {
                text.len() as u32 + 18
            };
            let numbers = [third as u32, first as u32, second as u32, second as u32 + 1];
            let rest = [0, 0, 0, 0, 0, name, 0, 0, 0, 0];
            let numbers = numbers.iter().chain(&rest);
            let data: Vec<u8> = numbers.flat_map(|n| n.to_le_bytes()).collect();
            unsafe { give(&data, target, size, needed) }
        }
        NAME => unsafe { with_text(&text, &[], target, needed, size) },
        HANDLE_FLAGS => {
            let mut flags = 0;
            let get = kernel32!("GetHandleInformation" as fn(u64, *mut u32) -> i32);
            unsafe { get(handle, &mut flags) };
            let data = [(flags & 1) as u8, (flags >> 1 & 1) as u8];
            unsafe { give(&data, target, size, needed) }
        }
        _ => {
            // OBJECT_TYPE_INFORMATION: after the name come how many objects and handles there are,
            // the attributes that are not valid, the rights and the kind of memory.
            let mut numbers = [0_u32; 22];
            (numbers[0], numbers[1]) = (second as u32, third as u32);
            numbers[13..17].copy_from_slice(&generic(&text, first as u32));
            numbers[17] = first as u32;
            let middle: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
            unsafe { with_text(&text, &middle, target, needed, size) }
        }
    }
}
