//! What is asked of `csrss.exe`, which there is one of in each session, and of `wininit.exe`. How the
//! messages are is in `comun::csr`.

use crate::lpc::NtSecureConnectPort;
use crate::lpc::{CaptureBuffer, NtRegisterThreadTerminatePort, NtRequestWaitReplyPort};
use crate::peb;
use alloc::vec::Vec;
use comun::csr::{self, Call, Notice, base};
use comun::lpc::Header;
use comun::nt::{Peb, Status, UnicodeString};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

const START: usize = size_of::<Header>() + size_of::<Call>();
const DISCONNECTED: Status = Status(0xC000_0037);

/// The open port of each server, or zero.
static PORTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

#[derive(Clone, Copy, PartialEq)]
enum Server {
    /// That of session 0.
    OfServices = 0,
    /// That of whoever uses the computer.
    OfUser = 1,
    Shutdown = 2,
}

impl Server {
    /// The one of the session of this program.
    fn own() -> Self {
        // SAFETY: the block of the process is always there.
        let session = unsafe {
            (peb() as *const u8)
                .add(Peb::SESSION as usize)
                .cast::<u32>()
                .read()
        };
        match session {
            0 => Self::OfServices,
            _ => Self::OfUser,
        }
    }

    fn port(self) -> Result<u64, Status> {
        /// `S-1-5-18`: nobody else can pass for it.
        const SYSTEM: [u8; 12] = [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        let place = &PORTS[self as usize];
        let known = place.load(SeqCst);
        if known != 0 {
            return Ok(known);
        }
        let name = match self {
            Self::OfServices => csr::PORT_OF_SERVICES,
            Self::OfUser => csr::PORT_OF_USER,
            Self::Shutdown => csr::SHUTDOWN_PORT,
        };
        let units: Vec<u16> = name.encode_utf16().collect();
        let size = units.len() as u16 * 2;
        let name = UnicodeString {
            length: size,
            maximum_length: size,
            buffer: units.as_ptr().cast_mut(),
        };
        let mut port = 0;
        // SAFETY: what is null is not used, and the rest lasts until the end of the call.
        let status = unsafe {
            NtSecureConnectPort(
                &mut port,
                &name,
                ptr::null(),
                ptr::null_mut(),
                SYSTEM.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if !status.is_success() {
            return Err(status);
        }
        // Another thread may have been faster.
        match place.compare_exchange(0, port, SeqCst, SeqCst) {
            Ok(_) => Ok(port),
            Err(other) => {
                close(port);
                Ok(other)
            }
        }
    }

    /// Sends a whole message and waits for its answer, which takes its place. If the server was
    /// opened again, connects again.
    fn exchange(self, message: &mut [u64], size: usize) -> Status {
        let sent = message.to_vec();
        for is_last in [false, true] {
            let port = match self.port() {
                Ok(port) => port,
                Err(status) => return status,
            };
            let place = message.as_mut_ptr().cast::<Header>();
            // SAFETY: there is room for the header, and what the size says comes after it.
            let status = unsafe {
                (*place) = Header {
                    data: (size - size_of::<Header>()) as u16,
                    total: size as u16,
                    ..Header::default()
                };
                NtRequestWaitReplyPort(port, place, place)
            };
            // After a fork, the handle is not this program's.
            let is_lost = [DISCONNECTED, Status::INVALID_HANDLE].contains(&status);
            if !is_lost || is_last {
                return status;
            }
            if PORTS[self as usize]
                .compare_exchange(port, 0, SeqCst, SeqCst)
                .is_ok()
                && status == DISCONNECTED
            {
                close(port);
            }
            message.copy_from_slice(&sent);
        }
        DISCONNECTED
    }
}

fn close(port: u64) {
    // SAFETY: it was open, and nobody else has it.
    unsafe { crate::syscalls::NtClose(port) };
}

/// The pointers that the buffer has noted down, and where they are.
unsafe fn pointers<'a>(buffer: *const CaptureBuffer) -> &'a [u64] {
    unsafe {
        let list = buffer.add(1).cast::<u64>();
        core::slice::from_raw_parts(list, (*buffer).count as usize)
    }
}

/// `message` is a `CSR_API_MSG` with that many bytes of arguments.
unsafe fn call(
    server: Server,
    message: *mut u8,
    buffer: *mut CaptureBuffer,
    number: u32,
    arguments: usize,
) -> Status {
    let captured = match buffer.is_null() {
        true => 0,
        false => unsafe { (*buffer).size as usize },
    };
    let size = START + arguments + captured;
    if size > csr::LARGEST {
        return Status::INVALID_PARAMETER;
    }
    // The answer may be as large as the largest one.
    let mut whole: Vec<u64> = alloc::vec![0; (crate::lpc::LARGEST as usize + 1) / 8];
    let bytes = whole.as_mut_ptr().cast::<u8>();
    // SAFETY: all of it is within the message, the buffer and `whole`, which have those sizes.
    unsafe {
        bytes.add(size_of::<Header>()).cast::<Call>().write(Call {
            captured: captured as u64,
            number,
            arguments: arguments as u32,
            ..Call::default()
        });
        let (own_arguments, own_captured) = (bytes.add(START), bytes.add(START + arguments));
        own_arguments.copy_from_nonoverlapping(message.add(START), arguments);
        if captured != 0 {
            own_captured.copy_from_nonoverlapping(buffer.cast(), captured);
            // Each pointer becomes how far it is from the start of the buffer.
            for &place in pointers(buffer) {
                let (of_message, of_buffer) = (message.add(START) as u64, buffer as u64);
                let copy = match place {
                    0 => continue,
                    _ if (of_message..of_message + arguments as u64).contains(&place) => {
                        own_arguments.add((place - of_message) as usize)
                    }
                    _ if (of_buffer..of_buffer + captured as u64).contains(&place) => {
                        own_captured.add((place - of_buffer) as usize)
                    }
                    _ => return Status::INVALID_PARAMETER,
                };
                let pointer = (place as *const u64).read_unaligned();
                copy.cast::<u64>()
                    .write_unaligned(pointer.wrapping_sub(of_buffer));
            }
        }
        let status = server.exchange(&mut whole, size);
        let bytes = whole.as_ptr().cast::<u8>();
        let status = match status.is_success() {
            true => Status((*bytes.add(size_of::<Header>()).cast::<Call>()).status),
            false => status,
        };
        // What comes back, except for the pointers, which are still those of here.
        let kept: Vec<(u64, u64)> = match captured {
            0 => Vec::new(),
            _ => pointers(buffer)
                .iter()
                .filter(|&&place| place != 0)
                .map(|&place| (place, (place as *const u64).read_unaligned()))
                .collect(),
        };
        message
            .add(START)
            .copy_from_nonoverlapping(bytes.add(START), arguments);
        if captured != 0 {
            let data = size_of::<CaptureBuffer>() + size_of_val(pointers(buffer));
            buffer
                .cast::<u8>()
                .add(data)
                .copy_from_nonoverlapping(bytes.add(START + arguments + data), captured - data);
        }
        for (place, pointer) in kept {
            (place as *mut u64).write_unaligned(pointer);
        }
        let header = message.add(size_of::<Header>()).cast::<Call>();
        (*header).captured = buffer as u64;
        (*header).number = number;
        (*header).status = status.0;
        status
    }
}

/// The size is the one of the arguments, which come after the first 64 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrClientCallServer(
    message: *mut u8,
    buffer: *mut CaptureBuffer,
    number: u32,
    size: i32,
) -> Status {
    // With a negative size, it does not matter whether the server is hung.
    let size = size.unsigned_abs() as usize;
    unsafe { call(Server::own(), message, buffer, number, size) }
}

/// The same, for `wininit.exe`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosCallShutdownServer(
    message: *mut u8,
    buffer: *mut CaptureBuffer,
    number: u32,
    size: u32,
) -> Status {
    unsafe { call(Server::Shutdown, message, buffer, number, size as usize) }
}

/// A call that is only its number.
fn ask(number: u32) -> Status {
    let mut message = [0_u64; START / 8];
    // SAFETY: it has no arguments.
    unsafe {
        call(
            Server::own(),
            message.as_mut_ptr().cast(),
            ptr::null_mut(),
            number,
            0,
        )
    }
}

/// The libraries of the server need nothing when a program arrives. `is_server` is whether this is
/// `csrss.exe` itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CsrClientConnectToServer(
    _folder: *const u16,
    library: u32,
    _information: u64,
    _size: u32,
    is_server: *mut u8,
) -> Status {
    /// `basesrv`, `consrv`, `winsrv` and `sxssrv`.
    const LIBRARIES: u32 = 4;
    if library > LIBRARIES {
        return Status::INVALID_PARAMETER;
    }
    let status = ask(base::PING);
    if status.is_success() && !is_server.is_null() {
        unsafe { *is_server = 0 };
    }
    status
}

#[unsafe(no_mangle)]
pub extern "system" fn CsrClientThreadConnect() -> Status {
    ask(base::NEW_THREAD)
}

/// The server finds out when this thread ends.
#[unsafe(no_mangle)]
pub extern "system" fn CsrNewThread() -> Status {
    match Server::own().port() {
        Ok(port) => NtRegisterThreadTerminatePort(port),
        Err(status) => status,
    }
}

/// Any thread can be woken: nobody has to be told.
#[unsafe(no_mangle)]
pub extern "system" fn CsrIdentifyAlertableThread() -> Status {
    Status::SUCCESS
}

/// Shows a notice to whoever uses the computer, and says which button they press. The texts end in
/// a zero. With a limit, it goes away by itself.
pub fn show_notice(text: &[u16], title: &[u16], style: u32, limit_ms: u32) -> Result<u32, Status> {
    #[repr(C)]
    struct Message {
        start: [u64; START / 8],
        notice: Notice,
    }
    /// What is too long is cut: nobody reads that much there.
    const LONGEST: usize = 8192;
    let mut message = Message {
        start: [0; START / 8],
        notice: Notice {
            style,
            limit_ms,
            ..Notice::default()
        },
    };
    let without_end = |text: &'_ [u16]| {
        let end = text
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(text.len());
        end.min(LONGEST)
    };
    let all = [(text, without_end(text)), (title, without_end(title))];
    // SAFETY: the buffer has room for both texts, and the pointers are inside of the message, which
    // does not move until the end.
    unsafe {
        let room = all.iter().map(|one| one.1 as u32 * 2 + 4).sum();
        let buffer = crate::lpc::CsrAllocateCaptureBuffer(2, room);
        if buffer.is_null() {
            return Err(Status::NO_MEMORY);
        }
        let places = [&raw mut message.notice.text, &raw mut message.notice.title];
        for ((text, length), place) in all.into_iter().zip(places) {
            let size = length as u32 * 2;
            let (text, place) = (text.as_ptr().cast(), place.cast());
            crate::lpc::CsrCaptureMessageString(buffer, text, size, size, place);
        }
        let size = size_of::<Notice>();
        let place = (&raw mut message).cast();
        let status = call(Server::OfUser, place, buffer, base::SHOW_NOTICE, size);
        crate::lpc::CsrFreeCaptureBuffer(buffer);
        match status.is_success() && message.notice.style != 0 {
            true => Ok(message.notice.style),
            false if status.is_success() => Ok(CANCEL),
            false => Err(status),
        }
    }
}

/// `IDCANCEL`: nobody has answered it.
const CANCEL: u32 = 2;

/// The same, for the programs of the system that are not in the session of whoever uses the computer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosShowNotice(
    text: *const u16,
    title: *const u16,
    style: u32,
    limit_ms: u32,
) -> Status {
    let units = |text: *const u16| unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    };
    match show_notice(units(text), units(title), style, limit_ms) {
        Ok(_) => Status::SUCCESS,
        Err(status) => status,
    }
}
