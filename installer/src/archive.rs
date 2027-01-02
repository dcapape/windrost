//! The tables as text files, the `.idt` ones, and joining a database with another.

use crate::database::{Cell, Column, Database, Row, Source, Table, kind};
use crate::encoding::{decode, encode};
use crate::summary::{Property, Summary, id};
use crate::view::create;
use crate::{Answer, error};
use std::fs;
use std::io;
use std::path::Path;

const SUMMARY: &str = "_SummaryInformation";
const PAGE: &str = "_ForceCodepage";

/// How the type of a column is written, as `MsiViewGetColumnInfo` gives it.
pub fn type_name(column: &Column) -> String {
    let size = column.kind & kind::SIZE;
    let (is_text, temporary) = (column.has(kind::TEXT), column.has(kind::TEMPORARY));
    let letter = match (is_text, column.is_stream()) {
        (_, true) if temporary => 'o',
        (_, true) => 'v',
        (true, _) if temporary => 'g',
        (true, _) if column.has(kind::LOCALIZABLE) => 'l',
        (true, _) => 's',
        _ if temporary => 'j',
        _ => 'i',
    };
    let letter = match column.has(kind::NULLABLE) {
        true => letter.to_ascii_uppercase(),
        false => letter,
    };
    format!("{letter}{size}")
}

fn type_from(name: &str) -> Option<u16> {
    let letter = name.chars().next()?;
    let size: u16 = name[letter.len_utf8()..].parse().ok()?;
    let size = if size > kind::SIZE { 0 } else { size };
    let kind = match letter.to_ascii_lowercase() {
        's' => kind::STRING | size,
        'l' => kind::STRING | kind::LOCALIZABLE | size,
        'g' => kind::STRING | kind::TEMPORARY | size,
        'v' | 'o' => kind::STREAM,
        'i' | 'j' if size <= 2 => kind::SHORT,
        'i' | 'j' => kind::LONG,
        _ => return None,
    };
    let nullable = if letter.is_uppercase() {
        kind::NULLABLE
    } else {
        0
    };
    Some(kind | nullable)
}

/// What cannot go in a line, and what is written for it.
const MARKS: [(char, char); 7] = [
    ('\0', '\x15'),
    ('\x08', '\x1B'),
    ('\t', '\x10'),
    ('\n', '\x19'),
    ('\x0C', '\x18'),
    ('\r', '\x11'),
    ('\x1A', '\x1A'),
];

fn marked(text: &str) -> String {
    let mark = |c| MARKS.iter().find(|(from, _)| *from == c).map_or(c, |m| m.1);
    text.chars().map(mark).collect()
}

fn unmarked(text: &str) -> String {
    let mark = |c| MARKS.iter().find(|(_, to)| *to == c).map_or(c, |m| m.0);
    text.chars().map(mark).collect()
}

/// A `FILETIME` as `2027/01/02 03:04:05`.
fn date_text(time: u64) -> String {
    const START: i64 = 584_694;
    let seconds = time / 10_000_000;
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Since 1601, in the calendar that starts the years in March.
    let days = days + START;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + (month <= 2) as i64;
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}/{month:02}/{day:02} {hour:02}:{minute:02}:{second:02}")
}

fn date_from(text: &str) -> Option<u64> {
    const START: i64 = 584_694;
    let parts: Vec<i64> = text
        .split(['/', ' ', ':'])
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    let [year, month, day, hour, minute, second] = parts[..] else {
        return None;
    };
    let (year, month) = match month {
        1 | 2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let of_year = (153 * month + 2) / 5 + day - 1;
    let days = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let seconds = (days + of_year - START) * 86_400 + hour * 3600 + minute * 60 + second;
    u64::try_from(seconds).ok()?.checked_mul(10_000_000)
}

/// One of the summary from the text with which a transform or an `.idt` gives it.
pub fn summary_property(number: u32, text: &str) -> Option<Property> {
    Some(match number {
        id::CODEPAGE => Property::Short(text.parse::<i32>().ok()? as i16),
        10..=13 => Property::Time(date_from(text)?),
        id::PAGE_COUNT..=id::CHARACTER_COUNT | id::LAST => Property::Int(text.parse().ok()?),
        _ => Property::Text(text.into()),
    })
}

/// Writes a table. What its files have inside goes in a folder with its name.
pub fn export(database: &Database, name: &str, folder: &Path, file: &Path) -> Answer {
    let failed = |_: io::Error| error::FUNCTION_FAILED;
    let mut lines = Vec::new();
    if name == SUMMARY {
        lines.extend(["PropertyId\tValue", "i2\tl255"].map(String::from));
        lines.push(format!("{SUMMARY}\tPropertyId"));
        for (number, property) in &database.summary.0 {
            let value = match property {
                Property::Short(value) => (*value as u16).to_string(),
                Property::Int(value) => value.to_string(),
                Property::Text(text) => marked(text),
                Property::Time(time) => date_text(*time),
            };
            lines.push(format!("{number}\t{value}"));
        }
    } else if name == PAGE {
        lines.extend([String::new(), String::new()]);
        lines.push(format!("{}\t{PAGE}", database.page));
    } else {
        let table = database.table(name)?;
        let kept = |column: &&Column| !column.has(kind::TEMPORARY);
        let columns: Vec<&Column> = table.columns.iter().filter(kept).collect();
        let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
        let types: Vec<String> = columns.iter().map(|column| type_name(column)).collect();
        let keys = columns.iter().filter(|column| column.has(kind::KEY));
        let keys: Vec<&str> = keys.map(|column| column.name.as_str()).collect();
        lines.extend([names.join("\t"), types.join("\t")]);
        let mut rows = Vec::new();
        for row in table.rows.iter().filter(|row| !row.is_temporary) {
            let mut values = Vec::new();
            for (column, cell) in table.columns.iter().zip(&row.cells) {
                if !kept(&column) {
                    continue;
                }
                values.push(match cell {
                    Cell::Stream(source) => {
                        let stream = table.stream_of(&row.cells);
                        let own = stream.strip_prefix(&format!("{name}."));
                        let own = format!("{}.ibd", own.unwrap_or(&stream));
                        let inside = folder.join(name);
                        fs::create_dir_all(&inside).map_err(failed)?;
                        let data = source.read().map_err(failed)?;
                        fs::write(inside.join(&own), data).map_err(failed)?;
                        own
                    }
                    cell => marked(&cell.show()),
                });
            }
            rows.push(values.join("\t"));
        }
        let is_plain = rows.iter().all(|row| row.is_ascii());
        let page = match is_plain {
            true => String::new(),
            false => format!(
                "{}\t",
                if database.page == 0 {
                    1252
                } else {
                    database.page
                }
            ),
        };
        lines.push(format!("{page}{name}\t{}", keys.join("\t")));
        lines.extend(rows);
    }
    let text = lines.join("\r\n") + "\r\n";
    let page = match name {
        SUMMARY => database.summary.page(),
        _ => database.page,
    };
    fs::write(folder.join(file), encode(page, &text)).map_err(failed)
}

/// Reads a table, in the place of the one that there is.
pub fn import(database: &mut Database, folder: &Path, file: &Path) -> Answer {
    let failed = error::FUNCTION_FAILED;
    let data = fs::read(folder.join(file)).map_err(|_| failed)?;
    let mut raw = data
        .split(|&byte| byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let (names, types) = (raw.next().ok_or(failed)?, raw.next().ok_or(failed)?);
    let keys = decode(0, raw.next().ok_or(failed)?);
    let mut keys: Vec<&str> = keys.split('\t').collect();
    // In front it may say the page of the texts.
    let page = keys[0].parse::<u32>().ok().filter(|_| keys.len() > 1);
    if page.is_some() {
        keys.remove(0);
    }
    let name = keys.remove(0);
    if name == PAGE {
        database.page = page.ok_or(failed)?;
        database.is_changed = true;
        return Ok(());
    }
    if let Some(page) = page.filter(|&page| page != database.page) {
        // A neutral database takes that of the first one that has one.
        if database.page != 0 {
            return Err(failed);
        }
        database.page = page;
    }
    let lines = raw.filter(|line| !line.is_empty());
    let lines: Vec<String> = lines
        .map(|line| decode(page.unwrap_or(database.page), line))
        .collect();
    if name == SUMMARY {
        let mut summary = Summary::default();
        for line in &lines {
            let (number, value) = line.split_once('\t').ok_or(failed)?;
            let number = number.parse().map_err(|_| failed)?;
            let value = summary_property(number, &unmarked(value)).ok_or(failed)?;
            summary.0.insert(number, value);
        }
        database.summary = summary;
        database.is_changed = true;
        return Ok(());
    }
    let (names, types) = (decode(0, names), decode(0, types));
    let mut columns = Vec::new();
    for (column, kind) in names.split('\t').zip(types.split('\t')) {
        let mut column = Column::new(column, type_from(kind).ok_or(failed)?);
        if keys.contains(&column.name.as_str()) {
            column.kind |= kind::KEY;
        }
        columns.push(column);
    }
    let old = database.tables.remove(name);
    let result = (|| {
        create(database, name, &columns, false)?;
        for line in &lines {
            let mut cells = Vec::new();
            for (column, value) in columns.iter().zip(line.split('\t')) {
                cells.push(match column.is_stream() && !value.is_empty() {
                    true => {
                        let data = fs::read(folder.join(name).join(value));
                        Cell::Stream(Source::new(data.map_err(|_| failed)?))
                    }
                    false => Cell::text(&unmarked(value)),
                });
            }
            cells.resize(columns.len(), Cell::Null);
            database.insert(name, &cells, false)?;
        }
        Ok(())
    })();
    if result.is_err() {
        database.tables.remove(name);
        if let Some(old) = old {
            database.tables.insert(name.into(), old);
        }
    }
    result
}

/// Two rows from different databases, also by what their files have inside.
fn is_same(a: &[Cell], b: &[Cell]) -> bool {
    a.iter().zip(b).all(|pair| match pair {
        (Cell::Stream(a), Cell::Stream(b)) => same_data(a, b),
        (a, b) => a == b,
    })
}

pub(crate) fn same_data(a: &Source, b: &Source) -> bool {
    a.len() == b.len() && matches!((a.read(), b.read()), (Ok(a), Ok(b)) if a == b)
}

/// Adds the tables and the rows of another one. What is different in both is not touched: how many
/// rows there are like that is noted in the table `notes`, if it has a name, and it fails.
pub fn merge(database: &mut Database, other: &Database, notes: &str) -> Answer {
    let mut conflicts: Vec<(String, i32)> = Vec::new();
    let is_kept = |row: &&Row| !row.is_temporary;
    let tables = || other.tables.values().filter(|table| !table.is_temporary);
    for table in tables() {
        // Nothing is changed if they cannot be joined.
        let Some(own) = database.tables.get(&table.name) else {
            continue;
        };
        let is_short = own.columns.len() > table.columns.len();
        let mut pairs = own.columns.iter().zip(&table.columns);
        let is_alike = |a: &Column, b: &Column| {
            a.name == b.name && (a.kind ^ b.kind) & !(kind::SIZE | kind::LOCALIZABLE) == 0
        };
        if is_short || !pairs.all(|(a, b)| is_alike(a, b)) {
            return Err(error::DATATYPE_MISMATCH);
        }
    }
    for table in tables() {
        let missing: Vec<Column> = match database.tables.get(&table.name) {
            Some(own) => table.columns[own.columns.len()..].to_vec(),
            None => {
                let new = Table::new(&table.name, table.columns.clone());
                database.tables.insert(table.name.clone(), new);
                Vec::new()
            }
        };
        let own = database.table_mut(&table.name)?;
        for column in missing {
            own.columns.push(column);
            for row in &mut own.rows {
                row.cells.push(Cell::Null);
            }
        }
        let mut count = 0;
        for row in table.rows.iter().filter(is_kept) {
            let own = database.table(&table.name)?;
            let found = own.find(&own.key(&row.cells));
            match found.and_then(|id| own.position(id)) {
                Some(at) if is_same(&own.rows[at].cells, &row.cells) => {}
                Some(_) => count += 1,
                None => _ = database.insert(&table.name, &row.cells, false)?,
            }
        }
        if count != 0 {
            conflicts.push((table.name.clone(), count));
        }
    }
    if conflicts.is_empty() {
        return Ok(());
    }
    if !notes.is_empty() {
        if !database.tables.contains_key(notes) {
            let columns = [
                Column::new("Table", kind::STRING | kind::KEY | 255),
                Column::new("NumRowMergeConflicts", kind::SHORT),
            ];
            create(database, notes, &columns, false)?;
        }
        for (name, count) in conflicts {
            let _ = database.insert(notes, &[Cell::text(&name), Cell::Int(count)], false);
        }
    }
    Err(error::FUNCTION_FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        // 01-01-1601 is zero, and 01-01-1970, what everyone knows.
        assert_eq!(date_text(0), "1601/01/01 00:00:00");
        assert_eq!(date_text(116_444_736_000_000_000), "1970/01/01 00:00:00");
        for text in ["2000/02/29 23:59:59", "2027/01/02 03:04:05"] {
            assert_eq!(date_text(date_from(text).unwrap()), text);
        }
    }
}
