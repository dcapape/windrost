//! What is asked of `csrss.exe` and of `wininit.exe`: when this program is told that the computer is
//! being turned off, the names of devices, and the shutdowns that have a time. And what is left for
//! the next time that the computer is turned on, which `smss.exe` does.

use crate::native::NtClose;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::csr::{Call, Device, Order, Text, Timed, base};
use comun::lpc::Header;
use comun::nt::{ObjectAttributes, Status, UnicodeString, power};
use core::ptr;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn CsrAllocateCaptureBuffer(pointers: u32, size: u32) -> *mut u8;
    fn CsrCaptureMessageString(
        buffer: *mut u8,
        text: *const u8,
        length: u32,
        room: u32,
        target: *mut Text,
    );
    fn CsrClientCallServer(message: *mut u8, buffer: *mut u8, number: u32, size: i32) -> Status;
    fn CsrFreeCaptureBuffer(buffer: *mut u8);
    fn MiosCallShutdownServer(message: *mut u8, buffer: *mut u8, number: u32, size: u32) -> Status;
    fn NtOpenSymbolicLinkObject(
        link: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
    ) -> Status;
    fn NtQuerySymbolicLinkObject(link: u64, target: *mut UnicodeString, size: *mut u32) -> Status;
}

/// `CSR_API_MSG`
#[repr(C)]
struct Message<T> {
    header: Header,
    call: Call,
    arguments: T,
}

/// `texts` says where each text goes in the arguments.
fn ask<T: Copy>(
    number: u32,
    arguments: T,
    texts: &[(&[u16], fn(&mut T) -> &mut Text)],
) -> Result<T, Status> {
    let mut message = Message {
        header: Header::default(),
        call: Call::default(),
        arguments,
    };
    let size = size_of::<T>() as u32;
    let mut room = 0;
    for (text, _) in texts {
        // `UNICODE_STRING` holds no more.
        let bytes = u16::try_from(size_of_val(*text)).map_err(|_| Status::INVALID_PARAMETER)?;
        room += bytes as u32 + 4;
    }
    // SAFETY: there is room for all the texts, and the message does not move until the end.
    unsafe {
        let buffer = match texts {
            [] => ptr::null_mut(),
            _ => CsrAllocateCaptureBuffer(texts.len() as u32, room),
        };
        if buffer.is_null() && !texts.is_empty() {
            return Err(Status::NO_MEMORY);
        }
        for (text, place) in texts {
            let bytes = size_of_val(*text) as u32;
            let place = place(&mut message.arguments);
            CsrCaptureMessageString(buffer, text.as_ptr().cast(), bytes, bytes, place);
        }
        let place = (&raw mut message).cast();
        let status = match number {
            base::START_SHUTDOWN | base::ABORT_SHUTDOWN => {
                MiosCallShutdownServer(place, buffer, number, size)
            }
            _ => CsrClientCallServer(place, buffer, number, size as i32),
        };
        if !buffer.is_null() {
            CsrFreeCaptureBuffer(buffer);
        }
        match status.is_success() {
            true => Ok(message.arguments),
            false => Err(status),
        }
    }
}

/// In what order it is told that the computer is being turned off: the highest ones first.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessShutdownParameters(level: u32, options: u32) -> Bool {
    finish(ask(base::SET_SHUTDOWN, Order { level, options }, &[]).map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessShutdownParameters(
    level: *mut u32,
    options: *mut u32,
) -> Bool {
    finish(
        ask(base::GET_SHUTDOWN, Order::default(), &[]).map(|order| unsafe {
            *level = order.level;
            *options = order.options;
        }),
    )
}

/// Whoever uses the computer leaves, and their programs end.
pub fn sign_out() -> Bool {
    finish(ask(base::SIGN_OUT, 0_u32, &[]).map(drop))
}

// --- Names of devices ---

/// Gives a name to a folder or to a device, which files can then be opened through, as `subst`
/// does.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefineDosDeviceW(
    flags: u32,
    name: *const u16,
    target: *const u16,
) -> Bool {
    const RAW: u32 = 1;
    const REMOVES: u32 = 2;
    const ALL: u32 = 0x1F;
    if name.is_null() || flags & !ALL != 0 || target.is_null() && flags & REMOVES == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let name = unsafe { wide(name) };
    let target = match target.is_null() {
        true => Ok(Vec::new()),
        false if flags & RAW != 0 => Ok(unsafe { wide(target) }.to_vec()),
        false => crate::link::to_nt(unsafe { wide(target) }),
    };
    finish(target.and_then(|target| {
        let device = Device {
            flags,
            ..Device::default()
        };
        let texts: [(&[u16], fn(&mut Device) -> &mut Text); 2] = [
            (name, |one| &mut one.name),
            (&target, |one| &mut one.target),
        ];
        ask(base::DEFINE_DEVICE, device, &texts).map(drop)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefineDosDeviceA(
    flags: u32,
    name: *const u8,
    target: *const u8,
) -> Bool {
    let (name, target) = unsafe { (to_wide(name), to_wide(target)) };
    unsafe { DefineDosDeviceW(flags, pointer(&name), pointer(&target)) }
}

/// What the system calls a device.
pub fn device_of(name: &[u16]) -> Result<Vec<u16>, Status> {
    const QUERY: u32 = 1;
    const ANY_CASE: u32 = 0x40;
    let upper = name.iter().map(|&unit| match u8::try_from(unit) {
        Ok(unit) => unit.to_ascii_uppercase().into(),
        Err(_) => unit,
    });
    let mut path: Vec<u16> = r"\GLOBAL??\".encode_utf16().chain(upper).collect();
    let size = size_of_val(&path[..]) as u16;
    let path = UnicodeString {
        length: size,
        maximum_length: size,
        buffer: path.as_mut_ptr(),
    };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &path,
        attributes: ANY_CASE,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut link = 0;
    let mut units = alloc::vec![0_u16; 0x7FFF];
    let mut target = UnicodeString {
        length: 0,
        maximum_length: size_of_val(&units[..]) as u16,
        buffer: units.as_mut_ptr(),
    };
    // SAFETY: everything lasts until the end of the calls, and there is room for the longest one.
    unsafe {
        let status = NtOpenSymbolicLinkObject(&mut link, QUERY, &attributes);
        if !status.is_success() {
            return Err(status);
        }
        let status = NtQuerySymbolicLinkObject(link, &mut target, ptr::null_mut());
        NtClose(link);
        if !status.is_success() {
            return Err(status);
        }
    }
    units.truncate(target.length as usize / 2);
    Ok(units)
}

// --- For when it is turned on again ---

const MANAGER: &str = "SYSTEM\\CurrentControlSet\\Control\\Session Manager\0";
const PENDING: &str = "PendingFileRenameOperations\0";

/// Moves a file, or deletes it without a second name, before any program is opened the next time
/// that the computer is turned on. Only an administrator can.
pub fn move_later(from: &[u16], to: Option<&[u16]>, replaces: bool) -> Result<(), u32> {
    use crate::registry::{RegCloseKey, RegCreateKeyExW, RegQueryValueExW, RegSetValueExW};
    const MACHINE: u64 = 0x8000_0002;
    const READ_AND_WRITE: u32 = 3;
    const MULTI_SZ: u32 = 7;
    const MORE_DATA: u32 = 234;
    let nt = |path: &[u16]| crate::link::to_nt(path).map_err(|_| error::PATH_NOT_FOUND);
    let mut new = nt(from)?;
    new.push(0);
    if let Some(to) = to {
        if replaces {
            new.push(b'!' as u16);
        }
        new.extend(nt(to)?);
    }
    // That of this text, and that of the whole list.
    new.extend([0, 0]);
    let (path, name): (Vec<u16>, Vec<u16>) = (
        MANAGER.encode_utf16().collect(),
        PENDING.encode_utf16().collect(),
    );
    let done = |code: u32| match code {
        0 => Ok(()),
        code => Err(code),
    };
    let mut key = 0;
    // SAFETY: the texts end in a null, and the sizes are those of each thing.
    unsafe {
        let (none, nothing) = (ptr::null(), ptr::null_mut());
        let place = path.as_ptr();
        done(RegCreateKeyExW(
            MACHINE,
            place,
            0,
            none,
            0,
            READ_AND_WRITE,
            0,
            &mut key,
            nothing,
        ) as u32)?;
        let mut all: Vec<u16> = Vec::new();
        let result = loop {
            let mut size = size_of_val(&all[..]) as u32;
            let data = match all.is_empty() {
                true => ptr::null_mut(),
                false => all.as_mut_ptr().cast(),
            };
            let (none, kind) = (ptr::null(), ptr::null_mut());
            let code = RegQueryValueExW(key, name.as_ptr(), none, kind, data, &mut size) as u32;
            let length = (size as usize).div_ceil(2);
            match code {
                0 if all.is_empty() && size > 0 => all.resize(length, 0),
                MORE_DATA => all.resize(length, 0),
                0 => {
                    all.truncate(length);
                    break Ok(());
                }
                error::FILE_NOT_FOUND => break Ok(()),
                code => break Err(code),
            }
        };
        let result = result.and_then(|()| {
            // The null of the whole list.
            all.pop();
            all.extend(new);
            let (data, size) = (all.as_ptr().cast(), size_of_val(&all[..]) as u32);
            done(RegSetValueExW(key, name.as_ptr(), 0, MULTI_SZ, data, size) as u32)
        });
        RegCloseKey(key);
        result
    }
}

// --- Shutdowns with a time ---

/// Whether that is this computer: the others are not reached.
unsafe fn is_this(machine: *const u16) -> bool {
    if machine.is_null() {
        return true;
    }
    let name = String::from_utf16_lossy(unsafe { wide(machine) });
    let name = name.trim_start_matches('\\');
    name.is_empty() || name.eq_ignore_ascii_case(comun::COMPUTER) || name == "."
}

unsafe fn start_shutdown(machine: *const u16, message: *const u16, timed: Timed) -> u32 {
    const BAD_PATH: u32 = 53;
    const IN_PROGRESS: u32 = 1115;
    const NO_PRIVILEGE: u32 = 1314;
    if !unsafe { is_this(machine) } {
        return BAD_PATH;
    }
    let message = match message.is_null() {
        true => &[][..],
        false => unsafe { wide(message) },
    };
    let texts: [(&[u16], fn(&mut Timed) -> &mut Text); 1] = [(message, |one| &mut one.message)];
    match ask(base::START_SHUTDOWN, timed, &texts) {
        Ok(_) => 0,
        Err(Status::DEVICE_BUSY) => IN_PROGRESS,
        Err(Status::PRIVILEGE_NOT_HELD) => NO_PRIVILEGE,
        Err(Status::INVALID_PARAMETER) => error::INVALID_PARAMETER,
        Err(_) => error::GEN_FAILURE,
    }
}

fn or_fail(code: u32) -> Bool {
    match code {
        0 => TRUE,
        code => fail(code),
    }
}

/// The computer is turned off, or restarted, when that many seconds have gone by.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateSystemShutdownExW(
    machine: *const u16,
    message: *const u16,
    seconds: u32,
    is_forced: Bool,
    restarts: Bool,
    reason: u32,
) -> Bool {
    let timed = Timed {
        seconds,
        action: if restarts != FALSE {
            power::REBOOT
        } else {
            power::OFF
        },
        is_forced: is_forced as u32,
        reason,
        message: Text::default(),
    };
    or_fail(unsafe { start_shutdown(machine, message, timed) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateSystemShutdownExA(
    machine: *const u8,
    message: *const u8,
    seconds: u32,
    is_forced: Bool,
    restarts: Bool,
    reason: u32,
) -> Bool {
    let (machine, message) = unsafe { (to_wide(machine), to_wide(message)) };
    let (machine, message) = (pointer(&machine), pointer(&message));
    unsafe { InitiateSystemShutdownExW(machine, message, seconds, is_forced, restarts, reason) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateSystemShutdownW(
    machine: *const u16,
    message: *const u16,
    seconds: u32,
    is_forced: Bool,
    restarts: Bool,
) -> Bool {
    unsafe { InitiateSystemShutdownExW(machine, message, seconds, is_forced, restarts, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateSystemShutdownA(
    machine: *const u8,
    message: *const u8,
    seconds: u32,
    is_forced: Bool,
    restarts: Bool,
) -> Bool {
    unsafe { InitiateSystemShutdownExA(machine, message, seconds, is_forced, restarts, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateShutdownW(
    machine: *const u16,
    message: *const u16,
    seconds: u32,
    options: u32,
    reason: u32,
) -> u32 {
    /// Others that are signed in, and the programs of this one.
    const FORCES: u32 = 1 | 2;
    const RESTARTS: u32 = 4;
    /// With the programs that were open, which nobody opens again here.
    const RESTARTS_PROGRAMS: u32 = 0x80;
    const TURNS_OFF: u32 = 8 | 0x10;
    /// Without the time.
    const AT_ONCE: u32 = 0x20;
    if options & (RESTARTS | RESTARTS_PROGRAMS | TURNS_OFF) == 0 {
        return error::INVALID_PARAMETER;
    }
    let restarts = options & (RESTARTS | RESTARTS_PROGRAMS) != 0;
    let timed = Timed {
        seconds: if options & AT_ONCE != 0 { 0 } else { seconds },
        action: if restarts { power::REBOOT } else { power::OFF },
        is_forced: (options & FORCES != 0) as u32,
        reason,
        message: Text::default(),
    };
    unsafe { start_shutdown(machine, message, timed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitiateShutdownA(
    machine: *const u8,
    message: *const u8,
    seconds: u32,
    options: u32,
    reason: u32,
) -> u32 {
    let (machine, message) = unsafe { (to_wide(machine), to_wide(message)) };
    unsafe {
        InitiateShutdownW(
            pointer(&machine),
            pointer(&message),
            seconds,
            options,
            reason,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AbortSystemShutdownW(machine: *const u16) -> Bool {
    const BAD_PATH: u32 = 53;
    const NO_SHUTDOWN: u32 = 1116;
    const NO_PRIVILEGE: u32 = 1314;
    if !unsafe { is_this(machine) } {
        return fail(BAD_PATH);
    }
    or_fail(match ask(base::ABORT_SHUTDOWN, 0_u32, &[]) {
        Ok(_) => 0,
        Err(Status::PRIVILEGE_NOT_HELD) => NO_PRIVILEGE,
        Err(_) => NO_SHUTDOWN,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AbortSystemShutdownA(machine: *const u8) -> Bool {
    unsafe { AbortSystemShutdownW(pointer(&to_wide(machine))) }
}
