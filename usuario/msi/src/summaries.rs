//! The summary of a package: who made it, for which processor and with which languages.

use crate::databases::Base;
use crate::handles::{Object, database, keep, lock, summary};
use crate::text::{Letter, give, given, or_empty, put};
use crate::{code, error};
use installer::database::Database;
use installer::summary::{Property, Summary, id};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// A summary that someone has open.
pub struct Open {
    summary: Summary,
    /// How many can still be changed.
    left: u32,
    place: Place,
}

enum Place {
    /// With its database.
    Base(Base),
    File(Box<Database>),
}

pub unsafe fn get_summary_information<L: Letter>(
    handle: u32,
    path: *const L,
    left: u32,
    target: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees the text.
    let path = unsafe { or_empty(path) };
    let open = || {
        if target.is_null() || (handle == 0) == path.is_empty() {
            return Err(error::INVALID_PARAMETER);
        }
        let (summary, place) = match handle {
            0 => {
                let opened = Database::open(Path::new(&path)).map_err(|_| error::OPEN_FAILED)?;
                (opened.summary.clone(), Place::File(Box::new(opened)))
            }
            handle => {
                let base = database(handle)?;
                let summary = base.with(|database| Ok(database.summary.clone()))?;
                (summary, Place::Base(base))
            }
        };
        let open = Open {
            summary,
            left,
            place,
        };
        let object = Object::Summary(Arc::new(Mutex::new(open)));
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(keep(object)) };
        Ok(())
    };
    code(open())
}

pub unsafe fn summary_info_get_property_count(handle: u32, target: *mut u32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let count = summary(handle).map(|open| {
        let count = lock(&open).summary.0.len() as u32;
        // SAFETY: it is not null, and the caller guarantees it.
        unsafe { target.write(count) };
    });
    code(count)
}

/// The types of the values, those of `VARIANT`.
mod kind {
    pub const EMPTY: u32 = 0;
    pub const SHORT: u32 = 2;
    pub const INT: u32 = 3;
    pub const TEXT: u32 = 30;
    pub const TIME: u32 = 64;
}

fn kind_of(number: u32) -> Option<u32> {
    Some(match number {
        id::CODEPAGE => kind::SHORT,
        2..=9 | 18 => kind::TEXT,
        10..=13 => kind::TIME,
        14..=16 | 19 => kind::INT,
        _ => return None,
    })
}

pub unsafe fn summary_info_get_property<L: Letter>(
    handle: u32,
    number: u32,
    what: *mut u32,
    integer: *mut i32,
    time: *mut [u32; 2],
    target: *mut L,
    size: *mut u32,
) -> u32 {
    if number > id::LAST {
        return error::UNKNOWN_PROPERTY;
    }
    let open = match summary(handle) {
        Ok(open) => open,
        Err(error) => return error,
    };
    let open = lock(&open);
    // SAFETY: the caller guarantees what is not null.
    unsafe {
        match open.summary.0.get(&number) {
            None => put(what, kind::EMPTY),
            Some(Property::Short(value)) => {
                put(what, kind::SHORT);
                put(integer, (*value).into());
            }
            Some(Property::Int(value)) => {
                put(what, kind::INT);
                put(integer, *value);
            }
            Some(Property::Time(value)) => {
                put(what, kind::TIME);
                put(time, [*value as u32, (*value >> 32) as u32]);
            }
            Some(Property::Text(text)) => {
                put(what, kind::TEXT);
                return give(text, target, size);
            }
        }
    }
    error::SUCCESS
}

pub unsafe fn summary_info_set_property<L: Letter>(
    handle: u32,
    number: u32,
    what: u32,
    integer: i32,
    time: *mut [u32; 2],
    text: *const L,
) -> u32 {
    // SAFETY: the caller guarantees what is not null.
    let (time, text) = unsafe { (time.as_ref().copied(), given(text)) };
    let set = || {
        let wanted = kind_of(number).ok_or(error::UNKNOWN_PROPERTY)?;
        let open = summary(handle)?;
        let mut open = lock(&open);
        let value = match what {
            kind::EMPTY => None,
            what if what != wanted => return Err(error::DATATYPE_MISMATCH),
            kind::SHORT => Some(Property::Short(integer as i16)),
            kind::INT => Some(Property::Int(integer)),
            kind::TIME => {
                let [low, high] = time.ok_or(error::INVALID_PARAMETER)?;
                Some(Property::Time(u64::from(high) << 32 | u64::from(low)))
            }
            _ => Some(Property::Text(text.ok_or(error::INVALID_PARAMETER)?)),
        };
        if open.left == 0 {
            return Err(error::FUNCTION_FAILED);
        }
        open.left -= 1;
        match value {
            Some(value) => _ = open.summary.0.insert(number, value),
            None => _ = open.summary.0.remove(&number),
        }
        Ok(())
    };
    code(set())
}

pub unsafe fn summary_info_persist(handle: u32) -> u32 {
    let persist = || {
        let open = summary(handle)?;
        let mut open = lock(&open);
        let new = open.summary.clone();
        match &mut open.place {
            Place::Base(base) => base.with(|database| {
                database.summary = new;
                database.is_changed = true;
                Ok(())
            }),
            Place::File(file) => {
                file.summary = new;
                file.save().map_err(|_| error::FUNCTION_FAILED)
            }
        }
    };
    code(persist())
}
