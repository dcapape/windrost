//! `strftime` and `mktime`.

/// Year, month, day, hour, minute and second.
type Parts = [i64; 6];

/// Days since 1970 of a date of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // The years start in March, so that the leap day is the last one.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

fn parts(seconds: i64) -> Parts {
    let day = seconds.div_euclid(86_400) + 719_468;
    let second = seconds.rem_euclid(86_400);
    let era = day.div_euclid(146_097);
    let day_of_era = day.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month = (5 * day_of_year + 2) / 153;
    let date = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    [
        year,
        month,
        date,
        second / 3600,
        second / 60 % 60,
        second % 60,
    ]
}

fn seconds([year, month, day, hour, minute, second]: Parts) -> i64 {
    // The months that are out of the year move it.
    let year = year + (month - 1).div_euclid(12);
    let month = (month - 1).rem_euclid(12) + 1;
    days(year, month, 1).saturating_add(day - 1) * 86_400 + hour * 3600 + minute * 60 + second
}

/// What has to be added to UTC at that moment.
#[cfg(windows)]
fn offset(seconds: i64) -> i64 {
    const TO_1970: i64 = 116_444_736_000_000_000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToSystemTime(time: *const i64, parts: *mut [u16; 8]) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const u8,
            time: *const [u16; 8],
            local: *mut [u16; 8],
        ) -> i32;
        fn SystemTimeToFileTime(parts: *const [u16; 8], time: *mut i64) -> i32;
    }
    let time = seconds.saturating_mul(10_000_000).saturating_add(TO_1970);
    let (mut utc, mut local, mut result) = ([0; 8], [0; 8], 0);
    // SAFETY: the pointers are valid during the calls, and without a zone it is the current one.
    let is_done = unsafe {
        FileTimeToSystemTime(&time, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut result) != 0
    };
    if !is_done {
        return 0;
    }
    // Those functions do not go below the millisecond.
    ((result - time) as f64 / 1e7).round() as i64
}

#[cfg(not(windows))]
fn offset(_: i64) -> i64 {
    0
}

pub fn now() -> i64 {
    let now = std::time::SystemTime::now();
    now.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

/// From "YYYY MM DD HH MM SS [DST]". -1 if it is not so.
pub fn mktime(text: &str, utc: bool) -> f64 {
    let mut all = text.split_whitespace().map(|part| part.parse::<i64>());
    let mut parts = [0; 6];
    for part in &mut parts {
        let Some(Ok(value)) = all.next() else {
            return -1.0;
        };
        if value.abs() > 1_000_000_000 {
            return -1.0;
        }
        *part = value;
    }
    let local = seconds(parts);
    if utc {
        return local as f64;
    }
    let guess = local - offset(local);
    (local - offset(guess)) as f64
}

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

pub const DEFAULT: &str = "%a %b %e %H:%M:%S %Z %Y";

pub fn strftime(format: &str, time: i64, utc: bool) -> String {
    let offset = if utc { 0 } else { offset(time) };
    let time_here = time.saturating_add(offset);
    let [year, month, day, hour, minute, second] = parts(time_here);
    let week_day = (time_here.div_euclid(86_400) + 4).rem_euclid(7);
    let year_day = days(year, month, day) - days(year, 1, 1);
    let (iso_year, iso_week) = iso_week(year, year_day, week_day);
    let hour12 = (hour + 11) % 12 + 1;
    let sign = if offset < 0 { '-' } else { '+' };
    let zone = format!(
        "{sign}{:02}{:02}",
        offset.abs() / 3600,
        offset.abs() / 60 % 60
    );
    let mut all = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            all.push(c);
            continue;
        }
        let mut kind = chars.next();
        // `%-d` does not fill, and `%E` and `%O` change nothing here.
        let fills = kind != Some('-');
        if matches!(kind, Some('-' | 'E' | 'O')) {
            kind = chars.next();
        }
        let Some(kind) = kind else {
            all.push('%');
            break;
        };
        let two = |value: i64| match fills {
            true => format!("{value:02}"),
            false => value.to_string(),
        };
        let spaced = |value: i64| match fills {
            true => format!("{value:2}"),
            false => value.to_string(),
        };
        let part = |format: &str| strftime(format, time, utc);
        let text = match kind {
            'a' => DAYS[week_day as usize][..3].into(),
            'A' => DAYS[week_day as usize].into(),
            'b' | 'h' => MONTHS[month as usize - 1][..3].into(),
            'B' => MONTHS[month as usize - 1].into(),
            'c' => part("%a %b %e %H:%M:%S %Y"),
            'C' => two(year.div_euclid(100)),
            'd' => two(day),
            'D' | 'x' => part("%m/%d/%y"),
            'e' => spaced(day),
            'F' => part("%Y-%m-%d"),
            'g' => two(iso_year.rem_euclid(100)),
            'G' => iso_year.to_string(),
            'H' => two(hour),
            'I' => two(hour12),
            'j' if fills => format!("{:03}", year_day + 1),
            'j' => (year_day + 1).to_string(),
            'k' => spaced(hour),
            'l' => spaced(hour12),
            'm' => two(month),
            'M' => two(minute),
            'n' => "\n".into(),
            'p' => if hour < 12 { "AM" } else { "PM" }.into(),
            'P' => if hour < 12 { "am" } else { "pm" }.into(),
            'r' => part("%I:%M:%S %p"),
            'R' => part("%H:%M"),
            's' => time.to_string(),
            'S' => two(second),
            't' => "\t".into(),
            'T' | 'X' => part("%H:%M:%S"),
            'u' => ((week_day + 6) % 7 + 1).to_string(),
            'U' => two((year_day + 7 - week_day) / 7),
            'V' => two(iso_week),
            'w' => week_day.to_string(),
            'W' => two((year_day + 7 - (week_day + 6) % 7) / 7),
            'y' => two(year.rem_euclid(100)),
            'Y' => year.to_string(),
            'z' => zone.clone(),
            // Windows does not give the short name of the zone.
            'Z' if offset == 0 => "UTC".into(),
            'Z' => zone.clone(),
            '%' => "%".into(),
            _ => format!("%{kind}"),
        };
        all.push_str(&text);
    }
    all
}

/// The year and the week of ISO 8601, whose first one has the first Thursday.
fn iso_week(year: i64, year_day: i64, week_day: i64) -> (i64, i64) {
    let weeks = |year: i64| {
        let first = (days(year, 1, 1) + 4).rem_euclid(7);
        let is_leap = days(year + 1, 1, 1) - days(year, 1, 1) == 366;
        if first == 4 || is_leap && first == 3 {
            53
        } else {
            52
        }
    };
    let week = (year_day + 10 - ((week_day + 6) % 7 + 1)) / 7;
    if week < 1 {
        (year - 1, weeks(year - 1))
    } else if week > weeks(year) {
        (year + 1, 1)
    } else {
        (year, week)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(parts(0), [1970, 1, 1, 0, 0, 0]);
        assert_eq!(parts(951_782_400), [2000, 2, 29, 0, 0, 0]);
        assert_eq!(seconds([2000, 2, 29, 0, 0, 0]), 951_782_400);
        assert_eq!(parts(-1), [1969, 12, 31, 23, 59, 59]);
        assert_eq!(
            strftime("%F %T %a %j %V %G", 1_609_459_200, true),
            "2021-01-01 00:00:00 Fri 001 53 2020"
        );
    }
}
