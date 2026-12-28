//! `TransmitFile` y `TransmitPackets`: enviar un archivo, o varios trozos, de una vez. Si la
//! operación puede quedar pendiente la hace un hilo aparte.

use crate::native::{self, CreateEventW, GetOverlappedResult};
use crate::overlapped::{Overlapped, SEND, announce, answer};
use crate::socket::{self, check_socket, renew, shutdown};
use crate::{Result, WSAGetLastError, check, error};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{IoStatus, Status};
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadFile(
        file: u64,
        target: *mut u8,
        size: u32,
        read: *mut u32,
        operation: *mut FileOperation,
    ) -> i32;
}

/// Lo que se lee de un archivo cada vez.
const CHUNK: usize = 64 * 1024;
/// Desde donde esté el archivo.
const HERE: u64 = u64::MAX;

/// Lo que se hace al acabar.
const DISCONNECT: u32 = 1;
const REUSE: u32 = 2;

/// `TRANSMIT_FILE_BUFFERS`.
#[repr(C)]
pub struct Around {
    head: *const u8,
    head_length: u32,
    tail: *const u8,
    tail_length: u32,
}

/// `TRANSMIT_PACKETS_ELEMENT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Element {
    flags: u32,
    length: u32,
    /// Los datos o, en un archivo, desde dónde.
    place: u64,
    file: u64,
}

const MEMORY: u32 = 1;
const FILE: u32 = 2;

#[repr(C)]
struct FileOperation {
    io: IoStatus,
    offset: u64,
    event: u64,
}

struct Job {
    socket: u64,
    elements: Vec<Element>,
    flags: u32,
    operation: *mut Overlapped,
}

/// Lee de un archivo desde un sitio. Da cero al final.
fn read(file: u64, event: u64, at: u64, target: &mut [u8]) -> Result<usize> {
    const END: i32 = 38;
    let mut operation = FileOperation {
        io: IoStatus::default(),
        offset: at,
        // Con el bit de abajo no se avisa en el puerto que tenga el archivo.
        event: event | 1,
    };
    let (mut done, size) = (0, target.len() as u32);
    // SAFETY: los punteros duran hasta que acaba la lectura, que se espera aquí.
    unsafe {
        if at == HERE {
            return match ReadFile(file, target.as_mut_ptr(), size, &mut done, ptr::null_mut()) {
                0 => Err(WSAGetLastError()),
                _ => Ok(done as usize),
            };
        }
        if ReadFile(
            file,
            target.as_mut_ptr(),
            size,
            ptr::null_mut(),
            &mut operation,
        ) == 0
        {
            match WSAGetLastError() {
                error::PENDING => {}
                END => return Ok(0),
                error => return Err(error),
            }
        }
        match GetOverlappedResult(file, &operation.io, &mut done, 1) {
            0 if WSAGetLastError() == END => Ok(0),
            0 => Err(WSAGetLastError()),
            _ => Ok(done as usize),
        }
    }
}

impl Job {
    /// Envía unos datos enteros, aunque el socket sea de los que no esperan.
    fn send(&self, data: &[u8], total: &mut u32) -> Result {
        let mut rest = data;
        while !rest.is_empty() {
            let mut sent = 0;
            // SAFETY: los datos son válidos durante la llamada.
            check(unsafe {
                let (data, size) = (rest.as_ptr(), rest.len() as u32);
                native::NtSendSocket(self.socket, data, size, ptr::null(), &mut sent, ptr::null())
            })?;
            rest = &rest[sent as usize..];
            *total += sent;
        }
        Ok(())
    }

    fn send_file(&self, element: &Element, event: u64, total: &mut u32) -> Result {
        let mut buffer = alloc::vec![0; CHUNK];
        let mut left = match element.length {
            0 => u64::MAX,
            length => length as u64,
        };
        let mut at = element.place;
        while left > 0 {
            let most = left.min(CHUNK as u64) as usize;
            let count = read(element.file, event, at, &mut buffer[..most])?;
            if count == 0 {
                break;
            }
            self.send(&buffer[..count], total)?;
            left -= count as u64;
            if at != HERE {
                at += count as u64;
            }
        }
        Ok(())
    }

    fn run(&self, total: &mut u32) -> Result {
        // SAFETY: no lleva punteros.
        let event = unsafe { CreateEventW(0, 1, 0, 0) };
        let result = self.elements.iter().try_for_each(|element| {
            if element.flags & FILE != 0 {
                return self.send_file(element, event, total);
            }
            if element.flags & MEMORY == 0 || element.length == 0 {
                return Ok(());
            }
            let (data, size) = (element.place as *const u8, element.length as usize);
            // SAFETY: quien llama mantiene los datos hasta que acaba la operación.
            self.send(unsafe { core::slice::from_raw_parts(data, size) }, total)
        });
        // SAFETY: es de aquí.
        unsafe { native::CloseHandle(event) };
        result?;
        if self.flags & REUSE != 0 {
            return renew(self.socket);
        }
        if self.flags & DISCONNECT != 0 && shutdown(self.socket, SEND) != 0 {
            return Err(WSAGetLastError());
        }
        Ok(())
    }
}

/// El hilo que hace una que ha quedado pendiente.
unsafe extern "system" fn work(job: u64) -> u32 {
    // SAFETY: lo ha dejado `begin` para este hilo.
    let job = unsafe { Box::from_raw(job as *mut Job) };
    let mut total = 0;
    let status = match job.run(&mut total) {
        Ok(()) => Status::SUCCESS,
        Err(error::RESET) => Status::CONNECTION_RESET,
        Err(error::ABORTED) => Status::CONNECTION_ABORTED,
        Err(error::NOT_CONNECTED | error::NOT_SOCKET) => Status::CONNECTION_INVALID,
        Err(_) => Status::IO_DEVICE_ERROR,
    };
    // SAFETY: el programa mantiene la operación hasta que se le dice que ha acabado.
    unsafe { announce(job.socket, job.operation, total, status) };
    0
}

fn begin(job: Job) -> Result {
    let information = socket::query(job.socket)?;
    if information.peer.port == 0 || information.error != 0 {
        return Err(error::NOT_CONNECTED);
    }
    if job.operation.is_null() {
        return job.run(&mut 0);
    }
    // SAFETY: lo garantiza quien llama. El trabajo pasa a ser del hilo.
    unsafe {
        (*job.operation).begin();
        let job = Box::into_raw(Box::new(job));
        let thread = native::CreateThread(0, 0, work, job as u64, 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(job));
            return Err(error::NO_BUFFERS);
        }
        native::CloseHandle(thread);
    }
    Err(error::PENDING)
}

/// Un archivo, con unos datos delante y otros detrás. Sin archivo, solo los datos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TransmitFile(
    socket: u64,
    file: u64,
    size: u32,
    _each: u32,
    operation: *mut Overlapped,
    around: *const Around,
    flags: u32,
) -> i32 {
    answer(check_socket(socket).and_then(|()| {
        let memory = |data: *const u8, length| Element {
            flags: MEMORY,
            length,
            place: data as u64,
            file: 0,
        };
        // SAFETY: lo garantiza quien llama.
        let (around, operation_at) = unsafe { (around.as_ref(), operation.as_ref()) };
        let mut elements = Vec::new();
        elements.extend(around.map(|around| memory(around.head, around.head_length)));
        if file != 0 {
            elements.push(Element {
                flags: FILE,
                length: size,
                place: operation_at.map_or(HERE, Overlapped::offset),
                file,
            });
        }
        elements.extend(around.map(|around| memory(around.tail, around.tail_length)));
        begin(Job {
            socket,
            elements,
            flags,
            operation,
        })
    }))
}

pub unsafe extern "system" fn TransmitPackets(
    socket: u64,
    elements: *const Element,
    count: u32,
    _each: u32,
    operation: *mut Overlapped,
    flags: u32,
) -> i32 {
    answer(check_socket(socket).and_then(|()| {
        // SAFETY: lo garantiza quien llama.
        let elements = match count {
            0 => Vec::new(),
            _ if elements.is_null() => return Err(error::FAULT),
            count => unsafe { core::slice::from_raw_parts(elements, count as usize) }.to_vec(),
        };
        begin(Job {
            socket,
            elements,
            flags,
            operation,
        })
    }))
}

/// `recv`, que dice en las opciones si un mensaje no ha cabido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecvEx(
    socket: u64,
    data: *mut u8,
    size: i32,
    flags: *mut i32,
) -> i32 {
    const PARTIAL: i32 = 0x8000;
    if flags.is_null() {
        return crate::finish(Err(error::FAULT));
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let count = socket::recv(socket, data, size, *flags);
        let is_cut = count < 0 && WSAGetLastError() == error::MESSAGE_SIZE;
        *flags = if is_cut { PARTIAL } else { 0 };
        if is_cut { size } else { count }
    }
}
