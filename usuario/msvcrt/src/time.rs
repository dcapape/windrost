//! Fechas y horas. La hora local es la universal: mi-os no tiene husos horarios.

use crate::Global;
use crate::errno::{self, EINVAL, ERANGE, thread_data};
use crate::strings::{Unit, slice};
use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;
use comun::date::{self, UNITS_PER_SECOND};
use core::fmt::Write;
use core::ptr;

/// `struct tm`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Date {
    second: i32,
    minute: i32,
    hour: i32,
    day: i32,
    /// Desde cero.
    month: i32,
    /// Desde 1900.
    year: i32,
    week_day: i32,
    year_day: i32,
    daylight: i32,
}

/// Segundos entre 1601 y 1970.
const EPOCH: i64 = 11_644_473_600;
/// Final del año 3000, lo máximo que admite la biblioteca de Windows.
const LATEST: i64 = 32_535_291_599;
/// Antes de 1970 solo hay medio día de margen, por los husos horarios.
const EARLIEST: i64 = -43_200;

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// De la hora de Windows a segundos desde 1970.
pub fn from_windows(time: i64) -> i64 {
    time.div_euclid(UNITS_PER_SECOND) - EPOCH
}

fn to_windows(time: i64) -> i64 {
    (time + EPOCH) * UNITS_PER_SECOND
}

fn now() -> i64 {
    let mut time = 0;
    // SAFETY: el puntero es válido durante la llamada.
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    time
}

impl Date {
    fn new(time: i64) -> Self {
        let units = to_windows(time);
        let date = date::Date::from_units(units);
        let first = date::Date {
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            ..date
        };
        let days = units.div_euclid(date::UNITS_PER_DAY);
        Self {
            second: date.second as i32,
            minute: date.minute as i32,
            hour: date.hour as i32,
            day: date.day as i32,
            month: date.month as i32 - 1,
            year: date.year as i32 - 1900,
            week_day: (days + 1).rem_euclid(7) as i32, // 1601 empezó en lunes
            year_day: (days - first.to_units() / date::UNITS_PER_DAY) as i32,
            daylight: 0,
        }
    }

    /// Segundos desde 1970, admitiendo valores fuera de lo normal.
    fn to_seconds(self) -> i64 {
        let months = self.year as i64 * 12 + self.month as i64;
        let start = date::Date {
            year: 1900 + months.div_euclid(12),
            month: months.rem_euclid(12) + 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        from_windows(start.to_units())
            + (self.day as i64 - 1) * 86_400
            + self.hour as i64 * 3600
            + self.minute as i64 * 60
            + self.second as i64
    }

    /// `Sun Jun 04 03:02:01 2026` y un salto de línea.
    fn text(&self) -> String {
        let day = DAYS[self.week_day.clamp(0, 6) as usize];
        let month = MONTHS[self.month.clamp(0, 11) as usize];
        alloc::format!(
            "{} {} {:02} {:02}:{:02}:{:02} {}\n",
            &day[..3],
            &month[..3],
            self.day,
            self.hour,
            self.minute,
            self.second,
            self.year as i64 + 1900,
        )
    }
}

macro_rules! time_family {
    ($($kind:ty: [$($time:ident)*] [$($broken:ident)*] [$($broken_s:ident)*] [$($make:ident)*]
     [$($ctime:ident)*] [$($wctime:ident)*] [$($difference:ident)*];)*) => { $(
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $time(target: *mut $kind) -> $kind {
                let time = from_windows(now()) as $kind;
                if !target.is_null() {
                    unsafe { *target = time };
                }
                time
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $broken(time: *const $kind) -> *mut Date {
                let time = if time.is_null() { i64::MIN } else { unsafe { *time as i64 } };
                if !(EARLIEST..=LATEST).contains(&time) {
                    errno::set(EINVAL);
                    return ptr::null_mut();
                }
                let data = thread_data();
                data.date = Date::new(time);
                &mut data.date
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $broken_s(target: *mut Date, time: *const $kind) -> i32 {
                let time = if time.is_null() { i64::MIN } else { unsafe { *time as i64 } };
                if target.is_null() || !(EARLIEST..=LATEST).contains(&time) {
                    errno::set(EINVAL);
                    return EINVAL;
                }
                unsafe { *target = Date::new(time) };
                0
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $make(date: *mut Date) -> $kind {
                unsafe {
                    let time = (*date).to_seconds();
                    if !(EARLIEST..=LATEST).contains(&time) {
                        errno::set(EINVAL);
                        return -1;
                    }
                    *date = Date::new(time);
                    time as $kind
                }
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $ctime(time: *const $kind) -> *const u8 {
                let time = unsafe { *time as i64 };
                if !(0..=LATEST).contains(&time) {
                    errno::set(EINVAL);
                    return ptr::null();
                }
                unsafe { asctime(&Date::new(time)) }
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $wctime(time: *const $kind) -> *const u16 {
                let time = unsafe { *time as i64 };
                if !(0..=LATEST).contains(&time) {
                    errno::set(EINVAL);
                    return ptr::null();
                }
                unsafe { _wasctime(&Date::new(time)) }
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $difference(end: $kind, start: $kind) -> f64 {
                end as f64 - start as f64
            }
        )*
    )* };
}

time_family! {
    i64: [time _time64] [gmtime _gmtime64 localtime _localtime64]
        [_gmtime64_s _localtime64_s] [mktime _mktime64 _mkgmtime _mkgmtime64]
        [ctime _ctime64] [_wctime _wctime64] [difftime _difftime64];
    i32: [_time32] [_gmtime32 _localtime32] [_gmtime32_s _localtime32_s] [_mktime32 _mkgmtime32]
        [_ctime32] [_wctime32] [_difftime32];
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn asctime(date: *const Date) -> *const u8 {
    let text = unsafe { (*date).text() };
    let target = &mut thread_data().date_text;
    let count = text.len().min(target.len() - 1);
    target[..count].copy_from_slice(&text.as_bytes()[..count]);
    target[count] = 0;
    target.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wasctime(date: *const Date) -> *const u16 {
    let text = unsafe { (*date).text() };
    let target = &mut thread_data().wide_date_text;
    let last = target.len() - 1;
    for (target, c) in target[..last].iter_mut().zip(text.bytes().chain([0])) {
        *target = c as u16;
    }
    target.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn asctime_s(target: *mut u8, size: usize, date: *const Date) -> i32 {
    let text = unsafe { (*date).text() };
    if text.len() >= size {
        errno::set(ERANGE);
        return ERANGE;
    }
    unsafe { crate::strings::put(target, text.as_bytes()) };
    0
}

/// Milisegundos desde que empezó el proceso.
#[unsafe(no_mangle)]
pub extern "C" fn clock() -> i32 {
    ((now() - crate::process::start_time()) / 10_000) as i32
}

// --- Texto a medida ---

/// Número de semana con lunes o domingo como primer día.
fn week(date: &Date, monday: bool) -> i32 {
    let week_day = if monday {
        (date.week_day + 6) % 7
    } else {
        date.week_day
    };
    (date.year_day + 7 - week_day) / 7
}

/// Año y semana ISO 8601.
fn iso_week(date: &Date) -> (i32, i32) {
    let year = date.year + 1900;
    let is_leap = |year: i32| year % 4 == 0 && year % 100 != 0 || year % 400 == 0;
    let monday = (date.week_day + 6) % 7;
    // El jueves de la semana decide a qué año pertenece.
    let thursday = date.year_day - monday + 3;
    if thursday < 0 {
        let size = 365 + is_leap(year - 1) as i32;
        return (year - 1, (thursday + size) / 7 + 1);
    }
    let size = 365 + is_leap(year) as i32;
    if thursday >= size {
        return (year + 1, 1);
    }
    (year, thursday / 7 + 1)
}

/// `None` si el formato no es válido.
fn describe<T: Unit>(pattern: &[T], date: &Date, output: &mut String) -> Option<()> {
    let name = |list: &'static [&'static str], index: i32| {
        usize::try_from(index)
            .ok()
            .and_then(|i| list.get(i))
            .copied()
    };
    let hour12 = (date.hour + 11) % 12 + 1;
    let year = date.year as i64 + 1900;
    let mut letters = pattern
        .iter()
        .map(|c| char::from_u32(c.code()).unwrap_or('?'));
    while let Some(c) = letters.next() {
        if c != '%' {
            output.push(c);
            continue;
        }
        let mut letter = letters.next()?;
        // «#» quita los ceros de delante.
        let short = letter == '#';
        if short || matches!(letter, 'E' | 'O') {
            letter = letters.next()?;
        }
        let number = |output: &mut String, value: i32, width: usize| {
            let width = if short { 0 } else { width };
            write!(output, "{value:0width$}").ok()
        };
        let nested =
            |output: &mut String, pattern: &str| describe(pattern.as_bytes(), date, output);
        match letter {
            'd' => number(output, date.day, 2)?,
            'H' => number(output, date.hour, 2)?,
            'I' => number(output, hour12, 2)?,
            'j' => number(output, date.year_day + 1, 3)?,
            'm' => number(output, date.month + 1, 2)?,
            'M' => number(output, date.minute, 2)?,
            'S' => number(output, date.second, 2)?,
            'U' => number(output, week(date, false), 2)?,
            'W' => number(output, week(date, true), 2)?,
            'V' => number(output, iso_week(date).1, 2)?,
            'w' => number(output, date.week_day, 1)?,
            'u' => number(output, (date.week_day + 6) % 7 + 1, 1)?,
            'y' => number(output, (year % 100) as i32, 2)?,
            'C' => number(output, (year / 100) as i32, 2)?,
            'g' => number(output, iso_week(date).0 % 100, 2)?,
            'G' => number(output, iso_week(date).0, 4)?,
            'Y' => number(output, year as i32, 4)?,
            'e' => write!(output, "{:2}", date.day).ok()?,
            'a' => output.push_str(&name(&DAYS, date.week_day)?[..3]),
            'A' => output.push_str(name(&DAYS, date.week_day)?),
            'b' | 'h' => output.push_str(&name(&MONTHS, date.month)?[..3]),
            'B' => output.push_str(name(&MONTHS, date.month)?),
            'p' => output.push_str(if date.hour < 12 { "AM" } else { "PM" }),
            'c' if short => nested(output, "%A, %B %d, %Y %H:%M:%S")?,
            'x' if short => nested(output, "%A, %B %d, %Y")?,
            'c' if crate::convert::modern() => nested(output, "%a %b %e %H:%M:%S %Y")?,
            'c' => nested(output, "%m/%d/%y %H:%M:%S")?,
            'x' | 'D' => nested(output, "%m/%d/%y")?,
            'X' | 'T' => nested(output, "%H:%M:%S")?,
            'F' => nested(output, "%Y-%m-%d")?,
            'R' => nested(output, "%H:%M")?,
            'r' => nested(output, "%I:%M:%S %p")?,
            'z' => output.push_str("+0000"),
            'Z' => output.push_str("UTC"),
            'n' => output.push('\n'),
            't' => output.push('\t'),
            '%' => output.push('%'),
            _ => return None,
        }
    }
    Some(())
}

unsafe fn format<T: Unit>(
    target: *mut T,
    size: usize,
    pattern: *const T,
    date: *const Date,
) -> usize {
    if target.is_null() || size == 0 || pattern.is_null() {
        errno::set(EINVAL);
        return 0;
    }
    unsafe {
        *target = T::default();
        let mut output = String::new();
        if describe(slice(pattern), &*date, &mut output).is_none() {
            errno::set(EINVAL);
            return 0;
        }
        let text: Vec<T> = if size_of::<T>() == 1 {
            // Cada letra era un byte: vuelve a serlo.
            output.chars().map(|c| T::from_code(c as u32)).collect()
        } else {
            output
                .encode_utf16()
                .map(|c| T::from_code(c as u32))
                .collect()
        };
        if text.len() >= size {
            errno::set(ERANGE);
            return 0;
        }
        crate::strings::put(target, &text);
        text.len()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strftime(
    target: *mut u8,
    size: usize,
    pattern: *const u8,
    date: *const Date,
) -> usize {
    unsafe { format(target, size, pattern, date) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strftime_l(
    target: *mut u8,
    size: usize,
    pattern: *const u8,
    date: *const Date,
    _locale: u64,
) -> usize {
    unsafe { format(target, size, pattern, date) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsftime(
    target: *mut u16,
    size: usize,
    pattern: *const u16,
    date: *const Date,
) -> usize {
    unsafe { format(target, size, pattern, date) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strdate(target: *mut u8) -> *mut u8 {
    let date = Date::new(from_windows(now()));
    unsafe { format(target, 9, c"%m/%d/%y".as_ptr().cast(), &date) };
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtime(target: *mut u8) -> *mut u8 {
    let date = Date::new(from_windows(now()));
    unsafe { format(target, 9, c"%H:%M:%S".as_ptr().cast(), &date) };
    target
}

// --- Más precisión ---

/// `struct _timeb`.
#[repr(C)]
pub struct Moment<T> {
    time: T,
    milliseconds: u16,
    zone: i16,
    daylight: i16,
}

macro_rules! moment_family {
    ($($kind:ty: [$($name:ident)*] [$($checked:ident)*];)*) => { $(
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $name(target: *mut Moment<$kind>) {
                let now = now();
                let milliseconds = now.rem_euclid(UNITS_PER_SECOND) / 10_000;
                unsafe {
                    target.write(Moment {
                        time: from_windows(now) as $kind,
                        milliseconds: milliseconds as u16,
                        zone: 0,
                        daylight: 0,
                    });
                }
            }
        )*
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $checked(target: *mut Moment<$kind>) -> i32 {
                unsafe { _ftime64(target.cast()) };
                0
            }
        )*
    )* };
}

moment_family! {
    i64: [_ftime _ftime64] [_ftime64_s];
    i32: [_ftime32] [];
}

/// `struct timespec` con segundos de 64 bits.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _timespec64_get(target: *mut (i64, i32), base: i32) -> i32 {
    if base != 1 {
        return 0;
    }
    let now = now();
    let nanoseconds = now.rem_euclid(UNITS_PER_SECOND) * 100;
    unsafe {
        (*target).0 = from_windows(now);
        (*target).1 = nanoseconds as i32;
    }
    base
}

/// Cambia las fechas de acceso y escritura de un archivo.
fn set_times(handle: u64, times: Option<(i64, i64)>) -> i32 {
    let (accessed, written) = times.map_or_else(
        || (now(), now()),
        |(accessed, written)| (to_windows(accessed), to_windows(written)),
    );
    // SAFETY: los punteros son válidos durante la llamada.
    if unsafe { SetFileTime(handle, 0, &accessed, &written) } == 0 {
        errno::from_last();
        return -1;
    }
    0
}

fn set_path_times(path: &[u16], times: Option<(i64, i64)>) -> i32 {
    // SAFETY: la ruta acaba en nulo.
    unsafe {
        let handle = CreateFileW(path.as_ptr(), 0x100, 7, ptr::null(), 3, 0x0200_0000, 0);
        if handle == INVALID_HANDLE {
            errno::from_last();
            return -1;
        }
        let result = set_times(handle, times);
        CloseHandle(handle);
        result
    }
}

macro_rules! utime_family {
    ($($kind:ty: $by_number:ident [$($narrow:ident)*] [$($wide:ident)*];)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $by_number(file: i32, times: *const [$kind; 2]) -> i32 {
            let Some(entry) = crate::files::entry(file) else {
                return -1;
            };
            let times = unsafe { times.as_ref() };
            set_times(entry.handle, times.map(|&[a, b]| (a as i64, b as i64)))
        }
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $narrow(name: *const u8, times: *const [$kind; 2]) -> i32 {
                let times = unsafe { times.as_ref() }.map(|&[a, b]| (a as i64, b as i64));
                set_path_times(&unsafe { path(name) }, times)
            }
        )*
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $wide(name: *const u16, times: *const [$kind; 2]) -> i32 {
                let times = unsafe { times.as_ref() }.map(|&[a, b]| (a as i64, b as i64));
                set_path_times(&unsafe { path(name) }, times)
            }
        )*
    )* };
}

utime_family! {
    i64: _futime64 [_utime _utime64] [_wutime _wutime64];
    i32: _futime32 [_utime32] [_wutime32];
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _futime(file: i32, times: *const [i64; 2]) -> i32 {
    unsafe { _futime64(file, times) }
}

// --- Husos horarios ---

#[unsafe(no_mangle)]
pub static _timezone: Global<i32> = Global::new(0);
#[unsafe(no_mangle)]
pub static _daylight: Global<i32> = Global::new(0);
#[unsafe(no_mangle)]
pub static _dstbias: Global<i32> = Global::new(0);
#[unsafe(no_mangle)]
pub static _tzname: Global<[*const i8; 2]> = Global::new([c"UTC".as_ptr(), c"UTC".as_ptr()]);

#[unsafe(no_mangle)]
pub extern "C" fn _tzset() {}

#[unsafe(no_mangle)]
pub extern "C" fn __timezone() -> *mut i32 {
    _timezone.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn __daylight() -> *mut i32 {
    _daylight.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn __dstbias() -> *mut i32 {
    _dstbias.get()
}

#[unsafe(no_mangle)]
pub extern "C" fn __tzname() -> *mut [*const i8; 2] {
    _tzname.get()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_timezone(target: *mut i32) -> i32 {
    unsafe { *target = 0 };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_daylight(target: *mut i32) -> i32 {
    unsafe { *target = 0 };
    0
}
