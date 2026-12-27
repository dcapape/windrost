use crate::native::*;
use crate::sync::{Security, inherits, timeout, timeout_pointer};
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use comun::nt::{
    self, CURRENT_PROCESS, CURRENT_THREAD, Context, ObjectAttributes, Status, Teb,
    ThreadBasicInformation, object,
};
use core::arch::asm;
use core::ptr;

pub fn teb() -> *mut Teb {
    let teb;
    // SAFETY: GS apunta siempre al bloque de entorno, que empieza con su dirección.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly)) };
    teb
}

const CREATE_SUSPENDED: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateThread(
    security: *const Security,
    stack_size: usize,
    start: u64,
    argument: u64,
    flags: u32,
    id: *mut u32,
) -> u64 {
    let process = CURRENT_PROCESS;
    unsafe { CreateRemoteThreadEx(process, security, stack_size, start, argument, flags, 0, id) }
}

/// El núcleo solo admite el proceso actual. Los atributos adicionales no se usan.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRemoteThreadEx(
    process: u64,
    security: *const Security,
    stack_size: usize,
    start: u64,
    argument: u64,
    flags: u32,
    _attributes: u64,
    id: *mut u32,
) -> u64 {
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: ptr::null(),
        attributes: if unsafe { inherits(security) } {
            object::INHERIT
        } else {
            0
        },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    // Siempre se crea parado, para saber su número antes de que pueda terminar.
    let (mut thread, stack) = (0, stack_size as u64);
    let status = unsafe {
        NtCreateThreadEx(
            &mut thread,
            0,
            &attributes,
            process,
            start,
            argument,
            1,
            0,
            stack,
            stack,
            0,
        )
    };
    if check(status) == FALSE {
        return 0;
    }
    if !id.is_null() {
        unsafe { *id = GetThreadId(thread) };
    }
    if flags & CREATE_SUSPENDED == 0 {
        unsafe { NtResumeThread(thread, ptr::null_mut()) };
    }
    thread
}

/// Sin atributos adicionales es la misma.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRemoteThread(
    process: u64,
    security: *const Security,
    stack_size: usize,
    start: u64,
    argument: u64,
    flags: u32,
    id: *mut u32,
) -> u64 {
    unsafe { CreateRemoteThreadEx(process, security, stack_size, start, argument, flags, 0, id) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ExitThread(code: u32) -> ! {
    // SAFETY: no tiene requisitos.
    unsafe { RtlExitUserThread(code) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeLibraryAndExitThread(_module: u64, code: u32) -> ! {
    ExitThread(code)
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateThread(thread: u64, code: u32) -> Bool {
    // SAFETY: si el identificador no es válido, el núcleo lo rechaza.
    check(unsafe { NtTerminateThread(thread, code) })
}

/// Devuelve cuántas veces estaba parado, o `u32::MAX` si falla.
#[unsafe(no_mangle)]
pub extern "system" fn ResumeThread(thread: u64) -> u32 {
    let mut before = 0;
    // SAFETY: el puntero es válido durante la llamada.
    if check(unsafe { NtResumeThread(thread, &mut before) }) == FALSE {
        return u32::MAX;
    }
    before
}

/// Como `ResumeThread`, al revés.
#[unsafe(no_mangle)]
pub extern "system" fn SuspendThread(thread: u64) -> u32 {
    let mut before = 0;
    // SAFETY: el puntero es válido durante la llamada.
    if check(unsafe { NtSuspendThread(thread, &mut before) }) == FALSE {
        return u32::MAX;
    }
    before
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenThread(access: u32, inherit: Bool, id: u32) -> u64 {
    crate::processes::open_thread(access, inherit, id).unwrap_or_else(|error| check(error) as u64)
}

/// Da siempre todos los registros, aunque se pidan menos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadContext(thread: u64, context: *mut Context) -> Bool {
    check(unsafe { NtGetContextThread(thread, context) })
}

/// Cambiar los registros de otro hilo no se puede.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadContext(_thread: u64, _context: *const Context) -> Bool {
    check(Status::NOT_SUPPORTED)
}

pub fn information(thread: u64) -> Result<ThreadBasicInformation, Status> {
    let mut information = ThreadBasicInformation::default();
    let size = size_of::<ThreadBasicInformation>() as u32;
    let buffer = (&raw mut information).cast();
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { NtQueryInformationThread(thread, 0, buffer, size, ptr::null_mut()) }.ok()?;
    Ok(information)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExitCodeThread(thread: u64, code: *mut u32) -> Bool {
    let information = information(thread);
    crate::finish(information.map(|found| unsafe { *code = found.exit_status as u32 }))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadId(thread: u64) -> u32 {
    match information(thread) {
        Ok(found) => found.thread_id as u32,
        Err(status) => check(status) as u32,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessIdOfThread(thread: u64) -> u32 {
    match information(thread) {
        Ok(found) => found.process_id as u32,
        Err(status) => check(status) as u32,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThread() -> u64 {
    CURRENT_THREAD
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThreadId() -> u32 {
    // SAFETY: el bloque de entorno siempre es válido.
    unsafe { (*teb()).thread_id as u32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SwitchToThread() -> Bool {
    // SAFETY: no tiene requisitos.
    unsafe { NtYieldExecution() };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SleepEx(ms: u32, alertable: Bool) -> u32 {
    let timeout = timeout(ms);
    let forever = [i64::MIN];
    let interval = timeout_pointer(&timeout);
    let interval = if interval.is_null() {
        forever.as_ptr()
    } else {
        interval
    };
    loop {
        // SAFETY: el puntero es válido durante la llamada.
        if unsafe { NtDelayExecution(alertable as u8, interval) } == Status::USER_APC {
            return Status::USER_APC.0;
        }
        if timeout.is_some() {
            return 0;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Sleep(ms: u32) {
    SleepEx(ms, FALSE);
}

/// `THREAD_PRIORITY_TIME_CRITICAL` y `THREAD_PRIORITY_IDLE`, que el núcleo cuenta de otra
/// manera.
const EXTREMES: [(i32, i32); 2] = [
    (15, nt::thread::HIGHEST_PRIORITY),
    (-15, nt::thread::LOWEST_PRIORITY),
];

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadPriority(thread: u64, priority: i32) -> Bool {
    /// `THREAD_MODE_BACKGROUND_BEGIN` y `END`: cambian también el orden en el disco, que
    /// aquí es el de llegada.
    const BACKGROUND: [i32; 2] = [0x1_0000, 0x2_0000];
    const SIZE: u32 = size_of::<i32>() as u32;
    if BACKGROUND.contains(&priority) {
        return TRUE;
    }
    let extreme = EXTREMES.iter().find(|(own, _)| *own == priority);
    let asked = extreme.map_or(priority, |&(_, native)| native);
    if extreme.is_none() && !(-2..=2).contains(&priority) {
        return fail(error::INVALID_PARAMETER);
    }
    let class = nt::thread::BASE_PRIORITY;
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { NtSetInformationThread(thread, class, (&raw const asked).cast(), SIZE) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadPriority(thread: u64) -> i32 {
    const ERROR: i32 = i32::MAX;
    match information(thread) {
        Ok(found) => {
            let native = found.base_priority;
            let extreme = EXTREMES.iter().find(|(_, other)| *other == native);
            extreme.map_or(native, |&(own, _)| own)
        }
        Err(status) => {
            check(status);
            ERROR
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadPriorityBoost(_thread: u64, _disable: Bool) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadInformation(_thread: u64, _: u32, _: u64, _size: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDescription(_thread: u64, _name: *const u16) -> u32 {
    0
}

/// Devuelve los que tenía antes, o cero si falla.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadAffinityMask(thread: u64, mask: u64) -> u64 {
    const SIZE: u32 = size_of::<u64>() as u32;
    let before = information(thread).map(|found| found.affinity);
    let result = before.and_then(|before| {
        let class = comun::nt::thread::AFFINITY;
        // SAFETY: el puntero es válido durante la llamada.
        unsafe { NtSetInformationThread(thread, class, (&raw const mask).cast(), SIZE) }.ok()?;
        Ok(before)
    });
    match result {
        Ok(before) => before,
        Err(status) => check(status) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadStackGuarantee(size: *mut u32) -> Bool {
    // El núcleo siempre aparta 28 KiB para atender un desbordamiento.
    unsafe { *size = 0 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentThreadStackLimits(low: *mut u64, high: *mut u64) {
    unsafe { (*low, *high) = ((*teb()).stack_limit, (*teb()).stack_base) };
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsAlloc() -> u32 {
    // SAFETY: no tiene requisitos.
    let index = unsafe { RtlTlsAlloc() };
    if index == u32::MAX {
        fail(error::NOT_ENOUGH_MEMORY);
    }
    index
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsFree(index: u32) -> Bool {
    // SAFETY: no tiene requisitos.
    match unsafe { RtlTlsFree(index) } {
        0 => fail(error::INVALID_PARAMETER),
        _ => TRUE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn TlsSetValue(index: u32, value: u64) -> Bool {
    // SAFETY: no tiene requisitos.
    match unsafe { RtlTlsSetValue(index, value) } {
        0 => fail(error::INVALID_PARAMETER),
        _ => TRUE,
    }
}

/// Un éxito borra el error anterior, para distinguirlo de un valor nulo.
#[unsafe(no_mangle)]
pub extern "system" fn TlsGetValue(index: u32) -> u64 {
    let mut value = 0;
    // SAFETY: el puntero es válido durante la llamada.
    let found = unsafe { RtlTlsGetValue(index, &mut value) } != 0;
    SetLastError(if found { 0 } else { error::INVALID_PARAMETER });
    value
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsAlloc(callback: u64) -> u32 {
    let mut index = u32::MAX;
    // SAFETY: el puntero es válido durante la llamada.
    check(unsafe { RtlFlsAlloc(callback, &mut index) });
    index
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsFree(index: u32) -> Bool {
    // SAFETY: no tiene requisitos.
    check(unsafe { RtlFlsFree(index) })
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsSetValue(index: u32, value: u64) -> Bool {
    // SAFETY: no tiene requisitos.
    check(unsafe { RtlFlsSetValue(index, value) })
}

#[unsafe(no_mangle)]
pub extern "system" fn FlsGetValue(index: u32) -> u64 {
    let mut value = 0;
    // SAFETY: el puntero es válido durante la llamada.
    let status = unsafe { RtlFlsGetValue(index, &mut value) };
    if status.is_success() {
        SetLastError(0);
    } else {
        check(status);
    }
    value
}

/// `GROUP_AFFINITY`.
#[repr(C)]
pub struct GroupAffinity {
    mask: u64,
    group: u16,
    reserved: [u16; 3],
}

/// Todos los procesadores son del mismo grupo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadGroupAffinity(
    thread: u64,
    found: *mut GroupAffinity,
) -> Bool {
    if found.is_null() {
        return crate::fail(crate::error::INVALID_PARAMETER);
    }
    match information(thread) {
        Ok(information) => {
            let affinity = GroupAffinity {
                mask: information.affinity,
                group: 0,
                reserved: [0; 3],
            };
            // SAFETY: lo garantiza quien llama.
            unsafe { found.write(affinity) };
            TRUE
        }
        Err(status) => check(status),
    }
}
