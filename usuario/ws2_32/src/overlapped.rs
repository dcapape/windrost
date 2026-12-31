//! Operations that stay pending (`OVERLAPPED`). The kernel carries them out, and notifies their end
//! with an event, on a port or by calling a function of the program.
//!
//! Those of `mswsock.dll` (`AcceptEx`, `ConnectEx`…) are requested with `WSAIoctl`, as in Windows.

use crate::events::{self, WSARecvMsg, WSASendMsg};
use crate::native;
use crate::socket::{self, Address, Buffer};
use crate::transmit::{TransmitFile, TransmitPackets};
use crate::{Result, WSASetLastError, code, error, finish};
use comun::nt::{IoStatus, SocketRequest, Status, network};
use core::ptr;

/// `WSAOVERLAPPED`.
#[repr(C)]
pub struct Overlapped {
    io: IoStatus,
    offset: u64,
    event: u64,
}

/// The function called on completion: error, bytes, the operation and options.
type Completed = unsafe extern "system" fn(u32, u32, *mut Overlapped, u32);

/// What `ntdll` calls when an operation with a function finishes.
unsafe extern "system" fn completed(routine: Completed, operation: *mut Overlapped, _: u64) {
    // SAFETY: the program keeps it until its function is called.
    unsafe {
        let IoStatus {
            status,
            information,
        } = (&raw const (*operation).io).read_volatile();
        let (error, flags) = outcome(Status(status as u32));
        routine(error as u32, information as u32, operation, flags);
    }
}

/// The error it ended with, or zero, and the options it gives when receiving.
fn outcome(status: Status) -> (i32, u32) {
    const PARTIAL: u32 = 0x8000;
    match status {
        Status::SUCCESS => (0, 0),
        Status::BUFFER_OVERFLOW => (error::MESSAGE_SIZE, PARTIAL),
        status => (code(status), 0),
    }
}

/// Starts an operation. If it finishes right away it leaves in `count` how much it has moved; if it
/// stays pending, the error is `WSA_IO_PENDING`.
unsafe fn start(
    socket: u64,
    kind: u32,
    request: &SocketRequest,
    operation: *mut Overlapped,
    routine: u64,
    count: *mut u32,
) -> Result {
    socket::check_socket(socket)?;
    if operation.is_null() {
        return Err(error::INVALID);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let event = (*operation).event;
        // With a function the event is not used, and the function is what the call receives.
        let (event, start, context) = match routine {
            0 if event & 1 != 0 => (event & !1, 0, 0),
            0 => (event, 0, operation as u64),
            routine => (0, completed as *const () as u64, routine),
        };
        let io = operation.cast();
        let status = native::NtStartSocket(socket, event, start, context, io, kind, request);
        if status != Status::SUCCESS {
            return Err(code(status));
        }
        if !count.is_null() {
            *count = (*operation).io.information as u32;
        }
    }
    Ok(())
}

pub unsafe fn send(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    sent: *mut u32,
    to: *const Address,
    length: i32,
    operation: u64,
    routine: u64,
) -> Result {
    let to = match to.is_null() {
        true => None,
        // SAFETY: the caller guarantees it.
        false => Some(unsafe { socket::read_address(socket, to, length)? }),
    };
    let request = SocketRequest {
        buffers: buffers as u64,
        count,
        to: to.as_ref().map_or(0, |to| ptr::from_ref(to) as u64),
        ..SocketRequest::default()
    };
    let operation = operation as *mut Overlapped;
    unsafe { start(socket, network::SEND, &request, operation, routine, sent) }
}

pub unsafe fn receive(
    socket: u64,
    buffers: *const Buffer,
    count: u32,
    received: *mut u32,
    flags: *mut u32,
    (from, length): (*mut Address, *mut i32),
    control: u64,
    operation: u64,
    routine: u64,
) -> Result {
    const PEEK: u32 = 2;
    const PARTIAL: u32 = 0x8000;
    if socket::is_receive_closed(socket)? {
        return Err(error::SHUT_DOWN);
    }
    // SAFETY: the caller guarantees it.
    let asked = match flags.is_null() {
        true => 0,
        false => unsafe { *flags },
    };
    if asked & !(PEEK | PARTIAL | socket::PUSH_IMMEDIATE) != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    // SAFETY: same as above.
    if !from.is_null() && (length.is_null() || unsafe { *length } < socket::address_size(socket)?) {
        return Err(error::FAULT);
    }
    let request = SocketRequest {
        buffers: buffers as u64,
        count,
        options: if asked & PEEK != 0 { network::PEEK } else { 0 },
        from: from as u64,
        from_length: length as u64,
        control,
        ..SocketRequest::default()
    };
    let operation = operation as *mut Overlapped;
    unsafe {
        start(
            socket,
            network::RECEIVE,
            &request,
            operation,
            routine,
            received,
        )
        .inspect_err(|_| events::again(socket, events::READ))?;
        events::again(socket, events::READ);
        if !flags.is_null() {
            *flags = 0;
        }
    }
    Ok(())
}

impl Overlapped {
    /// Where it is read from, if it is from a file.
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// It stays pending, even if the kernel does not know it.
    pub fn begin(&mut self) {
        // SAFETY: the event, if any, belongs to the program. The low bit is not part of it.
        unsafe {
            (&raw mut self.io.status).write_volatile(Status::PENDING.0 as _);
            if self.event & !1 != 0 {
                native::ResetEvent(self.event & !1);
            }
        }
    }
}

/// Announces the end of an operation that has been done here.
pub unsafe fn announce(socket: u64, operation: *mut Overlapped, count: u32, status: Status) {
    let request = SocketRequest {
        data_length: count,
        local_length: status.0,
        ..SocketRequest::default()
    };
    let nowhere = ptr::null_mut();
    // SAFETY: the caller guarantees it. If the socket is no longer there, there is nobody to tell.
    unsafe {
        if start(socket, network::FINISHED, &request, operation, 0, nowhere).is_err() {
            (&raw mut (*operation).io.status).write_volatile(status.0 as _);
            let event = (*operation).event & !1;
            if event != 0 {
                native::SetEvent(event);
            }
        }
    }
}

/// How an operation has ended, or waits for it to end.
pub unsafe extern "system" fn WSAGetOverlappedResult(
    socket: u64,
    operation: *const Overlapped,
    done: *mut u32,
    wait: i32,
    flags: *mut u32,
) -> i32 {
    if operation.is_null() || done.is_null() || flags.is_null() {
        WSASetLastError(error::FAULT);
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let result = socket::check_socket(socket).and_then(|()| unsafe {
        let io = &raw const (*operation).io;
        let status = || Status((&raw const (*io).status).read_volatile() as u32);
        if wait != 0 && status() == Status::PENDING {
            native::GetOverlappedResult(socket, io, done, 1);
        }
        if status() == Status::PENDING {
            return Err(error::INCOMPLETE);
        }
        *done = (*io).information as u32;
        let (error, partial) = outcome(status());
        *flags = partial;
        match error {
            0 => Ok(()),
            error => Err(error),
        }
    });
    if let Err(error) = result {
        WSASetLastError(error);
    }
    result.is_ok() as i32
}

// --- Those requested with `WSAIoctl` ---

/// The function with that identifier.
pub fn extension([a, b, c, d]: [u32; 4]) -> Option<u64> {
    // The four pieces of each GUID, just as they are in memory.
    Some(match (a, b, c, d) {
        (0xB536_7DF1, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F) => AcceptEx as *const () as u64,
        (0xB536_7DF0, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F) => TransmitFile as *const () as u64,
        (0xD968_9DA0, 0x11D3_1F90, 0xC000_7199, 0x76C8_684F) => TransmitPackets as *const () as u64,
        (0x18C7_6F85, 0x4964_DC66, 0xC223_2E97, 0x2B31_3872) => socket::WSAPoll as *const () as u64,
        (0xB536_7DF2, 0x11CF_CBAC, 0x8000_CA95, 0x92A1_485F) => {
            GetAcceptExSockaddrs as *const () as u64
        }
        (0x25A2_07B9, 0x4660_DDF3, 0xE576_E98E, 0x3E06_748C) => ConnectEx as *const () as u64,
        (0x7FDA_2E11, 0x436F_8630, 0x36F5_31A0, 0x57C1_EEA6) => DisconnectEx as *const () as u64,
        (0xF689_D7C8, 0x436B_6F1F, 0x4FE5_538A, 0x22C3_51E3) => WSARecvMsg as *const () as u64,
        (0xA441_E712, 0x43CA_754F, 0xEE0D_A784, 0x6D60_CF44) => WSASendMsg as *const () as u64,
        _ => return None,
    })
}

/// Zero or one, like the functions of `mswsock`.
pub fn answer(result: Result) -> i32 {
    (finish(result) == 0) as i32
}

/// Waits for a connection for a socket that already exists. After the first data it leaves the two
/// addresses.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AcceptEx(
    listener: u64,
    accepting: u64,
    output: *mut u8,
    data_length: u32,
    local_length: u32,
    remote_length: u32,
    received: *mut u32,
    operation: *mut Overlapped,
) -> i32 {
    /// The extra space to be left for each address.
    const EXTRA: u32 = 16;
    answer(socket::check_stream(accepting).and_then(|()| {
        let least = socket::address_size(listener)? as u32 + EXTRA;
        if output.is_null() || local_length < least || remote_length < least {
            return Err(error::FAULT);
        }
        let buffer = Buffer::new(output, data_length);
        let request = SocketRequest {
            buffers: &raw const buffer as u64,
            count: 1,
            socket: accepting,
            data_length,
            local_length,
            ..SocketRequest::default()
        };
        // SAFETY: the caller guarantees it.
        let result = unsafe { start(listener, network::ACCEPT, &request, operation, 0, received) };
        events::again(listener, events::ACCEPT);
        result
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAcceptExSockaddrs(
    output: *mut u8,
    data_length: u32,
    local_length: u32,
    _remote_length: u32,
    local: *mut *mut u8,
    local_size: *mut i32,
    remote: *mut *mut u8,
    remote_size: *mut i32,
) {
    // SAFETY: the caller guarantees it.
    unsafe {
        let first = output.add(data_length as usize);
        // Both are of the same family, which is the first thing in each.
        let family = first.cast::<u16>().read_unaligned();
        let size = socket::size_of_family(family as i32);
        *local = first;
        *local_size = size;
        *remote = first.add(local_length as usize);
        *remote_size = size;
    }
}

unsafe extern "system" fn ConnectEx(
    socket: u64,
    address: *const Address,
    length: i32,
    data: *mut u8,
    size: u32,
    sent: *mut u32,
    operation: *mut Overlapped,
) -> i32 {
    // SAFETY: the caller guarantees it.
    answer(socket::check_stream(socket).and_then(|()| unsafe {
        let to = socket::read_address(socket, address, length)?;
        let buffer = Buffer::new(data, size);
        let request = SocketRequest {
            buffers: &raw const buffer as u64,
            count: !data.is_null() as u32,
            to: &raw const to as u64,
            ..SocketRequest::default()
        };
        start(socket, network::CONNECT, &request, operation, 0, sent)
    }))
}

/// Says goodbye. If requested, the socket is left for another connection.
unsafe extern "system" fn DisconnectEx(
    socket: u64,
    operation: *mut Overlapped,
    flags: u32,
    _reserved: u32,
) -> i32 {
    const REUSE: u32 = 2;
    let result = match flags & REUSE {
        0 => match socket::shutdown(socket, SEND) {
            0 => Ok(()),
            _ => return 0,
        },
        _ => socket::renew(socket),
    };
    if result.is_ok() && !operation.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { announce(socket, operation, 0, Status::SUCCESS) };
    }
    answer(result)
}

/// What `shutdown` stops doing.
pub const SEND: i32 = 1;
