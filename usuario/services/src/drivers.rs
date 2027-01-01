//! The drivers: the kernel loads them, and here it is told which ones and when. The other way
//! round, what they and the kernel want from the registry is done here, because the kernel does not
//! know it (`comun::driver`).

use comun::driver::{Entry, control, registry as operation, state};
use comun::nt::{Status, UnicodeString};
use comun::redirector::{MOST_DATA, Plain, Request};
use ordenes::line::function;
use ordenes::manager::Answer;
use ordenes::registry::{self, Path, READ, WRITE, wide};
use std::ffi::c_void;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

const SERVICES: &str = r"\Registry\Machine\System\CurrentControlSet\Services\";

type Control = unsafe extern "system" fn(u32, u64, u64, u64, u64) -> Status;

/// `NtDriverControl`, which only windrost has.
fn call() -> Option<Control> {
    static FOUND: OnceLock<Option<Control>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let found = function(c"ntdll.dll", c"NtDriverControl")?;
        // SAFETY: it is of that type.
        Some(unsafe { std::mem::transmute::<*const c_void, Control>(found) })
    })
}

fn to_win32(status: Status) -> u32 {
    type Convert = unsafe extern "system" fn(Status) -> u32;
    const NOT_SUPPORTED: u32 = 50;
    let Some(found) = function(c"ntdll.dll", c"RtlNtStatusToDosError") else {
        return NOT_SUPPORTED;
    };
    // SAFETY: it is of that type.
    unsafe { std::mem::transmute::<*const c_void, Convert>(found)(status) }
}

/// Asks the kernel for something about the driver of that service.
fn ask(what: u32, name: &str, more: u64) -> Result<(), Status> {
    let call = call().ok_or(Status::NOT_SUPPORTED)?;
    let path = wide(&format!("{SERVICES}{name}"));
    let size = (path.len() * 2) as u16;
    let text = UnicodeString {
        length: size - 2,
        maximum_length: size,
        buffer: path.as_ptr().cast_mut(),
    };
    // SAFETY: the text lasts until the end of the call.
    let status = unsafe { call(what, (&raw const text) as u64, more, 0, 0) };
    status.ok().map(drop)
}

pub fn load(name: &str) -> Answer {
    // The thread that answers may still be starting.
    const TRIES: u32 = 100;
    let mut result = ask(control::LOAD, name, 0);
    for _ in 0..TRIES {
        if result != Err(Status::CONNECTION_DISCONNECTED) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        result = ask(control::LOAD, name, 0);
    }
    result.map_err(to_win32)
}

pub fn unload(name: &str) -> Answer {
    ask(control::UNLOAD, name, 0).map_err(to_win32)
}

/// The bits of `comun::driver::state`.
pub fn state(name: &str) -> u32 {
    let mut bits = 0u32;
    match ask(control::STATE, name, (&raw mut bits) as u64) {
        Ok(()) => bits,
        Err(_) => 0,
    }
}

pub fn is_loaded(bits: u32) -> bool {
    bits & state::LOADED != 0
}

pub fn is_ending(bits: u32) -> bool {
    bits & state::ENDING != 0
}

pub fn can_unload(bits: u32) -> bool {
    bits & state::CAN_UNLOAD != 0
}

/// Answers the kernel, as long as the machine is on.
pub fn serve() {
    let Some(call) = call() else { return };
    let mut room = vec![0u8; size_of::<Request>() + MOST_DATA];
    loop {
        let mut needed = 0u64;
        let (at, size) = (room.as_mut_ptr() as u64, room.len() as u64);
        // SAFETY: the size is that of the block, and the pointers are valid during the call.
        let status = unsafe { call(control::NEXT, at, size, (&raw mut needed) as u64, 0) };
        if status == Status::BUFFER_TOO_SMALL && needed as usize > room.len() {
            room.resize(needed as usize, 0);
            continue;
        }
        if status.is_failure() {
            return;
        }
        let Some((request, data)) = Request::split(&room) else {
            return;
        };
        let answer = data
            .get(..request.size as usize)
            .ok_or(Status::INVALID_PARAMETER)
            .and_then(|data| attend(&request, data));
        let (status, data) = match answer {
            Ok(data) => (Status::SUCCESS, data),
            Err(status) => (status, Vec::new()),
        };
        let (at, size) = (data.as_ptr() as u64, data.len() as u64);
        // SAFETY: the size is that of the data. If nobody waits for it any more, nothing happens.
        unsafe { call(control::REPLY, request.number, status.0 as u64, at, size) };
    }
}

fn to_status(error: u32) -> Status {
    const DELETED: u32 = 1018;
    match error {
        registry::FILE_NOT_FOUND | DELETED => Status::OBJECT_NAME_NOT_FOUND,
        registry::ACCESS_DENIED => Status::ACCESS_DENIED,
        87 => Status::INVALID_PARAMETER,
        _ => Status::UNSUCCESSFUL,
    }
}

/// `\Registry\Machine\...` as it is known here.
fn path_of(text: &str) -> Option<Path> {
    let after = |start: &str| {
        let own = text.get(..start.len())?;
        let rest = &text[start.len()..];
        let is_whole = rest.is_empty() || rest.starts_with('\\');
        (own.eq_ignore_ascii_case(start) && is_whole).then_some(rest)
    };
    if let Some(rest) = after(r"\Registry\Machine") {
        return Path::parse(&format!("HKLM{rest}"));
    }
    after(r"\Registry\User").and_then(|rest| Path::parse(&format!("HKU{rest}")))
}

fn put(target: &mut Vec<u8>, kind: u32, name: &str, data: &[u8]) {
    let entry = Entry {
        kind: kind.into(),
        name: name.len() as u64,
        data: data.len() as u64,
    };
    target.extend_from_slice(entry.bytes());
    target.extend_from_slice(name.as_bytes());
    target.extend_from_slice(data);
}

fn attend(request: &Request, data: &[u8]) -> Result<Vec<u8>, Status> {
    let [path_size, name_size, _] = request.values.map(|size| size as usize);
    let split = data.split_at_checked(path_size);
    let split = split.and_then(|(path, rest)| Some((path, rest.split_at_checked(name_size)?)));
    let (path, (name, data)) = split.ok_or(Status::INVALID_PARAMETER)?;
    let text = |bytes| str::from_utf8(bytes).map_err(|_| Status::OBJECT_NAME_INVALID);
    let (path, name) = (text(path)?, text(name)?);
    let path = path_of(path).ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
    let mut answer = Vec::new();
    let result = (|| {
        match request.operation {
            operation::OPEN => drop(path.open(READ)?),
            operation::CREATE => {
                // The one that contains it has to be there, as in Windows.
                if let Some((above, _)) = path.split() {
                    above.open(READ)?;
                }
                let (_, is_new) = path.create(READ | WRITE)?;
                answer = u64::from(is_new).to_le_bytes().to_vec();
            }
            operation::VALUE => {
                let value = path.open(READ)?.value(name)?;
                put(&mut answer, value.kind, "", &value.data);
            }
            operation::SET => path.open(READ | WRITE)?.set(name, request.root, data)?,
            operation::DELETE_VALUE => path.open(READ | WRITE)?.delete_value(name)?,
            operation::DELETE => {
                // One with others inside is not deleted, as in Windows.
                if !path.open(READ)?.children()?.is_empty() {
                    return Err(registry::ACCESS_DENIED);
                }
                registry::delete(&path, 0)?;
            }
            operation::VALUES => {
                for value in path.open(READ)?.values()? {
                    put(&mut answer, value.kind, &value.name, &value.data);
                }
            }
            operation::KEYS => {
                for name in path.open(READ)?.children()? {
                    put(&mut answer, 0, &name, &[]);
                }
            }
            _ => return Err(87),
        }
        Ok(())
    })();
    result.map(|()| answer).map_err(to_status)
}
