//! What is checked of a row with the table `_Validation`, which says what each column admits.

use crate::database::{Cell, Database, kind};
use crate::expression;

/// `MSIDBERROR`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    DuplicateKey = 1,
    Required = 2,
    BadLink = 3,
    Overflow = 4,
    Underflow = 5,
    NotInSet = 6,
    BadVersion = 7,
    BadCase = 8,
    BadGuid = 9,
    BadIdentifier = 11,
    BadLanguage = 12,
    BadFileName = 13,
    BadCondition = 15,
    BadProperty = 21,
    MissingData = 22,
    BadCabinet = 26,
    StringOverflow = 28,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub fault: Fault,
    pub column: String,
}

pub fn is_identifier(text: &str) -> bool {
    let mut all = text.chars();
    all.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && all.all(|c| c.is_ascii_alphanumeric() || "_.".contains(c))
}

pub fn is_guid(text: &str) -> bool {
    text.len() == 38
        && text.bytes().enumerate().all(|(at, byte)| match at {
            0 => byte == b'{',
            37 => byte == b'}',
            9 | 14 | 19 | 24 => byte == b'-',
            _ => byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte),
        })
}

fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() <= 4 && parts.iter().all(|part| part.parse::<u16>().is_ok())
}

/// The short name, and the long one if there is one after a bar.
fn is_file_name(text: &str) -> bool {
    let is_wrong = |c: char| "\\/:*?\"<>".contains(c) || c < ' ';
    let (short, long) = match text.split_once('|') {
        Some((short, long)) => (short, Some(long)),
        None => (text, None),
    };
    let (name, extension) = short.split_once('.').unwrap_or((short, ""));
    let fits = (1..=8).contains(&name.len()) && extension.len() <= 3;
    fits && !short.contains(is_wrong)
        && long.is_none_or(|one| !one.is_empty() && !one.contains(is_wrong))
}

fn of_category(category: &str, text: &str) -> Option<Fault> {
    let when = |is_wrong: bool, fault| is_wrong.then_some(fault);
    let has_lower = text.chars().any(char::is_lowercase);
    match category.to_ascii_lowercase().as_str() {
        "guid" => when(!is_guid(text), Fault::BadGuid),
        "identifier" => when(!is_identifier(text), Fault::BadIdentifier),
        "property" => {
            let name = text.strip_prefix('%').unwrap_or(text);
            when(!is_identifier(name), Fault::BadProperty)
        }
        "uppercase" => when(has_lower, Fault::BadCase),
        "lowercase" => when(text.chars().any(char::is_uppercase), Fault::BadCase),
        "version" => when(!is_version(text), Fault::BadVersion),
        "language" => {
            let is_number = |one: &str| one.trim().parse::<u16>().is_ok();
            when(!text.split(',').all(is_number), Fault::BadLanguage)
        }
        "filename" => when(!is_file_name(text), Fault::BadFileName),
        "condition" => when(!expression::is_valid(text), Fault::BadCondition),
        "cabinet" => {
            let is_right = match text.strip_prefix('#') {
                Some(stream) => is_identifier(stream),
                None => is_file_name(text),
            };
            when(!is_right, Fault::BadCabinet)
        }
        _ => None,
    }
}

/// What `_Validation` says of a column, in the order of its columns.
fn rule(database: &Database, table: &str, column: &str) -> Option<Vec<Cell>> {
    let rules = database.tables.get("_Validation")?;
    let id = rules.find(&[Cell::text(table), Cell::text(column)])?;
    let cells = &rules.rows[rules.position(id)?].cells;
    (cells.len() >= 9).then(|| cells.clone())
}

fn has_row(database: &Database, table: &str, column: usize, cell: &Cell) -> bool {
    let Some(table) = database.tables.get(table) else {
        return false;
    };
    table
        .rows
        .iter()
        .any(|row| row.cells.get(column) == Some(cell))
}

/// `own` is the one that it already is, if it is one. `looked` says which columns count, and
/// `with_links`, whether what it names in other tables does too.
pub fn row(
    database: &Database,
    name: &str,
    cells: &[Cell],
    own: Option<u64>,
    with_links: bool,
    looked: &dyn Fn(usize) -> bool,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let Some(table) = database.tables.get(name) else {
        return problems;
    };
    for (at, (column, cell)) in table.columns.iter().zip(cells).enumerate() {
        if !looked(at) {
            continue;
        }
        let mut wrong = |fault| {
            let column = column.name.clone();
            problems.push(Problem { fault, column });
        };
        if with_links && at == 0 {
            let same = table.find(&table.key(cells));
            if same.is_some_and(|same| Some(same) != own) {
                wrong(Fault::DuplicateKey);
                continue;
            }
        }
        if cell.is_null() {
            if !column.has(kind::NULLABLE) {
                wrong(Fault::Required);
            }
            continue;
        }
        let size = (column.kind & kind::SIZE) as usize;
        if column.is_text() && size != 0 && cell.show().chars().count() > size {
            wrong(Fault::StringOverflow);
            continue;
        }
        let Some(rule) = rule(database, name, &column.name) else {
            continue;
        };
        let text = cell.show();
        if let (Some(number), false) = (cell.as_number(), column.is_text()) {
            if rule[3].as_number().is_some_and(|least| number < least) {
                wrong(Fault::Underflow);
                continue;
            }
            // Without the highest one, it can only be the lowest.
            if rule[4].as_number().is_some_and(|most| number > most) {
                wrong(Fault::Overflow);
                continue;
            }
        }
        let set = rule[8].show();
        let is_in_set = set.split(';').any(|one| one.trim() == text);
        if !set.is_empty() && is_in_set {
            continue;
        }
        if let (true, false, false) = (with_links, rule[5].is_null(), column.is_stream()) {
            let key = rule[6].as_number().unwrap_or(1).max(1) as usize - 1;
            let tables = rule[5].show();
            if !tables
                .split(';')
                .any(|one| has_row(database, one, key, cell))
            {
                wrong(Fault::BadLink);
                continue;
            }
        }
        if !set.is_empty() {
            wrong(Fault::NotInSet);
        } else if let Some(fault) = of_category(&rule[7].show(), &text).filter(|_| column.is_text())
        {
            wrong(fault);
        }
    }
    problems
}

/// Which columns of other tables name a row that is going to be deleted.
pub fn deletion(database: &Database, name: &str, cells: &[Cell]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let Some(rules) = database.tables.get("_Validation") else {
        return problems;
    };
    for rule in rules.rows.iter().map(|row| &row.cells) {
        let Some(tables) = rule.get(5).and_then(Cell::as_text) else {
            continue;
        };
        if !tables.split(';').any(|one| one == name) {
            continue;
        }
        let key = rule[6].as_number().unwrap_or(1).max(1) as usize - 1;
        let Some(value) = cells.get(key) else {
            continue;
        };
        let (other, column) = (rule[0].show(), rule[1].show());
        let place = database
            .tables
            .get(&other)
            .and_then(|one| one.column(&column));
        if place.is_some_and(|place| has_row(database, &other, place, value)) {
            let fault = Fault::BadLink;
            problems.push(Problem { fault, column });
        }
    }
    problems
}
