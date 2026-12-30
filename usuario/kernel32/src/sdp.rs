//! The part of `bluetoothapis` that reads the records with which devices tell what they offer. It
//! only looks at the bytes that it is given.

use crate::{Bool, FALSE, TRUE, error, fail};
use core::ffi::c_void;

const NO_MORE_ITEMS: u32 = 259;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// The kinds of element. The numbers are those with which they are written.
mod kind {
    pub const NOTHING: u8 = 0;
    pub const UNSIGNED: u8 = 1;
    pub const SIGNED: u8 = 2;
    pub const IDENTIFIER: u8 = 3;
    pub const TEXT: u8 = 4;
    pub const TRUTH: u8 = 5;
    pub const SEQUENCE: u8 = 6;
    pub const ADDRESS: u8 = 8;
}

/// An element: its kind, where its value starts and how much it takes up.
#[derive(Clone, Copy)]
struct Element {
    kind: u8,
    start: usize,
    size: usize,
}

fn measure(bytes: &[u8]) -> Option<Element> {
    let &first = bytes.first()?;
    let (kind, size) = (first >> 3, first & 7);
    let long = |count: usize| {
        let add = |sum: usize, &byte: &u8| sum << 8 | byte as usize;
        Some((1 + count, bytes.get(1..1 + count)?.iter().fold(0, add)))
    };
    let is_right = match kind {
        kind::NOTHING | kind::TRUTH => size == 0,
        kind::UNSIGNED | kind::SIGNED => size <= 4,
        kind::IDENTIFIER => [1, 2, 4].contains(&size),
        kind::TEXT..=kind::ADDRESS => size >= 5,
        _ => false,
    };
    let (start, size) = match size {
        _ if !is_right => return None,
        _ if kind == kind::NOTHING => (1, 0),
        0..=4 => (1, 1 << size),
        size => long(1 << (size - 5))?,
    };
    let is_whole = bytes.len() - start >= size;
    is_whole.then_some(Element { kind, start, size })
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Piece {
    start: *const u8,
    size: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union Value {
    number: [u64; 2],
    guid: Guid,
    piece: Piece,
}

#[repr(C)]
pub struct ElementData {
    kind: u32,
    exact: u32,
    value: Value,
}

const _: () = assert!(size_of::<ElementData>() == 24);

impl Element {
    fn read(self, bytes: &[u8]) -> ElementData {
        let whole = &bytes[..self.start + self.size];
        let inside = &whole[self.start..];
        let add = |sum: u128, &byte: &u8| sum << 8 | byte as u128;
        // Only the short ones are numbers.
        let number = match inside.len() {
            0..=16 => inside.iter().fold(0, add),
            _ => 0,
        };
        let level = self.size.max(1).trailing_zeros() << 8;
        let halves = |number: u128| Value {
            number: [number as u64, (number >> 64) as u64],
        };
        let (exact, value) = match self.kind {
            kind::UNSIGNED => (0x10 | level, halves(number)),
            kind::SIGNED => {
                let empty = 128 - 8 * self.size as u32;
                let number = (number as i128) << empty >> empty;
                (0x20 | level, halves(number as u128))
            }
            // The one of 32 bits has the number that Microsoft gave it.
            kind::IDENTIFIER if self.size == 4 => (0x220, halves(number)),
            kind::IDENTIFIER if self.size == 2 => (0x130, halves(number)),
            kind::IDENTIFIER => {
                let guid = Guid {
                    data1: (number >> 96) as u32,
                    data2: (number >> 80) as u16,
                    data3: (number >> 64) as u16,
                    data4: (number as u64).to_be_bytes(),
                };
                (0x430, Value { guid })
            }
            kind::TRUTH => (0, halves((number != 0).into())),
            kind::NOTHING => (0, halves(0)),
            _ => {
                // A list is given with its header, so that it can be gone through later.
                let is_list = (kind::SEQUENCE..kind::ADDRESS).contains(&self.kind);
                let piece = if is_list { whole } else { inside };
                let (start, size) = (piece.as_ptr(), piece.len() as u32);
                let mut value = halves(0);
                value.piece = Piece { start, size };
                (0, value)
            }
        };
        ElementData {
            kind: self.kind.into(),
            exact,
            value,
        }
    }
}

unsafe fn stream<'a>(start: *const u8, size: u32) -> Option<&'a [u8]> {
    if start.is_null() || size == 0 {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts(start, size as usize) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSdpGetElementData(
    start: *const u8,
    size: u32,
    target: *mut ElementData,
) -> u32 {
    let bytes = unsafe { stream(start, size) };
    let read = bytes.and_then(|bytes| Some(measure(bytes)?.read(bytes)));
    match read {
        Some(data) if !target.is_null() => {
            unsafe { target.write(data) };
            0
        }
        _ => error::INVALID_PARAMETER,
    }
}

/// The handle is where the next element is, and zero at the beginning.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSdpGetContainerElementData(
    start: *const u8,
    size: u32,
    place: *mut u64,
    target: *mut ElementData,
) -> u32 {
    let inside = unsafe { stream(start, size) }.and_then(|bytes| {
        let list = measure(bytes)?;
        let is_list = (kind::SEQUENCE..kind::ADDRESS).contains(&list.kind);
        is_list.then(|| &bytes[list.start..list.start + list.size])
    });
    let (Some(inside), false) = (inside, place.is_null() || target.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    let first = inside.as_ptr() as u64;
    let at = match unsafe { *place } {
        0 => 0,
        next => next.wrapping_sub(first) as usize,
    };
    match inside.get(at..) {
        Some([]) => NO_MORE_ITEMS,
        Some(rest) => match measure(rest) {
            Some(element) => {
                unsafe {
                    target.write(element.read(rest));
                    *place = first + (at + element.start + element.size) as u64;
                }
                0
            }
            None => error::INVALID_PARAMETER,
        },
        None => error::INVALID_PARAMETER,
    }
}

/// Goes through the attributes of a record: each one is its number and its value. `None` if it is not
/// well written.
fn each(record: &[u8], mut found: impl FnMut(u16, &[u8]) -> bool) -> Option<()> {
    let list = measure(record).filter(|list| list.kind == kind::SEQUENCE)?;
    let mut rest = &record[list.start..list.start + list.size];
    while !rest.is_empty() {
        let id = measure(rest).filter(|id| id.kind == kind::UNSIGNED && id.size == 2)?;
        let number = u16::from_be_bytes(rest[id.start..][..2].try_into().ok()?);
        rest = &rest[id.start + id.size..];
        let value = measure(rest)?;
        let (value, others) = rest.split_at(value.start + value.size);
        if !found(number, value) {
            break;
        }
        rest = others;
    }
    Some(())
}

/// The value of an attribute, or the error.
fn attribute(record: &[u8], wanted: u16) -> Result<&[u8], u32> {
    let start = record.as_ptr() as usize;
    let mut found = None;
    let result = each(record, |id, value| {
        if id == wanted {
            let at = value.as_ptr() as usize - start;
            found = Some(at..at + value.len());
        }
        found.is_none()
    });
    result.ok_or(error::INVALID_PARAMETER)?;
    found
        .map(|range| &record[range])
        .ok_or(error::FILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSdpGetAttributeValue(
    start: *const u8,
    size: u32,
    id: u16,
    target: *mut ElementData,
) -> u32 {
    let (Some(record), false) = (unsafe { stream(start, size) }, target.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    match attribute(record, id) {
        Ok(value) => {
            let element = measure(value).expect("it has already been measured");
            unsafe { target.write(element.read(value)) };
            0
        }
        Err(error) => error,
    }
}

type Told = unsafe extern "system" fn(u32, *const u8, u32, *mut c_void) -> Bool;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSdpEnumAttributes(
    start: *const u8,
    size: u32,
    callback: Option<Told>,
    context: *mut c_void,
) -> Bool {
    let (Some(record), Some(callback)) = (unsafe { stream(start, size) }, callback) else {
        return fail(error::INVALID_PARAMETER);
    };
    let result = each(record, |id, value| {
        // SAFETY: whoever calls answers for it.
        unsafe { callback(id.into(), value.as_ptr(), value.len() as u32, context) != FALSE }
    });
    match result {
        Some(()) => TRUE,
        None => fail(error::INVALID_PARAMETER),
    }
}

/// How a text is written, and from which number the attributes with its language start.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Language {
    encoding: u16,
    name: u16,
    base: u16,
}

/// The first language of a record.
fn language(record: &[u8]) -> Option<Language> {
    const LANGUAGES: u16 = 0x0006;
    let list = attribute(record, LANGUAGES).ok()?;
    let mut rest = &list[measure(list)?.start..];
    let mut next = || {
        let one = measure(rest).filter(|one| one.kind == kind::UNSIGNED && one.size == 2)?;
        let number = u16::from_be_bytes(rest[one.start..][..2].try_into().ok()?);
        rest = &rest[one.start + one.size..];
        Some(number)
    };
    Some(Language {
        encoding: next()?,
        name: next()?,
        base: next()?,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSdpGetString(
    start: *const u8,
    size: u32,
    wanted: *const Language,
    offset: u16,
    target: *mut u16,
    length: *mut u32,
) -> u32 {
    /// What there is if the record does not say it: English, in UTF-8.
    const USUAL: Language = Language {
        encoding: 0x656E,
        name: UTF8,
        base: 0x0100,
    };
    const UTF8: u16 = 106;
    const UTF16: u16 = 1013;
    let (Some(record), false) = (unsafe { stream(start, size) }, length.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    let chosen = match wanted.is_null() {
        true => language(record).unwrap_or(USUAL),
        false => unsafe { *wanted },
    };
    let value = match attribute(record, chosen.base.wrapping_add(offset)) {
        Ok(value) => value,
        Err(error) => return error,
    };
    let Some(text) = measure(value).filter(|value| value.kind == kind::TEXT) else {
        return error::INVALID_PARAMETER;
    };
    let text = &value[text.start..];
    let mut units: alloc::vec::Vec<u16> = match chosen.name {
        UTF16 => {
            let pairs = text.chunks_exact(2);
            pairs
                .map(|two| u16::from_be_bytes([two[0], two[1]]))
                .collect()
        }
        _ => alloc::string::String::from_utf8_lossy(text)
            .encode_utf16()
            .collect(),
    };
    // Some already come with their ending.
    while units.last() == Some(&0) {
        units.pop();
    }
    units.push(0);
    let room = unsafe { *length } as usize;
    unsafe { *length = units.len() as u32 };
    if target.is_null() || room < units.len() {
        return error::MORE_DATA;
    }
    unsafe { units.as_ptr().copy_to_nonoverlapping(target, units.len()) };
    0
}
