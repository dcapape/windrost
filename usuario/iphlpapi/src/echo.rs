//! Mandar ecos (ICMP) y esperar la respuesta: lo que hace `ping`.

use crate::changes::spawn;
use crate::{error, set_error};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{Endpoint, Status, network};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::{ptr, slice};

/// Cómo ha ido (`IP_STATUS`).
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
    // SAFETY: escribe el identificador.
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

/// No hay versión 6.
#[unsafe(no_mangle)]
pub extern "system" fn Icmp6CreateFile() -> u64 {
    set_error(error::NOT_SUPPORTED);
    INVALID
}

#[unsafe(no_mangle)]
pub extern "system" fn IcmpCloseHandle(socket: u64) -> i32 {
    // SAFETY: solo cierra un identificador.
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

/// Lo que se pide, con las direcciones del programa: tienen que durar hasta la respuesta.
struct Job {
    socket: u64,
    to: [u8; 4],
    /// Con su cabecera delante.
    data: Vec<u8>,
    reply: usize,
    room: usize,
    timeout: u32,
}

impl Job {
    /// Cuántas respuestas ha habido, que puede ser que no se llegue.
    fn run(self) -> Result<u32, u32> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        const UNIT: i64 = 10_000;
        let head = network::ECHO_HEADER;
        let size = self.data.len() - head;
        let number = NEXT.fetch_add(1, Relaxed) as u16;
        let to = Endpoint {
            address: self.to,
            port: number,
            reserved: 0,
        };
        // SAFETY: no tiene requisitos.
        let start = unsafe { GetTickCount64() };
        let left = || {
            // SAFETY: igual que arriba.
            let passed = unsafe { GetTickCount64() } - start;
            -((self.timeout as i64 - passed as i64).max(0) * UNIT)
        };
        let mut answer = alloc::vec![0u8; self.data.len().max(head + 1500)];
        // SAFETY: los tamaños son los de cada bloque.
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
                    Status::SUCCESS if from.port == number && count as usize >= head => {
                        let time = (GetTickCount64() - start) as u32;
                        let answer = &answer[..count as usize];
                        self.write(from.address, time, answer, size);
                        return Ok(1);
                    }
                    // La de otro que ya no se esperaba.
                    Status::SUCCESS => {}
                    Status::TIMEOUT => return Err(outcome::TIMED_OUT),
                    _ => return Err(outcome::GENERAL_FAILURE),
                }
            }
        }
    }

    unsafe fn write(&self, address: [u8; 4], time: u32, answer: &[u8], size: usize) {
        let (head, data) = answer.split_at(network::ECHO_HEADER);
        let status = match (head[0], head[1]) {
            (0, _) => 0,
            (3, 0) => outcome::NETWORK_UNREACHABLE,
            (3, 2) => outcome::PROTOCOL_UNREACHABLE,
            (3, 3) => outcome::PORT_UNREACHABLE,
            (3, 4) => outcome::PACKET_TOO_BIG,
            (3, _) => outcome::HOST_UNREACHABLE,
            (11, 1) => outcome::REASSEMBLY,
            _ => outcome::TOO_FAR,
        };
        let data = &data[..data.len().min(size)];
        let place = self.reply + size_of::<Reply>();
        let reply = Reply {
            address,
            status,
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
        // SAFETY: se comprobó que cabían la respuesta y tantos datos como se mandan.
        unsafe {
            (self.reply as *mut u8).write_bytes(0, self.room);
            (self.reply as *mut Reply).write_unaligned(reply);
            (place as *mut u8).copy_from(data.as_ptr(), data.len());
        }
    }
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
    if (room as usize) < size_of::<Reply>() + size as usize {
        return fail(outcome::BUFFER_TOO_SMALL);
    }
    if to == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    let hops = unsafe { options.as_ref() }.map_or(HOPS, |options| options.hops);
    let mut message = [hops, 0, 0, 0].to_vec();
    if !data.is_null() {
        // SAFETY: igual que arriba.
        message.extend(unsafe { slice::from_raw_parts(data, size as usize) });
    }
    let job = Job {
        socket,
        // Va en el orden de la red.
        to: to.to_ne_bytes(),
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
    // Se avisa con el suceso o, en el hilo que lo pide, con su función.
    let mut thread = 0;
    if event == 0 {
        let me = CURRENT_PROCESS;
        // SAFETY: duplica el seudoidentificador del hilo.
        unsafe { DuplicateHandle(me, CURRENT_THREAD, me, &mut thread, 0, 0, SAME_ACCESS) };
    }
    let started = spawn(Box::new(move || {
        let (address, status) = (job.reply, &mut 0);
        if let Err(error) = job.run() {
            *status = error;
            // Quien mire la respuesta verá por qué no la hay.
            // SAFETY: cabe al menos una.
            unsafe { ptr::write_unaligned((address + 4) as *mut u32, error) };
        }
        // SAFETY: el suceso es del programa; el hilo se duplicó antes.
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

/// La función del programa quiere tres datos: el suyo, un `IO_STATUS_BLOCK` y un cero.
unsafe extern "system" fn call_back(argument: u64) {
    // SAFETY: lo ha dejado el hilo que esperaba la respuesta.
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

/// Después de avisar: cuántas respuestas hay.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpParseReplies(reply: *const Reply, size: u32) -> u32 {
    if reply.is_null() || (size as usize) < size_of::<Reply>() {
        set_error(error::INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: lo garantiza quien llama.
    let reply = unsafe { reply.read_unaligned() };
    // Las que ha habido de verdad van contadas.
    if reply.reserved == 0 {
        set_error(reply.status);
    }
    reply.reserved as u32
}

macro_rules! no_version_6 {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            set_error(error::NOT_SUPPORTED);
            0
        }
    )* };
}

no_version_6! { Icmp6ParseReplies Icmp6SendEcho2 }
