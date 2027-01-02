//! The records: lists of values, which count from one. In the zero is the text that they are put in.

use crate::handles::{Object, keep, lock, record, session};
use crate::text::{Letter, give, given};
use crate::{code, error};
use installer::Answer;
use installer::database::{Cell, Source};
use installer::expression::{self, Scope};
use installer::view::Record;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// A record that someone has, with how much of each file they have read.
#[derive(Default)]
pub struct Held {
    pub record: Record,
    read: HashMap<u32, (Arc<Vec<u8>>, usize)>,
}

pub fn keep_record(record: Record) -> u32 {
    let held = Held {
        record,
        read: HashMap::new(),
    };
    keep(Object::Record(Arc::new(Mutex::new(held))))
}

thread_local! {
    /// What the last function that failed has to say.
    static LAST: RefCell<Option<Record>> = const { RefCell::new(None) };
}

/// Notes down why something failed, with the number that the message has in Windows.
pub fn explain(number: i32, values: &[&str]) {
    let first = [Cell::Int(number)].into_iter();
    let values = values.iter().map(|text| Cell::text(text));
    LAST.set(Some(Record::of(first.chain(values))));
}

pub unsafe fn get_last_error_record() -> u32 {
    LAST.take().map_or(0, keep_record)
}

pub unsafe fn create_record(count: u32) -> u32 {
    match count {
        0..=0xFFFF => keep_record(Record::new(count as usize)),
        _ => 0,
    }
}

pub unsafe fn record_get_field_count(handle: u32) -> u32 {
    let count = |held: Arc<Mutex<Held>>| lock(&held).record.values().len() as u32;
    record(handle).map_or(u32::MAX, count)
}

pub unsafe fn record_is_null(handle: u32, field: u32) -> i32 {
    let is_null = |held: Arc<Mutex<Held>>| lock(&held).record.get(field as usize).is_null();
    record(handle).is_ok_and(is_null).into()
}

pub unsafe fn record_data_size(handle: u32, field: u32) -> u32 {
    let Ok(held) = record(handle) else { return 0 };
    let held = lock(&held);
    match held.record.get(field as usize) {
        Cell::Null => 0,
        Cell::Int(_) => 4,
        Cell::Text(text) => text.encode_utf16().count() as u32,
        Cell::Stream(source) => source.len() as u32,
    }
}

pub unsafe fn record_get_integer(handle: u32, field: u32) -> i32 {
    /// What there is when there is nothing.
    const NULL: i32 = i32::MIN;
    let Ok(held) = record(handle) else {
        return NULL;
    };
    let number = lock(&held).record.get(field as usize).as_number();
    number.unwrap_or(NULL)
}

pub unsafe fn record_get_string<L: Letter>(
    handle: u32,
    field: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    let held = match record(handle) {
        Ok(held) => held,
        Err(error) => return error,
    };
    let cell = lock(&held).record.get(field as usize).clone();
    match cell {
        Cell::Stream(_) => error::INVALID_DATATYPE,
        // SAFETY: the caller guarantees the room.
        cell => unsafe { give(&cell.show(), target, size) },
    }
}

fn set(handle: u32, field: u32, cell: Cell, wrong: u32) -> Answer {
    let held = record(handle)?;
    let mut held = lock(&held);
    held.read.remove(&field);
    let place = held.record.cells.get_mut(field as usize).ok_or(wrong)?;
    *place = cell;
    Ok(())
}

pub unsafe fn record_set_integer(handle: u32, field: u32, value: i32) -> u32 {
    const NULL: i32 = i32::MIN;
    let cell = match value {
        NULL => Cell::Null,
        value => Cell::Int(value),
    };
    code(set(handle, field, cell, error::INVALID_FIELD))
}

pub unsafe fn record_set_string<L: Letter>(handle: u32, field: u32, value: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let value = unsafe { given(value) }.unwrap_or_default();
    let cell = Cell::text(&value);
    code(set(handle, field, cell, error::INVALID_PARAMETER))
}

pub unsafe fn record_set_stream<L: Letter>(handle: u32, field: u32, path: *const L) -> u32 {
    // SAFETY: the caller guarantees the text.
    let path = unsafe { given(path) };
    let set = || {
        let Some(path) = path else {
            // It is read again from the start.
            let held = record(handle)?;
            let mut held = lock(&held);
            if !matches!(held.record.get(field as usize), Cell::Stream(_)) {
                return Err(error::INVALID_FIELD);
            }
            held.read.remove(&field);
            return Ok(());
        };
        let data = std::fs::read(path).map_err(|_| error::BAD_PATHNAME)?;
        let cell = Cell::Stream(Source::new(data));
        set(handle, field, cell, error::INVALID_FIELD)
    };
    code(set())
}

pub unsafe fn record_read_stream(handle: u32, field: u32, target: *mut u8, size: *mut u32) -> u32 {
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let read = || {
        let held = record(handle)?;
        let mut held = lock(&held);
        let source = match held.record.get(field as usize) {
            Cell::Stream(source) => source.clone(),
            _ => return Err(error::INVALID_DATATYPE),
        };
        if let std::collections::hash_map::Entry::Vacant(place) = held.read.entry(field) {
            let data = source.read().map_err(|_| error::FUNCTION_FAILED)?;
            place.insert((Arc::new(data), 0));
        }
        let (data, at) = held.read.get_mut(&field).ok_or(error::FUNCTION_FAILED)?;
        let rest = &data[*at..];
        // SAFETY: the caller guarantees the room that it says.
        unsafe {
            if target.is_null() {
                *size = rest.len() as u32;
                return Ok(());
            }
            let count = rest.len().min(*size as usize);
            target.copy_from_nonoverlapping(rest.as_ptr(), count);
            *size = count as u32;
            *at += count;
        }
        Ok(())
    };
    code(read())
}

pub unsafe fn record_clear_data(handle: u32) -> u32 {
    let clear = || {
        let held = record(handle)?;
        let mut held = lock(&held);
        held.record.cells.fill(Cell::Null);
        held.read.clear();
        Ok(())
    };
    code(clear())
}

/// What a text with names between brackets finds: the fields of a record, and what an installation
/// has, if there is one.
struct Fields<'a> {
    record: &'a Record,
    rest: Option<&'a dyn Scope>,
}

impl Scope for Fields<'_> {
    fn property(&self, name: &str) -> Option<String> {
        if let Ok(field) = name.parse::<usize>() {
            let cell = self.record.get(field);
            return (!cell.is_null()).then(|| cell.show());
        }
        match self.rest {
            Some(rest) => rest.property(name),
            // There is nowhere to look it up.
            None => Some(format!("[{name}]")),
        }
    }

    fn file(&self, name: &str) -> Option<String> {
        self.rest?.file(name)
    }

    fn component(&self, name: &str) -> Option<String> {
        self.rest?.component(name)
    }

    fn state(&self, mark: char, name: &str) -> i64 {
        self.rest.map_or(-1, |rest| rest.state(mark, name))
    }
}

/// The text of a record. Without one of its own, it says all its fields.
pub fn format(record: &Record, scope: Option<&dyn Scope>) -> String {
    let template = match record.get(0).as_text() {
        Some(template) => template.to_string(),
        None => {
            let count = record.values().len();
            (1..=count).map(|n| format!("{n}: [{n}] ")).collect()
        }
    };
    let rest = scope;
    expression::text(&Fields { record, rest }, &template)
}

pub unsafe fn format_record<L: Letter>(
    install: u32,
    handle: u32,
    target: *mut L,
    size: *mut u32,
) -> u32 {
    let make = || {
        let held = record(handle)?;
        let copy = lock(&held).record.clone();
        match install {
            0 => Ok(format(&copy, None)),
            install => session(install)?.with(|work| Ok(format(&copy, Some(&work.state)))),
        }
    };
    match make() {
        // SAFETY: the caller guarantees the room.
        Ok(text) => unsafe { give(&text, target, size) },
        Err(error) => error,
    }
}
