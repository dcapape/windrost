//! Lectura y escritura, también las que quedan pendientes (`OVERLAPPED`).

use crate::native::*;
use crate::sync::WaitForSingleObject;
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use comun::nt::{IoStatus, Status};
use core::ptr;

const INFINITE: u32 = u32::MAX;

/// Los dos primeros campos son el `IO_STATUS_BLOCK` de la operación.
#[repr(C)]
pub struct Overlapped {
    internal: u64,
    transferred: u64,
    offset: i64,
    event: u64,
}

impl Overlapped {
    pub fn at(offset: i64) -> Self {
        Self {
            internal: 0,
            transferred: 0,
            offset,
            event: 0,
        }
    }
}

/// Cómo se pide una operación al núcleo.
pub struct Request {
    pub io: *mut IoStatus,
    pub event: u64,
    pub routine: u64,
    pub context: u64,
    offset: *const i64,
}

/// Hace una operación con los argumentos de `ReadFile` y `WriteFile`. Sin `OVERLAPPED`
/// espera a que acabe, y `handle` es por lo que se espera.
pub unsafe fn transfer(
    handle: u64,
    count: *mut u32,
    overlapped: *mut Overlapped,
    operation: impl FnOnce(&Request) -> Status,
) -> Status {
    let mut own = IoStatus::default();
    let mut request = Request {
        io: &mut own,
        event: 0,
        routine: 0,
        context: 0,
        offset: ptr::null(),
    };
    if !overlapped.is_null() {
        request.io = overlapped.cast();
        let event = unsafe { (*overlapped).event };
        // Si no hay nada más que ese bit, el núcleo dirá que no vale.
        request.event = if event == 1 { event } else { event & !1 };
        // Con ese bit no se quiere aviso en el puerto del archivo.
        if event & 1 == 0 {
            request.context = overlapped as u64;
        }
        request.offset = unsafe { &raw const (*overlapped).offset };
    }
    unsafe {
        if !count.is_null() {
            *count = 0;
        }
        let io = request.io;
        let mut status = operation(&request);
        if status == Status::PENDING && overlapped.is_null() {
            status = wait_for(handle, io, INFINITE, FALSE);
        }
        if status != Status::PENDING && !status.is_failure() && !count.is_null() {
            *count = (*io).information as u32;
        }
        status
    }
}

/// Espera por el propio archivo a que acabe una operación, y dice cómo ha acabado. Si la
/// espera termina por otra cosa, devuelve por cuál.
unsafe fn wait_for(handle: u64, io: *const IoStatus, ms: u32, alertable: Bool) -> Status {
    // El núcleo lo cambia desde fuera de este hilo.
    let status = || Status(unsafe { (&raw const (*io).status).read_volatile() } as u32);
    let start = crate::time::GetTickCount64();
    while status() == Status::PENDING {
        let waited = crate::time::GetTickCount64() - start;
        let left = match ms {
            INFINITE => INFINITE,
            _ if waited >= ms as u64 => return Status::TIMEOUT,
            _ => ms - waited as u32,
        };
        let result = crate::sync::WaitForSingleObjectEx(handle, left, alertable);
        if result == Status::USER_APC.0 {
            return Status::USER_APC;
        }
        // Lo que ha acabado puede ser otra operación, o quizá por esto no se pueda
        // esperar: entonces se mira de vez en cuando.
        if status() == Status::PENDING && result != Status::TIMEOUT.0 {
            crate::thread::SleepEx(1, FALSE);
        }
    }
    status()
}

/// Una operación pendiente no ha fallado, pero se anuncia como un error.
pub fn finish(status: Status) -> Bool {
    match status {
        Status::PENDING => fail(error::IO_PENDING),
        _ => check(status),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFile(
    handle: u64,
    buffer: *const u8,
    length: u32,
    written: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let status = unsafe {
        transfer(handle, written, overlapped, |r| {
            let key = ptr::null();
            NtWriteFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    };
    finish(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFile(
    handle: u64,
    buffer: *mut u8,
    length: u32,
    read: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let status = unsafe {
        transfer(handle, read, overlapped, |r| {
            let key = ptr::null();
            NtReadFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    };
    // El final del archivo no es un error: se leen cero bytes.
    if status == Status::END_OF_FILE && overlapped.is_null() {
        return TRUE;
    }
    // Un Ctrl+C mientras se lee del teclado tampoco.
    if status == Status::CANCELLED {
        check(status);
        return TRUE;
    }
    finish(status)
}

type Completed = extern "system" fn(u32, u32, *mut Overlapped);

/// Lo que llama `ntdll` al terminar una operación de `ReadFileEx`.
extern "system" fn completed(routine: Completed, overlapped: *mut Overlapped, _: u64) {
    // SAFETY: el programa la mantiene hasta que se llama a su función.
    let (status, count) = unsafe { ((*overlapped).internal, (*overlapped).transferred) };
    // SAFETY: no tiene requisitos.
    let error = unsafe { RtlNtStatusToDosError(Status(status as u32)) };
    routine(error, count as u32, overlapped);
}

pub unsafe fn with_routine(
    overlapped: *mut Overlapped,
    routine: u64,
    operation: impl FnOnce(&Request) -> Status,
) -> Bool {
    let status = operation(&Request {
        io: overlapped.cast(),
        event: 0,
        routine: completed as *const () as u64,
        context: routine,
        offset: unsafe { &raw const (*overlapped).offset },
    });
    if status.is_success() {
        SetLastError(0);
    }
    check(status)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFileEx(
    handle: u64,
    buffer: *mut u8,
    length: u32,
    overlapped: *mut Overlapped,
    routine: u64,
) -> Bool {
    unsafe {
        with_routine(overlapped, routine, |r| {
            let key = ptr::null();
            NtReadFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFileEx(
    handle: u64,
    buffer: *const u8,
    length: u32,
    overlapped: *mut Overlapped,
    routine: u64,
) -> Bool {
    unsafe {
        with_routine(overlapped, routine, |r| {
            let key = ptr::null();
            NtWriteFile(
                handle, r.event, r.routine, r.context, r.io, buffer, length, r.offset, key,
            )
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResultEx(
    handle: u64,
    overlapped: *const Overlapped,
    transferred: *mut u32,
    ms: u32,
    alertable: Bool,
) -> Bool {
    const WAIT_FAILED: u32 = u32::MAX;
    // El núcleo lo cambia desde fuera de este hilo.
    let status = || Status(unsafe { (&raw const (*overlapped).internal).read_volatile() } as u32);
    let event = unsafe { (*overlapped).event } & !1;
    let start = crate::time::GetTickCount64();
    while status() == Status::PENDING {
        if ms == 0 {
            return fail(error::IO_INCOMPLETE);
        }
        let result = match event {
            0 => match unsafe { wait_for(handle, overlapped.cast(), ms, alertable) } {
                stopped @ (Status::USER_APC | Status::TIMEOUT) => stopped.0,
                _ => 0,
            },
            _ => crate::sync::WaitForSingleObjectEx(event, ms, alertable),
        };
        match result {
            WAIT_FAILED => return FALSE,
            result if result == Status::USER_APC.0 => return fail(result),
            _ => {}
        }
        let waited = crate::time::GetTickCount64() - start;
        if ms != INFINITE && waited >= ms as u64 && status() == Status::PENDING {
            return fail(Status::TIMEOUT.0);
        }
    }
    unsafe { *transferred = (*overlapped).transferred as u32 };
    check(status())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResult(
    handle: u64,
    overlapped: *const Overlapped,
    transferred: *mut u32,
    wait: Bool,
) -> Bool {
    let ms = if wait == FALSE { 0 } else { INFINITE };
    unsafe { GetOverlappedResultEx(handle, overlapped, transferred, ms, FALSE) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIoEx(handle: u64, overlapped: *const Overlapped) -> Bool {
    let mut io = IoStatus::default();
    // SAFETY: el núcleo solo compara la dirección de la operación.
    check(unsafe { NtCancelIoFileEx(handle, overlapped.cast(), &mut io) })
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIo(handle: u64) -> Bool {
    let mut io = IoStatus::default();
    // SAFETY: los punteros son válidos durante la llamada.
    match unsafe { NtCancelIoFileEx(handle, ptr::null(), &mut io) } {
        // No tener nada que anular no es un error.
        Status::NOT_FOUND => TRUE,
        status => check(status),
    }
}

/// Lo que llama `ntdll` para las de `QueueUserAPC`, que solo reciben un dato.
extern "system" fn call(routine: extern "system" fn(u64), data: u64, _: u64) {
    routine(data);
}

#[unsafe(no_mangle)]
pub extern "system" fn QueueUserAPC(routine: u64, thread: u64, data: u64) -> u32 {
    let start = call as *const () as u64;
    // SAFETY: la función la elige el programa.
    check(unsafe { NtQueueApcThread(thread, start, routine, data, 0) }) as u32
}

/// Espera a que se active un suceso después de activar otro objeto.
#[unsafe(no_mangle)]
pub extern "system" fn SignalObjectAndWait(signal: u64, wait: u64, ms: u32, _: Bool) -> u32 {
    if crate::sync::SetEvent(signal) == FALSE {
        return u32::MAX;
    }
    WaitForSingleObject(wait, ms)
}
