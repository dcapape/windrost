//! From the times of the archives, which are seconds since 1970, to those of the computer.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// From 1601, where Windows' start, to 1970, in tenths of a microsecond.
const TO_1970: i64 = 116_444_736_000_000_000;
const SECOND: i64 = 10_000_000;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToLocalFileTime(time: *const i64, local: *mut i64) -> i32;
    fn LocalFileTimeToFileTime(local: *const i64, time: *mut i64) -> i32;
    fn FileTimeToSystemTime(time: *const i64, parts: *mut [u16; 8]) -> i32;
    fn SystemTimeToFileTime(parts: *const [u16; 8], time: *mut i64) -> i32;
}

/// Year, month, day, hour, minute and second in the time zone of the computer.
pub fn local(seconds: i64) -> [u16; 6] {
    let time = seconds.saturating_mul(SECOND).saturating_add(TO_1970);
    let mut local = 0;
    let mut parts = [0; 8];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    let [year, month, _, day, hour, minute, second, _] = parts;
    [year, month, day, hour, minute, second]
}

/// The other way round.
pub fn from_local([year, month, day, hour, minute, second]: [u16; 6]) -> Option<i64> {
    let (mut local, mut time) = (0, 0);
    // SAFETY: as in the previous one.
    let is_done = unsafe {
        SystemTimeToFileTime(&[year, month, 0, day, hour, minute, second, 0], &mut local) != 0
            && LocalFileTimeToFileTime(&local, &mut time) != 0
    };
    is_done.then_some((time - TO_1970).div_euclid(SECOND))
}

/// In tenths of a microsecond since 1601, as in the 7z archives. Nothing if it was before.
pub fn to_file_time(seconds: i64) -> Option<u64> {
    let time = seconds.checked_mul(SECOND)?.checked_add(TO_1970)?;
    u64::try_from(time).ok()
}

pub fn from_file_time(time: u64) -> i64 {
    (time as i64 - TO_1970).div_euclid(SECOND)
}

pub fn seconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    }
}

pub fn system(seconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_secs(seconds.unsigned_abs());
    match seconds < 0 {
        true => UNIX_EPOCH.checked_sub(distance),
        false => UNIX_EPOCH.checked_add(distance),
    }
}

/// As the lists have it: with the hour or, if it is far from now, with the year.
pub fn listed(seconds: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const HALF_A_YEAR: u64 = 365 * 86400 / 2;
    let [year, month, day, hour, minute, _] = local(seconds);
    let month = MONTHS
        .get((month as usize).wrapping_sub(1))
        .unwrap_or(&"???");
    match self::seconds(SystemTime::now()).abs_diff(seconds) > HALF_A_YEAR {
        true => format!("{month} {day:>2}  {year}"),
        false => format!("{month} {day:>2} {hour:02}:{minute:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let time = 1_700_000_000;
        assert_eq!(from_local(local(time)), Some(time));
        assert_eq!(system(time).map(seconds), Some(time));
        assert_eq!(system(-5).map(seconds), Some(-5));
    }
}
