//! `propsys.dll`: property values (`PROPVARIANT`), which are like those of `VARIANT` plus lists,
//! ordinary texts, dates and classes. The property store is the in-memory one: windrost files do not
//! have them, and none is described.

use crate::array::{
    Array, SafeArrayAccessData, SafeArrayCreateVector, SafeArrayDestroy, SafeArrayUnaccessData,
    elements,
};
use crate::bags::{BAG, Named, bag_of};
use crate::object::{Object, Table, guid, query};
use crate::value::Value;
use crate::variant::{self, VariantInit, kind, kind_of, write_array};
use crate::{
    E_INVALIDARG, E_OUTOFMEMORY, S_OK, SysFreeString, TYPE_MISMATCH, lstrlenW, new_text, text,
};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use comun::zone::SystemTime;
use core::cmp::Ordering;
use core::ptr;

/// A whole value: the type in the first two bytes and the content from the eighth.
pub type Whole = [u64; 3];
pub type Result<T> = core::result::Result<T, i32>;

pub const TEXT: u16 = 30;
pub const WIDE_TEXT: u16 = 31;
pub const TIME: u16 = 64;
pub const CLASS: u16 = 72;
pub const VECTOR: u16 = 0x1000;

pub const ELEMENT_NOT_FOUND: i32 = 0x8002_802B_u32 as i32;
/// `ERROR_INSUFFICIENT_BUFFER`.
pub const TOO_SHORT: i32 = 0x8007_007A_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

crate::lazy::lazy! { c"ole32.dll":
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
    fn PropVariantClear(value: *mut u8) -> i32;
    fn PropVariantCopy(target: *mut u8, source: *const u8) -> i32;
}

crate::lazy::lazy! { c"shlwapi.dll":
    fn StrCmpLogicalW(first: *const u16, second: *const u16) -> i32;
}

crate::lazy::lazy! { c"user32.dll":
    fn LoadStringW(module: u64, number: u32, target: *mut *const u16, size: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(time: *const u64, target: *mut SystemTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        zone: u64,
        source: *const SystemTime,
        target: *mut SystemTime,
    ) -> i32;
    fn SystemTimeToFileTime(source: *const SystemTime, target: *mut u64) -> i32;
}

pub fn status(result: Result<()>) -> i32 {
    result.err().unwrap_or(S_OK)
}

/// A new block the program frees with `CoTaskMemFree`.
pub fn block(data: &[u8]) -> Result<*mut u8> {
    // SAFETY: the block has the size that is copied.
    unsafe {
        let block = CoTaskMemAlloc(data.len().max(1));
        if block.is_null() {
            return Err(E_OUTOFMEMORY);
        }
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        Ok(block)
    }
}

pub fn wide_block(text: &[u16]) -> Result<*mut u8> {
    let units = text.iter().copied().chain([0]);
    block(&units.flat_map(u16::to_ne_bytes).collect::<Vec<u8>>())
}

pub fn whole(kind: u16, first: u64, second: u64) -> Whole {
    [kind as u64, first, second]
}

// --- Leerlos ---

pub fn element_size(kind: u16) -> Option<usize> {
    Some(match kind {
        kind::I1 | kind::UI1 => 1,
        kind::I2 | kind::UI2 | kind::BOOL => 2,
        kind::I4 | kind::UI4 | kind::INT | kind::UINT | kind::R4 | kind::ERROR => 4,
        kind::I8 | kind::UI8 | kind::R8 | kind::CY | kind::DATE | kind::BSTR => 8,
        TEXT | WIDE_TEXT | TIME => 8,
        CLASS => 16,
        kind::VARIANT => 24,
        _ => return None,
    })
}

/// The elements of a list. A single value is a list of one, and nothing, of none.
pub unsafe fn count(value: *const u8) -> usize {
    // SAFETY: the caller guarantees it.
    unsafe {
        match kind_of(value) {
            kind::EMPTY | kind::NULL => 0,
            kind if kind & VECTOR != 0 => value.add(8).cast::<u32>().read() as usize,
            kind if kind & kind::ARRAY != 0 => match array(value) {
                array if array.is_null() => 0,
                array => elements(array).0,
            },
            _ => 1,
        }
    }
}

unsafe fn array(value: *const u8) -> *const Array {
    // SAFETY: the caller guarantees it. It can go by reference.
    unsafe {
        let inside = value.add(8).cast::<*const Array>();
        match kind_of(value) & kind::BY_REFERENCE {
            0 => inside.read(),
            _ => inside.cast::<*const *const Array>().read().read(),
        }
    }
}

/// An element as a single value. It is not a copy: what it points to still belongs to the list.
pub unsafe fn element(value: *const u8, index: usize) -> Result<Whole> {
    // SAFETY: the caller guarantees it.
    unsafe {
        if index >= count(value) {
            return Err(E_INVALIDARG);
        }
        let own = kind_of(value);
        let kind = own & !(VECTOR | kind::ARRAY | kind::BY_REFERENCE);
        let start: *const u8 = match own {
            own if own & VECTOR != 0 => value.add(16).cast::<*const u8>().read(),
            own if own & kind::ARRAY != 0 => elements(array(value)).1,
            own if own & kind::BY_REFERENCE != 0 => value.add(8).cast::<*const u8>().read(),
            _ => return Ok(value.cast::<Whole>().read_unaligned()),
        };
        let size = element_size(kind).ok_or(TYPE_MISMATCH)?;
        if start.is_null() {
            return Err(E_INVALIDARG);
        }
        let start = start.add(index * size);
        Ok(match kind {
            kind::VARIANT => start.cast::<Whole>().read_unaligned(),
            // The identifier does not fit: where it is is given.
            CLASS => whole(kind, start as u64, 0),
            _ => {
                let mut content = [0; 8];
                content[..size].copy_from_slice(core::slice::from_raw_parts(start, size));
                whole(kind, u64::from_ne_bytes(content), 0)
            }
        })
    }
}

pub fn class_text(id: &[u8; 16]) -> Vec<u16> {
    let [a, b, c, d, e, f, g, h, rest @ ..] = *id;
    let first = u32::from_le_bytes([a, b, c, d]);
    let (second, third) = (u16::from_le_bytes([e, f]), u16::from_le_bytes([g, h]));
    let rest = u64::from_be_bytes(rest);
    let (fourth, last) = (rest >> 48, rest & 0xFFFF_FFFF_FFFF);
    let text = alloc::format!("{{{first:08X}-{second:04X}-{third:04X}-{fourth:04X}-{last:012X}}}");
    text.encode_utf16().collect()
}

/// `2026/12/27:18:30:00.000`.
fn time_text(time: u64) -> Vec<u16> {
    // SAFETY: it is a type made of numbers, and the pointer is valid during the call.
    let now = unsafe {
        let mut now: SystemTime = core::mem::zeroed();
        FileTimeToSystemTime(&time, &mut now);
        now
    };
    let text = alloc::format!(
        "{}/{:02}/{:02}:{:02}:{:02}:{:02}.{:03}",
        now.year,
        now.month,
        now.day,
        now.hour,
        now.minute,
        now.second,
        now.milliseconds
    );
    text.encode_utf16().collect()
}

/// Ten-thousandths of a millisecond in a day, and day zero of COM dates.
const DAY: f64 = 864e9;
const DATES_START: f64 = 109_205.0;

/// The text of a value that already is one, or that can only be understood in written form.
pub unsafe fn own_text(one: &Whole) -> Option<Vec<u16>> {
    // SAFETY: it is a single value of `element`.
    unsafe {
        let content = one[1];
        Some(match one[0] as u16 {
            WIDE_TEXT if content != 0 => {
                let text = content as *const u16;
                core::slice::from_raw_parts(text, lstrlenW(text) as usize).to_vec()
            }
            TEXT if content != 0 => {
                let text = core::ffi::CStr::from_ptr(content as *const i8);
                String::from_utf8_lossy(text.to_bytes())
                    .encode_utf16()
                    .collect()
            }
            WIDE_TEXT | TEXT => Vec::new(),
            kind::BSTR => variant::text(content as *const u16).to_vec(),
            CLASS if content != 0 => class_text(&*(content as *const [u8; 16])),
            TIME => time_text(content),
            _ => return None,
        })
    }
}

/// The whole value in written form. The elements of a list are separated by semicolons.
pub unsafe fn whole_text(value: *const u8, flags: u16) -> Result<Vec<u16>> {
    let mut all = Vec::new();
    // SAFETY: the caller guarantees it.
    unsafe {
        for index in 0..count(value) {
            if index > 0 {
                all.extend("; ".encode_utf16());
            }
            let one = element(value, index)?;
            match own_text(&one) {
                Some(text) => all.extend(text),
                None => {
                    let new = variant::convert((&raw const one).cast(), kind::BSTR, flags)?;
                    let text = new[1] as *mut u16;
                    all.extend(variant::text(text));
                    SysFreeString(text);
                }
            }
        }
    }
    Ok(all)
}

// --- Changing their type ---

/// A single value of another type, owned by whoever asks for it.
pub unsafe fn change(value: *const u8, wanted: u16, flags: u16) -> Result<Whole> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let own = kind_of(value);
        if own == wanted {
            let mut copy = [0; 3];
            return match PropVariantCopy((&raw mut copy).cast(), value) {
                S_OK => Ok(copy),
                error => Err(error),
            };
        }
        if wanted & VECTOR != 0 {
            return change_list(value, wanted & !VECTOR, flags);
        }
        match wanted {
            WIDE_TEXT => {
                let text = wide_block(&whole_text(value, flags)?)?;
                return Ok(whole(wanted, text as u64, 0));
            }
            TEXT => {
                let text = String::from_utf16_lossy(&whole_text(value, flags)?) + "\0";
                return Ok(whole(wanted, block(text.as_bytes())? as u64, 0));
            }
            kind::BSTR => {
                let text = new_text(&whole_text(value, flags)?)?;
                return Ok(whole(wanted, text as u64, 0));
            }
            _ => {}
        }
        // A list of one counts as its element.
        let one = match count(value) {
            0 | 1 if own & (VECTOR | kind::ARRAY) == 0 => value.cast::<Whole>().read_unaligned(),
            1 => element(value, 0)?,
            _ => return Err(TYPE_MISMATCH),
        };
        let from = one[0] as u16;
        if wanted == TIME {
            return Ok(whole(wanted, file_time(&one)?, 0));
        }
        let plain = match own_text(&one) {
            _ if from == TIME && wanted == kind::DATE => {
                let date = one[1] as f64 / DAY - DATES_START;
                return Ok(whole(wanted, date.to_bits(), 0));
            }
            _ if from == TIME => whole(kind::UI8, one[1], 0),
            _ if from == CLASS => return Err(TYPE_MISMATCH),
            Some(text) => {
                let text = new_text(&text)?;
                let source = whole(kind::BSTR, text as u64, 0);
                let done = variant::convert((&raw const source).cast(), wanted, flags);
                SysFreeString(text);
                return done;
            }
            None => one,
        };
        variant::convert((&raw const plain).cast(), wanted, flags)
    }
}

/// The same with each element.
unsafe fn change_list(value: *const u8, wanted: u16, flags: u16) -> Result<Whole> {
    let size = element_size(wanted).ok_or(TYPE_MISMATCH)?;
    // These two go whole in the list, and do not fit in the value.
    if matches!(wanted, CLASS | kind::VARIANT) {
        return Err(TYPE_MISMATCH);
    }
    let mut data = Vec::new();
    let mut result = Ok(());
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut done = Vec::new();
        for index in 0..count(value) {
            let one = element(value, index);
            match one.and_then(|one| change((&raw const one).cast(), wanted, flags)) {
                Ok(new) => {
                    data.extend_from_slice(&new[1].to_ne_bytes()[..size]);
                    done.push(new);
                }
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        let list = result.and_then(|()| block(&data));
        if list.is_err() {
            for mut one in done {
                PropVariantClear((&raw mut one).cast());
            }
        }
        let count = (data.len() / size) as u64;
        Ok(whole(wanted | VECTOR, count, list? as u64))
    }
}

fn file_time(one: &Whole) -> Result<u64> {
    let days = match one[0] as u16 {
        TIME | kind::UI8 | kind::I8 => return Ok(one[1]),
        kind::DATE => f64::from_bits(one[1]),
        // SAFETY: it is a single value of `element`.
        _ => match unsafe { own_text(one) } {
            Some(text) => Value::Text(&text).date()?,
            None => return Err(TYPE_MISMATCH),
        },
    };
    let units = (days + DATES_START) * DAY;
    (units >= 0.0).then_some(units as u64).ok_or(TYPE_MISMATCH)
}

/// Puts a new one where requested. Whatever was there is not released: it is unused space.
pub unsafe fn put(target: *mut u8, new: Result<Whole>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { target.cast::<Whole>().write(new.unwrap_or_default()) };
    status(new.map(drop))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantChangeType(
    target: *mut u8,
    source: *const u8,
    flags: u32,
    wanted: u16,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { put(target, change(source, wanted, flags as u16)) }
}

/// As a property that is not described would store it: texts, always of the same type.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSCoerceToCanonicalValue(_key: *const Key, value: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let wanted = match kind_of(value) {
            kind::BSTR | TEXT => WIDE_TEXT,
            _ => return S_OK,
        };
        match change(value, wanted, 0) {
            Ok(new) => {
                PropVariantClear(value);
                value.cast::<Whole>().write(new);
                S_OK
            }
            Err(error) => error,
        }
    }
}

/// Lists become `SAFEARRAY`, and texts, COM ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToVariant(source: *const u8, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        VariantInit(target);
        let own = kind_of(source);
        let wanted = match own & !(VECTOR | kind::ARRAY) {
            TEXT | WIDE_TEXT | CLASS => kind::BSTR,
            TIME => kind::DATE,
            same if same <= kind::UINT && same != 15 => same,
            _ => return TYPE_MISMATCH,
        };
        if own & kind::ARRAY != 0 {
            return variant::VariantCopy(target, source);
        }
        if own & VECTOR == 0 {
            return put(target, change(source, wanted, 0));
        }
        let Some(size) = element_size(wanted) else {
            return TYPE_MISMATCH;
        };
        let count = count(source);
        let array = SafeArrayCreateVector(wanted, 0, count as u32);
        let mut start = ptr::null_mut();
        if array.is_null() || SafeArrayAccessData(array, &mut start) != S_OK {
            return E_OUTOFMEMORY;
        }
        let mut result = Ok(());
        for index in 0..count {
            let one = element(source, index);
            let place = start.add(index * size);
            match one.and_then(|one| change((&raw const one).cast(), wanted, 0)) {
                Ok(new) if wanted == kind::VARIANT => place.cast::<Whole>().write(new),
                Ok(new) => place.copy_from_nonoverlapping((&raw const new[1]).cast(), size),
                Err(error) => {
                    result = Err(error);
                    break;
                }
            }
        }
        SafeArrayUnaccessData(array);
        match result {
            Ok(()) => write_array(target, wanted, array),
            Err(_) => drop(SafeArrayDestroy(array)),
        }
        status(result)
    }
}

// --- Getting something out of them ---

/// A number in written form or with decimals, rounded.
pub unsafe fn integer(value: *const u8) -> Result<i64> {
    // SAFETY: the caller guarantees it. Those of this type do not have to be released.
    unsafe { change(value, kind::I8, 0).map(|new| new[1] as i64) }
}

pub unsafe fn boolean(value: *const u8) -> Result<bool> {
    // SAFETY: same as above.
    unsafe {
        match kind_of(value) {
            kind::EMPTY => Ok(false),
            _ => change(value, kind::BOOL, 0).map(|new| new[1] as i16 != 0),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantGetElementCount(value: *const u8) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { count(value) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantGetElementCount(value: *const u8) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { count(value) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToStringAlloc(
    value: *const u8,
    target: *mut *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = whole_text(value, 0).and_then(|text| wide_block(&text));
        *target = text.unwrap_or(ptr::null_mut());
        status(text.map(drop))
    }
}

/// If it does not fit whole, gives what fits and says so.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToString(
    value: *const u8,
    target: *mut u16,
    size: u32,
) -> i32 {
    if target.is_null() || size == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let text = match whole_text(value, 0) {
            Ok(text) => text,
            Err(error) => return error,
        };
        let given = text.len().min(size as usize - 1);
        target.copy_from_nonoverlapping(text.as_ptr(), given);
        target.add(given).write(0);
        if given < text.len() { TOO_SHORT } else { S_OK }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToString(
    value: *const u8,
    target: *mut u16,
    size: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { PropVariantToString(value, target, size) }
}

/// The text inside, without copying it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToStringWithDefault(
    value: *const u8,
    default: *const u16,
) -> *const u16 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let content: *const u16 = value.add(8).cast::<*const u16>().read();
        match kind_of(value) {
            kind::EMPTY => &0,
            WIDE_TEXT | kind::BSTR if content.is_null() => &0,
            WIDE_TEXT | kind::BSTR => content,
            _ => default,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantGetStringElem(
    value: *const u8,
    index: u32,
    target: *mut *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = element(value, index as usize);
        let text = one.and_then(|one| match one[0] as u16 {
            WIDE_TEXT | TEXT | kind::BSTR => wide_block(&own_text(&one).unwrap_or_default()),
            _ => Err(TYPE_MISMATCH),
        });
        *target = text.unwrap_or(ptr::null_mut());
        status(text.map(drop))
    }
}

/// The first bytes of a list of them. There have to be at least as many as requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToBuffer(
    value: *const u8,
    target: *mut u8,
    size: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let start = match kind_of(value) {
            kind if kind == VECTOR | kind::UI1 => value.add(16).cast::<*const u8>().read(),
            kind if kind == kind::ARRAY | kind::UI1 => elements(array(value)).1,
            _ => return E_INVALIDARG,
        };
        if count(value) < size as usize {
            return E_INVALIDARG;
        }
        target.copy_from_nonoverlapping(start, size as usize);
    }
    S_OK
}

/// In Greenwich time, or in the local one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToFileTime(
    value: *const u8,
    wanted: u32,
    target: *mut u64,
) -> i32 {
    const LOCAL: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = value.cast::<Whole>().read_unaligned();
        if !matches!(one[0] as u16, TIME | kind::DATE) {
            return TYPE_MISMATCH;
        }
        let mut time = match file_time(&one) {
            Ok(time) => time,
            Err(error) => return error,
        };
        if wanted == LOCAL {
            let (mut source, mut local): (SystemTime, SystemTime) = core::mem::zeroed();
            FileTimeToSystemTime(&time, &mut source);
            SystemTimeToTzSpecificLocalTime(0, &source, &mut local);
            SystemTimeToFileTime(&local, &mut time);
        }
        target.write_unaligned(time);
    }
    S_OK
}

// --- Compararlos ---

/// How texts are compared (`PVCF_*`).
const EMPTY_LAST: u32 = 1;
const BY_LETTER: u32 = 0x2 | 0x4;
const BY_LETTER_ANY_CASE: u32 = 0x8 | 0x10;

unsafe fn compare_one(first: &Whole, second: &Whole, flags: u32) -> Result<Ordering> {
    // SAFETY: they are single values of `element`.
    unsafe {
        if let (Some(mut first), Some(mut second)) = (own_text(first), own_text(second)) {
            if flags & BY_LETTER != 0 {
                return Ok(first.cmp(&second));
            }
            if flags & BY_LETTER_ANY_CASE != 0 {
                let lower = |text: &[u16]| String::from_utf16_lossy(text).to_lowercase();
                return Ok(lower(&first).cmp(&lower(&second)));
            }
            first.push(0);
            second.push(0);
            return Ok(StrCmpLogicalW(first.as_ptr(), second.as_ptr()).cmp(&0));
        }
        // The second, like the first.
        let mut other = change((&raw const *second).cast(), first[0] as u16, 0)?;
        let done = match own_text(first).zip(own_text(&other)) {
            Some((first, second)) => Ok(first.cmp(&second)),
            None => variant::compare((&raw const *first).cast(), (&raw const other).cast()),
        };
        PropVariantClear((&raw mut other).cast());
        done
    }
}

unsafe fn compare(first: *const u8, second: *const u8, flags: u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let (left, right) = (count(first), count(second));
        if left == 0 || right == 0 {
            let order = left.cmp(&right) as i32;
            let last = flags & EMPTY_LAST != 0;
            return if last { -order } else { order };
        }
        for index in 0..left.min(right) {
            let (one, other) = (element(first, index), element(second, index));
            let (Ok(one), Ok(other)) = (one, other) else {
                return -1;
            };
            match compare_one(&one, &other, flags) {
                Ok(Ordering::Equal) => {}
                Ok(order) => return order as i32,
                // They cannot be compared.
                Err(_) => return -1,
            }
        }
        left.cmp(&right) as i32
    }
}

/// The unit of measure only changes dates, which are compared whole here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantCompareEx(
    first: *const u8,
    second: *const u8,
    _unit: u32,
    flags: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { compare(first, second, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantCompare(first: *const u8, second: *const u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { compare(first, second, 0) }
}

// --- Hacerlos ---

/// A list of `count` consecutive elements in memory.
unsafe fn list(kind: u16, data: *const u8, count: u32, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let size = element_size(kind).unwrap_or(1) * count as usize;
        let data = match size {
            0 => &[][..],
            size => core::slice::from_raw_parts(data, size),
        };
        let new = block(data).map(|block| whole(kind | VECTOR, count as u64, block as u64));
        put(target, new)
    }
}

macro_rules! lists {
    ($($name:ident: $type:ty = $kind:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            data: *const $type,
            count: u32,
            target: *mut u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { list($kind, data.cast(), count, target) }
        }
    )* };
}

lists! {
    InitPropVariantFromBuffer: u8 = kind::UI1;
    InitPropVariantFromInt16Vector: i16 = kind::I2;
    InitPropVariantFromUInt16Vector: u16 = kind::UI2;
    InitPropVariantFromInt32Vector: i32 = kind::I4;
    InitPropVariantFromUInt32Vector: u32 = kind::UI4;
    InitPropVariantFromInt64Vector: i64 = kind::I8;
    InitPropVariantFromUInt64Vector: u64 = kind::UI8;
    InitPropVariantFromDoubleVector: f64 = kind::R8;
    InitPropVariantFromFileTimeVector: u64 = TIME;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromBooleanVector(
    data: *const i32,
    count: u32,
    target: *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let each = (0..count as usize).map(|at| -((*data.add(at) != 0) as i16));
        let flags: Vec<i16> = each.collect();
        list(kind::BOOL, flags.as_ptr().cast(), count, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromCLSID(
    id: *const [u8; 16],
    target: *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let new = block(&*id).map(|block| whole(CLASS, block as u64, 0));
        put(target, new)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromFileTime(
    time: *const u64,
    target: *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { put(target, Ok(whole(TIME, time.read_unaligned(), 0))) }
}

pub unsafe fn text_list(texts: &[&[u16]], target: *mut u8) -> i32 {
    let mut blocks = Vec::new();
    let mut result = Ok(());
    for text in texts {
        match wide_block(text) {
            Ok(block) => blocks.push(block),
            Err(error) => result = Err(error),
        }
    }
    // SAFETY: the caller guarantees it; the blocks are from here.
    unsafe {
        let done = match result {
            Ok(()) => {
                let count = blocks.len() as u32;
                list(WIDE_TEXT, blocks.as_ptr().cast(), count, target)
            }
            Err(error) => put(target, Err(error)),
        };
        if done != S_OK {
            for block in blocks {
                CoTaskMemFree(block);
            }
        }
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromStringVector(
    texts: *const *const u16,
    count: u32,
    target: *mut u8,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let texts: Vec<_> = (0..count as usize).map(|at| text(*texts.add(at))).collect();
        text_list(&texts, target)
    }
}

/// A single one with semicolons: each piece is an element, without the spaces at the sides.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromStringAsVector(
    whole: *const u16,
    target: *mut u8,
) -> i32 {
    const SPACE: u16 = b' ' as u16;
    fn trim(mut text: &[u16]) -> &[u16] {
        while let [SPACE, rest @ ..] | [rest @ .., SPACE] = text {
            text = rest;
        }
        text
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let parts = text(whole).split(|&unit| unit == b';' as u16).map(trim);
        let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        match parts.is_empty() {
            true => put(target, Ok([0; 3])),
            false => text_list(&parts, target),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromResource(
    module: u64,
    number: u32,
    target: *mut u8,
) -> i32 {
    /// `HRESULT` for that resource not being there.
    const NOT_FOUND: i32 = 0x8007_0716_u32 as i32;
    // SAFETY: the caller guarantees it. Without a size, gives where the text is.
    unsafe {
        let mut start = ptr::null();
        let length = LoadStringW(module, number, &mut start, 0);
        let new = match length {
            1.. => wide_block(core::slice::from_raw_parts(start, length as usize)),
            _ => Err(NOT_FOUND),
        };
        put(target, new.map(|text| whole(WIDE_TEXT, text as u64, 0)))
    }
}

// --- Propiedades ---

/// `PROPERTYKEY`: from which set and which one.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Key {
    pub set: [u32; 4],
    pub number: u32,
}

/// None is described.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyDescription(
    _key: *const Key,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    ELEMENT_NOT_FOUND
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyDescriptionListFromString(
    _names: *const u16,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    ELEMENT_NOT_FOUND
}

pub const STORE: u128 = 0x886D8EEB_8CF2_4446_8D02_CDBA1DBDCF99;
const STORE_WITH_STATE: u128 = 0x3017056D_9A91_4E90_937D_746C72ABBF4F;

struct Property {
    key: Key,
    value: Whole,
    /// `PSC_STATE`.
    state: u32,
}

/// Releasing a value can call the program: it is never done with the lock taken.
impl Drop for Property {
    fn drop(&mut self) {
        // SAFETY: the value is its own.
        unsafe { PropVariantClear((&raw mut self.value).cast()) };
    }
}

/// What a store keeps: the properties, by their key, and what has been put in its bag with a name
/// that does not belong to any.
#[derive(Default)]
pub struct Contents {
    list: Lock<Vec<Property>>,
    pub named: Lock<Vec<Named>>,
}

pub type Store = Object<Contents>;

const NORMAL: u32 = 0;
const DIRTY: u32 = 2;

/// Those of `IPropertyStore` followed by those of `IPropertyStoreCache`.
static STORE_TABLE: Table<12> = Table([
    store_query as *const (),
    Store::add_reference as *const (),
    Store::release as *const (),
    store_count as *const (),
    store_key as *const (),
    store_get as *const (),
    store_set as *const (),
    store_commit as *const (),
    store_state as *const (),
    store_get_with_state as *const (),
    store_set_state as *const (),
    store_set_with_state as *const (),
]);

pub unsafe extern "system" fn store_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !target.is_null() && guid(id) == BAG {
            *target = bag_of(this);
            return S_OK;
        }
        query(this, id, target, &[STORE, STORE_WITH_STATE])
    }
}

unsafe extern "system" fn store_count(this: u64, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = Store::at(this).data.list.lock().len() as u32 };
    S_OK
}

unsafe extern "system" fn store_key(this: u64, index: u32, target: *mut Key) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match Store::at(this).data.list.lock().get(index as usize) {
            Some(property) => *target = property.key,
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

/// For one that is not there, an empty value.
pub unsafe extern "system" fn store_get(this: u64, key: *const Key, target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it. Copying only counts references to the objects.
    unsafe {
        VariantInit(target);
        let list = Store::at(this).data.list.lock();
        match list.iter().find(|one| one.key == *key) {
            Some(property) => PropVariantCopy(target, (&raw const property.value).cast()),
            None => S_OK,
        }
    }
}

unsafe fn store_put(this: u64, key: Key, value: *const u8, state: u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut copy = [0; 3];
        if !value.is_null() {
            let done = PropVariantCopy((&raw mut copy).cast(), value);
            if done != S_OK {
                return done;
            }
        }
        let new = Property {
            key,
            value: copy,
            state,
        };
        let mut list = Store::at(this).data.list.lock();
        let before = match list.iter_mut().find(|one| one.key == key) {
            Some(old) => Some(core::mem::replace(old, new)),
            None => {
                list.push(new);
                None
            }
        };
        drop(list);
        drop(before);
    }
    S_OK
}

pub unsafe extern "system" fn store_set(this: u64, key: *const Key, value: *const u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { store_put(this, *key, value, DIRTY) }
}

/// There is no file to save them to.
extern "system" fn store_commit(_: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn store_state(this: u64, key: *const Key, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let list = Store::at(this).data.list.lock();
        let found = list.iter().find(|one| one.key == *key);
        *target = found.map_or(NORMAL, |one| one.state);
        found.map_or(ELEMENT_NOT_FOUND, |_| S_OK)
    }
}

unsafe extern "system" fn store_get_with_state(
    this: u64,
    key: *const Key,
    value: *mut u8,
    state: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        VariantInit(value);
        match store_state(this, key, state) {
            S_OK => store_get(this, key, value),
            error => error,
        }
    }
}

unsafe extern "system" fn store_set_state(this: u64, key: *const Key, state: u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut list = Store::at(this).data.list.lock();
        match list.iter_mut().find(|one| one.key == *key) {
            Some(property) => property.state = state,
            None => return ELEMENT_NOT_FOUND,
        }
    }
    S_OK
}

unsafe extern "system" fn store_set_with_state(
    this: u64,
    key: *const Key,
    value: *const u8,
    state: u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { store_put(this, *key, value, state) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSCreateMemoryPropertyStore(id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let store = Store::create(&STORE_TABLE, Contents::default());
        let done = store_query(store, id, target);
        Store::release(store);
        done
    }
}

/// The properties of a file, which has none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSCreatePropertyStoreFromObject(
    _object: u64,
    _mode: u32,
    _id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    E_NOTIMPL
}
