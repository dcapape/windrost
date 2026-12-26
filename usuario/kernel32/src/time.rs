use crate::native::*;
use crate::processes::ask_system;
use crate::{Bool, TRUE, check, error, fail, finish};
use comun::date::{Date, UNITS_PER_DAY, UNITS_PER_SECOND};
use comun::nt::{ProcessorPerformanceInformation, system};

const UNITS_PER_MS: i64 = 10_000;

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    milliseconds: u16,
}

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
pub unsafe extern "system" fn FileTimeToLocalFileTime(
    source: *const i64,
    target: *mut i64,
) -> Bool {
    unsafe { target.write_unaligned(source.read_unaligned()) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LocalFileTimeToFileTime(
    source: *const i64,
    target: *mut i64,
) -> Bool {
    unsafe { target.write_unaligned(source.read_unaligned()) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToTzSpecificLocalTime(
    _zone: u64,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { *target = *source };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareFileTime(a: *const i64, b: *const i64) -> i32 {
    unsafe { a.read_unaligned().cmp(&b.read_unaligned()) as i32 }
}

/// `DYNAMIC_TIME_ZONE_INFORMATION`: sin diferencia con la hora universal. Empieza
/// igual que `TIME_ZONE_INFORMATION`, que solo llega hasta `ZONE`.
unsafe fn describe_zone(zone: *mut u8, size: usize) {
    const NAMES: [(usize, &str); 3] = [
        (4, "Coordinated Universal Time"),
        (88, "Coordinated Universal Time"),
        (ZONE, "UTC"),
    ];
    unsafe {
        zone.write_bytes(0, size);
        for (at, name) in NAMES.iter().filter(|(at, _)| *at < size) {
            for (index, unit) in name.encode_utf16().enumerate() {
                zone.add(at + index * 2).cast::<u16>().write_unaligned(unit);
            }
        }
    }
}

const ZONE: usize = 172;
const DYNAMIC_ZONE: usize = 432;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformation(zone: *mut u8) -> u32 {
    unsafe { describe_zone(zone, ZONE) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDynamicTimeZoneInformation(zone: *mut u8) -> u32 {
    unsafe { describe_zone(zone, DYNAMIC_ZONE) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTimeZoneInformationForYear(
    _year: u16,
    _dynamic: *const u8,
    zone: *mut u8,
) -> Bool {
    unsafe { describe_zone(zone, ZONE) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TzSpecificLocalTimeToSystemTime(
    _zone: *const u8,
    source: *const SystemTime,
    target: *mut SystemTime,
) -> Bool {
    unsafe { *target = *source };
    TRUE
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

/// El 1 de enero de 1601 fue lunes; el domingo es el cero.
fn week_day(units: i64) -> u16 {
    ((units / UNITS_PER_DAY + 1) % 7) as u16
}

/// Día de la semana de una fecha válida.
pub fn day_of_week(time: &SystemTime) -> u16 {
    let mut units = 0;
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { SystemTimeToFileTime(time, &mut units) };
    week_day(units)
}

fn to_system(units: i64) -> SystemTime {
    let date = Date::from_units(units);
    SystemTime {
        year: date.year as u16,
        month: date.month as u16,
        day_of_week: week_day(units),
        day: date.day as u16,
        hour: date.hour as u16,
        minute: date.minute as u16,
        second: date.second as u16,
        milliseconds: (units % UNITS_PER_SECOND / UNITS_PER_MS) as u16,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTime(time: *mut SystemTime) {
    unsafe { *time = to_system(now()) };
}

/// Todavía no hay zonas horarias: la hora local es la del reloj de la máquina.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocalTime(time: *mut SystemTime) {
    unsafe { GetSystemTime(time) };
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
    unsafe { *target = to_system(units) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToFileTime(
    source: *const SystemTime,
    target: *mut i64,
) -> Bool {
    let time = unsafe { *source };
    let date = Date {
        year: time.year as i64,
        month: time.month as i64,
        day: time.day as i64,
        hour: time.hour as i64,
        minute: time.minute as i64,
        second: time.second as i64,
    };
    let units = date.to_units();
    // Una fecha que no existe, como el 30 de febrero, sale convertida en otra.
    let valid = date.year >= 1601
        && (1..=12).contains(&date.month)
        && time.milliseconds < 1000
        && Date::from_units(units) == date;
    if !valid {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { target.write_unaligned(units + time.milliseconds as i64 * UNITS_PER_MS) };
    TRUE
}
