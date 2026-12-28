//! Sending echoes (ICMP) and waiting for the reply: what `ping` does.

use crate::changes::spawn;
use crate::{Address, error, set_error};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{Endpoint, Status, network};
use core::net::SocketAddr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::{ptr, slice};

/// How it went (`IP_STATUS`).
mod outcome {
    pub const NETWORK_UNREACHABLE: u32 = 11002;
    pub const HOST_UNREACHABLE: u32 = 11003;
    pub const PROTOCOL_UNREACHABLE: u32 = 11004;
    pub const PORT_UNREACHABLE: u32 = 11005;
    pub const BUFFER_TOO_SMALL: u32 = 11001;
    pub const PACKET_TOO_BIG: u32 = 11009;
    pub const TIMED_OUT: u32 = 11010;
    pub const TOO_FAR: u32 = 11013;
    pub const REASSEMBLY: u32 = 11014;
    pub const UNREACHABLE: u32 = 11040;
    pub const WRONG_SCOPE: u32 = 11045;
    pub const GENERAL_FAILURE: u32 = 11050;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateSocket(socket: *mut u64, kind: u32, inherit: u32) -> Status;
    fn NtSendSocket(
        socket: u64,
        data: *const u8,
        size: u32,
        to: *const Endpoint,
        sent: *mut u32,
        timeout: *const i64,
    ) -> Status;
    fn NtReceiveSocket(
        socket: u64,
        data: *mut u8,
        size: u32,
        options: u32,
        from: *mut Endpoint,
        received: *mut u32,
        timeout: *const i64,
    ) -> Status;
}

type Routine = unsafe extern "system" fn(u64, u64, u32);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn DuplicateHandle(
        from: u64,
        handle: u64,
        to: u64,
        target: *mut u64,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetTickCount64() -> u64;
    fn QueueUserAPC(routine: unsafe extern "system" fn(u64), thread: u64, argument: u64) -> u32;
    fn SetEvent(event: u64) -> i32;
}

const INVALID: u64 = u64::MAX;

fn create(kind: u32) -> u64 {
    let mut socket = 0;
    // SAFETY: it writes the handle.
    match unsafe { NtCreateSocket(&mut socket, kind, 0) } {
        Status::SUCCESS => socket,
        _ => {
            set_error(error::NETWORK_UNREACHABLE);
            INVALID
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IcmpCreateFile() -> u64 {
    create(network::ECHO)
}

#[unsafe(no_mangle)]
pub extern "system" fn Icmp6CreateFile() -> u64 {
    create(network::ECHO | network::LONG)
}

#[unsafe(no_mangle)]
pub extern "system" fn IcmpCloseHandle(socket: u64) -> i32 {
    // SAFETY: it only closes a handle.
    unsafe { CloseHandle(socket) }
}

/// `IP_OPTION_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Options {
    hops: u8,
    service: u8,
    flags: u8,
    size: u8,
    data: u64,
}

/// `ICMP_ECHO_REPLY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reply {
    address: [u8; 4],
    status: u32,
    time: u32,
    size: u16,
    reserved: u16,
    data: u64,
    options: Options,
}

const _: () = assert!(size_of::<Reply>() == 40);

/// `ICMPV6_ECHO_REPLY`. The address is unaligned, as in Windows.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LongReply {
    port: u16,
    flow: [u8; 4],
    address: [u8; 16],
    scope: [u8; 4],
    status: u32,
    time: u32,
}

const _: () = {
    assert!(size_of::<LongReply>() == 36);
    assert!(core::mem::offset_of!(LongReply, status) == 28);
};

/// What is requested, with the addresses of the program: they have to last until the reply.
struct Job {
    socket: u64,
    to: Endpoint,
    /// With its header in front.
    data: Vec<u8>,
    reply: usize,
    room: usize,
    timeout: u32,
}

impl Job {
    /// How many replies there have been, as the destination may not be reached.
    fn run(self) -> Result<u32, u32> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        const UNIT: i64 = 10_000;
        let head = network::ECHO_HEADER;
        let size = self.data.len() - head;
        let number = NEXT.fetch_add(1, Relaxed) as u16;
        let to = Endpoint {
            port: number,
            ..self.to
        };
        // SAFETY: it has no requirements.
        let start = unsafe { GetTickCount64() };
        let left = || {
            // SAFETY: same as above.
            let passed = unsafe { GetTickCount64() } - start;
            -((self.timeout as i64 - passed as i64).max(0) * UNIT)
        };
        let mut answer = alloc::vec![0u8; self.data.len().max(head + 1500)];
        // SAFETY: the sizes are those of each block.
        unsafe {
            let mut count = 0;
            let (data, limit) = (&self.data, left());
            let status = NtSendSocket(
                self.socket,
                data.as_ptr(),
                data.len() as u32,
                &to,
                &mut count,
                &limit,
            );
            match status {
                Status::SUCCESS => {}
                Status::TIMEOUT => return Err(outcome::TIMED_OUT),
                Status::INVALID_BUFFER_SIZE => return Err(outcome::PACKET_TOO_BIG),
                Status::INVALID_HANDLE => return Err(6),
                _ => return Err(outcome::GENERAL_FAILURE),
            }
            loop {
                let mut from = Endpoint::default();
                let limit = left();
                let status = NtReceiveSocket(
                    self.socket,
                    answer.as_mut_ptr(),
                    answer.len() as u32,
                    0,
                    &mut from,
                    &mut count,
                    &limit,
                );
                match status {
                    Status::SUCCESS | Status::BUFFER_OVERFLOW
                        if from.port == number && count as usize >= head =>
                    {
                        let time = (GetTickCount64() - start) as u32;
                        let answer = &answer[..count as usize];
                        self.write(from, time, answer, size);
                        return Ok(1);
                    }
                    // The reply to another one that was no longer expected.
                    Status::SUCCESS | Status::BUFFER_OVERFLOW => {}
                    Status::TIMEOUT => return Err(outcome::TIMED_OUT),
                    _ => return Err(outcome::GENERAL_FAILURE),
                }
            }
        }
    }

    fn is_long(&self) -> bool {
        self.to.family == Endpoint::V6
    }

    /// Where the status goes, inside the reply.
    fn status_place(&self) -> usize {
        self.reply
            + match self.is_long() {
                true => core::mem::offset_of!(LongReply, status),
                false => core::mem::offset_of!(Reply, status),
            }
    }

    unsafe fn write(&self, from: Endpoint, time: u32, answer: &[u8], size: usize) {
        let (head, data) = answer.split_at(network::ECHO_HEADER);
        let data = &data[..data.len().min(size)];
        // SAFETY: it was checked that the reply and as much data as is sent fit.
        unsafe {
            (self.reply as *mut u8).write_bytes(0, self.room);
            let place = match self.is_long() {
                true => {
                    let reply = LongReply {
                        port: 0,
                        flow: [0; 4],
                        address: from.address,
                        scope: from.scope.to_ne_bytes(),
                        status: long_status(head[0], head[1]),
                        time,
                    };
                    (self.reply as *mut LongReply).write_unaligned(reply);
                    self.reply + size_of::<LongReply>()
                }
                false => {
                    let place = self.reply + size_of::<Reply>();
                    let [a, b, c, d, ..] = from.address;
                    let reply = Reply {
                        address: [a, b, c, d],
                        status: status(head[0], head[1]),
                        time,
                        size: data.len() as u16,
                        reserved: 1,
                        data: place as u64,
                        options: Options {
                            hops: head[2],
                            service: 0,
                            flags: 0,
                            size: 0,
                            data: 0,
                        },
                    };
                    (self.reply as *mut Reply).write_unaligned(reply);
                    place
                }
            };
            (place as *mut u8).copy_from(data.as_ptr(), data.len());
        }
    }
}

/// What the message that has arrived means.
fn status(kind: u8, code: u8) -> u32 {
    match (kind, code) {
        (0, _) => 0,
        (3, 0) => outcome::NETWORK_UNREACHABLE,
        (3, 2) => outcome::PROTOCOL_UNREACHABLE,
        (3, 3) => outcome::PORT_UNREACHABLE,
        (3, 4) => outcome::PACKET_TOO_BIG,
        (3, _) => outcome::HOST_UNREACHABLE,
        (11, 1) => outcome::REASSEMBLY,
        _ => outcome::TOO_FAR,
    }
}

/// The same, with the IPv6 numbers.
fn long_status(kind: u8, code: u8) -> u32 {
    match (kind, code) {
        (129, _) => 0,
        (1, 0) => outcome::NETWORK_UNREACHABLE,
        // Prohibited by whoever runs that network.
        (1, 1) => outcome::PROTOCOL_UNREACHABLE,
        (1, 2) => outcome::WRONG_SCOPE,
        (1, 3) => outcome::HOST_UNREACHABLE,
        (1, 4) => outcome::PORT_UNREACHABLE,
        (1, _) => outcome::UNREACHABLE,
        (3, 1) => outcome::REASSEMBLY,
        _ => outcome::TOO_FAR,
    }
}

/// What both versions share when requesting an echo.
struct Request {
    socket: u64,
    event: u64,
    routine: Option<Routine>,
    context: u64,
    to: Endpoint,
    data: *const u8,
    size: u16,
    options: *const Options,
    reply: *mut u8,
    room: u32,
    timeout: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpSendEcho2Ex(
    socket: u64,
    event: u64,
    routine: Option<Routine>,
    context: u64,
    _from: u32,
    to: u32,
    data: *const u8,
    size: u16,
    options: *const Options,
    reply: *mut u8,
    room: u32,
    timeout: u32,
) -> u32 {
    let request = Request {
        socket,
        event,
        routine,
        context,
        // It goes in network order.
        to: SocketAddr::new(to.to_ne_bytes().into(), 0).into(),
        data,
        size,
        options,
        reply,
        room,
        timeout,
    };
    unsafe { send(request, size_of::<Reply>()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Icmp6SendEcho2(
    socket: u64,
    event: u64,
    routine: Option<Routine>,
    context: u64,
    _from: *const Address,
    to: *const Address,
    data: *const u8,
    size: u16,
    options: *const Options,
    reply: *mut u8,
    room: u32,
    timeout: u32,
) -> u32 {
    let to = match to.is_null() {
        true => None,
        // SAFETY: the caller guarantees it.
        false => unsafe { Address::read(to) },
    };
    let Some(to) = to.filter(|to| to.family == Endpoint::V6) else {
        set_error(error::INVALID_PARAMETER);
        return 0;
    };
    let request = Request {
        socket,
        event,
        routine,
        context,
        to,
        data,
        size,
        options,
        reply,
        room,
        timeout,
    };
    unsafe { send(request, size_of::<LongReply>()) }
}

/// `head` is the size of the reply without its data.
unsafe fn send(request: Request, head: usize) -> u32 {
    let Request {
        socket,
        event,
        routine,
        context,
        to,
        data,
        size,
        options,
        reply,
        room,
        timeout,
    } = request;
    const HOPS: u8 = 128;
    const CURRENT_PROCESS: u64 = u64::MAX;
    const CURRENT_THREAD: u64 = u64::MAX - 1;
    const SAME_ACCESS: u32 = 2;
    let fail = |error| {
        set_error(error);
        0
    };
    if reply.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if (room as usize) < head + size as usize {
        return fail(outcome::BUFFER_TOO_SMALL);
    }
    if to.ip().is_unspecified() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let hops = unsafe { options.as_ref() }.map_or(HOPS, |options| options.hops);
    let mut message = [hops, 0, 0, 0].to_vec();
    if !data.is_null() {
        // SAFETY: same as above.
        message.extend(unsafe { slice::from_raw_parts(data, size as usize) });
    }
    let job = Job {
        socket,
        to,
        data: message,
        reply: reply as usize,
        room: room as usize,
        timeout,
    };
    if event == 0 && routine.is_none() {
        let result = job.run();
        set_error(result.err().unwrap_or(0));
        return result.unwrap_or(0);
    }
    // Notification is done with the event or, on the requesting thread, with its function.
    let mut thread = 0;
    if event == 0 {
        let me = CURRENT_PROCESS;
        // SAFETY: it duplicates the pseudo-handle of the thread.
        unsafe { DuplicateHandle(me, CURRENT_THREAD, me, &mut thread, 0, 0, SAME_ACCESS) };
    }
    let started = spawn(Box::new(move || {
        let (place, status) = (job.status_place(), &mut 0);
        if let Err(error) = job.run() {
            *status = error;
            // Whoever looks at the reply will see why there is none. SAFETY: at least one fits.
            unsafe { ptr::write_unaligned(place as *mut u32, error) };
        }
        // SAFETY: the event belongs to the program; the thread was duplicated before.
        unsafe {
            match routine {
                Some(routine) if event == 0 => {
                    let call = Box::new((routine, context));
                    QueueUserAPC(call_back, thread, Box::into_raw(call) as u64);
                    CloseHandle(thread);
                }
                _ => _ = SetEvent(event),
            }
        }
    }));
    fail(match started {
        true => error::IO_PENDING,
        false => error::NOT_ENOUGH_MEMORY,
    })
}

/// The function of the program wants three values: its own, an `IO_STATUS_BLOCK` and a zero.
unsafe extern "system" fn call_back(argument: u64) {
    // SAFETY: the thread that was waiting for the reply left it.
    unsafe {
        let (routine, context) = *Box::from_raw(argument as *mut (Routine, u64));
        let status = [0u64, size_of::<Reply>() as u64];
        routine(context, status.as_ptr() as u64, 0);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpSendEcho2(
    socket: u64,
    event: u64,
    routine: Option<Routine>,
    context: u64,
    to: u32,
    data: *const u8,
    size: u16,
    options: *const Options,
    reply: *mut u8,
    room: u32,
    timeout: u32,
) -> u32 {
    unsafe {
        IcmpSendEcho2Ex(
            socket, event, routine, context, 0, to, data, size, options, reply, room, timeout,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpSendEcho(
    socket: u64,
    to: u32,
    data: *const u8,
    size: u16,
    options: *const Options,
    reply: *mut u8,
    room: u32,
    timeout: u32,
) -> u32 {
    unsafe {
        IcmpSendEcho2(
            socket, 0, None, 0, to, data, size, options, reply, room, timeout,
        )
    }
}

/// After notifying: how many replies there are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpParseReplies(reply: *const Reply, size: u32) -> u32 {
    if reply.is_null() || (size as usize) < size_of::<Reply>() {
        set_error(error::INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let reply = unsafe { reply.read_unaligned() };
    // The ones that have really arrived are counted.
    if reply.reserved == 0 {
        set_error(reply.status);
    }
    reply.reserved as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Icmp6ParseReplies(reply: *const LongReply, size: u32) -> u32 {
    if reply.is_null() || (size as usize) < size_of::<LongReply>() {
        set_error(error::INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let reply = unsafe { reply.read_unaligned() };
    // They are not counted here: there has been one if it says whose it is.
    if reply.address == [0; 16] {
        set_error(reply.status);
        return 0;
    }
    1
}
