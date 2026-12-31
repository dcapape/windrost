//! Dates and spans of time as tasks write them, and when a trigger fires.
//!
//! The dates are seconds since 1970 of the clock on the wall: a task at nine is at nine, whatever
//! happens with daylight saving time.

pub const DAY: i64 = 86400;

/// The day that a date is, counting from 1970.
pub fn day_number(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The other way round: year, month and day.
pub fn date_of(day: i64) -> [i64; 3] {
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let month = if part < 10 { part + 3 } else { part - 9 };
    let next = (month <= 2) as i64;
    [
        era * 400 + year + next,
        month,
        of_year - (153 * part + 2) / 5 + 1,
    ]
}

pub fn days_in(year: i64, month: i64) -> i64 {
    let (next, year_of_next) = if month == 12 {
        (1, year + 1)
    } else {
        (month + 1, year)
    };
    day_number(year_of_next, next, 1) - day_number(year, month, 1)
}

/// Sunday is zero.
pub fn week_day(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
}

/// `2026-12-31T10:00:00`, with or without fractions. With `Z` or a difference at the end it is not
/// of this clock: `offset` is how many seconds this one is ahead.
pub fn parse_date(text: &str, offset: i64) -> Option<i64> {
    let (date, time) = text
        .trim()
        .split_once('T')
        .unwrap_or((text.trim(), "00:00:00"));
    let mut date = date.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    if !(1601..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days_in(year, month)).contains(&day)
    {
        return None;
    }
    let (time, difference) = match time.find(['Z', '+', '-']) {
        None => (time, 0),
        Some(at) if &time[at..] == "Z" => (&time[..at], offset),
        Some(at) => {
            let (hours, minutes) = time[at + 1..].split_once(':')?;
            let own =
                3600 * hours.parse::<u8>().ok()? as i64 + 60 * minutes.parse::<u8>().ok()? as i64;
            let own = if time[at..].starts_with('-') {
                -own
            } else {
                own
            };
            (&time[..at], offset - own)
        }
    };
    let time = time.split('.').next()?;
    let mut parts = time.splitn(3, ':').map(|part| part.parse::<i64>().ok());
    let (hour, minute) = (parts.next()??, parts.next()??);
    let second = parts.next().unwrap_or(Some(0))?;
    let is_right =
        (0..24).contains(&hour) && (0..60).contains(&minute) && (0..60).contains(&second);
    let seconds = 3600 * hour + 60 * minute + second;
    is_right.then(|| DAY * day_number(year, month, day) + seconds + difference)
}

/// The parts of a date: year, month, day, hour, minute and second.
pub fn parts(date: i64) -> [i64; 6] {
    let [year, month, day] = date_of(date.div_euclid(DAY));
    let seconds = date.rem_euclid(DAY);
    [
        year,
        month,
        day,
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
    ]
}

pub fn write_date(date: i64) -> String {
    let [year, month, day, hour, minute, second] = parts(date);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

/// `P1DT2H30M`, in seconds. A month counts as thirty days and a year as 365.
pub fn parse_span(text: &str) -> Option<i64> {
    let mut rest = text.trim().strip_prefix('P')?;
    let (mut total, mut is_time, mut is_empty) = (0i64, false, true);
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('T') {
            if is_time {
                return None;
            }
            (rest, is_time) = (after, true);
            continue;
        }
        let end = rest.find(|c: char| !c.is_ascii_digit())?;
        let number: i64 = rest[..end].parse().ok()?;
        let unit = match (rest.as_bytes()[end], is_time) {
            (b'Y', false) => 365 * DAY,
            (b'M', false) => 30 * DAY,
            (b'W', false) => 7 * DAY,
            (b'D', false) => DAY,
            (b'H', true) => 3600,
            (b'M', true) => 60,
            (b'S', true) => 1,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        rest = &rest[end + 1..];
        is_empty = false;
    }
    (!is_empty).then_some(total)
}

pub fn write_span(seconds: i64) -> String {
    let (days, rest) = (seconds / DAY, seconds % DAY);
    let mut text = String::from("P");
    if days > 0 {
        text += &format!("{days}D");
    }
    if rest > 0 || days == 0 {
        text.push('T');
        for (number, unit) in [(rest / 3600, 'H'), (rest / 60 % 60, 'M'), (rest % 60, 'S')] {
            if number > 0 || seconds == 0 && unit == 'S' {
                text += &format!("{number}{unit}");
            }
        }
    }
    text
}

/// On which days a calendar trigger fires. In the masks, the first month and Sunday are bit zero.
#[derive(Clone, Debug, PartialEq)]
pub enum Days {
    Every(i64),
    Weeks {
        interval: i64,
        days: u32,
    },
    /// Bit 31 of the days is the last one of the month.
    Month {
        months: u32,
        days: u32,
    },
    /// Bit 4 of the weeks is the last one.
    MonthWeek {
        months: u32,
        weeks: u32,
        days: u32,
    },
}

impl Days {
    fn has(&self, day: i64, first: i64) -> bool {
        let bit = |mask: u32, at: i64| mask >> at & 1 != 0;
        let [year, month, of_month] = date_of(day);
        match *self {
            Self::Every(interval) => (day - first) % interval.max(1) == 0,
            Self::Weeks { interval, days } => {
                // The weeks start on Sunday.
                let week = |day: i64| (day + 4).div_euclid(7);
                bit(days, week_day(day)) && (week(day) - week(first)) % interval.max(1) == 0
            }
            Self::Month { months, days } => {
                let is_last = of_month == days_in(year, month);
                bit(months, month - 1) && (bit(days, of_month - 1) || is_last && bit(days, 31))
            }
            Self::MonthWeek {
                months,
                weeks,
                days,
            } => {
                let is_last = of_month + 7 > days_in(year, month);
                let week = (of_month - 1) / 7;
                bit(months, month - 1)
                    && bit(days, week_day(day))
                    && (week < 4 && bit(weeks, week) || is_last && bit(weeks, 4))
            }
        }
    }
}

/// Firing again and again since each time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repetition {
    /// Zero if it does not.
    pub interval: i64,
    /// `None` if it does not end.
    pub duration: Option<i64>,
    pub stops_at_end: bool,
}

/// The first time that it fires after `after`. Without `days` it is only once, at `start`.
pub fn next(
    start: i64,
    end: Option<i64>,
    days: Option<&Days>,
    repetition: &Repetition,
    after: i64,
) -> Option<i64> {
    /// A 29th of February may be eight years away.
    const LONGEST: i64 = 8 * 366 + 1;
    let (first, time) = (start.div_euclid(DAY), start.rem_euclid(DAY));
    let fires = |day: &i64| *day >= first && days.is_none_or(|days| days.has(*day, first));
    let when = |day: i64| DAY * day + time;
    let day = (after - time).div_euclid(DAY);
    // The last one that has been, for whatever it repeats, and the next one.
    let (before, following) = match days {
        None => (
            (start <= after).then_some(start),
            (start > after).then_some(start),
        ),
        Some(_) => {
            let from = (day + 1).max(first);
            let next = (from..from + LONGEST).find(fires).map(when);
            let oldest = first.max(day - LONGEST);
            ((oldest..=day).rev().find(fires).map(when), next)
        }
    };
    let repeated = before
        .filter(|_| repetition.interval > 0)
        .and_then(|before| {
            let count = (after - before) / repetition.interval + 1;
            let since = count * repetition.interval;
            let is_in = repetition.duration.is_none_or(|duration| since < duration);
            is_in.then_some(before + since)
        });
    let found = [repeated, following].into_iter().flatten().min()?;
    end.is_none_or(|end| found <= end).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(text: &str) -> i64 {
        parse_date(text, 0).unwrap()
    }

    fn times(start: &str, days: Option<Days>, repetition: Repetition, count: usize) -> Vec<String> {
        let start = date(start);
        let mut after = start - 1;
        let mut found = Vec::new();
        while let Some(at) = next(start, None, days.as_ref(), &repetition, after) {
            found.push(write_date(at)[..16].replace('T', " "));
            after = at;
            if found.len() == count {
                break;
            }
        }
        found
    }

    #[test]
    fn dates_and_spans() {
        for text in [
            "1970-01-01T00:00:00",
            "2024-02-29T23:59:59",
            "2100-03-01T00:00:01",
        ] {
            assert_eq!(write_date(date(text)), text);
        }
        assert_eq!(date("1970-01-02T00:00:00"), DAY);
        assert_eq!(week_day(day_number(2026, 12, 31)), 4);
        assert_eq!(
            parse_date("2026-01-01T10:00:00Z", 3600),
            Some(date("2026-01-01T11:00:00"))
        );
        let other = parse_date("2026-01-01T10:00:00.5+02:00", 3600);
        assert_eq!(other, Some(date("2026-01-01T09:00:00")));
        for wrong in [
            "2026-02-30T00:00:00",
            "2026-13-01",
            "x",
            "2026-01-01T25:00:00",
        ] {
            assert_eq!(parse_date(wrong, 0), None);
        }
        assert_eq!(parse_span("P1DT2H30M5S"), Some(DAY + 9005));
        assert_eq!(parse_span("PT5"), None);
        assert_eq!(parse_span("P"), None);
        for span in [0, 60, 3600, 5400, DAY, 3 * DAY + 61] {
            assert_eq!(parse_span(&write_span(span)), Some(span));
        }
    }

    #[test]
    fn by_days() {
        let none = Repetition::default;
        let start = "2026-12-30T09:00:00";
        assert_eq!(times(start, None, none(), 9), ["2026-12-30 09:00"]);
        assert_eq!(
            times(start, Some(Days::Every(2)), none(), 3),
            ["2026-12-30 09:00", "2027-01-01 09:00", "2027-01-03 09:00"]
        );
        // Mondays and Wednesdays, every two weeks: that day is a Wednesday.
        let weeks = Days::Weeks {
            interval: 2,
            days: 0b1010,
        };
        assert_eq!(
            times(start, Some(weeks), none(), 3),
            ["2026-12-30 09:00", "2027-01-11 09:00", "2027-01-13 09:00"]
        );
        let last = Days::Month {
            months: 0b11,
            days: 1 << 31 | 1 << 28,
        };
        assert_eq!(
            times(start, Some(last), none(), 4),
            [
                "2027-01-29 09:00",
                "2027-01-31 09:00",
                "2027-02-28 09:00",
                "2028-01-29 09:00"
            ]
        );
        // The first and the last Friday.
        let fridays = Days::MonthWeek {
            months: 0xFFF,
            weeks: 0b10001,
            days: 1 << 5,
        };
        assert_eq!(
            times(start, Some(fridays), none(), 3),
            ["2027-01-01 09:00", "2027-01-29 09:00", "2027-02-05 09:00"]
        );
        let leap = Days::Month {
            months: 0b10,
            days: 1 << 28,
        };
        assert_eq!(times(start, Some(leap), none(), 1), ["2028-02-29 09:00"]);
        let never = Days::Month { months: 0, days: 1 };
        assert!(times(start, Some(never), none(), 1).is_empty());
    }

    #[test]
    fn again_and_again() {
        let hours = Repetition {
            interval: 3600,
            duration: Some(2 * 3600 + 1),
            stops_at_end: false,
        };
        assert_eq!(
            times("2026-12-30T23:00:00", Some(Days::Every(1)), hours, 4),
            [
                "2026-12-30 23:00",
                "2026-12-31 00:00",
                "2026-12-31 01:00",
                "2026-12-31 23:00"
            ]
        );
        let forever = Repetition {
            interval: 60,
            ..Repetition::default()
        };
        let start = date("2020-01-01T00:00:30");
        let found = next(start, None, None, &forever, date("2026-01-01T00:00:00"));
        assert_eq!(found, Some(date("2026-01-01T00:00:30")));
        let end = Some(date("2025-01-01T00:00:00"));
        assert_eq!(
            next(start, end, None, &forever, date("2026-01-01T00:00:00")),
            None
        );
    }
}
