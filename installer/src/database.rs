//! A package as a database: its tables are in memory, and the files that it carries are read from
//! the disk when they are asked for. Nothing is written until it is saved.

use crate::encoding::{decode, encode, stored_name, stream_name};
use crate::summary::{self, Property, Summary};
use crate::{Answer, error};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The type of a column, as it is kept in the package.
pub mod kind {
    pub const SIZE: u16 = 0xFF;
    pub const VALID: u16 = 0x100;
    pub const LOCALIZABLE: u16 = 0x200;
    /// Without it, a text is the contents of a file.
    pub const PLAIN: u16 = 0x400;
    pub const TEXT: u16 = 0x800;
    pub const NULLABLE: u16 = 0x1000;
    pub const KEY: u16 = 0x2000;
    pub const TEMPORARY: u16 = 0x4000;

    pub const SHORT: u16 = VALID | PLAIN | 2;
    pub const LONG: u16 = VALID | 4;
    pub const STREAM: u16 = VALID | TEXT;
    pub const STRING: u16 = VALID | TEXT | PLAIN;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub kind: u16,
}

impl Column {
    pub fn new(name: &str, kind: u16) -> Self {
        let name = name.into();
        Self { name, kind }
    }

    pub fn has(&self, flag: u16) -> bool {
        self.kind & flag != 0
    }

    pub fn is_stream(&self) -> bool {
        self.has(kind::TEXT) && !self.has(kind::PLAIN)
    }

    pub fn is_text(&self) -> bool {
        self.has(kind::TEXT) && self.has(kind::PLAIN)
    }

    pub fn is_short(&self) -> bool {
        !self.has(kind::TEXT) && self.kind & kind::SIZE <= 2
    }

    /// What it takes up in the file. `long` is whether the texts need three bytes.
    fn width(&self, long: bool) -> usize {
        match (self.is_text(), self.is_stream() || self.is_short()) {
            (true, _) => 2 + long as usize,
            (_, true) => 2,
            _ => 4,
        }
    }
}

/// Where the contents of a file of the package are.
#[derive(Clone)]
pub enum Source {
    /// In the package itself, with that path inside it.
    Kept(Arc<Container>, String),
    Memory(Arc<Vec<u8>>),
}

impl Source {
    pub fn new(data: Vec<u8>) -> Self {
        Self::Memory(Arc::new(data))
    }

    pub fn read(&self) -> io::Result<Vec<u8>> {
        match self {
            Self::Kept(container, path) => container.read(path),
            Self::Memory(data) => Ok(data.to_vec()),
        }
    }

    pub fn len(&self) -> u64 {
        match self {
            Self::Kept(container, path) => container.size(path),
            Self::Memory(data) => data.len() as u64,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone)]
pub enum Cell {
    Null,
    Int(i32),
    /// Never empty: that is `Null`.
    Text(Arc<str>),
    Stream(Source),
}

impl Cell {
    pub fn text(text: &str) -> Self {
        match text {
            "" => Self::Null,
            text => Self::Text(text.into()),
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// A text with a number is also one.
    pub fn as_number(&self) -> Option<i32> {
        match self {
            Self::Int(number) => Some(*number),
            Self::Text(text) => text.trim().parse().ok(),
            _ => None,
        }
    }

    /// As a text, whatever it is. Nothing for the contents of a file.
    pub fn show(&self) -> String {
        match self {
            Self::Int(number) => number.to_string(),
            Self::Text(text) => text.to_string(),
            Self::Null | Self::Stream(_) => String::new(),
        }
    }
}

impl std::fmt::Debug for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Null => f.write_str("-"),
            Self::Int(number) => write!(f, "{number}"),
            Self::Text(text) => write!(f, "{text:?}"),
            Self::Stream(source) => write!(f, "<{}>", source.len()),
        }
    }
}

/// Two files are only the same if they are the same one: their contents are not looked at.
impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Stream(Source::Memory(a)), Self::Stream(Source::Memory(b))) => Arc::ptr_eq(a, b),
            (Self::Stream(Source::Kept(a, x)), Self::Stream(Source::Kept(b, y))) => {
                Arc::ptr_eq(a, b) && x == y
            }
            _ => false,
        }
    }
}

impl Eq for Cell {}

impl Hash for Cell {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Null | Self::Stream(_) => 0.hash(state),
            Self::Int(number) => number.hash(state),
            Self::Text(text) => text.hash(state),
        }
    }
}

// --- The file ---

/// Reads ahead. The format library asks for sectors one at a time, which can be 512 bytes, and they
/// are almost always consecutive.
pub struct Ahead {
    file: File,
    data: Vec<u8>,
    /// Where the contents of `data` start.
    start: u64,
    at: u64,
}

impl Ahead {
    const SIZE: usize = 1 << 20;
    /// The first read at a new position, in case only that is wanted.
    const FIRST: usize = 1 << 14;

    fn new(file: File) -> Self {
        Self {
            file,
            data: Vec::new(),
            start: 0,
            at: 0,
        }
    }
}

impl Read for Ahead {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let end = self.start + self.data.len() as u64;
        if !(self.start..end).contains(&self.at) {
            let follows = self.at == end;
            self.data
                .resize(if follows { Self::SIZE } else { Self::FIRST }, 0);
            self.start = self.at;
            let read = self
                .file
                .seek(SeekFrom::Start(self.at))
                .and_then(|_| self.file.read(&mut self.data));
            self.data.truncate(*read.as_ref().unwrap_or(&0));
            read?;
        }
        let count = (&self.data[(self.at - self.start) as usize..]).read(buffer)?;
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Ahead {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.file.metadata()?.len().checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

pub type Stream = cfb::Stream<Ahead>;
type Compound = cfb::CompoundFile<Ahead>;

/// The open file of a package. When it is saved again, the new one takes its place here, and what
/// was going to be read from it is still found.
pub struct Container {
    path: PathBuf,
    file: Mutex<Option<Compound>>,
}

fn gone() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Container {
    fn open(path: &Path) -> io::Result<Arc<Self>> {
        let file = Compound::open(Ahead::new(File::open(path)?))?;
        Ok(Arc::new(Self {
            path: path.into(),
            file: Mutex::new(Some(file)),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Option<Compound>> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stream(&self, path: &str) -> io::Result<Stream> {
        self.lock().as_mut().ok_or_else(gone)?.open_stream(path)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        self.stream(path)?.read_to_end(&mut data)?;
        Ok(data)
    }

    fn size(&self, path: &str) -> u64 {
        let file = self.lock();
        let entry = file.as_ref().and_then(|file| file.entry(path).ok());
        entry.map_or(0, |entry| entry.len())
    }
}

// --- The tables ---

#[derive(Clone, Debug)]
pub struct Row {
    /// It does not change while the database is open. They go in order.
    pub id: u64,
    pub cells: Vec<Cell>,
    pub is_temporary: bool,
}

#[derive(Clone, Default)]
pub struct Table {
    pub name: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub is_temporary: bool,
    /// How many times someone has asked to keep it, if it is temporary.
    pub holds: u32,
    /// Which row has each key.
    index: HashMap<Vec<Cell>, u64>,
}

impl Table {
    pub fn new(name: &str, columns: Vec<Column>) -> Self {
        Self {
            name: name.into(),
            columns,
            ..Self::default()
        }
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column.name == name)
    }

    pub fn key(&self, cells: &[Cell]) -> Vec<Cell> {
        let columns = self.columns.iter().zip(cells);
        let keys = columns.filter(|(column, _)| column.has(kind::KEY));
        keys.map(|(_, cell)| cell.clone()).collect()
    }

    /// Where a row is in the list.
    pub fn position(&self, id: u64) -> Option<usize> {
        self.rows.binary_search_by_key(&id, |row| row.id).ok()
    }

    pub fn find(&self, key: &[Cell]) -> Option<u64> {
        self.index.get(key).copied()
    }

    /// Puts each value in the type of its column. `None` if it does not fit in it.
    pub fn fit(column: &Column, cell: &Cell) -> Option<Cell> {
        Some(match cell {
            Cell::Null => Cell::Null,
            Cell::Stream(_) => return column.is_stream().then(|| cell.clone()),
            _ if column.is_stream() => return None,
            _ if column.is_text() => Cell::text(&cell.show()),
            _ => {
                let number = cell.as_number()?;
                // The lowest one of each size means that there is nothing.
                let lowest = if column.is_short() {
                    -0x7FFF
                } else {
                    -i32::MAX
                };
                let highest = if column.is_short() { 0x7FFF } else { i32::MAX };
                return (lowest..=highest)
                    .contains(&number)
                    .then_some(Cell::Int(number));
            }
        })
    }

    fn fitted(&self, cells: &[Cell]) -> Answer<Vec<Cell>> {
        let mut fitted = Vec::new();
        for (column, cell) in self.columns.iter().zip(cells) {
            let cell = Self::fit(column, cell).ok_or(error::DATATYPE_MISMATCH)?;
            if cell.is_null() && !column.has(kind::NULLABLE) {
                return Err(error::FUNCTION_FAILED);
            }
            fitted.push(cell);
        }
        Ok(fitted)
    }

    fn add(&mut self, id: u64, cells: Vec<Cell>, is_temporary: bool) -> Answer {
        let key = self.key(&cells);
        if self.index.contains_key(&key) {
            return Err(error::FUNCTION_FAILED);
        }
        self.index.insert(key, id);
        self.rows.push(Row {
            id,
            cells,
            is_temporary,
        });
        Ok(())
    }

    /// Changes a row. Nothing is changed if another one has its new key.
    pub fn change(&mut self, id: u64, cells: &[Cell]) -> Answer {
        let cells = self.fitted(cells)?;
        let at = self.position(id).ok_or(error::FUNCTION_FAILED)?;
        let (old, new) = (self.key(&self.rows[at].cells), self.key(&cells));
        if old != new {
            if self.index.contains_key(&new) {
                return Err(error::FUNCTION_FAILED);
            }
            self.index.remove(&old);
            self.index.insert(new, id);
        }
        self.rows[at].cells = cells;
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let row = self.rows.remove(at);
        self.index.remove(&self.key(&row.cells));
        true
    }

    /// Those that a condition chooses, which can be many.
    pub fn remove_all(&mut self, ids: &std::collections::HashSet<u64>) {
        self.rows.retain(|row| !ids.contains(&row.id));
        self.index.retain(|_, id| !ids.contains(id));
    }

    /// With which name the file of a row is kept.
    pub fn stream_of(&self, cells: &[Cell]) -> String {
        let mut name = self.name.clone();
        for cell in self.key(cells) {
            name.push('.');
            name += &cell.show();
        }
        name
    }

    fn has_saved_columns(&self) -> bool {
        self.columns.iter().any(|one| !one.has(kind::TEMPORARY))
    }
}

/// What the file is, which its mark says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Installer = 0x84,
    Patch = 0x86,
    Transform = 0x82,
}

/// What there is in a storage inside the package: the path of each thing and its contents.
#[derive(Clone, Default)]
pub struct Storage(pub Vec<(String, Source)>);

impl Storage {
    /// From a whole file, such as that of a transform.
    pub fn read(data: &[u8]) -> Option<Self> {
        let mut file = cfb::CompoundFile::open(io::Cursor::new(data)).ok()?;
        let entries = file.walk().filter(|entry| entry.is_stream());
        let paths: Vec<PathBuf> = entries.map(|entry| entry.path().into()).collect();
        let mut all = Vec::new();
        for path in paths {
            let mut data = Vec::new();
            file.open_stream(&path).ok()?.read_to_end(&mut data).ok()?;
            let parts = path.iter().filter(|part| *part != "/" && *part != "\\");
            let parts: Vec<_> = parts.map(|part| part.to_string_lossy()).collect();
            all.push((parts.join("/"), Source::new(data)));
        }
        Some(Self(all))
    }

    /// That of a transform that is inside a patch.
    pub fn summary(&self) -> Option<Summary> {
        let (_, source) = self.0.iter().find(|(name, _)| name == summary::NAME)?;
        Summary::read(&source.read().ok()?)
    }
}

#[derive(Clone)]
pub struct Database {
    container: Option<Arc<Container>>,
    /// Where it is saved.
    pub path: PathBuf,
    pub form: Form,
    pub page: u32,
    pub tables: BTreeMap<String, Table>,
    /// The files that are not of any table.
    pub streams: BTreeMap<String, Source>,
    pub storages: BTreeMap<String, Storage>,
    /// What a transform has, with the names of the file.
    pub raw: BTreeMap<String, Source>,
    pub summary: Summary,
    next: u64,
    pub is_changed: bool,
}

/// The texts of a package. Zero is nothing, and the rest count from one.
pub(crate) struct Strings {
    pub page: u32,
    is_long: bool,
    texts: Vec<Option<Arc<str>>>,
}

fn short(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?) as usize)
}

impl Strings {
    pub fn read(pool: &[u8], data: &[u8]) -> Option<Self> {
        const LONG: usize = 0x8000;
        let (page, flags) = (short(pool, 0)?, short(pool, 2)?);
        let page = (page | (flags & !LONG) << 16) as u32;
        let (mut texts, mut at, mut from) = (Vec::new(), 4, 0usize);
        while let (Some(mut size), Some(uses)) = (short(pool, at), short(pool, at + 2)) {
            at += 4;
            if size == 0 && uses != 0 {
                // It does not fit: it is in the next one.
                size = short(pool, at)? | short(pool, at + 2)? << 16;
                at += 4;
            }
            let text = decode(page, data.get(from..from.checked_add(size)?)?);
            from += size;
            texts.push((!text.is_empty()).then(|| text.into()));
        }
        Some(Self {
            page,
            is_long: flags & LONG != 0,
            texts,
        })
    }

    pub fn get(&self, number: usize) -> Option<Cell> {
        match number.checked_sub(1) {
            None => Some(Cell::Null),
            Some(at) => {
                let text = self.texts.get(at)?.clone();
                Some(text.map_or(Cell::Null, Cell::Text))
            }
        }
    }

    pub fn width(&self, column: &Column) -> usize {
        column.width(self.is_long)
    }

    /// A value as it is in the file. In those of files it only says whether there is one.
    pub fn cell(&self, column: &Column, data: &[u8]) -> Option<Cell> {
        let mut number = 0usize;
        for (at, &byte) in data.iter().enumerate() {
            number |= (byte as usize) << (8 * at);
        }
        Some(match (column.is_text(), column.is_stream()) {
            (true, _) => self.get(number)?,
            _ if number == 0 => Cell::Null,
            (_, true) => Cell::Int(1),
            _ if column.is_short() => Cell::Int(number as i32 - 0x8000),
            _ => Cell::Int((number as u32 ^ 0x8000_0000) as i32),
        })
    }
}

/// The texts while they are being saved.
#[derive(Default)]
pub(crate) struct Pool {
    texts: Vec<(Arc<str>, u32)>,
    numbers: HashMap<Arc<str>, usize>,
}

impl Pool {
    pub fn add(&mut self, text: &Arc<str>) -> usize {
        if let Some(&number) = self.numbers.get(text) {
            self.texts[number - 1].1 += 1;
            return number;
        }
        self.texts.push((text.clone(), 1));
        self.numbers.insert(text.clone(), self.texts.len());
        self.texts.len()
    }

    pub fn is_long(&self) -> bool {
        self.texts.len() > 0xFFFF
    }

    /// The value with which a cell is kept.
    pub fn value(&mut self, column: &Column, cell: &Cell) -> u32 {
        match cell {
            Cell::Null => 0,
            Cell::Stream(_) => 1,
            Cell::Text(text) => self.add(text) as u32,
            Cell::Int(number) if column.is_short() => (number + 0x8000) as u32,
            Cell::Int(number) => *number as u32 ^ 0x8000_0000,
        }
    }

    /// The list and the texts one after another.
    pub fn write(&self, page: u32) -> [Vec<u8>; 2] {
        let flag = if self.is_long() { 1 << 31 } else { 0 };
        let mut list = (page | flag).to_le_bytes().to_vec();
        let mut data = Vec::new();
        for (text, uses) in &self.texts {
            let bytes = encode(page, text);
            let uses = u16::try_from(*uses).unwrap_or(u16::MAX).to_le_bytes();
            match u16::try_from(bytes.len()) {
                Ok(size) => {
                    list.extend(size.to_le_bytes());
                    list.extend(uses);
                }
                Err(_) => {
                    list.extend([0, 0]);
                    list.extend(uses);
                    list.extend((bytes.len() as u32).to_le_bytes());
                }
            }
            data.extend(bytes);
        }
        [list, data]
    }
}

pub(crate) fn put(value: u32, width: usize, target: &mut Vec<u8>) {
    target.extend(&value.to_le_bytes()[..width]);
}

/// The tables that say which ones there are.
pub fn tables_columns() -> Vec<Column> {
    vec![Column::new("Name", kind::STRING | kind::KEY | 64)]
}

pub fn columns_columns() -> Vec<Column> {
    vec![
        Column::new("Table", kind::STRING | kind::KEY | 64),
        Column::new("Number", kind::SHORT | kind::KEY),
        Column::new("Name", kind::STRING | 64),
        Column::new("Type", kind::SHORT),
    ]
}

pub const POOL: &str = "_StringPool";
pub const TEXTS: &str = "_StringData";

/// The names of what there is directly in a storage, and whether each one is another.
pub(crate) fn list(container: &Container, path: &str) -> io::Result<Vec<(String, bool)>> {
    let file = container.lock();
    let entries = file.as_ref().ok_or_else(gone)?.read_storage(path)?;
    Ok(entries
        .map(|entry| (entry.name().to_string(), entry.is_storage()))
        .collect())
}

impl Database {
    pub fn new(path: &Path, form: Form) -> Self {
        let mut summary = Summary::default();
        let page = Property::Short(1252);
        summary.0.insert(summary::id::CODEPAGE, page);
        Self {
            container: None,
            path: path.into(),
            form,
            page: 0,
            tables: BTreeMap::new(),
            streams: BTreeMap::new(),
            storages: BTreeMap::new(),
            raw: BTreeMap::new(),
            summary,
            next: 1,
            is_changed: true,
        }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let container = Container::open(path)?;
        let mark = {
            let file = container.lock();
            let entry = file.as_ref().ok_or_else(gone)?.root_entry();
            *entry.clsid()
        };
        let form = [Form::Installer, Form::Patch, Form::Transform];
        let form = form
            .into_iter()
            .find(|&form| mark == mark_of(form))
            .ok_or_else(invalid)?;
        let mut database = Self {
            container: Some(container.clone()),
            form,
            is_changed: false,
            ..Self::new(path, form)
        };
        database.load(&container, "/", form != Form::Transform)?;
        Ok(database)
    }

    /// Reads what there is in a storage. A transform has no tables of its own.
    fn load(&mut self, container: &Arc<Container>, root: &str, has_tables: bool) -> io::Result<()> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let mut kept: HashMap<String, String> = HashMap::new();
        for (stored, is_storage) in list(container, root)? {
            let path = format!("{root}{stored}");
            let (name, is_table) = stream_name(&stored);
            if is_storage {
                let mut storage = Storage::default();
                gather(container, &path, "", &mut storage)?;
                self.storages.insert(name, storage);
            } else if name == summary::NAME {
                let data = container.read(&path)?;
                // Without one it cannot be installed, but it can be looked at.
                self.summary = Summary::read(&data).unwrap_or_default();
            } else if self.form == Form::Transform {
                self.raw
                    .insert(stored, Source::Kept(container.clone(), path));
            } else if is_table {
                kept.insert(name, path);
            } else {
                let source = Source::Kept(container.clone(), path);
                self.streams.insert(name, source);
            }
        }
        // Those of a patch are about itself, and it may have none.
        if !has_tables || self.form == Form::Patch && !kept.contains_key(POOL) {
            return Ok(());
        }
        let get = |name: &str| match kept.get(name) {
            Some(path) => container.read(path),
            None => Ok(Vec::new()),
        };
        let strings = match kept.contains_key(POOL) {
            true => Strings::read(&get(POOL)?, &get(TEXTS)?).ok_or_else(invalid)?,
            false => return Err(invalid()),
        };
        self.page = strings.page;
        let read = |name: &str, columns: &[Column]| {
            let data = get(name)?;
            rows(&strings, columns, &data).ok_or_else(invalid)
        };
        for row in read("_Tables", &tables_columns())? {
            let name = row[0].show();
            self.tables
                .insert(name.clone(), Table::new(&name, Vec::new()));
        }
        let mut columns = read("_Columns", &columns_columns())?;
        columns.sort_by_key(|row| row[1].as_number());
        for row in columns {
            let table = self.tables.get_mut(&row[0].show()).ok_or_else(invalid)?;
            let kind = row[3].as_number().ok_or_else(invalid)?;
            table.columns.push(Column::new(&row[2].show(), kind as u16));
        }
        let names: Vec<String> = self.tables.keys().cloned().collect();
        for name in names {
            let mut table = self.tables.remove(&name).ok_or_else(invalid)?;
            if table.columns.is_empty() {
                return Err(invalid());
            }
            for mut cells in read(&name, &table.columns)? {
                if table.columns.iter().any(Column::is_stream) {
                    let source = self.streams.remove(&table.stream_of(&cells));
                    for (column, cell) in table.columns.iter().zip(&mut cells) {
                        if column.is_stream() {
                            *cell = match &source {
                                Some(source) if !cell.is_null() => Cell::Stream(source.clone()),
                                _ => Cell::Null,
                            };
                        }
                    }
                }
                // A repeated one is ignored, as on Windows, which finds the first.
                let _ = table.add(self.next, cells, false);
                self.next += 1;
            }
            self.tables.insert(name, table);
        }
        Ok(())
    }

    pub fn container(&self) -> Option<&Arc<Container>> {
        self.container.as_ref()
    }

    pub fn table(&self, name: &str) -> Answer<&Table> {
        self.tables.get(name).ok_or(error::INVALID_TABLE)
    }

    pub fn table_mut(&mut self, name: &str) -> Answer<&mut Table> {
        self.is_changed = true;
        self.tables.get_mut(name).ok_or(error::INVALID_TABLE)
    }

    pub fn insert(&mut self, table: &str, cells: &[Cell], is_temporary: bool) -> Answer<u64> {
        let id = self.next;
        let table = self.table_mut(table)?;
        if cells.len() != table.columns.len() {
            return Err(error::INVALID_PARAMETER);
        }
        let cells = table.fitted(cells)?;
        let is_temporary = is_temporary || table.is_temporary;
        table.add(id, cells, is_temporary)?;
        self.next += 1;
        Ok(id)
    }

    /// A file of the package, be it of a table or not.
    pub fn stream(&self, name: &str) -> Option<Source> {
        if let Some(source) = self.streams.get(name) {
            return Some(source.clone());
        }
        let (table, _) = name.split_once('.')?;
        let table = self.tables.get(table)?;
        let at = table.columns.iter().position(Column::is_stream)?;
        let mut rows = table.rows.iter();
        match &rows.find(|row| table.stream_of(&row.cells) == name)?.cells[at] {
            Cell::Stream(source) => Some(source.clone()),
            _ => None,
        }
    }

    /// What a transform has, as if it were inside another file.
    pub fn contents(&self) -> Answer<Storage> {
        let raw = self.raw.iter();
        Ok(Storage(raw.map(|(a, b)| (a.clone(), b.clone())).collect()))
    }

    /// Saves it where it says. What is being read from the old file goes on in the new one.
    pub fn save(&mut self) -> io::Result<()> {
        let path = self.path.clone();
        let temporary = path.with_extension("tmp~");
        let written = self.write(&temporary);
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        // Someone may have it open to read from it, and that is not a file of this one.
        let own = self.container.clone().filter(|own| own.path == path);
        let mut old = own.as_ref().map(|own| own.lock());
        if let Some(old) = &mut old {
            **old = None;
        }
        let moved = fs::rename(&temporary, &path);
        if moved.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        let file = File::open(&path).and_then(|file| Compound::open(Ahead::new(file)));
        match old {
            Some(mut old) => {
                *old = Some(file?);
                drop(old);
            }
            None => {
                let file = Mutex::new(Some(file?));
                self.container = Some(Arc::new(Container { path, file }));
            }
        }
        moved?;
        self.point_to_file();
        self.is_changed = false;
        Ok(())
    }

    /// Everything is now in the file, with the name that it has there.
    fn point_to_file(&mut self) {
        let Some(container) = &self.container else {
            return;
        };
        let kept = |name: &str| {
            let path = format!("/{}", stored_name(name, false));
            Source::Kept(container.clone(), path)
        };
        for (name, source) in &mut self.streams {
            *source = kept(name);
        }
        for (stored, source) in &mut self.raw {
            *source = Source::Kept(container.clone(), format!("/{stored}"));
        }
        for table in self.tables.values_mut().filter(|one| !one.is_temporary) {
            let Some(at) = table.columns.iter().position(Column::is_stream) else {
                continue;
            };
            for index in 0..table.rows.len() {
                let row = &table.rows[index];
                if !row.is_temporary && matches!(row.cells[at], Cell::Stream(_)) {
                    let name = table.stream_of(&row.cells);
                    table.rows[index].cells[at] = Cell::Stream(kept(&name));
                }
            }
        }
        for (name, storage) in &mut self.storages {
            for (path, source) in &mut storage.0 {
                *source = Source::Kept(container.clone(), format!("/{name}/{path}"));
            }
        }
    }

    fn write(&self, path: &Path) -> io::Result<()> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        // Windows also uses sectors of 512 bytes in the packages.
        let mut file = cfb::CompoundFile::create_with_version(cfb::Version::V3, file)?;
        file.set_storage_clsid("/", mark_of(self.form))?;
        let mut save = |path: &str, source: &Source| -> io::Result<()> {
            let mut target = file.create_stream(path)?;
            match source {
                Source::Memory(data) => target.write_all(data)?,
                Source::Kept(container, from) => {
                    _ = io::copy(&mut container.stream(from)?, &mut target)?
                }
            }
            target.flush()
        };
        let plain = |name: &str| format!("/{}", stored_name(name, false));
        for (name, source) in &self.streams {
            save(&plain(name), source)?;
        }
        for (stored, source) in &self.raw {
            save(&format!("/{stored}"), source)?;
        }
        if !self.summary.0.is_empty() {
            let data = Source::new(self.summary.write());
            save(&format!("/{}", summary::NAME), &data)?;
        }
        if self.form == Form::Installer || !self.tables.is_empty() {
            let (tables, files) = self.stored_tables();
            for (name, data) in tables {
                let path = format!("/{}", stored_name(&name, true));
                save(&path, &Source::new(data))?;
            }
            for (name, source) in files {
                save(&plain(&name), &source)?;
            }
        }
        for (name, storage) in &self.storages {
            file.create_storage_all(format!("/{name}"))?;
            // Those inside a patch are transforms.
            file.set_storage_clsid(format!("/{name}"), mark_of(Form::Transform))?;
            for (inner, source) in &storage.0 {
                let path = format!("/{name}/{inner}");
                if let Some((folder, _)) = path.rsplit_once('/') {
                    file.create_storage_all(folder)?;
                }
                let mut target = file.create_stream(&path)?;
                target.write_all(&source.read()?)?;
                target.flush()?;
            }
        }
        file.flush()?;
        file.into_inner().sync_all()
    }

    /// The data of each table, with those that say which ones there are, and the files of its rows.
    #[allow(clippy::type_complexity)]
    fn stored_tables(&self) -> (Vec<(String, Vec<u8>)>, Vec<(String, Source)>) {
        let (mut pool, mut files) = (Pool::default(), Vec::new());
        let saved = self.tables.values();
        let saved: Vec<&Table> = saved
            .filter(|table| !table.is_temporary && table.has_saved_columns())
            .collect();
        let (mut names, mut columns) = (Vec::new(), Vec::new());
        for table in &saved {
            let name = Cell::text(&table.name);
            names.push(vec![name.clone()]);
            let kept = table.columns.iter().filter(|one| !one.has(kind::TEMPORARY));
            for (number, column) in (1..).zip(kept) {
                columns.push(vec![
                    name.clone(),
                    Cell::Int(number),
                    Cell::text(&column.name),
                    Cell::Int((column.kind as i16).into()),
                ]);
            }
        }
        // The numbers of the texts have to be known before how wide they are.
        let mut values: Vec<(String, Vec<Column>, Vec<Vec<u32>>)> = Vec::new();
        for (name, columns, rows) in [
            ("_Tables", tables_columns(), names),
            ("_Columns", columns_columns(), columns),
        ] {
            let mut stored = Vec::new();
            for row in rows {
                let cells = columns.iter().zip(&row);
                stored.push(cells.map(|(one, cell)| pool.value(one, cell)).collect());
            }
            values.push((name.into(), columns, stored));
        }
        for table in saved {
            let is_kept = |column: &&Column| !column.has(kind::TEMPORARY);
            let mut stored = Vec::new();
            for row in table.rows.iter().filter(|row| !row.is_temporary) {
                let mut line = Vec::new();
                for (column, cell) in table.columns.iter().zip(&row.cells) {
                    if !is_kept(&column) {
                        continue;
                    }
                    line.push(pool.value(column, cell));
                    if let Cell::Stream(source) = cell {
                        files.push((table.stream_of(&row.cells), source.clone()));
                    }
                }
                stored.push(line);
            }
            let columns = table.columns.iter().filter(is_kept).cloned().collect();
            values.push((table.name.clone(), columns, stored));
        }
        let mut tables = Vec::new();
        for (name, columns, mut rows) in values {
            // Windows looks them up by the numbers of their keys, in order.
            rows.sort_by_cached_key(|row| {
                let keys = columns
                    .iter()
                    .zip(row)
                    .filter(|(one, _)| one.has(kind::KEY));
                keys.map(|(_, value)| *value).collect::<Vec<u32>>()
            });
            let mut data = Vec::new();
            for (at, column) in columns.iter().enumerate() {
                let width = column.width(pool.is_long());
                for row in &rows {
                    put(row[at], width, &mut data);
                }
            }
            // One without rows has no stream.
            if !data.is_empty() {
                tables.push((name, data));
            }
        }
        let [list, texts] = pool.write(self.page);
        tables.push((POOL.into(), list));
        tables.push((TEXTS.into(), texts));
        (tables, files)
    }
}

/// {000C1084-0000-0000-C000-000000000046}, without the byte that says what it is.
const MARK: u128 = 0x000C_1000_0000_0000_C000_0000_0000_0046;

fn mark_of(form: Form) -> uuid::Uuid {
    uuid::Uuid::from_u128(MARK | (form as u128) << 96)
}

/// All that a storage has, also in those inside it.
fn gather(
    container: &Arc<Container>,
    root: &str,
    inner: &str,
    storage: &mut Storage,
) -> io::Result<()> {
    for (name, is_storage) in list(container, &format!("{root}/{inner}"))? {
        let path = format!("{inner}{name}");
        if is_storage {
            gather(container, root, &format!("{path}/"), storage)?;
        } else {
            let source = Source::Kept(container.clone(), format!("{root}/{path}"));
            storage.0.push((path, source));
        }
    }
    Ok(())
}

/// The rows of a table as they are in the file, column after column.
fn rows(strings: &Strings, columns: &[Column], data: &[u8]) -> Option<Vec<Vec<Cell>>> {
    let width: usize = columns.iter().map(|one| strings.width(one)).sum();
    let count = data.len() / width;
    let mut rows = vec![Vec::with_capacity(columns.len()); count];
    let mut at = 0;
    for column in columns {
        let width = strings.width(column);
        for row in &mut rows {
            row.push(strings.cell(column, &data[at..at + width])?);
            at += width;
        }
    }
    Some(rows)
}
