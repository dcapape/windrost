//! The list of languages for dates and numbers, which is in a text file that `cargo xtask` extracts
//! from the Windows where windrost is prepared. Each one is a line, with its parts separated by tabs:
//! its name, its number in hexadecimal and its data, such as `1F=dd/MM/yyyy`. What is not there is
//! as in English. English and Spanish are not in the list: they are part of `kernel32`.
//!
//! The numbers of the data are those of Windows (`LOCALE_…`), and besides them the ones here.

/// Where it is installed.
pub const FILE: &str = r"C:\Windows\System32\idiomas.txt";

/// The formats there are for dates and times, plus what is asked for (`DATE_SHORTDATE`…).
pub const DATE_FORMATS: u32 = 0x2000;
pub const TIME_FORMATS: u32 = 0x2100;
/// What separates them.
pub const BETWEEN_FORMATS: char = '|';
/// The months when they go with a day, if they are different.
pub const GENITIVE_MONTHS: u32 = 0x3000;
/// The same with their short names.
pub const SHORT_GENITIVE_MONTHS: u32 = 0x3100;
/// What a calendar is asked for, plus its number (`CAL_…`).
pub const CALENDAR: u32 = 0x4000;

#[derive(PartialEq)]
pub struct Entry<'a> {
    pub name: &'a str,
    pub number: u32,
    data: &'a str,
}

pub fn entries(text: &str) -> impl Iterator<Item = Entry<'_>> {
    text.lines().filter_map(|line| {
        let mut parts = line.splitn(3, '\t');
        Some(Entry {
            name: parts.next()?,
            number: u32::from_str_radix(parts.next()?, 16).ok()?,
            data: parts.next()?,
        })
    })
}

impl<'a> Entry<'a> {
    pub fn get(&self, kind: u32) -> Option<&'a str> {
        self.data.split('\t').find_map(|part| {
            let (own, value) = part.split_once('=')?;
            (u32::from_str_radix(own, 16) == Ok(kind)).then_some(value)
        })
    }
}
