//! Writing values with a format, as `Format` does in Visual Basic (`VarFormat`): `#,##0.00`,
//! `dd-mmm-yy`, `(@@@) @@@`, `Long Date`… The formats are written as in the United States, but what
//! comes out has the names, the separators and the order of the language of `language.rs`.

use crate::errors::put_text;
use crate::language::{self, Marks, with};
use crate::value::{self, Value};
use crate::variant::{follow, kind, kind_of, read};
use crate::{E_INVALIDARG, OVERFLOW, S_OK, dates, new_text};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::date::{Date, UNITS_PER_DAY};

type Result<T> = core::result::Result<T, i32>;

const BUFFER_TOO_SMALL: i32 = 0x8002_8016_u32 as i32;

/// How the caller counts weeks.
#[derive(Clone, Copy)]
struct Weeks {
    /// The first day, counting from Sunday, which is zero.
    first_day: i64,
    first_week: i32,
}

impl Weeks {
    fn new(first_day: i32, first_week: i32) -> Result<Self> {
        if !(0..=7).contains(&first_day) || !(0..=3).contains(&first_week) {
            return Err(E_INVALIDARG);
        }
        // With zero, those of the language, which counts the days from Monday.
        let first_day = match first_day {
            0 => (language::number(language::FIRST_DAY) as i64 + 1) % 7,
            _ => i64::from(first_day) - 1,
        };
        let first_week = match (first_week, language::number(language::FIRST_WEEK)) {
            (0, 1) => WHOLE,
            (0, 2) => FOUR_DAYS,
            _ => first_week,
        };
        Ok(Self {
            first_day,
            first_week,
        })
    }
}

/// Which week is the first one of the year: the first with four days, or the first whole one.
const FOUR_DAYS: i32 = 2;
const WHOLE: i32 = 3;

// --- Reading the format ---

/// A piece of the format.
enum Part {
    Literal(char),
    /// What separates the parts of a date or of a time, which depends on the language.
    Separator(char),
    /// A digit, which if missing becomes a zero (`0`) or nothing (`#`).
    Digit(bool),
    Point,
    /// An exponent: its letter, whether it always has a sign and its digits.
    Exponent(char, bool, usize),
    /// A part of the date and how many times its letter appears.
    Date(char, usize),
    /// Morning or afternoon, written like this.
    Half(&'static str, &'static str),
    /// As the language says.
    OwnHalf,
    /// A letter of the text, which if missing becomes a space (`@`) or nothing (`&`).
    Letter(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Nothing,
    Number,
    Date,
    Text,
}

#[derive(Default)]
struct Section {
    parts: Vec<Part>,
    /// Thousands have to be separated.
    grouped: bool,
    /// How many powers of ten to multiply by.
    scale: i32,
    lower: bool,
    upper: bool,
    from_left: bool,
}

struct Format {
    what: What,
    sections: Vec<Section>,
}

fn starts(rest: &[char], what: &str) -> bool {
    let mut wanted = what.chars();
    rest.len() >= what.len()
        && rest
            .iter()
            .zip(&mut wanted)
            .all(|(own, wanted)| own.eq_ignore_ascii_case(&wanted))
}

/// Removes from a section the pieces that no longer fit and records the thousands setting.
struct Reader {
    what: What,
    section: Section,
    /// Commas since the last digit of the integer part.
    commas: i32,
    has_point: bool,
    is_scientific: bool,
}

impl Reader {
    /// The commas after the last digit divide by a thousand.
    fn end_whole(&mut self) {
        self.section.scale -= 3 * core::mem::take(&mut self.commas);
    }

    fn literal(&mut self, letter: char) {
        self.section.parts.push(Part::Literal(letter));
    }

    /// Reads whatever is at the beginning and says how many letters it is.
    fn step(&mut self, rest: &[char]) -> usize {
        const HALVES: [(&str, &str, &str); 3] = [
            ("AM/PM", "AM", "PM"),
            ("AMPM", "AM", "PM"),
            ("A/P", "A", "P"),
        ];
        let letter = rest[0];
        let can_be = |what| self.what == What::Nothing || self.what == what;
        let (number, date, text) = (can_be(What::Number), can_be(What::Date), can_be(What::Text));
        let is_number = self.what == What::Number;
        let small = letter.to_ascii_lowercase();
        let run = rest
            .iter()
            .take_while(|one| one.eq_ignore_ascii_case(&small))
            .count();
        match small {
            '\\' => {
                if let Some(&next) = rest.get(1) {
                    self.literal(next);
                }
                return 2;
            }
            '"' => {
                let inside = rest[1..].iter().take_while(|&&one| one != '"');
                let count = inside.clone().count();
                inside.for_each(|&one| self.literal(one));
                return count + 2;
            }
            // Here there is no width to fill with the letter that follows.
            '*' => return 2,
            '0' | '#' if number => {
                self.what = What::Number;
                if self.commas > 0 && !self.has_point {
                    self.section.grouped = true;
                }
                self.commas = 0;
                self.section.parts.push(Part::Digit(letter == '0'));
            }
            '.' if number && !self.has_point && !self.is_scientific => {
                self.what = What::Number;
                self.end_whole();
                self.has_point = true;
                self.section.parts.push(Part::Point);
            }
            ',' if is_number => self.commas += !self.has_point as i32,
            '%' if is_number => {
                self.section.scale += 2;
                self.literal('%');
            }
            'e' if is_number && !self.is_scientific => {
                let zeros = rest.iter().skip(2).take_while(|&&one| one == '0').count();
                match rest.get(1) {
                    Some(&sign @ ('+' | '-')) if zeros > 0 => {
                        self.end_whole();
                        self.is_scientific = true;
                        let exponent = Part::Exponent(letter, sign == '+', zeros);
                        self.section.parts.push(exponent);
                        return 2 + zeros;
                    }
                    Some(_) => self.literal(letter),
                    None => {}
                }
            }
            '@' | '&' if text => {
                self.what = What::Text;
                self.section.parts.push(Part::Letter(letter == '@'));
            }
            '<' | '>' | '!' if text => {
                self.what = What::Text;
                match letter {
                    '<' => self.section.lower = true,
                    '>' => self.section.upper = true,
                    _ => self.section.from_left = true,
                }
            }
            'a' if date => {
                let found = HALVES.iter().find(|one| starts(rest, one.0));
                let Some((written, morning, evening)) = found else {
                    self.literal(letter);
                    return 1;
                };
                self.what = What::Date;
                let half = match (letter, *morning) {
                    _ if *written == "AMPM" => Part::OwnHalf,
                    ('a', "AM") => Part::Half("am", "pm"),
                    ('a', _) => Part::Half("a", "p"),
                    _ => Part::Half(morning, evening),
                };
                self.section.parts.push(half);
                return written.len();
            }
            'c' | 'd' | 'w' | 'm' | 'q' | 'y' | 'h' | 'n' | 's' if date => {
                self.what = What::Date;
                let count = match small {
                    'd' => run.min(6),
                    'm' => run.min(4),
                    'y' if run >= 4 => 4,
                    'w' | 'h' | 'n' | 's' | 'y' => run.min(2),
                    _ => 1,
                };
                self.section.parts.push(Part::Date(small, count));
                return count;
            }
            't' if date && run >= 5 => {
                self.what = What::Date;
                self.section.parts.push(Part::Date('t', 5));
                return 5;
            }
            '/' | ':' => self.section.parts.push(Part::Separator(letter)),
            _ => self.literal(letter),
        }
        1
    }
}

impl Format {
    fn read(text: &str) -> Self {
        let letters: Vec<char> = text.chars().collect();
        let mut sections = Vec::new();
        let mut reader = Reader {
            what: What::Nothing,
            section: Section::default(),
            commas: 0,
            has_point: false,
            is_scientific: false,
        };
        let mut at = 0;
        while at < letters.len() {
            if letters[at] == ';' {
                reader.end_whole();
                sections.push(core::mem::take(&mut reader.section));
                (reader.has_point, reader.is_scientific) = (false, false);
                at += 1;
                continue;
            }
            at += reader.step(&letters[at..]);
        }
        reader.end_whole();
        sections.push(reader.section);
        Self {
            what: reader.what,
            sections,
        }
    }

    /// The section there is for that case, if it says anything.
    fn section(&self, at: usize) -> Option<&Section> {
        self.sections.get(at).filter(|one| !one.parts.is_empty())
    }
}

// --- Numbers ---

/// The digits of a number and how many go before the decimal point, which can be outside them.
#[derive(Clone)]
struct Number {
    negative: bool,
    digits: Vec<u8>,
    whole: i32,
}

impl Number {
    fn new(text: &[u16]) -> Result<Self> {
        let (negative, digits, whole) = value::split(text)?;
        let digits = digits.trim_end_matches('0').as_bytes().to_vec();
        Ok(Self {
            negative: negative && !digits.is_empty(),
            digits,
            whole,
        })
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// Leaves it with at most that many digits. Halfway, it rounds up.
    fn keep(&mut self, count: i32) {
        let Ok(count) = usize::try_from(count) else {
            self.digits.clear();
            return;
        };
        if count >= self.digits.len() {
            return;
        }
        let goes_up = self.digits[count] >= b'5';
        self.digits.truncate(count);
        if goes_up {
            while let Some(b'9') = self.digits.last() {
                self.digits.pop();
            }
            match self.digits.last_mut() {
                Some(last) => *last += 1,
                None => {
                    self.digits.push(b'1');
                    self.whole += 1;
                }
            }
        }
        while let Some(b'0') = self.digits.last() {
            self.digits.pop();
        }
    }

    fn round(&mut self, decimals: usize) {
        self.keep(self.whole.saturating_add(decimals as i32));
    }

    /// The digit at a place: the negative ones are those after the decimal point.
    fn digit(&self, place: i32) -> Option<u8> {
        let at = self.whole - 1 - place;
        usize::try_from(at)
            .ok()
            .and_then(|at| self.digits.get(at))
            .copied()
    }
}

/// Writes a number in a section. Also says whether it ended up as zero.
fn write_number(section: &Section, number: &Number, marks: &Marks) -> (String, bool) {
    let mut number = number.clone();
    number.whole = number.whole.saturating_add(section.scale);
    let parts = &section.parts;
    let point = parts.iter().position(|one| matches!(one, Part::Point));
    let point = point.unwrap_or(parts.len());
    let is_digit = |one: &&Part| matches!(one, Part::Digit(_));
    let places = parts[..point].iter().filter(is_digit).count();
    let decimals = parts[point..].iter().filter(is_digit).count();
    let scientific = parts.iter().any(|one| matches!(one, Part::Exponent(..)));
    let mut power = 0;
    if scientific {
        // The digits in front are always filled.
        if number.is_zero() {
            number.whole = places as i32;
        }
        number.keep((places + decimals) as i32);
        power = number.whole - places as i32;
        number.whole = places as i32;
        if number.is_zero() {
            power = 0;
        }
    } else if places + decimals > 0 {
        number.round(decimals);
    }
    if number.is_zero() {
        number.whole = 0;
    }

    // From the first zero on, all places are zeros.
    let first_zero = parts[..point]
        .iter()
        .filter(is_digit)
        .position(|one| matches!(one, Part::Digit(true)));
    let zeros = first_zero.map_or(0, |at| places - at) as i32;
    let written = if scientific {
        places as i32
    } else {
        zeros.max(number.whole).max(0)
    };
    let mut text = String::new();
    let whole_digit = |text: &mut String, place: i32| {
        if place < written {
            text.push(number.digit(place).unwrap_or(b'0') as char);
            if section.grouped && place > 0 && place % 3 == 0 {
                text.push_str(&marks.thousands);
            }
        }
    };
    let mut digits = parts[point..].iter().filter(is_digit).rev();
    let after_zero = digits.position(|one| matches!(one, Part::Digit(true)));
    let needed = after_zero.map_or(0, |at| (decimals - at) as i32);
    let (mut seen, mut after) = (0, 0);
    for (at, part) in parts.iter().enumerate() {
        match part {
            Part::Literal(letter) | Part::Separator(letter) => text.push(*letter),
            Part::Point => {
                // With no place in front, they go here.
                if places == 0 {
                    (0..written)
                        .rev()
                        .for_each(|place| whole_digit(&mut text, place));
                }
                text.push_str(&marks.decimal);
            }
            Part::Digit(_) if at < point => {
                let place = places as i32 - 1 - seen;
                // The extra ones all go in the first place.
                if seen == 0 {
                    (places as i32..written)
                        .rev()
                        .for_each(|place| whole_digit(&mut text, place));
                }
                whole_digit(&mut text, place);
                seen += 1;
            }
            Part::Digit(_) => {
                after += 1;
                let is_there = number.digits.len() as i32 - number.whole >= after;
                if is_there || after <= needed {
                    text.push(number.digit(-after).unwrap_or(b'0') as char);
                }
            }
            Part::Exponent(letter, always, count) => {
                text.push(*letter);
                match power < 0 {
                    true => text.push('-'),
                    false if *always => text.push('+'),
                    false => {}
                }
                text.push_str(&alloc::format!("{:0count$}", power.abs(), count = *count));
            }
            _ => {}
        }
    }
    let has_digits = places + decimals > 0;
    (text, has_digits && number.is_zero())
}

/// With the section that corresponds to its sign. What ends up as zero no longer has one.
fn with_number(format: &Format, number: &Number, marks: &Marks) -> String {
    let (text, is_zero) = write_number(&format.sections[0], number, marks);
    if number.is_zero() || is_zero {
        let zero = Number {
            negative: false,
            digits: Vec::new(),
            whole: 0,
        };
        let own = format
            .section(2)
            .map(|section| write_number(section, &zero, marks).0);
        return own.unwrap_or(text);
    }
    match format.section(1) {
        _ if !number.negative || text.is_empty() => text,
        Some(section) => write_number(section, number, marks).0,
        None => alloc::format!("-{text}"),
    }
}

// --- Fechas ---

struct Moment {
    date: Date,
    units: i64,
    value: f64,
}

/// The first moment of a year.
fn start_of(year: i64) -> i64 {
    Date {
        year,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    }
    .to_units()
    .div_euclid(UNITS_PER_DAY)
}

/// The weekday of a day, counting from the one taken as first.
fn week_day(day: i64, weeks: Weeks) -> i64 {
    // 1 January 1601 was a Monday.
    (day + 1 - weeks.first_day).rem_euclid(7)
}

/// Which week of the year it is.
fn week(day: i64, year: i64, weeks: Weeks) -> i64 {
    let start = start_of(year);
    let before = week_day(start, weeks);
    let first = match weeks.first_week {
        FOUR_DAYS if before <= 3 => start - before,
        FOUR_DAYS => start + 7 - before,
        WHOLE => start + (7 - before) % 7,
        _ => start - before,
    };
    if day < first {
        // It is still the last one of the previous year.
        return week(start - 1, year - 1, weeks);
    }
    let next = start_of(year + 1);
    if weeks.first_week == FOUR_DAYS
        && day >= next - week_day(next, weeks)
        && week_day(next, weeks) <= 3
    {
        return 1;
    }
    (day - first) / 7 + 1
}

impl Moment {
    fn new(value: f64) -> Result<Self> {
        let units = dates::units(value).ok_or(OVERFLOW)?;
        Ok(Self {
            date: Date::from_units(units),
            units,
            value,
        })
    }

    fn write(&self, section: &Section, weeks: Weeks) -> Result<String> {
        let Date {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } = self.date;
        let today = self.units.div_euclid(UNITS_PER_DAY);
        let has_half = section
            .parts
            .iter()
            .any(|one| matches!(one, Part::Half(..) | Part::OwnHalf));
        let mut text = String::new();
        // After the hour, `m` is the minutes.
        let mut last = ' ';
        for part in &section.parts {
            let (letter, count) = match part {
                Part::Literal(letter) => {
                    text.push(*letter);
                    continue;
                }
                Part::Separator(letter) => {
                    let kind = match letter {
                        '/' => language::DATE_SEPARATOR,
                        _ => language::TIME_SEPARATOR,
                    };
                    text.push_str(&language::text(kind));
                    continue;
                }
                Part::OwnHalf => {
                    text.push_str(&language::half(hour));
                    continue;
                }
                Part::Half(morning, evening) => {
                    text.push_str(if hour < 12 { morning } else { evening });
                    continue;
                }
                Part::Date('m', count @ (1 | 2)) if last == 'h' => ('n', *count),
                Part::Date(letter, count) => (*letter, *count),
                _ => continue,
            };
            last = letter;
            let own = |kind| language::write_date(self.units, &language::text(kind));
            let number = match (letter, count) {
                ('c', _) => {
                    text.push_str(&dates::text(self.value, 0)?);
                    continue;
                }
                ('t', _) => {
                    text.push_str(&own(language::LONG_TIME));
                    continue;
                }
                ('d', 3 | 4) => {
                    text.push_str(&language::day_name(today + 1, count == 3));
                    continue;
                }
                ('d', 5) => {
                    text.push_str(&own(language::SHORT_DATE));
                    continue;
                }
                ('d', 6) => {
                    text.push_str(&own(language::LONG_DATE));
                    continue;
                }
                ('m', 3 | 4) => {
                    text.push_str(&language::month_name(month, count == 3));
                    continue;
                }
                ('d', _) => day,
                ('m', _) => month,
                ('w', 1) => week_day(today, weeks) + 1,
                ('w', _) => {
                    text.push_str(&week(today, year, weeks).to_string());
                    continue;
                }
                ('q', _) => (month + 2) / 3,
                ('y', 1) => today - start_of(year) + 1,
                ('y', 2) => year % 100,
                ('y', _) => year,
                ('h', _) if has_half => (hour + 11) % 12 + 1,
                ('h', _) => hour,
                ('n', _) => minute,
                _ => second,
            };
            text.push_str(&alloc::format!("{number:0count$}"));
        }
        Ok(text)
    }
}

// --- Textos ---

fn write_text(section: &Section, text: &str) -> String {
    let text = match (section.lower, section.upper) {
        (true, false) => text.to_lowercase(),
        (false, true) => text.to_uppercase(),
        _ => text.into(),
    };
    let letters: Vec<char> = text.chars().collect();
    let places = section
        .parts
        .iter()
        .filter(|one| matches!(one, Part::Letter(_)))
        .count();
    // What is missing goes in front; or after, and then what is left over is lost at the front.
    let missing = places.saturating_sub(letters.len());
    let (skipped, mut blank) = match section.from_left {
        true => (letters.len().saturating_sub(places), 0),
        false => (0, missing),
    };
    let mut letters = letters.into_iter().skip(skipped);
    let mut written = String::new();
    for part in &section.parts {
        match part {
            Part::Literal(letter) | Part::Separator(letter) => written.push(*letter),
            Part::Letter(has_space) => {
                let next = match blank {
                    0 => letters.next(),
                    _ => {
                        blank -= 1;
                        None
                    }
                };
                match next {
                    Some(letter) => written.push(letter),
                    None if *has_space => written.push(' '),
                    None => {}
                }
            }
            _ => {}
        }
    }
    // The extra ones go at the end.
    if !section.from_left {
        written.extend(letters);
    }
    written
}

// --- Todo junto ---

/// A named format: what it means, or which two words it chooses.
fn named(name: &str) -> Option<(&'static str, Option<[&'static str; 2]>)> {
    const NAMES: [(&str, &str); 12] = [
        ("General Number", ""),
        ("Fixed", "0.00"),
        ("Standard", "#,##0.00"),
        ("Percent", "0.00%"),
        ("Scientific", "0.00E+00"),
        ("General Date", "c"),
        ("Long Date", "dddddd"),
        ("Medium Date", "dd-mmm-yy"),
        ("Short Date", "ddddd"),
        ("Long Time", "ttttt"),
        ("Medium Time", "hh:nn AM/PM"),
        ("Short Time", "hh:nn"),
    ];
    const WORDS: [(&str, [&str; 2]); 3] = [
        ("Yes/No", ["No", "Yes"]),
        ("True/False", ["False", "True"]),
        ("On/Off", ["Off", "On"]),
    ];
    let is_it = |one: &str| one.eq_ignore_ascii_case(name);
    let found = NAMES
        .iter()
        .find(|one| is_it(one.0))
        .map(|one| (one.1, None));
    let words = || {
        WORDS
            .iter()
            .find(|one| is_it(one.0))
            .map(|one| ("", Some(one.1)))
    };
    found.or_else(words)
}

/// The money one, which the language says how it is: positive and negative.
fn money_format() -> String {
    let (positive, negative) = language::money_pictures();
    let number = number_format(language::number(language::MONEY_DIGITS), true, true);
    let [positive, negative] = [positive, negative].map(|picture| money(picture, &number));
    alloc::format!("{positive};{negative}")
}

/// Puts a number and the symbol of the currency where a picture says.
fn money(picture: &str, number: &str) -> String {
    let symbol = alloc::format!("\"{}\"", language::text(language::CURRENCY));
    // One by one: the symbol can have an `n`.
    let mut text = String::new();
    for letter in picture.chars() {
        match letter {
            '$' => text.push_str(&symbol),
            'n' => text.push_str(number),
            _ => text.push(letter),
        }
    }
    text
}

fn number_format(decimals: usize, leading_zero: bool, grouped: bool) -> String {
    let mut wanted = String::from(if grouped { "#,##" } else { "#" });
    wanted.push(if leading_zero { '0' } else { '#' });
    if decimals > 0 {
        wanted.push('.');
        (0..decimals).for_each(|_| wanted.push('0'));
    }
    wanted
}

fn letters(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// `None` if nothing comes out, not even an empty text.
unsafe fn format(source: *const u8, wanted: &str, weeks: Weeks) -> Result<Option<String>> {
    let source = unsafe { follow(source) }?;
    let source = (&raw const source).cast::<u8>();
    let kind = unsafe { kind_of(source) };
    let is_named = !wanted.is_empty();
    let is_money = wanted.eq_ignore_ascii_case("Currency");
    let money = is_money.then(money_format);
    let marks = if is_money {
        Marks::money
    } else {
        Marks::numbers
    };
    let (wanted, words) = match &money {
        Some(format) => (&**format, None),
        None => named(wanted).unwrap_or((wanted, None)),
    };
    let format = Format::read(wanted);
    let is_empty = matches!(kind, kind::NULL | kind::EMPTY);
    if is_empty && format.what != What::Text {
        // A null value has its own section, and an empty date is the first one.
        return match (kind, format.what) {
            (kind::EMPTY, What::Date) => {
                Ok(Some(Moment::new(0.0)?.write(&format.sections[0], weeks)?))
            }
            (kind::NULL, What::Number | What::Nothing) => {
                let section = format.section(3);
                let zero = Number {
                    negative: false,
                    digits: Vec::new(),
                    whole: 0,
                };
                Ok(section.map(|section| write_number(section, &zero, &Marks::numbers()).0))
            }
            _ => Ok(None),
        };
    }
    let value = match is_empty {
        true => Value::Text(&[]),
        false => unsafe { read(source) }?,
    };
    let text = || value.text(true).map(|text| String::from_utf16_lossy(&text));
    let as_is = |text: String| Ok((!text.is_empty()).then_some(text));
    if let Some([no, yes]) = words {
        return match value.real().or_else(|_| value.date()) {
            Ok(number) => Ok(Some(if number == 0.0 { no } else { yes }.into())),
            Err(_) => as_is(text()?),
        };
    }
    if wanted.is_empty() {
        // The general number is always a number, if it can be one.
        return match (is_named, &value) {
            (true, Value::Bool(is)) => as_is(if *is { "-1" } else { "0" }.into()),
            (true, Value::Text(_)) => match value.real().or_else(|_| value.date()) {
                Ok(number) => as_is(shown(Value::Real(number))?),
                Err(_) => as_is(text()?),
            },
            (true, Value::Date(date)) => as_is(shown(Value::Real(*date))?),
            _ => as_is(text()?),
        };
    }
    match format.what {
        What::Text => {
            let text = text()?;
            match text.is_empty() {
                true => Ok(format.section(1).map(|section| write_text(section, ""))),
                false => Ok(Some(write_text(&format.sections[0], &text))),
            }
        }
        What::Date => {
            let date = match &value {
                Value::Text(_) => match value.date().or_else(|_| value.real()) {
                    Ok(date) => date,
                    Err(_) => return as_is(text()?),
                },
                value => value.real()?,
            };
            Moment::new(date)?
                .write(&format.sections[0], weeks)
                .map(Some)
        }
        What::Number | What::Nothing => {
            let number = match &value {
                Value::Date(date) => Number::new(&Value::Real(*date).text(false)?),
                Value::Bool(is) => Number::new(&letters(if *is { "-1" } else { "0" })),
                value => {
                    let own = value.text(false).and_then(|text| Number::new(&text));
                    own.or_else(|_| Number::new(&Value::Real(value.date()?).text(false)?))
                }
            };
            match number {
                Ok(number) => Ok(Some(with_number(&format, &number, &marks()))),
                Err(_) => as_is(text()?),
            }
        }
    }
}

fn shown(value: Value) -> Result<String> {
    value.text(true).map(|text| String::from_utf16_lossy(&text))
}

unsafe fn give(target: *mut *mut u16, text: Result<Option<String>>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        target.write(core::ptr::null_mut());
        match text {
            Ok(None) => S_OK,
            Ok(Some(text)) => put_text(target, new_text(&letters(&text))),
            Err(status) => status,
        }
    }
}

unsafe fn written(format: *const u16) -> String {
    String::from_utf16_lossy(unsafe { crate::text(format) })
}

pub unsafe extern "system" fn VarFormat(
    value: *const u8,
    wanted: *const u16,
    first_day: i32,
    first_week: i32,
    _flags: u32,
    target: *mut *mut u16,
) -> i32 {
    if value.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let weeks = Weeks::new(first_day, first_week);
        give(
            target,
            weeks.and_then(|weeks| format(value, &written(wanted), weeks)),
        )
    }
}

/// What is stored of an already parsed format: how many bytes it is, the first day and the first
/// week. The caller gives the text again.
type Tokens = [u8; 3];

pub unsafe extern "system" fn VarTokenizeFormatString(
    _format: *const u16,
    tokens: *mut u8,
    size: i32,
    first_day: i32,
    first_week: i32,
    _language: u32,
    needed: *mut i32,
) -> i32 {
    if tokens.is_null() || Weeks::new(first_day, first_week).is_err() {
        return E_INVALIDARG;
    }
    const SIZE: i32 = size_of::<Tokens>() as i32;
    unsafe {
        if !needed.is_null() {
            *needed = SIZE;
        }
        if size < SIZE {
            return BUFFER_TOO_SMALL;
        }
        let own = [SIZE as u8, first_day as u8, first_week as u8];
        tokens.cast::<Tokens>().write(own);
    }
    S_OK
}

pub unsafe extern "system" fn VarFormatFromTokens(
    value: *const u8,
    wanted: *const u16,
    tokens: *const u8,
    flags: u32,
    target: *mut *mut u16,
    language: u32,
) -> i32 {
    if tokens.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let [_, first_day, first_week] = tokens.cast::<Tokens>().read();
        let (first_day, first_week) = (first_day as i32, first_week as i32);
        with(language, || {
            VarFormat(value, wanted, first_day, first_week, flags, target)
        })
    }
}

pub unsafe extern "system" fn VarFormatDateTime(
    value: *const u8,
    which: i32,
    flags: u32,
    target: *mut *mut u16,
) -> i32 {
    const FORMATS: [&str; 5] = ["c", "dddddd", "ddddd", "ttttt", "hh:nn"];
    let Some(wanted) = usize::try_from(which).ok().and_then(|at| FORMATS.get(at)) else {
        return E_INVALIDARG;
    };
    let wanted: Vec<u16> = wanted.encode_utf16().chain([0]).collect();
    unsafe { VarFormat(value, wanted.as_ptr(), 0, 0, flags, target) }
}

/// What can be chosen when writing a number: with -2, the usual.
struct Style {
    decimals: i32,
    leading_zero: i32,
    parentheses: i32,
    grouped: i32,
}

/// What the number is.
#[derive(Clone, Copy, PartialEq)]
enum Styled {
    Number,
    Percent,
    Money,
}

unsafe fn styled(value: *const u8, style: Style, what: Styled, target: *mut *mut u16) -> i32 {
    const USUAL: i32 = -2;
    if value.is_null() || !(-1..=255).contains(&style.decimals) {
        return E_INVALIDARG;
    }
    let is_money = what == Styled::Money;
    let decimals = usize::try_from(style.decimals).unwrap_or_else(|_| {
        language::number(match is_money {
            true => language::MONEY_DIGITS,
            false => language::DIGITS,
        })
    });
    let leading_zero = match style.leading_zero {
        USUAL => language::number(language::LEADING_ZERO) != 0,
        given => given != 0,
    };
    let number = number_format(decimals, leading_zero, style.grouped != 0);
    // The negative one also ends up with the text of the positive one.
    let (positive, negative) = match what {
        Styled::Money => language::money_pictures(),
        _ => (
            "n",
            if language::number(language::NEGATIVE_ORDER) == 0 {
                "(n)"
            } else {
                "-n"
            },
        ),
    };
    let negative = match style.parentheses {
        USUAL => negative.into(),
        0 if !negative.starts_with('(') => negative.into(),
        0 => alloc::format!("-{positive}"),
        _ => alloc::format!("({positive})"),
    };
    let after = if what == Styled::Percent { "%" } else { "" };
    let wanted = alloc::format!("{number}{after}");
    let run = || {
        // What ends up as zero after rounding is no longer negative.
        let source = unsafe { follow(value) }?;
        let read = unsafe { read((&raw const source).cast()) }?;
        let mut number = Number::new(&read.text(false)?)?;
        let scale = Format::read(&wanted).sections[0].scale as usize;
        number.round(decimals + scale);
        let is_negative = core::mem::take(&mut number.negative) && !number.is_zero();
        let picture = if is_negative { &negative } else { positive };
        let format = Format::read(&match is_money {
            true => money(picture, &wanted),
            false => picture.replace('n', &wanted),
        });
        let marks = if is_money {
            Marks::money
        } else {
            Marks::numbers
        };
        Ok(Some(with_number(&format, &number, &marks())))
    };
    unsafe { give(target, run()) }
}

macro_rules! with_style {
    ($($name:ident = $what:expr;)*) => { $(
        #[allow(clippy::too_many_arguments)]
        pub unsafe extern "system" fn $name(
            value: *const u8,
            decimals: i32,
            leading_zero: i32,
            parentheses: i32,
            grouped: i32,
            _flags: u32,
            target: *mut *mut u16,
        ) -> i32 {
            let style = Style { decimals, leading_zero, parentheses, grouped };
            unsafe { styled(value, style, $what, target) }
        }
    )* };
}

with_style! {
    VarFormatNumber = Styled::Number;
    VarFormatPercent = Styled::Percent;
    VarFormatCurrency = Styled::Money;
}

pub unsafe extern "system" fn VarMonthName(
    month: i32,
    is_short: i32,
    _flags: u32,
    target: *mut *mut u16,
) -> i32 {
    match month {
        1..=12 => unsafe {
            give(
                target,
                Ok(Some(language::month_name(month.into(), is_short != 0))),
            )
        },
        _ => E_INVALIDARG,
    }
}

pub unsafe extern "system" fn VarWeekdayName(
    day: i32,
    is_short: i32,
    first_day: i32,
    _flags: u32,
    target: *mut *mut u16,
) -> i32 {
    match (day, Weeks::new(first_day, 0)) {
        (1..=7, Ok(weeks)) => {
            let day = (day as i64 - 1 + weeks.first_day) % 7;
            unsafe { give(target, Ok(Some(language::day_name(day, is_short != 0)))) }
        }
        _ => E_INVALIDARG,
    }
}
