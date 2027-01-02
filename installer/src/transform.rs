//! The transforms, `.mst`: what has to be changed in a database to have another. Those of a patch are
//! the same, in storages inside it.
//!
//! Each table has a list of changes: two bytes that say what it is, and values like those of the
//! tables. Zero deletes the row with the key that follows. With the lowest bit, all the columns
//! follow, and the high byte says how many; without it, each bit is a column that changes, and the
//! key goes first.

use crate::archive::{same_data, summary_property};
use crate::database::{
    Cell, Column, Database, Form, POOL, Pool, Source, Storage, Strings, TEXTS, Table,
    columns_columns, kind, put, tables_columns,
};
use crate::encoding::{stored_name, stream_name};
use crate::summary::{Property, Summary, id};
use crate::view::create;
use crate::{Answer, error};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// What is forgiven when applying one (`MSITRANSFORM_ERROR`).
pub mod forgive {
    pub const ADD_ROW: u32 = 1;
    pub const DELETE_ROW: u32 = 2;
    pub const ADD_TABLE: u32 = 4;
    pub const DELETE_TABLE: u32 = 8;
    pub const UPDATE_ROW: u32 = 0x10;
    pub const CHANGE_PAGE: u32 = 0x20;
    /// It is not applied: what it would change is left in `_TransformView`.
    pub const VIEW: u32 = 0x100;
    pub const ALL: u32 = 0x3F;
}

/// What is checked before applying one (`MSITRANSFORM_VALIDATE`).
pub mod check {
    pub const LANGUAGE: u32 = 1;
    pub const PRODUCT: u32 = 2;
    pub const MAJOR: u32 = 8;
    pub const MINOR: u32 = 0x10;
    pub const UPDATE: u32 = 0x20;
    pub const LESS: u32 = 0x40;
    pub const LESS_OR_EQUAL: u32 = 0x80;
    pub const EQUAL: u32 = 0x100;
    pub const GREATER_OR_EQUAL: u32 = 0x200;
    pub const GREATER: u32 = 0x400;
    pub const UPGRADE_CODE: u32 = 0x800;
}

enum Edit {
    Delete(Vec<Cell>),
    Insert(Vec<Cell>),
    /// The key, and the columns with their new values.
    Update(Vec<Cell>, Vec<(usize, Cell)>),
}

// --- Making one ---

fn is_different(a: &Cell, b: &Cell) -> bool {
    match (a, b) {
        (Cell::Stream(a), Cell::Stream(b)) => !same_data(a, b),
        _ => a != b,
    }
}

fn edits(old: &Table, new: &Table) -> Vec<Edit> {
    /// With more, the bits of the changes do not fit.
    const MOST: usize = 16;
    let mut edits = Vec::new();
    for row in &old.rows {
        let key = old.key(&row.cells);
        if new.find(&key).is_none() {
            edits.push(Edit::Delete(key));
        }
    }
    for row in new.rows.iter().filter(|row| !row.is_temporary) {
        let key = new.key(&row.cells);
        let found = old.find(&key).and_then(|id| old.position(id));
        let Some(at) = found else {
            edits.push(Edit::Insert(row.cells.clone()));
            continue;
        };
        let before = &old.rows[at].cells;
        let changed = row.cells.iter().enumerate().filter(|(at, cell)| {
            let none = Cell::Null;
            is_different(before.get(*at).unwrap_or(&none), cell)
        });
        let changed: Vec<_> = changed.map(|(at, cell)| (at, cell.clone())).collect();
        if changed.is_empty() {
            continue;
        }
        edits.push(match new.columns.len() > MOST {
            true => Edit::Insert(row.cells.clone()),
            false => Edit::Update(key, changed),
        });
    }
    edits
}

type Streams = BTreeMap<String, Source>;

/// The values that are still to be written, once it is known how wide the texts are.
#[derive(Default)]
struct Writer {
    pool: Pool,
    tables: Vec<(String, Vec<Written>)>,
    streams: Streams,
}

enum Written {
    Mask(u16),
    Value(Column, u32),
}

impl Writer {
    fn add(&mut self, table: &Table, edits: &[Edit]) {
        let mut all = Vec::new();
        let keys = table.columns.iter().filter(|one| one.has(kind::KEY));
        let keys: Vec<&Column> = keys.collect();
        for edit in edits {
            let (mask, mut values): (u16, Vec<(&Column, &Cell)>) = match edit {
                Edit::Delete(key) => (0, keys.iter().copied().zip(key).collect()),
                Edit::Insert(cells) => {
                    let mask = (table.columns.len() as u16) << 8 | 1;
                    (mask, table.columns.iter().zip(cells).collect())
                }
                Edit::Update(key, changed) => {
                    let mask = changed.iter().fold(0, |mask, (at, _)| mask | 1 << at);
                    (mask, keys.iter().copied().zip(key).collect())
                }
            };
            if let Edit::Update(_, changed) = edit {
                let changed = changed.iter();
                values.extend(changed.map(|(at, cell)| (&table.columns[*at], cell)));
            }
            all.push(Written::Mask(mask));
            for (column, cell) in values {
                all.push(Written::Value(
                    column.clone(),
                    self.pool.value(column, cell),
                ));
                if let Cell::Stream(source) = cell {
                    let key = match edit {
                        Edit::Insert(cells) => table.key(cells),
                        Edit::Delete(key) | Edit::Update(key, _) => key.clone(),
                    };
                    let key = key.iter().map(Cell::show).collect::<Vec<_>>();
                    let name = format!("{}.{}", table.name, key.join("."));
                    self.streams.insert(name, source.clone());
                }
            }
        }
        if !all.is_empty() {
            self.tables.push((table.name.clone(), all));
        }
    }
}

/// What has to be changed in `old` to have `new`. `None` if they are the same.
pub fn generate(new: &Database, old: &Database) -> Option<Storage> {
    let mut writer = Writer::default();
    let is_kept = |table: &&Table| !table.is_temporary;
    let (mut tables, mut columns) = (Vec::new(), Vec::new());
    let describe = |table: &Table, from: usize, columns: &mut Vec<Edit>| {
        for (at, column) in table.columns.iter().enumerate().skip(from) {
            columns.push(Edit::Insert(vec![
                Cell::text(&table.name),
                Cell::Int(at as i32 + 1),
                Cell::text(&column.name),
                Cell::Int((column.kind as i16).into()),
            ]));
        }
    };
    let mut changes = Vec::new();
    for table in old.tables.values().filter(is_kept) {
        if !new.tables.contains_key(&table.name) {
            tables.push(Edit::Delete(vec![Cell::text(&table.name)]));
        }
    }
    for table in new.tables.values().filter(is_kept) {
        match old.tables.get(&table.name) {
            Some(before) => {
                describe(table, before.columns.len(), &mut columns);
                changes.push((table, edits(before, table)));
            }
            None => {
                tables.push(Edit::Insert(vec![Cell::text(&table.name)]));
                describe(table, 0, &mut columns);
                let empty = Table::new(&table.name, table.columns.clone());
                changes.push((table, edits(&empty, table)));
            }
        }
    }
    writer.add(&Table::new("_Tables", tables_columns()), &tables);
    writer.add(&Table::new("_Columns", columns_columns()), &columns);
    for (table, edits) in changes {
        writer.add(table, &edits);
    }
    let changed = |name: &String, source: &Source| {
        let before = old.streams.get(name);
        before.is_none_or(|before| !same_data(before, source))
    };
    for (name, source) in new.streams.iter().filter(|(name, one)| changed(name, one)) {
        writer.streams.insert(name.clone(), source.clone());
    }
    if writer.tables.is_empty() && writer.streams.is_empty() && new.page == old.page {
        return None;
    }
    let mut storage = Storage::default();
    let is_long = writer.pool.is_long();
    for (name, values) in &writer.tables {
        let mut data = Vec::new();
        for value in values {
            match value {
                Written::Mask(mask) => data.extend(mask.to_le_bytes()),
                Written::Value(column, value) => {
                    let width = match (column.is_text(), column.is_stream() || column.is_short()) {
                        (true, _) => 2 + is_long as usize,
                        (_, true) => 2,
                        _ => 4,
                    };
                    put(*value, width, &mut data);
                }
            }
        }
        storage.0.push((stored_name(name, true), Source::new(data)));
    }
    let [list, texts] = writer.pool.write(new.page);
    storage.0.push((stored_name(POOL, true), Source::new(list)));
    storage
        .0
        .push((stored_name(TEXTS, true), Source::new(texts)));
    for (name, source) in writer.streams {
        storage.0.push((stored_name(&name, false), source));
    }
    Some(storage)
}

pub fn property(database: &Database, name: &str) -> String {
    let find = || {
        let table = database.tables.get("Property")?;
        let at = table.position(table.find(&[Cell::text(name)])?)?;
        Some(table.rows[at].cells.get(1)?.show())
    };
    find().unwrap_or_default()
}

/// The summary that says which database it is for, and what it gives.
pub fn describe(new: &Database, old: &Database, forgiven: u32, checks: u32) -> Summary {
    let get = |database, name| property(database, name);
    let codes = format!(
        "{}{};{}{};{}",
        get(old, "ProductCode"),
        get(old, "ProductVersion"),
        get(new, "ProductCode"),
        get(new, "ProductVersion"),
        get(new, "UpgradeCode")
    );
    let mut summary = new.summary.clone();
    let flags = (forgiven & 0xFFFF | checks << 16) as i32;
    summary.0.insert(id::REVISION, Property::Text(codes));
    summary.0.insert(id::CHARACTER_COUNT, Property::Int(flags));
    let template = old.summary.text(id::TEMPLATE);
    if !template.is_empty() {
        let template = Property::Text(template.into());
        summary.0.insert(id::TEMPLATE, template);
    }
    // And after applying it.
    let template = new.summary.text(id::TEMPLATE);
    if !template.is_empty() {
        let template = Property::Text(template.into());
        summary.0.insert(id::LAST_AUTHOR, template);
    }
    summary
}

/// A transform with its summary, to be saved as a file.
pub fn file(path: &Path, storage: &Storage, summary: Summary) -> Database {
    let mut made = Database::new(path, Form::Transform);
    made.summary = summary;
    for (stored, source) in &storage.0 {
        made.raw.insert(stored.clone(), source.clone());
    }
    made
}

// --- Applying one ---

/// What is in a transform: its tables of changes, and the files.
struct Reader {
    strings: Strings,
    tables: HashMap<String, Vec<u8>>,
    streams: Streams,
}

impl Reader {
    fn new(storage: &Storage) -> Answer<Self> {
        let damaged = error::PACKAGE_INVALID;
        let (mut tables, mut streams) = (HashMap::new(), Streams::new());
        for (stored, source) in &storage.0 {
            let (name, is_table) = stream_name(stored);
            match is_table {
                true => _ = tables.insert(name, source.read().map_err(|_| damaged)?),
                false => _ = streams.insert(name, source.clone()),
            }
        }
        let none = Vec::new();
        let list = tables.get(POOL).ok_or(damaged)?;
        let texts = tables.get(TEXTS).unwrap_or(&none);
        let strings = Strings::read(list, texts).ok_or(damaged)?;
        Ok(Self {
            strings,
            tables,
            streams,
        })
    }

    fn edits(&self, table: &str, columns: &[Column]) -> Option<Vec<Edit>> {
        let Some(data) = self.tables.get(table) else {
            return Some(Vec::new());
        };
        let (mut edits, mut at) = (Vec::new(), 0);
        let value = |column: &Column, at: &mut usize| {
            let width = self.strings.width(column);
            let cell = self.strings.cell(column, data.get(*at..*at + width)?);
            *at += width;
            cell
        };
        while at < data.len() {
            let mask = u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?);
            at += 2;
            if mask & 1 != 0 {
                let mut cells = Vec::new();
                for column in columns.iter().take((mask >> 8) as usize) {
                    cells.push(value(column, &mut at)?);
                }
                cells.resize(columns.len(), Cell::Null);
                self.find_streams(table, columns, &cells.clone(), &mut cells);
                edits.push(Edit::Insert(cells));
                continue;
            }
            let mut key = Vec::new();
            for column in columns.iter().filter(|column| column.has(kind::KEY)) {
                key.push(value(column, &mut at)?);
            }
            if mask == 0 {
                edits.push(Edit::Delete(key));
                continue;
            }
            let mut changed = Vec::new();
            for (index, column) in columns.iter().enumerate().take(16) {
                if mask & 1 << index != 0 {
                    let mut cell = value(column, &mut at)?;
                    if column.is_stream() {
                        cell = self.stream(table, &key);
                    }
                    changed.push((index, cell));
                }
            }
            edits.push(Edit::Update(key, changed));
        }
        Some(edits)
    }

    fn stream(&self, table: &str, key: &[Cell]) -> Cell {
        let key: Vec<String> = key.iter().map(Cell::show).collect();
        let source = self.streams.get(&format!("{table}.{}", key.join(".")));
        source.map_or(Cell::Null, |source| Cell::Stream(source.clone()))
    }

    fn find_streams(&self, table: &str, columns: &[Column], row: &[Cell], cells: &mut [Cell]) {
        let keys = columns.iter().zip(row);
        let keys = keys.filter(|(column, _)| column.has(kind::KEY));
        let key: Vec<Cell> = keys.map(|(_, cell)| cell.clone()).collect();
        for (column, cell) in columns.iter().zip(cells) {
            if column.is_stream() && !cell.is_null() {
                *cell = self.stream(table, &key);
            }
        }
    }
}

/// Applies one, or none of it if it fails.
pub fn apply(database: &mut Database, storage: &Storage, forgiven: u32) -> Answer {
    let reader = Reader::new(storage)?;
    let mut new = database.clone();
    let mut seen = Vec::new();
    change(&mut new, &reader, forgiven, &mut seen)?;
    if forgiven & forgive::VIEW != 0 {
        return show(database, &seen);
    }
    new.is_changed = true;
    *database = new;
    Ok(())
}

/// What is changed, for `_TransformView`: the table, the column, the row, the new value and the old.
type Seen = Vec<[String; 5]>;

fn change(database: &mut Database, reader: &Reader, forgiven: u32, seen: &mut Seen) -> Answer {
    let damaged = error::PACKAGE_INVALID;
    let failed = |flag: u32| match forgiven & (flag | forgive::VIEW) != 0 {
        true => Ok(()),
        false => Err(error::FUNCTION_FAILED),
    };
    let row_name = |key: &[Cell]| {
        let key: Vec<String> = key.iter().map(Cell::show).collect();
        key.join("\t")
    };
    let mut note = |table: &str, column: &str, row: String, new: String, old: String| {
        seen.push([table.into(), column.into(), row, new, old]);
    };
    if reader.strings.page != 0 && reader.strings.page != database.page {
        if database.page != 0 {
            failed(forgive::CHANGE_PAGE)?;
        }
        database.page = reader.strings.page;
    }
    for edit in reader.edits("_Tables", &tables_columns()).ok_or(damaged)? {
        match edit {
            Edit::Delete(key) => {
                note(
                    &key[0].show(),
                    "DROP",
                    String::new(),
                    String::new(),
                    String::new(),
                );
                if database.tables.remove(&key[0].show()).is_none() {
                    failed(forgive::DELETE_TABLE)?;
                }
            }
            Edit::Insert(cells) => {
                let name = cells[0].show();
                note(&name, "CREATE", String::new(), String::new(), String::new());
                match database.tables.contains_key(&name) {
                    true => failed(forgive::ADD_TABLE)?,
                    false => {
                        let empty = Table::new(&name, Vec::new());
                        database.tables.insert(name, empty);
                    }
                }
            }
            Edit::Update(..) => return Err(damaged),
        }
    }
    let mut columns = reader
        .edits("_Columns", &columns_columns())
        .ok_or(damaged)?;
    columns.sort_by_key(|edit| match edit {
        Edit::Insert(cells) => cells[1].as_number(),
        _ => None,
    });
    for edit in columns {
        // Those of a deleted table go with it.
        let Edit::Insert(cells) = edit else { continue };
        let table = database.tables.get_mut(&cells[0].show()).ok_or(damaged)?;
        let kind = cells[3].as_number().ok_or(damaged)? as u16;
        let name = cells[2].show();
        if table.column(&name).is_none() {
            table.columns.push(Column::new(&name, kind));
            for row in &mut table.rows {
                row.cells.push(Cell::Null);
            }
        }
    }
    let own = [POOL, TEXTS, "_Tables", "_Columns"];
    let mut names: Vec<&String> = reader.tables.keys().collect();
    names.sort();
    for name in names
        .into_iter()
        .filter(|name| !own.contains(&name.as_str()))
    {
        let Some(table) = database.tables.get(name) else {
            failed(forgive::DELETE_TABLE)?;
            continue;
        };
        if table.columns.is_empty() {
            return Err(damaged);
        }
        let columns = table.columns.clone();
        for edit in reader.edits(name, &columns).ok_or(damaged)? {
            let table = database.table_mut(name)?;
            match edit {
                Edit::Delete(key) => {
                    note(name, "DELETE", row_name(&key), String::new(), String::new());
                    match table.find(&key) {
                        Some(id) => _ = table.remove(id),
                        None => failed(forgive::DELETE_ROW)?,
                    }
                }
                Edit::Insert(cells) => {
                    let key = table.key(&cells);
                    note(name, "INSERT", row_name(&key), String::new(), String::new());
                    for (column, cell) in columns.iter().zip(&cells) {
                        if !column.has(kind::KEY) && !cell.is_null() {
                            note(
                                name,
                                &column.name,
                                row_name(&key),
                                cell.show(),
                                String::new(),
                            );
                        }
                    }
                    match table.find(&key) {
                        Some(id) => {
                            // It is also how a row with many columns is changed.
                            if columns.len() <= 16 {
                                failed(forgive::ADD_ROW)?;
                            }
                            table.change(id, &cells)?;
                        }
                        None => _ = database.insert(name, &cells, false)?,
                    }
                }
                Edit::Update(key, changed) => {
                    let found = table.find(&key).and_then(|id| table.position(id));
                    let Some(at) = found else {
                        failed(forgive::UPDATE_ROW)?;
                        continue;
                    };
                    let (id, mut cells) = (table.rows[at].id, table.rows[at].cells.clone());
                    for (at, cell) in changed {
                        let column = &columns[at].name;
                        note(name, column, row_name(&key), cell.show(), cells[at].show());
                        cells[at] = cell;
                    }
                    table.change(id, &cells)?;
                }
            }
        }
    }
    // The files that are of no table.
    for (name, source) in &reader.streams {
        let table = name.split_once('.').map(|(table, _)| table);
        let is_of_table = table.and_then(|table| database.tables.get(table));
        let is_of_table = is_of_table.is_some_and(|one| one.columns.iter().any(Column::is_stream));
        if !is_of_table && !name.starts_with('\u{5}') {
            database.streams.insert(name.clone(), source.clone());
        }
    }
    Ok(())
}

fn show(database: &mut Database, seen: &Seen) -> Answer {
    const NAME: &str = "_TransformView";
    let text = kind::STRING | kind::NULLABLE | kind::TEMPORARY;
    if !database.tables.contains_key(NAME) {
        let columns = [
            Column::new("Table", text | kind::KEY),
            Column::new("Column", text | kind::KEY),
            Column::new("Row", text | kind::KEY),
            Column::new("Data", text),
            Column::new("Current", text),
        ];
        create(database, NAME, &columns, true)?;
    }
    for one in seen {
        let _ = database.insert(NAME, &one.each_ref().map(|text| Cell::text(text)), true);
    }
    Ok(())
}

/// A file with a transform: its summary and the rest.
pub fn open(path: &Path) -> Answer<(Summary, Storage)> {
    let file = Database::open(path).map_err(|_| error::OPEN_FAILED)?;
    if file.form == Form::Installer {
        return Err(error::OPEN_FAILED);
    }
    Ok((file.summary.clone(), file.contents()?))
}

fn version(text: &str) -> [u32; 3] {
    let mut parts = text.split('.').map(|part| part.trim().parse().unwrap_or(0));
    [0; 3].map(|_| parts.next().unwrap_or(0))
}

/// Whether one is for this database, by what its summary says.
pub fn is_for(database: &Database, summary: &Summary) -> bool {
    let checks = (summary.number(id::CHARACTER_COUNT).unwrap_or(0) as u32) >> 16;
    let codes = summary.text(id::REVISION);
    let mut codes = codes.split(';');
    let (old, _) = (codes.next().unwrap_or(""), codes.next());
    let family = codes.next().unwrap_or("");
    let (code, from) = old.split_at(old.find('}').map_or(0, |at| at + 1));
    let has = |flag: u32| checks & flag != 0;
    let own = property(database, "ProductVersion");
    let parts = match (has(check::UPDATE), has(check::MINOR), has(check::MAJOR)) {
        (true, ..) => 3,
        (_, true, _) => 2,
        (_, _, true) => 1,
        _ => 0,
    };
    let (own, from) = (version(&own), version(from));
    let order = own[..parts].cmp(&from[..parts]);
    let is_in_order = match () {
        _ if has(check::LESS) => order.is_lt(),
        _ if has(check::LESS_OR_EQUAL) => order.is_le(),
        _ if has(check::EQUAL) => order.is_eq(),
        _ if has(check::GREATER_OR_EQUAL) => order.is_ge(),
        _ if has(check::GREATER) => order.is_gt(),
        _ => true,
    };
    let language = property(database, "ProductLanguage");
    let template = summary.text(id::TEMPLATE);
    let languages = template.split_once(';').map_or("", |(_, rest)| rest);
    (!has(check::PRODUCT) || property(database, "ProductCode").eq_ignore_ascii_case(code))
        && (!has(check::UPGRADE_CODE)
            || property(database, "UpgradeCode").eq_ignore_ascii_case(family))
        && (!has(check::LANGUAGE) || languages.split(',').any(|one| one == language))
        && (parts == 0 || is_in_order)
}

/// What is changed in the summary when a database takes one.
pub fn summary_after(database: &mut Database, summary: &Summary) {
    let template = summary.text(id::LAST_AUTHOR);
    if template.contains(';')
        && let Some(property) = summary_property(id::TEMPLATE, template)
    {
        database.summary.0.insert(id::TEMPLATE, property);
    }
}
