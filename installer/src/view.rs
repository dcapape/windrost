//! The queries while they are used: what they find, row by row, and the changes that are made to it.

// The files that a cell may have are compared by which one they are, and that does not change.
#![allow(clippy::mutable_key_type)]

use crate::database::{
    Cell, Column, Database, Source, Storage, Table, columns_columns, kind, tables_columns,
};
use crate::query::{Condition, Field, Query, Sign, Term, parse};
use crate::validate::{self, Problem};
use crate::{Answer, error};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// A list of values, which count from one. In the zero is the text that they are put in.
#[derive(Clone, Debug, Default)]
pub struct Record {
    pub cells: Vec<Cell>,
    /// From which row of a table it comes.
    pub origin: Option<(String, u64)>,
}

impl Record {
    pub fn new(count: usize) -> Self {
        Self {
            cells: vec![Cell::Null; count + 1],
            origin: None,
        }
    }

    pub fn of(values: impl IntoIterator<Item = Cell>) -> Self {
        let mut cells = vec![Cell::Null];
        cells.extend(values);
        Self {
            cells,
            origin: None,
        }
    }

    pub fn get(&self, field: usize) -> &Cell {
        self.cells.get(field).unwrap_or(&Cell::Null)
    }

    pub fn values(&self) -> &[Cell] {
        self.cells.get(1..).unwrap_or_default()
    }
}

/// `MSIMODIFY`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Seek,
    Refresh,
    Insert,
    Update,
    Assign,
    Replace,
    Merge,
    Delete,
    InsertTemporary,
    Validate,
    ValidateNew,
    ValidateField,
    ValidateDelete,
}

impl Change {
    pub fn from_number(number: i32) -> Option<Self> {
        const ALL: [Change; 13] = [
            Change::Seek,
            Change::Refresh,
            Change::Insert,
            Change::Update,
            Change::Assign,
            Change::Replace,
            Change::Merge,
            Change::Delete,
            Change::InsertTemporary,
            Change::Validate,
            Change::ValidateNew,
            Change::ValidateField,
            Change::ValidateDelete,
        ];
        ALL.get(usize::try_from(number + 1).ok()?).copied()
    }
}

struct Found {
    cells: Vec<Cell>,
    /// Its row, if it is all from one table.
    row: Option<u64>,
}

pub struct View {
    query: Query,
    columns: Vec<Column>,
    /// Which column of the table each one is, if there is only one table.
    places: Vec<usize>,
    found: Option<Vec<Found>>,
    at: usize,
    pub problems: Vec<Problem>,
}

/// The tables that are not kept as such, but can be asked about.
fn table<'a>(database: &'a Database, name: &str) -> Answer<Cow<'a, Table>> {
    if let Some(table) = database.tables.get(name) {
        return Ok(Cow::Borrowed(table));
    }
    let data = |name: &str| {
        vec![
            Column::new(name, kind::STRING | kind::KEY | 62),
            Column::new("Data", kind::STREAM | kind::NULLABLE),
        ]
    };
    let (columns, rows): (_, Vec<Vec<Cell>>) = match name {
        "_Tables" => {
            let tables = database.tables.keys();
            (
                tables_columns(),
                tables.map(|name| vec![Cell::text(name)]).collect(),
            )
        }
        "_Columns" => {
            let mut rows = Vec::new();
            for table in database.tables.values() {
                for (number, column) in (1..).zip(&table.columns) {
                    rows.push(vec![
                        Cell::text(&table.name),
                        Cell::Int(number),
                        Cell::text(&column.name),
                        Cell::Int((column.kind as i16).into()),
                    ]);
                }
            }
            (columns_columns(), rows)
        }
        "_Streams" => {
            let loose = database.streams.iter();
            let mut rows: Vec<_> = loose
                .map(|(name, source)| vec![Cell::text(name), Cell::Stream(source.clone())])
                .collect();
            for table in database.tables.values() {
                for row in &table.rows {
                    let streams = row.cells.iter();
                    let streams = streams.filter(|cell| matches!(cell, Cell::Stream(_)));
                    let name = || Cell::text(&table.stream_of(&row.cells));
                    rows.extend(streams.map(|cell| vec![name(), cell.clone()]));
                }
            }
            (data("Name"), rows)
        }
        "_Storages" => {
            let names = database.storages.keys();
            let rows = names.map(|name| vec![Cell::text(name), Cell::Null]);
            (data("Name"), rows.collect())
        }
        _ => return Err(error::BAD_QUERY_SYNTAX),
    };
    let mut made = Table::new(name, columns);
    for (id, cells) in (1..).zip(rows) {
        made.rows.push(crate::database::Row {
            id,
            cells,
            is_temporary: true,
        });
    }
    Ok(Cow::Owned(made))
}

/// Which table, and which column in it.
type Place = (usize, usize);

fn locate(field: &Field, tables: &[Cow<Table>]) -> Answer<Place> {
    let mut places = tables.iter().enumerate().filter_map(|(at, table)| {
        let is_it = field.table.as_ref().is_none_or(|name| *name == table.name);
        Some((at, table.column(&field.name).filter(|_| is_it)?))
    });
    let place = places.next().ok_or(error::BAD_QUERY_SYNTAX)?;
    // In two of them it is not known which one it is.
    match places.next() {
        Some(_) => Err(error::BAD_QUERY_SYNTAX),
        None => Ok(place),
    }
}

enum Value {
    Place(Place),
    Fixed(Cell),
}

enum Test {
    And(Box<Test>, Box<Test>),
    Or(Box<Test>, Box<Test>),
    Compare(Value, Sign, Value),
    IsNull(Value, bool),
}

/// The rows chosen so far, one of each table.
type Chosen<'a> = [&'a [Cell]];

impl Value {
    fn get<'a>(&'a self, rows: &Chosen<'a>) -> &'a Cell {
        match self {
            Self::Place((table, column)) => &rows[*table][*column],
            Self::Fixed(cell) => cell,
        }
    }

    fn last(&self) -> usize {
        match self {
            Self::Place((table, _)) => *table,
            Self::Fixed(_) => 0,
        }
    }
}

fn compare(left: &Cell, sign: Sign, right: &Cell) -> bool {
    let order = match (left, right) {
        (Cell::Text(a), Cell::Text(b)) => a.cmp(b),
        (Cell::Null, Cell::Null) => Ordering::Equal,
        (Cell::Null, _) | (_, Cell::Null) => return sign == Sign::Different,
        _ => match (left.as_number(), right.as_number()) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => return sign == Sign::Different,
        },
    };
    match sign {
        Sign::Equal => order.is_eq(),
        Sign::Different => order.is_ne(),
        Sign::Less => order.is_lt(),
        Sign::LessOrEqual => order.is_le(),
        Sign::Greater => order.is_gt(),
        Sign::GreaterOrEqual => order.is_ge(),
    }
}

impl Test {
    fn is_met(&self, rows: &Chosen) -> bool {
        match self {
            Self::And(a, b) => a.is_met(rows) && b.is_met(rows),
            Self::Or(a, b) => a.is_met(rows) || b.is_met(rows),
            Self::Compare(a, sign, b) => compare(a.get(rows), *sign, b.get(rows)),
            Self::IsNull(value, wanted) => value.get(rows).is_null() == *wanted,
        }
    }

    /// The last of the tables that it needs.
    fn last(&self) -> usize {
        match self {
            Self::And(a, b) | Self::Or(a, b) => a.last().max(b.last()),
            Self::Compare(a, _, b) => a.last().max(b.last()),
            Self::IsNull(value, _) => value.last(),
        }
    }

    fn parts(self, parts: &mut Vec<Self>) {
        match self {
            Self::And(a, b) => {
                a.parts(parts);
                b.parts(parts);
            }
            other => parts.push(other),
        }
    }
}

fn value(term: &Term, tables: &[Cow<Table>], given: &Record) -> Answer<Value> {
    Ok(match term {
        Term::Field(field) => Value::Place(locate(field, tables)?),
        Term::Value(cell) => Value::Fixed(cell.clone()),
        Term::Given(at) => Value::Fixed(given.get(*at).clone()),
    })
}

fn test(condition: &Condition, tables: &[Cow<Table>], given: &Record) -> Answer<Test> {
    let inner = |one: &Condition| test(one, tables, given).map(Box::new);
    let value = |term: &Term| value(term, tables, given);
    Ok(match condition {
        Condition::And(a, b) => Test::And(inner(a)?, inner(b)?),
        Condition::Or(a, b) => Test::Or(inner(a)?, inner(b)?),
        Condition::Compare(a, sign, b) => Test::Compare(value(a)?, *sign, value(b)?),
        Condition::IsNull(a, wanted) => Test::IsNull(value(a)?, *wanted),
    })
}

/// For each table, what has to be met once its row is chosen, and where to look for those that can
/// do it, so as not to try all of them with all the others.
struct Step<'a> {
    tests: Vec<Test>,
    index: Option<(Place, HashMap<&'a Cell, Vec<usize>>)>,
}

fn steps<'a>(condition: Option<Test>, tables: &'a [Cow<Table>]) -> Vec<Step<'a>> {
    let mut parts = Vec::new();
    if let Some(condition) = condition {
        condition.parts(&mut parts);
    }
    let mut steps: Vec<Step> = Vec::new();
    for _ in tables {
        steps.push(Step {
            tests: Vec::new(),
            index: None,
        });
    }
    for part in parts {
        let last = part.last();
        if let Test::Compare(Value::Place(a), Sign::Equal, Value::Place(b)) = &part {
            let (own, other) = if a.0 == last { (a, b) } else { (b, a) };
            if other.0 < last && steps[last].index.is_none() {
                let mut index: HashMap<&Cell, Vec<usize>> = HashMap::new();
                for (at, row) in tables[last].rows.iter().enumerate() {
                    index.entry(&row.cells[own.1]).or_default().push(at);
                }
                steps[last].index = Some((*other, index));
            }
        }
        steps[last].tests.push(part);
    }
    steps
}

fn choose<'a>(
    tables: &'a [Cow<Table>],
    steps: &[Step],
    chosen: &mut Vec<&'a [Cell]>,
    ids: &mut Vec<u64>,
    found: &mut dyn FnMut(&Chosen<'a>, &[u64]),
) {
    let level = chosen.len();
    let Some(step) = steps.get(level) else {
        return found(chosen, ids);
    };
    let rows = &tables[level].rows;
    let candidates: Box<dyn Iterator<Item = &'a crate::database::Row>> = match &step.index {
        Some(((table, column), index)) => {
            let places = index.get(&chosen[*table][*column]);
            Box::new(places.into_iter().flatten().map(|&at| &rows[at]))
        }
        None => Box::new(rows.iter()),
    };
    for row in candidates {
        chosen.push(&row.cells);
        ids.push(row.id);
        if step.tests.iter().all(|test| test.is_met(chosen)) {
            choose(tables, steps, chosen, ids, found);
        }
        chosen.pop();
        ids.pop();
    }
}

/// The rows of one table that meet a condition.
fn chosen_ids(
    database: &Database,
    name: &str,
    condition: &Option<Condition>,
    given: &Record,
) -> Answer<HashSet<u64>> {
    let tables = [table(database, name)?];
    let condition = condition.as_ref();
    let condition = condition.map(|one| test(one, &tables, given)).transpose()?;
    let mut all = HashSet::new();
    let steps = steps(condition, &tables);
    choose(&tables, &steps, &mut vec![], &mut vec![], &mut |_, ids| {
        all.insert(ids[0]);
    });
    Ok(all)
}

/// The one that lists what storages there are inside.
const STORAGES: &str = "_Storages";

/// The files that are not of a table are changed through the table that lists them.
fn is_list_of_streams(name: &str) -> bool {
    name == "_Streams" || name == STORAGES
}

fn stream(cell: &Cell) -> Answer<Source> {
    match cell {
        Cell::Stream(source) => Ok(source.clone()),
        _ => Err(error::FUNCTION_FAILED),
    }
}

impl View {
    pub fn open(database: &Database, text: &str) -> Answer<Self> {
        let query = parse(text)?;
        let mut view = Self {
            query,
            columns: Vec::new(),
            places: Vec::new(),
            found: None,
            at: 0,
            problems: Vec::new(),
        };
        view.check(database)?;
        Ok(view)
    }

    /// That what it talks about exists, and which columns it gives.
    fn check(&mut self, database: &Database) -> Answer {
        let none = Record::default();
        let (names, condition) = match &self.query {
            Query::Select {
                tables, condition, ..
            } => (tables.clone(), condition),
            Query::Update {
                table, condition, ..
            }
            | Query::Delete { table, condition } => (vec![table.clone()], condition),
            Query::Insert { table, .. } => (vec![table.clone()], &None),
            _ => return Ok(()),
        };
        let mut tables = Vec::new();
        for name in &names {
            tables.push(table(database, name)?);
        }
        if let Some(condition) = condition {
            test(condition, &tables, &none)?;
        }
        match &self.query {
            Query::Select { fields, order, .. } => {
                for field in order {
                    locate(field, &tables)?;
                }
                let mut places = Vec::new();
                for field in fields {
                    places.push(locate(field, &tables)?);
                }
                if fields.is_empty() {
                    for (at, table) in tables.iter().enumerate() {
                        places.extend((0..table.columns.len()).map(|column| (at, column)));
                    }
                }
                let column =
                    |&(table, column): &(usize, usize)| tables[table].columns[column].clone();
                self.columns = places.iter().map(column).collect();
                self.places = places.into_iter().map(|(_, column)| column).collect();
            }
            Query::Update { changes, .. } => {
                for (field, term) in changes {
                    let (_, column) = locate(field, &tables)?;
                    value(term, &tables, &none)?;
                    // That would be another row.
                    if tables[0].columns[column].has(kind::KEY) {
                        return Err(error::BAD_QUERY_SYNTAX);
                    }
                }
            }
            Query::Insert { fields, values, .. } => {
                let count = match fields.len() {
                    0 => tables[0].columns.len(),
                    count => count,
                };
                for field in fields {
                    locate(field, &tables)?;
                }
                if values.len() != count || values.iter().any(|one| matches!(one, Term::Field(_))) {
                    return Err(error::BAD_QUERY_SYNTAX);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// Whether it changes the database.
    pub fn is_change(&self) -> bool {
        !matches!(self.query, Query::Select { .. })
    }

    /// The only table that it looks at.
    fn table_name(&self) -> Option<&str> {
        match &self.query {
            Query::Select { tables, .. } if tables.len() == 1 => Some(&tables[0]),
            _ => None,
        }
    }

    pub fn close(&mut self) {
        self.found = None;
        self.at = 0;
    }

    pub fn execute(&mut self, database: &mut Database, given: &Record) -> Answer {
        self.close();
        match &self.query {
            Query::Select { .. } => self.select(database, given),
            _ => change(&self.query, database, given),
        }
    }

    fn select(&mut self, database: &Database, given: &Record) -> Answer {
        let Query::Select {
            is_distinct,
            fields,
            tables: names,
            condition,
            order,
        } = &self.query
        else {
            return Ok(());
        };
        let mut tables = Vec::new();
        for name in names {
            tables.push(table(database, name)?);
        }
        let condition = condition.as_ref();
        let condition = condition.map(|one| test(one, &tables, given)).transpose()?;
        let (mut places, mut sorting) = (Vec::new(), Vec::new());
        for field in fields {
            places.push(locate(field, &tables)?);
        }
        for field in order {
            sorting.push(locate(field, &tables)?);
        }
        if fields.is_empty() {
            for (at, table) in tables.iter().enumerate() {
                places.extend((0..table.columns.len()).map(|column| (at, column)));
            }
        }
        let mut all: Vec<(Vec<Cell>, Found)> = Vec::new();
        let mut seen = HashSet::new();
        let steps = steps(condition, &tables);
        choose(
            &tables,
            &steps,
            &mut vec![],
            &mut vec![],
            &mut |rows, ids| {
                let pick = |places: &[Place]| -> Vec<Cell> {
                    let cells = places.iter().map(|&(table, column)| &rows[table][column]);
                    cells.cloned().collect()
                };
                let cells = pick(&places);
                if *is_distinct && !seen.insert(cells.clone()) {
                    return;
                }
                let row = (ids.len() == 1).then(|| ids[0]);
                all.push((pick(&sorting), Found { cells, row }));
            },
        );
        if !sorting.is_empty() {
            all.sort_by(|(a, _), (b, _)| {
                let pairs = a.iter().zip(b);
                let mut orders = pairs.map(|(a, b)| match (a, b) {
                    (Cell::Int(a), Cell::Int(b)) => a.cmp(b),
                    _ => a.show().cmp(&b.show()),
                });
                orders.find(|one| one.is_ne()).unwrap_or(Ordering::Equal)
            });
        }
        self.found = Some(all.into_iter().map(|(_, found)| found).collect());
        Ok(())
    }

    pub fn fetch(&mut self) -> Answer<Record> {
        if self.is_change() {
            return Err(error::NO_MORE_ITEMS);
        }
        let found = self.found.as_ref().ok_or(error::FUNCTION_FAILED)?;
        let Some(one) = found.get(self.at) else {
            // It can be asked for again from the start once it is executed.
            return Err(error::NO_MORE_ITEMS);
        };
        self.at += 1;
        let table = self.table_name().map(String::from);
        Ok(Record {
            origin: table.zip(one.row),
            ..Record::of(one.cells.iter().cloned())
        })
    }

    /// The row that a record would be in the table: what the view does not have comes from `base`.
    fn whole(&self, table: &Table, record: &Record, base: Option<&[Cell]>) -> Vec<Cell> {
        let mut cells = match base {
            Some(base) => base.to_vec(),
            None => vec![Cell::Null; table.columns.len()],
        };
        for (field, &place) in (1..).zip(&self.places) {
            cells[place] = record.get(field).clone();
        }
        cells
    }

    /// `MsiViewModify`.
    pub fn modify(&mut self, database: &mut Database, how: Change, record: &mut Record) -> Answer {
        use Change::*;
        let name = self.table_name().ok_or(error::FUNCTION_FAILED)?.to_string();
        if self.found.is_none() {
            return Err(error::FUNCTION_FAILED);
        }
        if is_list_of_streams(&name) {
            return self.modify_streams(database, &name, how, record);
        }
        let table = database.table(&name)?;
        let origin = record.origin.as_ref();
        let origin = origin.filter(|(from, _)| *from == name).map(|(_, id)| *id);
        let old = origin.and_then(|id| table.position(id));
        let old = old.map(|at| table.rows[at].cells.clone());
        let cells = self.whole(table, record, old.as_deref());
        let same = table.find(&table.key(&cells));
        let given = |id: u64| Some((name.clone(), id));
        match how {
            Seek => {
                let id = same.ok_or(error::FUNCTION_FAILED)?;
                let at = table.position(id).ok_or(error::FUNCTION_FAILED)?;
                let row = &table.rows[at].cells;
                let values = self.places.iter().map(|&place| row[place].clone());
                *record = Record::of(values);
                record.origin = given(id);
            }
            Refresh => {
                let old = old.ok_or(error::FUNCTION_FAILED)?;
                let values = self.places.iter().map(|&place| old[place].clone());
                let origin = record.origin.take();
                *record = Record::of(values);
                record.origin = origin;
            }
            Insert | InsertTemporary => {
                let cells = self.whole(table, record, None);
                let id = database.insert(&name, &cells, how == InsertTemporary)?;
                record.origin = given(id);
            }
            Update => {
                let (id, old) = origin.zip(old).ok_or(error::FUNCTION_FAILED)?;
                if table.key(&old) != table.key(&cells) {
                    return Err(error::FUNCTION_FAILED);
                }
                database.table_mut(&name)?.change(id, &cells)?;
            }
            Assign => match same {
                Some(id) => {
                    let at = table.position(id).ok_or(error::FUNCTION_FAILED)?;
                    let cells = self.whole(table, record, Some(&table.rows[at].cells));
                    database.table_mut(&name)?.change(id, &cells)?;
                    record.origin = given(id);
                }
                None => {
                    let id = database.insert(&name, &self.whole(table, record, None), false)?;
                    record.origin = given(id);
                }
            },
            // With another key, it takes the place of the one that it was.
            Replace => match origin.filter(|_| old.is_some()).or(same) {
                Some(id) => {
                    database.table_mut(&name)?.change(id, &cells)?;
                    record.origin = given(id);
                }
                None => record.origin = given(database.insert(&name, &cells, false)?),
            },
            Merge => match same {
                Some(id) => {
                    let at = table.position(id).ok_or(error::FUNCTION_FAILED)?;
                    if table.rows[at].cells != cells {
                        return Err(error::FUNCTION_FAILED);
                    }
                }
                None => record.origin = given(database.insert(&name, &cells, false)?),
            },
            Delete => {
                let id = origin.or(same).ok_or(error::FUNCTION_FAILED)?;
                if !database.table_mut(&name)?.remove(id) {
                    return Err(error::FUNCTION_FAILED);
                }
                record.origin = None;
            }
            Validate | ValidateNew | ValidateField | ValidateDelete => {
                let own = match how {
                    ValidateNew => None,
                    _ => origin.or(same),
                };
                self.problems = match how {
                    ValidateDelete => validate::deletion(database, &name, &cells),
                    _ => {
                        let only_given = how == ValidateField;
                        let places = &self.places;
                        let looked = |place: usize| match only_given {
                            true => places
                                .iter()
                                .position(|&one| one == place)
                                .is_some_and(|field| !record.get(field + 1).is_null()),
                            false => true,
                        };
                        validate::row(database, &name, &cells, own, !only_given, &looked)
                    }
                };
                if !self.problems.is_empty() {
                    return Err(error::INVALID_DATA);
                }
            }
        }
        Ok(())
    }

    fn modify_streams(
        &mut self,
        database: &mut Database,
        list: &str,
        how: Change,
        record: &mut Record,
    ) -> Answer {
        let columns = table(database, list)?;
        let cells = self.whole(&columns, record, None);
        drop(columns);
        let name = cells[0].show();
        let exists = match list == STORAGES {
            true => database.storages.contains_key(&name),
            false => database.stream(&name).is_some(),
        };
        match how {
            Change::Insert | Change::InsertTemporary if exists => Err(error::FUNCTION_FAILED),
            Change::Insert
            | Change::InsertTemporary
            | Change::Assign
            | Change::Replace
            | Change::Update
            | Change::Merge => set_stream(database, list, &name, &cells[1]),
            Change::Delete => delete_stream(database, list, &name),
            // What a storage has inside is not one file.
            Change::Seek | Change::Refresh if list == STORAGES => match exists {
                true => Ok(()),
                false => Err(error::FUNCTION_FAILED),
            },
            Change::Seek | Change::Refresh => {
                let found = Cell::Stream(database.stream(&name).ok_or(error::FUNCTION_FAILED)?);
                let all = [cells[0].clone(), found];
                *record = Record::of(self.places.iter().map(|&place| all[place].clone()));
                Ok(())
            }
            _ => Err(error::INVALID_PARAMETER),
        }
    }
}

fn set_stream(database: &mut Database, list: &str, name: &str, data: &Cell) -> Answer {
    /// The longest name that fits in the file, once it is compressed.
    const LONGEST: usize = 31;
    if list == STORAGES {
        // It is given as the file that it was.
        let data = stream(data)?.read().map_err(|_| error::FUNCTION_FAILED)?;
        let storage = Storage::read(&data).ok_or(error::FUNCTION_FAILED)?;
        if name.is_empty() || name.encode_utf16().count() > LONGEST {
            return Err(error::BAD_QUERY_SYNTAX);
        }
        database.is_changed = true;
        database.storages.insert(name.into(), storage);
        return Ok(());
    }
    let stored = crate::encoding::stored_name(name, false);
    if name.is_empty() || stored.encode_utf16().count() > LONGEST {
        return Err(error::BAD_QUERY_SYNTAX);
    }
    let source = stream(data)?;
    database.is_changed = true;
    database.streams.insert(name.into(), source);
    Ok(())
}

fn delete_stream(database: &mut Database, list: &str, name: &str) -> Answer {
    database.is_changed = true;
    let is_removed = match list == STORAGES {
        true => database.storages.remove(name).is_some(),
        false => database.streams.remove(name).is_some(),
    };
    is_removed.then_some(()).ok_or(error::FUNCTION_FAILED)
}

/// What a query that is not `SELECT` does.
fn change(query: &Query, database: &mut Database, given: &Record) -> Answer {
    match query {
        Query::Select { .. } => {}
        Query::Insert {
            table: name,
            fields,
            values,
            is_temporary,
        } => {
            let cells = {
                let tables = [table(database, name)?];
                let mut cells = vec![Cell::Null; tables[0].columns.len()];
                for (at, term) in values.iter().enumerate() {
                    let place = match fields.get(at) {
                        Some(field) => locate(field, &tables)?.1,
                        None => at,
                    };
                    if let Value::Fixed(cell) = value(term, &tables, given)? {
                        *cells.get_mut(place).ok_or(error::BAD_QUERY_SYNTAX)? = cell;
                    }
                }
                cells
            };
            if is_list_of_streams(name) {
                return set_stream(database, name, &cells[0].show(), &cells[1]);
            }
            database.insert(name, &cells, *is_temporary)?;
        }
        Query::Update {
            table: name,
            changes,
            condition,
        } => {
            let ids = chosen_ids(database, name, condition, given)?;
            let mut changed: Vec<(u64, String, Vec<Cell>)> = Vec::new();
            {
                let tables = [table(database, name)?];
                let mut set = Vec::new();
                for (field, term) in changes {
                    set.push((locate(field, &tables)?.1, value(term, &tables, given)?));
                }
                for row in tables[0].rows.iter().filter(|row| ids.contains(&row.id)) {
                    let mut cells = row.cells.clone();
                    for (place, value) in &set {
                        cells[*place] = value.get(&[&row.cells]).clone();
                    }
                    changed.push((row.id, row.cells[0].show(), cells));
                }
            }
            for (id, first, cells) in changed {
                match is_list_of_streams(name) {
                    true => set_stream(database, name, &first, &cells[1])?,
                    false => database.table_mut(name)?.change(id, &cells)?,
                }
            }
        }
        Query::Delete {
            table: name,
            condition,
        } => {
            let ids = chosen_ids(database, name, condition, given)?;
            if is_list_of_streams(name) {
                let names: Vec<String> = {
                    let streams = table(database, name)?;
                    let rows = streams.rows.iter().filter(|row| ids.contains(&row.id));
                    rows.map(|row| row.cells[0].show()).collect()
                };
                for one in names {
                    delete_stream(database, name, &one)?;
                }
                return Ok(());
            }
            database.table_mut(name)?.remove_all(&ids);
        }
        Query::Create {
            table: name,
            columns,
            is_held,
        } => create(database, name, columns, *is_held)?,
        Query::Drop(name) => {
            database.is_changed = true;
            let removed = database.tables.remove(name);
            removed.ok_or(error::BAD_QUERY_SYNTAX)?;
        }
        Query::Add(name, column) => {
            let table = database.table_mut(name);
            let table = table.map_err(|_| error::BAD_QUERY_SYNTAX)?;
            // With rows, those that there are would be left without something that they need.
            let is_needed = !column.has(kind::NULLABLE) && !table.rows.is_empty();
            if table.column(&column.name).is_some() || is_needed {
                return Err(error::BAD_QUERY_SYNTAX);
            }
            table.columns.push(column.clone());
            for row in &mut table.rows {
                row.cells.push(Cell::Null);
            }
        }
        Query::Hold(name, holds) => {
            let table = database.tables.get_mut(name);
            let table = table.ok_or(error::BAD_QUERY_SYNTAX)?;
            if *holds {
                table.holds += 1;
            } else {
                table.holds = table.holds.saturating_sub(1);
                if table.holds == 0 && table.is_temporary {
                    database.tables.remove(name);
                }
            }
        }
    }
    Ok(())
}

/// The table that a query looks for and is not there.
pub fn missing_table(database: &Database, text: &str) -> Option<String> {
    let names = match parse(text).ok()? {
        Query::Select { tables, .. } => tables,
        Query::Update { table, .. }
        | Query::Insert { table, .. }
        | Query::Delete { table, .. }
        | Query::Drop(table)
        | Query::Add(table, _)
        | Query::Hold(table, _) => vec![table],
        Query::Create { .. } => Vec::new(),
    };
    let mut names = names.into_iter();
    names.find(|name| table(database, name).is_err())
}

/// Adds a table, with what is asked of one.
pub fn create(database: &mut Database, name: &str, columns: &[Column], is_held: bool) -> Answer {
    const MOST: usize = 32;
    let mut names = HashSet::new();
    let is_repeated = columns.iter().any(|column| !names.insert(&column.name));
    // The keys go first.
    let has_key = columns.first().is_some_and(|column| column.has(kind::KEY));
    let is_known = table(database, name).is_ok();
    if is_known || is_repeated || !has_key || columns.len() > MOST || !is_name(name) {
        return Err(error::BAD_QUERY_SYNTAX);
    }
    let mut table = Table::new(name, columns.to_vec());
    table.is_temporary = columns.iter().all(|one| one.has(kind::TEMPORARY));
    table.holds = is_held as u32;
    database.is_changed = true;
    database.tables.insert(name.into(), table);
    Ok(())
}

/// Up to 31 letters, which fit in the name of its stream, and that are those of a name.
fn is_name(name: &str) -> bool {
    let stored = crate::encoding::stored_name(name, true);
    !name.is_empty() && stored.encode_utf16().count() <= 31 && !name.contains(['\\', '/', ':', '!'])
}
