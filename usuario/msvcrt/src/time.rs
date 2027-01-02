//! Dates and times. The time zone is the Windows one, unless the `TZ` variable gives it.

use crate::Global;
use crate::errno::{self, EINVAL, ERANGE, thread_data};
use crate::strings::{Unit, slice};
use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;
use comun::date::{self, UNITS_PER_SECOND};
use comun::user::Lock;
use comun::zone::{self, Rule, SystemTime, ZoneInformation};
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

/// Seconds between 1601 and 1970.
const EPOCH: i64 = 11_644_473_600;
/// Before 1970 there is only half a day of margin, because of time zones. In local time, not even
/// that.
const EARLIEST: i64 = -43_200;

/// The maximum the Windows library accepts, towards the end of the year 3000, in universal time and
/// in local time.
fn latest() -> (i64, i64) {
    match crate::convert::modern() {
        true => (32_536_850_399, 32_536_799_999),
        false => (32_535_291_599, 32_535_244_799),
    }
}

pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub const MONTHS: [&str; 12] = [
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

/// From Windows time to seconds since 1970.
pub fn from_windows(time: i64) -> i64 {
    time.div_euclid(UNITS_PER_SECOND) - EPOCH
}

fn to_windows(time: i64) -> i64 {
    (time + EPOCH) * UNITS_PER_SECOND
}

fn now() -> i64 {
    let mut time = 0;
    // SAFETY: the pointer is valid during the call.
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
            week_day: (days + 1).rem_euclid(7) as i32, // 1601 started on a Monday
            year_day: (days - first.to_units() / date::UNITS_PER_DAY) as i32,
            daylight: 0,
        }
    }

    /// Seconds since 1970, accepting values out of the normal range.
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

    /// `Sun Jun 04 03:02:01 2026` and a line feed.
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

/// Universal time, if it is among the accepted ones.
fn universal(time: i64) -> Option<Date> {
    (EARLIEST..=latest().0).contains(&time).then(|| {
        let mut date = Date::new(time);
        if time < 0 {
            // The last day of 1969 was a Wednesday, but Windows says Thursday.
            date.week_day = 4;
        }
        date
    })
}

/// Local time, if it is among the accepted ones.
fn local(time: i64) -> Option<Date> {
    if !(0..=latest().1).contains(&time) {
        return None;
    }
    start_zone();
    let standard = time - zone_global(&_timezone) as i64;
    let daylight = is_daylight(standard);
    let shift = if daylight {
        zone_global(&_dstbias) as i64
    } else {
        0
    };
    let mut date = Date::new(standard - shift);
    date.daylight = daylight as i32;
    Some(date)
}

/// The opposite of `universal`.
fn from_universal(date: &Date) -> Option<(i64, Date)> {
    let time = date.to_seconds();
    Some((time, universal(time)?))
}

/// The opposite of `local`. The program says with `tm_isdst` whether it is daylight saving time, or
/// that it does not know; then, the hour that is repeated in autumn is taken as standard time.
fn from_local(date: &Date) -> Option<(i64, Date)> {
    start_zone();
    let standard = date.to_seconds();
    let daylight = match date.daylight {
        ..0 => is_daylight(standard),
        0 => false,
        1.. => true,
    };
    let shift = if daylight {
        zone_global(&_dstbias) as i64
    } else {
        0
    };
    let time = standard + zone_global(&_timezone) as i64 + shift;
    Some((time, local(time)?))
}

macro_rules! time_family {
    ($($kind:ty: [$($time:ident)*] [$($broken:ident $from:ident)*]
     [$($broken_s:ident $from_s:ident)*] [$($make:ident $into:ident)*]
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
                let Some(date) = $from(time) else {
                    errno::set(EINVAL);
                    return ptr::null_mut();
                };
                let data = thread_data();
                data.date = date;
                &mut data.date
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $broken_s(target: *mut Date, time: *const $kind) -> i32 {
                let time = if time.is_null() { i64::MIN } else { unsafe { *time as i64 } };
                let (false, Some(date)) = (target.is_null(), $from_s(time)) else {
                    errno::set(EINVAL);
                    return EINVAL;
                };
                unsafe { *target = date };
                0
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $make(date: *mut Date) -> $kind {
                let Some((time, fixed)) = $into(unsafe { &*date }) else {
                    errno::set(EINVAL);
                    return -1;
                };
                unsafe { *date = fixed };
                time as $kind
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $ctime(time: *const $kind) -> *const u8 {
                let Some(date) = local(unsafe { *time as i64 }) else {
                    errno::set(EINVAL);
                    return ptr::null();
                };
                unsafe { asctime(&date) }
            }
        )*

        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $wctime(time: *const $kind) -> *const u16 {
                let Some(date) = local(unsafe { *time as i64 }) else {
                    errno::set(EINVAL);
                    return ptr::null();
                };
                unsafe { _wasctime(&date) }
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
    i64: [time _time64]
        [gmtime universal _gmtime64 universal localtime local _localtime64 local]
        [_gmtime64_s universal _localtime64_s local]
        [mktime from_local _mktime64 from_local
         _mkgmtime from_universal _mkgmtime64 from_universal]
        [ctime _ctime64] [_wctime _wctime64] [difftime _difftime64];
    i32: [_time32] [_gmtime32 universal _localtime32 local]
        [_gmtime32_s universal _localtime32_s local]
        [_mktime32 from_local _mkgmtime32 from_universal]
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

/// Milliseconds since the process started.
#[unsafe(no_mangle)]
pub extern "C" fn clock() -> i32 {
    ((now() - crate::process::start_time()) / 10_000) as i32
}

// --- Texto a medida ---

/// Week number with Monday or Sunday as the first day.
fn week(date: &Date, monday: bool) -> i32 {
    let week_day = if monday {
        (date.week_day + 6) % 7
    } else {
        date.week_day
    };
    (date.year_day + 7 - week_day) / 7
}

/// ISO 8601 year and week.
fn iso_week(date: &Date) -> (i32, i32) {
    let year = date.year + 1900;
    let is_leap = |year: i32| year % 4 == 0 && year % 100 != 0 || year % 400 == 0;
    let monday = (date.week_day + 6) % 7;
    // The Thursday of the week decides which year it belongs to.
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

/// `None` if the format is not valid. With `names` it is `_Strftime`, that takes the names apart.
fn describe<T: Unit>(pattern: &[T], date: &Date, names: bool, output: &mut String) -> Option<()> {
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
        // "#" removes the leading zeros.
        let short = letter == '#';
        if short || matches!(letter, 'E' | 'O') {
            letter = letters.next()?;
        }
        let number = |output: &mut String, value: i32, width: usize| {
            let width = if short { 0 } else { width };
            write!(output, "{value:0width$}").ok()
        };
        let nested =
            |output: &mut String, pattern: &str| describe(pattern.as_bytes(), date, names, output);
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
            'e' if short => number(output, date.day, 0)?,
            'e' => write!(output, "{:2}", date.day).ok()?,
            'a' => output.push_str(&name(&DAYS, date.week_day)?[..3]),
            'A' => output.push_str(name(&DAYS, date.week_day)?),
            'b' | 'h' => output.push_str(&name(&MONTHS, date.month)?[..3]),
            'B' => output.push_str(name(&MONTHS, date.month)?),
            'p' => output.push_str(if date.hour < 12 { "AM" } else { "PM" }),
            'c' if short => nested(output, "%A, %B %d, %Y %H:%M:%S")?,
            'x' if short => nested(output, "%A, %B %d, %Y")?,
            'c' if crate::convert::modern() && !names => nested(output, "%a %b %e %H:%M:%S %Y")?,
            'c' => nested(output, "%m/%d/%y %H:%M:%S")?,
            // In these the "#" passes to each number.
            'D' if short => nested(output, "%#m/%#d/%#y")?,
            'F' if short => nested(output, "%Y-%#m-%#d")?,
            'R' if short => nested(output, "%#H:%#M")?,
            'T' if short => nested(output, "%#H:%#M:%#S")?,
            // As in Windows: with the names apart it is no longer the "C" locale. In the others the
            // hour goes up to 23, and "%c" is the short date.
            'r' if names => nested(output, "%H:%M:%S")?,
            'r' if short => nested(output, "%#I:%#M:%#S %p")?,
            'x' | 'D' => nested(output, "%m/%d/%y")?,
            'X' | 'T' => nested(output, "%H:%M:%S")?,
            'F' => nested(output, "%Y-%m-%d")?,
            'R' => nested(output, "%H:%M")?,
            'r' => nested(output, "%I:%M:%S %p")?,
            'z' if crate::convert::modern() => {
                start_zone();
                let mut west = zone_global(&_timezone);
                if date.daylight != 0 {
                    west += zone_global(&_dstbias);
                }
                let (sign, minutes) = (if west > 0 { '-' } else { '+' }, west.abs() / 60);
                write!(output, "{sign}{:02}{:02}", minutes / 60, minutes % 60).ok()?
            }
            // The old library writes the name in both cases.
            'z' | 'Z' => {
                start_zone();
                let name = zone_global(&_tzname)[(date.daylight != 0) as usize];
                // SAFETY: the names end in a null and are not freed.
                let name = unsafe { crate::strings::bytes(name.cast()) };
                output.extend(name.iter().map(|&byte| byte as char));
            }
            'n' => output.push('\n'),
            't' => output.push('\t'),
            '%' => output.push('%'),
            _ => return None,
        }
    }
    Some(())
}

pub unsafe fn format<T: Unit>(
    target: *mut T,
    size: usize,
    pattern: *const T,
    date: *const Date,
    names: bool,
) -> usize {
    if target.is_null() || size == 0 || pattern.is_null() {
        errno::set(EINVAL);
        return 0;
    }
    unsafe {
        *target = T::default();
        let mut output = String::new();
        if describe(slice(pattern), &*date, names, &mut output).is_none() {
            errno::set(EINVAL);
            return 0;
        }
        let text: Vec<T> = if size_of::<T>() == 1 {
            // Each letter was a byte: it becomes one again.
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
    unsafe { format(target, size, pattern, date, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strftime_l(
    target: *mut u8,
    size: usize,
    pattern: *const u8,
    date: *const Date,
    _locale: u64,
) -> usize {
    unsafe { format(target, size, pattern, date, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsftime(
    target: *mut u16,
    size: usize,
    pattern: *const u16,
    date: *const Date,
) -> usize {
    unsafe { format(target, size, pattern, date, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strdate(target: *mut u8) -> *mut u8 {
    let date = local(from_windows(now())).unwrap_or_default();
    unsafe { format(target, 9, c"%m/%d/%y".as_ptr().cast(), &date, false) };
    target
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strtime(target: *mut u8) -> *mut u8 {
    let date = local(from_windows(now())).unwrap_or_default();
    unsafe { format(target, 9, c"%H:%M:%S".as_ptr().cast(), &date, false) };
    target
}

// --- More precision ---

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
                let date = local(from_windows(now)).unwrap_or_default();
                unsafe {
                    target.write(Moment {
                        time: from_windows(now) as $kind,
                        milliseconds: milliseconds as u16,
                        zone: (zone_global(&_timezone) / 60) as i16,
                        daylight: date.daylight as i16,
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

/// `struct timespec` with 64-bit seconds.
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

/// The same with 32-bit seconds.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _timespec32_get(target: *mut (i32, i32), base: i32) -> i32 {
    let mut wide = (0, 0);
    unsafe {
        let base = _timespec64_get(&mut wide, base);
        if base != 0 {
            (*target).0 = wide.0 as i32;
            (*target).1 = wide.1;
        }
        base
    }
}

/// Changes the access and write dates of a file.
fn set_times(handle: u64, times: Option<(i64, i64)>) -> i32 {
    let (accessed, written) = times.map_or_else(
        || (now(), now()),
        |(accessed, written)| (to_windows(accessed), to_windows(written)),
    );
    // SAFETY: the pointers are valid during the call.
    if unsafe { SetFileTime(handle, 0, &accessed, &written) } == 0 {
        errno::from_last();
        return -1;
    }
    0
}

fn set_path_times(path: &[u16], times: Option<(i64, i64)>) -> i32 {
    // SAFETY: the path ends in a null.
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

// The values before the first call to `_tzset`, which are also these on Windows.
/// Seconds to add to local standard time to get universal time.
#[unsafe(no_mangle)]
pub static _timezone: Global<i32> = Global::new(8 * 3600);
/// Whether there is daylight saving time at some point in the year.
#[unsafe(no_mangle)]
pub static _daylight: Global<i32> = Global::new(1);
/// What is added to `_timezone` in summer.
#[unsafe(no_mangle)]
pub static _dstbias: Global<i32> = Global::new(-3600);
/// Names in winter and in summer.
#[unsafe(no_mangle)]
pub static _tzname: Global<[*const i8; 2]> = Global::new([c"PST".as_ptr(), c"PDT".as_ptr()]);

/// The program can change them whenever it wants.
fn zone_global<T: Copy>(global: &Global<T>) -> T {
    // SAFETY: they are simple data, without protection between threads, as on Windows.
    unsafe { global.get().read() }
}

/// Where the dates of the time change come from.
enum Source {
    System(Rule),
    /// With `TZ`, those of the United States are always used.
    Variable,
}

/// `None` until the first time it is needed.
static SOURCE: Lock<Option<Source>> = Lock::new(None);

const fn sunday(month: u16, which: u16) -> SystemTime {
    SystemTime {
        year: 0,
        month,
        day_of_week: 0,
        day: which,
        hour: 2,
        minute: 0,
        second: 0,
        milliseconds: 0,
    }
}

fn american(year: i64) -> Rule {
    let (daylight, standard) = if year < 2007 {
        (sunday(4, 1), sunday(10, 5))
    } else {
        (sunday(3, 2), sunday(11, 1))
    };
    Rule {
        daylight,
        standard,
        ..Rule::default()
    }
}

/// Whether it is summer at a given moment in local standard time.
fn is_daylight(standard: i64) -> bool {
    if zone_global(&_daylight) == 0 {
        return false;
    }
    let time = to_windows(standard);
    let year = date::Date::from_units(time).year;
    let rule = match &*SOURCE.lock() {
        Some(Source::System(rule)) => *rule,
        _ => american(year),
    };
    let Ok(Some((start, end))) = rule.changes(year) else {
        return false;
    };
    // The end comes in daylight saving time.
    let end = end + zone_global(&_dstbias) as i64 * UNITS_PER_SECOND;
    zone::between(time, start, end)
}

/// A number at the beginning of a text, after the spaces, and how many bytes it takes without them.
fn leading_number(text: &[u8]) -> i32 {
    let digits = text.trim_ascii_start().iter();
    let digits = digits.take_while(|byte| byte.is_ascii_digit());
    digits.fold(0_i32, |number, digit| {
        number.wrapping_mul(10).wrapping_add((digit - b'0') as i32)
    })
}

fn skip_digits(text: &[u8]) -> &[u8] {
    let count = text.iter().take_while(|byte| byte.is_ascii_digit());
    &text[count.count()..]
}

/// Reads `TZ`: three letters, the difference (`horas[:minutos[:segundos]]`, positive to the west)
/// and, if there is daylight saving time, another three.
fn parse_variable(text: &[u8]) -> (i32, [&[u8]; 2]) {
    let (name, rest) = text.split_at(text.len().min(3));
    let (negative, mut rest) = match rest {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, rest),
    };
    let mut seconds = leading_number(rest).wrapping_mul(3600);
    rest = skip_digits(rest);
    for unit in [60, 1] {
        let [b':', after @ ..] = rest else {
            break;
        };
        seconds = seconds.wrapping_add(leading_number(after).wrapping_mul(unit));
        rest = skip_digits(after);
    }
    let summer = &rest[..rest.len().min(3)];
    (if negative { -seconds } else { seconds }, [name, summer])
}

fn publish(timezone: i32, daylight: bool, bias: i32, names: [&[u8]; 2]) {
    // The previous names may still be in use, so they are only changed if they are different.
    let old = zone_global(&_tzname);
    let mut index = 0;
    let names = names.map(|name| {
        // SAFETY: the names end in a null.
        let same = unsafe { crate::strings::bytes(old[index].cast()) } == name;
        index += 1;
        match same {
            true => old[index - 1],
            false => crate::strings::duplicate(name).cast_const().cast(),
        }
    });
    // SAFETY: same as in `zone_global`.
    unsafe {
        *_timezone.get() = timezone;
        *_daylight.get() = daylight as i32;
        *_dstbias.get() = bias;
        *_tzname.get() = names;
    }
}

/// Reads the zone the first time it is needed. Afterwards it only changes with `_tzset`.
fn start_zone() {
    let mut source = SOURCE.lock();
    if source.is_none() {
        *source = Some(read_zone());
    }
}

fn read_zone() -> Source {
    let name: Vec<u16> = "TZ".encode_utf16().collect();
    let variable = crate::environment::variable(&name).filter(|text| !text.is_empty());
    if let Some(text) = variable {
        let text = narrow(&text);
        let (seconds, names) = parse_variable(&text);
        publish(seconds, !names[1].is_empty(), -3600, names);
        return Source::Variable;
    }
    let mut zone = ZoneInformation::EMPTY;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetTimeZoneInformation(&mut zone) };
    let rule = zone.rule();
    let winter = rule.bias_in(false);
    let summer = rule.bias_in(true) - winter;
    let daylight = rule.has_daylight() && rule.daylight_bias != 0;
    let names =
        [zone.standard_name, zone.daylight_name].map(|name| narrow(zone::until_null(&name)));
    publish(
        (winter * 60) as i32,
        daylight,
        if daylight { summer as i32 * 60 } else { 0 },
        [&names[0], &names[1]],
    );
    Source::System(rule)
}

#[unsafe(no_mangle)]
pub extern "C" fn _tzset() {
    let mut source = SOURCE.lock();
    *source = Some(read_zone());
}

macro_rules! zone_getters {
    ($($kind:ty: $global:ident [$($name:ident)*];)*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> *mut $kind {
            $global.get()
        }
    )*)* };
}

zone_getters! {
    i32: _timezone [__timezone __p__timezone];
    i32: _daylight [__daylight __p__daylight];
    i32: _dstbias [__dstbias __p__dstbias];
    [*const i8; 2]: _tzname [__tzname __p__tzname];
}

macro_rules! zone_copies {
    ($($name:ident $global:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(target: *mut i32) -> i32 {
            if target.is_null() {
                errno::set(EINVAL);
                return EINVAL;
            }
            unsafe { *target = zone_global(&$global) };
            0
        }
    )* };
}

zone_copies! {
    _get_timezone _timezone
    _get_daylight _daylight
    _get_dstbias _dstbias
}

/// Copies one of the two names. With nowhere to put it, only says what it takes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_tzname(
    needed: *mut usize,
    target: *mut u8,
    size: usize,
    index: i32,
) -> i32 {
    if needed.is_null() || target.is_null() != (size == 0) || !(0..2).contains(&index) {
        errno::set(EINVAL);
        return EINVAL;
    }
    let name = zone_global(&_tzname)[index as usize];
    // SAFETY: the names end in a null, and the destination belongs to the caller.
    unsafe {
        let name = crate::strings::bytes(name.cast());
        *needed = name.len() + 1;
        if target.is_null() {
            return 0;
        }
        *target = 0;
        if name.len() >= size {
            return ERANGE;
        }
        crate::strings::put(target, name);
    }
    0
}
