use crate::native::*;
use crate::processes::ask_system;
use crate::{Bool, TRUE, check, error, fail, finish};
use comun::date::UNITS_PER_SECOND;
use comun::nt::{ProcessorPerformanceInformation, system};
pub use comun::zone::SystemTime;
use comun::zone::{UNITS_PER_MS, week_day};

/// Unidades de 100 ns desde el arranque.
pub fn uptime() -> i64 {
    let (mut counter, mut frequency) = (0, 1);
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { NtQueryPerformanceCounter(&mut counter, &mut frequency) };
    (counter as i128 * UNITS_PER_SECOND as i128 / frequency as i128) as i64
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTickCount64() -> u64 {
    (uptime() / UNITS_PER_MS) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTickCount() -> u32 {
    GetTickCount64() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryPerformanceCounter(counter: *mut i64) -> Bool {
    check(unsafe { NtQueryPerformanceCounter(counter, core::ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryPerformanceFrequency(frequency: *mut i64) -> Bool {
    let mut counter = 0;
    check(unsafe { NtQueryPerformanceCounter(&mut counter, frequency) })
}

pub fn now() -> i64 {
    let mut time = 0;
    // SAFETY: el puntero es válido durante la llamada.
    unsafe { NtQuerySystemTime(&mut time) };
    time
}

/// `FILETIME` solo está alineado a cuatro bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimeAsFileTime(time: *mut i64) {
    unsafe { time.write_unaligned(now()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimePreciseAsFileTime(time: *mut i64) {
    unsafe { time.write_unaligned(now()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareFileTime(a: *const i64, b: *const i64) -> i32 {
    unsafe { a.read_unaligned().cmp(&b.read_unaligned()) as i32 }
}

/// El tiempo del núcleo incluye el de descanso.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimes(
    idle: *mut i64,
    kernel: *mut i64,
    user: *mut i64,
) -> Bool {
    let times: ProcessorPerformanceInformation = match ask_system(system::PROCESSOR_PERFORMANCE) {
        Ok(times) => times,
        Err(error) => return finish(Err(error)),
    };
    for (target, value) in [
        (idle, times.idle_time),
        (kernel, times.kernel_time),
        (user, times.user_time),
    ] {
        if !target.is_null() {
            unsafe { target.write_unaligned(value) };
        }
    }
    TRUE
}

/// Día de la semana de una fecha válida.
pub fn day_of_week(time: &SystemTime) -> u16 {
    time.to_units().map_or(0, week_day)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTime(time: *mut SystemTime) {
    unsafe { *time = SystemTime::from_units(now()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocalTime(time: *mut SystemTime) {
    unsafe { *time = SystemTime::from_units(crate::zone::local_now()) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToSystemTime(
    source: *const i64,
    target: *mut SystemTime,
) -> Bool {
    let units = unsafe { source.read_unaligned() };
    if units < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { *target = SystemTime::from_units(units) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToFileTime(
    source: *const SystemTime,
    target: *mut i64,
) -> Bool {
    let Some(units) = (unsafe { *source }).to_units() else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { target.write_unaligned(units) };
    TRUE
}
