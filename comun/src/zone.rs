//! Time zones like those of Windows: how far they are from universal time and when daylight saving
//! time starts and ends.
//!
//! The minutes of a zone (`bias`) are those that must be added to local time to get universal time:
//! east of Greenwich they are negative.
//!
//! The list of zones is in a text file that `cargo xtask` extracts from the Windows where windrost is
//! prepared (see `Entry`).

use crate::date::{Date, UNITS_PER_DAY, UNITS_PER_SECOND};

pub const UNITS_PER_MS: i64 = 10_000;
pub const UNITS_PER_MINUTE: i64 = 60 * UNITS_PER_SECOND;

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct SystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

/// 1 January 1601 was a Monday; Sunday is zero.
pub fn week_day(units: i64) -> u16 {
    (units.div_euclid(UNITS_PER_DAY) + 1).rem_euclid(7) as u16
}

impl SystemTime {
    pub fn from_units(units: i64) -> Self {
        let date = Date::from_units(units);
        Self {
            year: date.year as u16,
            month: date.month as u16,
            day_of_week: week_day(units),
            day: date.day as u16,
            hour: date.hour as u16,
            minute: date.minute as u16,
            second: date.second as u16,
            milliseconds: (units.rem_euclid(UNITS_PER_SECOND) / UNITS_PER_MS) as u16,
        }
    }

    /// `None` if it is not a date between the years 1601 and 30827. The day of the week is not
    /// looked at.
    pub fn to_units(self) -> Option<i64> {
        let date = Date {
            year: self.year as i64,
            month: self.month as i64,
            day: self.day as i64,
            hour: self.hour as i64,
            minute: self.minute as i64,
            second: self.second as i64,
        };
        let units = date.to_units();
        // A date that does not exist, such as 30 February, comes out converted into another one.
        let valid = (1601..=30827).contains(&date.year)
            && (1..=12).contains(&date.month)
            && self.milliseconds < 1000
            && Date::from_units(units) == date;
        valid.then_some(units + self.milliseconds as i64 * UNITS_PER_MS)
    }
}

/// What Windows says about the time change. Without a month, there is no change. With the year set
/// to zero it repeats every year: `day` is then which of the `day_of_week` days of the month it is,
/// and the fifth is the last one.
fn is_valid(change: &SystemTime) -> bool {
    if change.year != 0 {
        return change.to_units().is_some();
    }
    (1..=12).contains(&change.month)
        && (1..=5).contains(&change.day)
        && change.hour < 24
        && change.minute < 60
        && change.second < 60
        && change.milliseconds < 1000
}

/// When a change happens in that year, if there is one.
fn moment(change: &SystemTime, year: i64) -> Option<i64> {
    if change.year != 0 {
        return change.to_units().filter(|_| change.year as i64 == year);
    }
    let month = change.month as i64;
    let start_of = |year, month| {
        let first = Date {
            year,
            month,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        first.to_units()
    };
    let first = start_of(year, month);
    let next = match month {
        12 => start_of(year + 1, 1),
        _ => start_of(year, month + 1),
    };
    let ahead = (change.day_of_week as i64 + 7 - week_day(first) as i64) % 7;
    let mut day = first + (ahead + (change.day as i64 - 1) * 7) * UNITS_PER_DAY;
    while day >= next {
        day -= 7 * UNITS_PER_DAY;
    }
    let seconds = change.hour as i64 * 3600 + change.minute as i64 * 60 + change.second as i64;
    Some(day + seconds * UNITS_PER_SECOND + change.milliseconds as i64 * UNITS_PER_MS)
}

/// The offsets and time changes of a zone, without its names.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rule {
    /// In minutes.
    pub bias: i32,
    /// When standard time starts, in daylight saving time.
    pub standard: SystemTime,
    /// What is added to `bias` in winter, almost always zero.
    pub standard_bias: i32,
    /// When daylight saving time starts, in standard time.
    pub daylight: SystemTime,
    pub daylight_bias: i32,
}

/// A badly described zone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Invalid;

impl Rule {
    /// Is there daylight saving time?
    pub fn has_daylight(&self) -> bool {
        self.standard.month != 0 && self.daylight.month != 0
    }

    /// Minutes of difference from universal time in summer or in winter.
    pub fn bias_in(&self, daylight: bool) -> i64 {
        // Windows does not look at the other two if there are no time changes.
        let extra = match (self.has_daylight(), daylight) {
            (false, _) => 0,
            (true, false) => self.standard_bias,
            (true, true) => self.daylight_bias,
        };
        self.bias as i64 + extra as i64
    }

    /// When daylight saving time and standard time start in that year. Each one, in the local time
    /// that clocks show just before the change.
    pub fn changes(&self, year: i64) -> Result<Option<(i64, i64)>, Invalid> {
        if !self.has_daylight() {
            return Ok(None);
        }
        if !is_valid(&self.standard) || !is_valid(&self.daylight) {
            return Err(Invalid);
        }
        Ok(moment(&self.daylight, year).zip(moment(&self.standard, year)))
    }

    /// Whether it is summer time at a moment in universal time.
    pub fn is_daylight(&self, universal: i64) -> Result<bool, Invalid> {
        let (summer, winter) = (self.bias_in(true), self.bias_in(false));
        // The year that counts is the one the clocks show.
        let year = Date::from_units(universal - winter * UNITS_PER_MINUTE).year;
        let changes = self.changes(year)?;
        Ok(changes.is_some_and(|(start, end)| {
            let start = start + winter * UNITS_PER_MINUTE;
            let end = end + summer * UNITS_PER_MINUTE;
            between(universal, start, end)
        }))
    }

    pub fn to_local(&self, universal: i64) -> Result<i64, Invalid> {
        let daylight = self.is_daylight(universal)?;
        Ok(universal - self.bias_in(daylight) * UNITS_PER_MINUTE)
    }

    /// The hour that repeats when summer time ends is taken as summer time, and so is the one
    /// skipped when it starts.
    pub fn to_universal(&self, local: i64) -> Result<i64, Invalid> {
        let changes = self.changes(Date::from_units(local).year)?;
        let daylight = changes.is_some_and(|(start, end)| between(local, start, end));
        Ok(local + self.bias_in(daylight) * UNITS_PER_MINUTE)
    }
}

/// Whether it is summer time at a moment of the year. In the south, summer time starts after it
/// ends.
pub fn between(time: i64, start: i64, end: i64) -> bool {
    if start < end {
        (start..end).contains(&time)
    } else {
        !(end..start).contains(&time)
    }
}

/// `TIME_ZONE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ZoneInformation {
    pub bias: i32,
    pub standard_name: [u16; 32],
    pub standard: SystemTime,
    pub standard_bias: i32,
    pub daylight_name: [u16; 32],
    pub daylight: SystemTime,
    pub daylight_bias: i32,
}

/// `DYNAMIC_TIME_ZONE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DynamicZone {
    pub zone: ZoneInformation,
    /// Name of the zone in the list.
    pub key: [u16; 128],
    /// Do not look at how it was in other years.
    pub fixed: u8,
}

const _: () = assert!(size_of::<ZoneInformation>() == 172 && size_of::<DynamicZone>() == 432);

impl ZoneInformation {
    pub const EMPTY: Self = Self {
        bias: 0,
        standard_name: [0; 32],
        standard: NO_CHANGE,
        standard_bias: 0,
        daylight_name: [0; 32],
        daylight: NO_CHANGE,
        daylight_bias: 0,
    };

    pub fn rule(&self) -> Rule {
        Rule {
            bias: self.bias,
            standard: self.standard,
            standard_bias: self.standard_bias,
            daylight: self.daylight,
            daylight_bias: self.daylight_bias,
        }
    }

    pub fn set_rule(&mut self, rule: &Rule) {
        self.bias = rule.bias;
        self.standard = rule.standard;
        self.standard_bias = rule.standard_bias;
        self.daylight = rule.daylight;
        self.daylight_bias = rule.daylight_bias;
    }
}

const NO_CHANGE: SystemTime = SystemTime {
    year: 0,
    month: 0,
    day_of_week: 0,
    day: 0,
    hour: 0,
    minute: 0,
    second: 0,
    milliseconds: 0,
};

/// Copies a text with its null. What does not fit is lost.
fn put_name(target: &mut [u16], text: impl Iterator<Item = u16>) {
    let last = target.len() - 1;
    target.fill(0);
    for (target, unit) in target[..last].iter_mut().zip(text) {
        *target = unit;
    }
}

/// Up to the null, if there is one.
pub fn until_null(text: &[u16]) -> &[u16] {
    let end = text.iter().position(|&unit| unit == 0);
    &text[..end.unwrap_or(text.len())]
}

/// Where the list of zones is installed.
pub const FILE: &str = r"C:\Windows\System32\zonas.txt";

/// A zone in the list, which is several lines with the fields separated by tabs:
///
/// ```text
/// Eastern Standard Time ⇥ (UTC-05:00) Hora del este ⇥ 300 0 11 0 1 2 0 0 0 0 0 3 0 2 2 0 0 0 -60
/// ⇥ 0 ⇥ 300 0 10 0 5 2 …       since when a rule that is no longer the current one applied
/// ⇥ 2007 ⇥ 300 0 11 0 1 2 …
/// ```
///
/// The numbers of a rule are those of `Rule`, in the same order. The first zone is that of the
/// machine where windrost was prepared, and the rest are in alphabetical order.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    /// The name by which programs know it.
    pub key: &'a str,
    /// As Windows describes it, in the language of the machine that prepared windrost.
    pub display: &'a str,
    pub rule: Rule,
    /// The lines of other years.
    years: &'a str,
}

fn parse_rule(text: &str) -> Option<Rule> {
    let mut numbers = [0; 19];
    let mut fields = text.split(' ');
    for number in &mut numbers {
        *number = fields.next()?.parse::<i32>().ok()?;
    }
    let change = |at: usize| SystemTime {
        year: numbers[at] as u16,
        month: numbers[at + 1] as u16,
        day_of_week: numbers[at + 2] as u16,
        day: numbers[at + 3] as u16,
        hour: numbers[at + 4] as u16,
        minute: numbers[at + 5] as u16,
        second: numbers[at + 6] as u16,
        milliseconds: numbers[at + 7] as u16,
    };
    Some(Rule {
        bias: numbers[0],
        standard: change(1),
        standard_bias: numbers[9],
        daylight: change(10),
        daylight_bias: numbers[18],
    })
}

/// The zones in the list, in their order.
pub fn entries(text: &str) -> impl Iterator<Item = Entry<'_>> {
    let mut rest = text;
    core::iter::from_fn(move || {
        let (first, after) = rest.split_once('\n')?;
        let mut fields = first.split('\t');
        let (key, display) = (fields.next()?, fields.next()?);
        let rule = parse_rule(fields.next()?)?;
        // Its own are the ones that start with a tab.
        let size: usize = after
            .split_inclusive('\n')
            .take_while(|line| line.starts_with('\t'))
            .map(str::len)
            .sum();
        let (years, next) = after.split_at(size);
        rest = next;
        Some(Entry {
            key,
            display,
            rule,
            years,
        })
    })
}

impl Entry<'_> {
    /// The rules of other years and the year from which each one applied, in order.
    fn past(&self) -> impl DoubleEndedIterator<Item = (u16, Rule)> {
        self.years.lines().filter_map(|line| {
            let (year, rule) = line.strip_prefix('\t')?.split_once('\t')?;
            Some((year.parse().ok()?, parse_rule(rule)?))
        })
    }

    /// Whether it has different rules depending on the year.
    pub fn changes_with_years(&self) -> bool {
        !self.years.is_empty()
    }

    /// First and last year with a rule of its own. Before and after, theirs apply.
    pub fn years(&self) -> Option<(u16, u16)> {
        Some((self.past().next()?.0, self.past().next_back()?.0))
    }

    pub fn rule_in(&self, year: u16) -> Rule {
        let last = self.past().rfind(|&(first, _)| first <= year);
        let found = last.or_else(|| self.past().next());
        found.map_or(self.rule, |(_, rule)| rule)
    }

    /// What Windows tells about a zone, with the rule it is given. The names are the English ones,
    /// like the rest of the texts of windrost, and come from that of the zone.
    pub fn describe(&self, rule: &Rule) -> DynamicZone {
        let mut zone = ZoneInformation::EMPTY;
        zone.set_rule(rule);
        let (standard, daylight) = match self.key.split_once("Standard Time") {
            _ if self.key == "UTC" => (["Coordinated Universal Time", ""], None),
            Some((place, "")) => ([self.key, ""], Some([place, "Daylight Time"])),
            _ => ([self.key, ""], None),
        };
        let put = |target: &mut [u16], parts: [&str; 2]| {
            put_name(target, parts.iter().flat_map(|part| part.encode_utf16()));
        };
        put(&mut zone.standard_name, standard);
        put(&mut zone.daylight_name, daylight.unwrap_or(standard));
        let mut key = [0; 128];
        put_name(&mut key, self.key.encode_utf16());
        DynamicZone {
            zone,
            key,
            fixed: 0,
        }
    }
}
