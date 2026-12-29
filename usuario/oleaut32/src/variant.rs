//! `VARIANT`: a value with its type. Copying them, releasing them and converting them from one type
//! to another.

use crate::array::{Array, SafeArrayCopy, SafeArrayDestroy};
use crate::object::{add_reference, method, release};
use crate::value::{Decimal, Value};
use crate::{E_INVALIDARG, E_OUTOFMEMORY, S_OK, SysAllocStringByteLen, SysFreeString};
use crate::{SysStringByteLen, SysStringLen, TYPE_MISMATCH};
use core::ptr;

const BAD_KIND: i32 = 0x8002_0008_u32 as i32;

/// A two-byte type and, at the eighth byte, the value.
pub const SIZE: usize = 24;

/// `VARENUM`.
pub mod kind {
    pub const EMPTY: u16 = 0;
    pub const NULL: u16 = 1;
    pub const I2: u16 = 2;
    pub const I4: u16 = 3;
    pub const R4: u16 = 4;
    pub const R8: u16 = 5;
    pub const CY: u16 = 6;
    pub const DATE: u16 = 7;
    pub const BSTR: u16 = 8;
    pub const DISPATCH: u16 = 9;
    pub const ERROR: u16 = 10;
    pub const BOOL: u16 = 11;
    pub const VARIANT: u16 = 12;
    pub const UNKNOWN: u16 = 13;
    pub const DECIMAL: u16 = 14;
    pub const I1: u16 = 16;
    pub const UI1: u16 = 17;
    pub const UI2: u16 = 18;
    pub const UI4: u16 = 19;
    pub const I8: u16 = 20;
    pub const UI8: u16 = 21;
    pub const INT: u16 = 22;
    pub const UINT: u16 = 23;
    pub const RECORD: u16 = 36;
    pub const ARRAY: u16 = 0x2000;
    pub const BY_REFERENCE: u16 = 0x4000;
}

/// Structures are released and copied by the object that describes them (`IRecordInfo`).
pub mod record_function {
    use super::method;

    type Clear = unsafe extern "system" fn(u64, *mut u8) -> i32;
    type Copy = unsafe extern "system" fn(u64, *const u8, *mut u8) -> i32;
    type Again = unsafe extern "system" fn(u64, *const u8, *mut *mut u8) -> i32;

    pub unsafe fn clear(information: u64, record: *mut u8) {
        if information != 0 {
            unsafe { method::<Clear>(information, 4)(information, record) };
        }
    }

    pub unsafe fn copy(information: u64, from: *const u8, target: *mut u8) -> i32 {
        if information == 0 {
            return crate::E_INVALIDARG;
        }
        unsafe { method::<Copy>(information, 5)(information, from, target) }
    }

    /// A new one, equal to another.
    pub unsafe fn again(information: u64, from: *const u8, target: *mut *mut u8) -> i32 {
        unsafe { method::<Again>(information, 17)(information, from, target) }
    }

    pub unsafe fn destroy(information: u64, record: *mut u8) {
        unsafe { method::<Clear>(information, 18)(information, record) };
    }
}

pub unsafe fn kind_of(variant: *const u8) -> u16 {
    unsafe { variant.cast::<u16>().read() }
}

/// The value, which almost always fits in eight bytes.
pub unsafe fn content<T: Copy>(variant: *const u8) -> T {
    unsafe { variant.add(8).cast::<T>().read() }
}

fn is_valid(kind: u16) -> bool {
    let simple = kind & !(kind::ARRAY | kind::BY_REFERENCE);
    match simple {
        // Empty ones, only as is, and another `VARIANT`, only from outside.
        kind::EMPTY | kind::NULL => kind == simple,
        kind::VARIANT => kind != simple,
        15 => false,
        _ => simple <= kind::UINT || simple == kind::RECORD,
    }
}

pub unsafe extern "system" fn VariantInit(variant: *mut u8) {
    unsafe { variant.write_bytes(0, SIZE) };
}

pub unsafe extern "system" fn VariantClear(variant: *mut u8) -> i32 {
    unsafe {
        let kind = kind_of(variant);
        if !is_valid(kind) {
            return BAD_KIND;
        }
        if kind & kind::BY_REFERENCE == 0 {
            if kind & kind::ARRAY != 0 {
                let status = SafeArrayDestroy(content(variant));
                if status != S_OK {
                    return status;
                }
            } else if kind == kind::BSTR {
                SysFreeString(content(variant));
            } else if matches!(kind, kind::UNKNOWN | kind::DISPATCH) {
                release(content(variant));
            } else if kind == kind::RECORD {
                let [_, record, information] = variant.cast::<[u64; 3]>().read();
                if information != 0 {
                    if record != 0 {
                        record_function::destroy(information, record as *mut u8);
                    }
                    release(information);
                }
            }
        }
        variant.cast::<u16>().write(kind::EMPTY);
    }
    S_OK
}

/// Copies a value into a place with nothing to release.
unsafe fn duplicate(source: *const u8, target: *mut u8) -> i32 {
    unsafe {
        let kind = kind_of(source);
        let mut copy = source.cast::<[u64; SIZE / 8]>().read();
        if kind & kind::BY_REFERENCE == 0 {
            if kind & kind::ARRAY != 0 {
                let mut array = ptr::null_mut();
                let status = SafeArrayCopy(content(source), &mut array);
                if status != S_OK {
                    return status;
                }
                copy[1] = array as u64;
            } else if kind == kind::BSTR {
                let text: *const u16 = content(source);
                if !text.is_null() {
                    let text = SysAllocStringByteLen(text.cast(), SysStringByteLen(text));
                    if text.is_null() {
                        return E_OUTOFMEMORY;
                    }
                    copy[1] = text as u64;
                }
            } else if matches!(kind, kind::UNKNOWN | kind::DISPATCH) && copy[1] != 0 {
                add_reference(copy[1]);
            } else if kind == kind::RECORD && copy[2] != 0 {
                if copy[1] != 0 {
                    let mut new = ptr::null_mut();
                    let from = copy[1] as *const u8;
                    let status = record_function::again(copy[2], from, &mut new);
                    if status != S_OK {
                        return status;
                    }
                    copy[1] = new as u64;
                }
                add_reference(copy[2]);
            }
        }
        target.cast::<[u64; SIZE / 8]>().write(copy);
    }
    S_OK
}

/// Puts a newly made value in its place, after releasing whatever was there.
unsafe fn replace(target: *mut u8, status: i32, new: [u64; SIZE / 8]) -> i32 {
    if status != S_OK {
        return status;
    }
    let mut new = new;
    unsafe {
        let cleared = VariantClear(target);
        if cleared != S_OK {
            VariantClear((&raw mut new).cast());
            return cleared;
        }
        target.cast::<[u64; SIZE / 8]>().write(new);
    }
    S_OK
}

pub unsafe extern "system" fn VariantCopy(target: *mut u8, source: *const u8) -> i32 {
    unsafe {
        if !is_valid(kind_of(source)) {
            return BAD_KIND;
        }
        if ptr::eq(target, source) {
            return S_OK;
        }
        let mut new = [0; SIZE / 8];
        let status = duplicate(source, (&raw mut new).cast());
        replace(target, status, new)
    }
}

/// The size of a value that is pointed to.
pub fn size_of_kind(kind: u16) -> Option<usize> {
    Some(match kind {
        kind::I1 | kind::UI1 => 1,
        kind::I2 | kind::UI2 | kind::BOOL => 2,
        kind::I4 | kind::UI4 | kind::R4 | kind::ERROR | kind::INT | kind::UINT => 4,
        kind::I8 | kind::UI8 | kind::R8 | kind::CY | kind::DATE => 8,
        kind::BSTR | kind::UNKNOWN | kind::DISPATCH => 8,
        _ => return None,
    })
}

/// The value behind a pointer, without copying what it holds.
pub unsafe fn follow(source: *const u8) -> Result<[u64; SIZE / 8], i32> {
    unsafe {
        let kind = kind_of(source);
        if !is_valid(kind) {
            return Err(BAD_KIND);
        }
        if kind & kind::BY_REFERENCE == 0 {
            return Ok(source.cast::<[u64; SIZE / 8]>().read());
        }
        let inside: *const u8 = content(source);
        if inside.is_null() {
            return Err(E_INVALIDARG);
        }
        let mut found = [0; SIZE / 8];
        let start = (&raw mut found).cast::<u8>();
        match kind & !kind::BY_REFERENCE {
            kind::VARIANT => {
                let inner = kind_of(inside);
                // One that points to another that points to another is not valid.
                if inner == kind::VARIANT | kind::BY_REFERENCE {
                    return Err(E_INVALIDARG);
                }
                return follow(inside);
            }
            // It takes up the place of the type, which is written afterwards.
            kind::DECIMAL => start.copy_from_nonoverlapping(inside, 16),
            // With what describes it behind.
            kind::RECORD => found = source.cast::<[u64; SIZE / 8]>().read(),
            simple if simple & kind::ARRAY != 0 => found[1] = inside.cast::<u64>().read(),
            simple => {
                let size = size_of_kind(simple).ok_or(BAD_KIND)?;
                start.add(8).copy_from_nonoverlapping(inside, size);
            }
        }
        start.cast::<u16>().write(kind & !kind::BY_REFERENCE);
        Ok(found)
    }
}

/// Like `VariantCopy`, but if it points to a value it copies that value.
pub unsafe extern "system" fn VariantCopyInd(target: *mut u8, source: *const u8) -> i32 {
    unsafe {
        if kind_of(source) & kind::BY_REFERENCE == 0 {
            return VariantCopy(target, source);
        }
        let mut new = [0; SIZE / 8];
        let status = match follow(source) {
            Ok(found) => duplicate((&raw const found).cast(), (&raw mut new).cast()),
            Err(status) => status,
        };
        replace(target, status, new)
    }
}

/// Reads a value without pointers.
pub unsafe fn read(source: *const u8) -> Result<Value<'static>, i32> {
    unsafe {
        Ok(match kind_of(source) {
            kind::EMPTY => Value::Empty,
            kind::I1 => Value::Integer(content::<i8>(source) as i128),
            kind::UI1 => Value::Integer(content::<u8>(source) as i128),
            kind::I2 => Value::Integer(content::<i16>(source) as i128),
            kind::UI2 => Value::Integer(content::<u16>(source) as i128),
            kind::I4 | kind::INT => Value::Integer(content::<i32>(source) as i128),
            kind::UI4 | kind::UINT => Value::Integer(content::<u32>(source) as i128),
            kind::I8 => Value::Integer(content::<i64>(source) as i128),
            kind::UI8 => Value::Integer(content::<u64>(source) as i128),
            kind::R4 => Value::Single(content(source)),
            kind::R8 => Value::Real(content(source)),
            kind::CY => Value::Money(content(source)),
            kind::DATE => Value::Date(content(source)),
            kind::BOOL => Value::Bool(content::<i16>(source) != 0),
            kind::BSTR => Value::Text(text(content(source))),
            kind::DECIMAL => Value::Decimal(Decimal::read(source)),
            _ => return Err(TYPE_MISMATCH),
        })
    }
}

/// The letters of a COM string. Without one, none.
pub unsafe fn text<'a>(text: *const u16) -> &'a [u16] {
    match text.is_null() {
        true => &[],
        false => unsafe { core::slice::from_raw_parts(text, SysStringLen(text) as usize) },
    }
}

/// Writes `true` as "True" and not as "-1".
const ALPHA_BOOL: u16 = 2;

/// The value of an object: its main property. It is not followed if it is another object.
unsafe fn main_value(object: u64) -> Result<[u64; SIZE / 8], i32> {
    type Invoke = unsafe extern "system" fn(
        u64,
        i32,
        *const [u64; 2],
        u32,
        u16,
        *mut [u64; 3],
        *mut [u64; SIZE / 8],
        u64,
        u64,
    ) -> i32;
    const MAIN: i32 = 0;
    const GET: u16 = 2;
    if object == 0 {
        return Err(TYPE_MISMATCH);
    }
    let mut value = [0; SIZE / 8];
    // SAFETY: the caller guarantees it: it is an `IDispatch`. No argument is passed to it.
    unsafe {
        let none = &mut [0; 3];
        let done =
            method::<Invoke>(object, 6)(object, MAIN, &[0; 2], 0, GET, none, &mut value, 0, 0);
        if done < 0 || value[0] as u16 == kind::DISPATCH {
            VariantClear((&raw mut value).cast());
            return Err(TYPE_MISMATCH);
        }
    }
    Ok(value)
}

pub unsafe fn convert(source: *const u8, wanted: u16, flags: u16) -> Result<[u64; SIZE / 8], i32> {
    const NO_VALUE: u32 = 0x8002_0004;
    unsafe {
        let mut new = [0; SIZE / 8];
        let target = (&raw mut new).cast::<u8>();
        let kind = kind_of(source);
        if kind == wanted {
            return match duplicate(source, target) {
                S_OK => Ok(new),
                status => Err(status),
            };
        }
        // From one interface to another of the same object.
        if let (kind::UNKNOWN | kind::DISPATCH, kind::UNKNOWN | kind::DISPATCH) = (kind, wanted) {
            type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
            let mut id = [0; 16];
            id[8..].copy_from_slice(&[0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
            if wanted == kind::DISPATCH {
                id[1..3].copy_from_slice(&[4, 2]);
            }
            let object: u64 = content(source);
            let mut found = 0;
            if object != 0 && method::<Query>(object, 0)(object, id.as_ptr(), &mut found) < 0 {
                return Err(TYPE_MISMATCH);
            }
            new[1] = found;
            target.cast::<u16>().write(wanted);
            return Ok(new);
        }
        if kind == kind::DISPATCH && wanted != kind::EMPTY && wanted != kind::NULL {
            let own = main_value(content(source))?;
            let result = convert((&raw const own).cast(), wanted, flags);
            VariantClear((&raw const own).cast_mut().cast());
            return result;
        }
        if kind == kind::ERROR && content::<u32>(source) == NO_VALUE {
            // The slot of an argument that has not been given.
            return Err(0x8002_0004_u32 as i32);
        }
        let value = read(source)?;
        // The type goes first: in a decimal it is overwritten.
        let data = target.add(8);
        macro_rules! integer {
            ($type:ty) => {
                data.cast::<$type>().write(value.integer()?)
            };
        }
        match wanted {
            kind::EMPTY | kind::NULL => return Err(TYPE_MISMATCH),
            kind::I1 => integer!(i8),
            kind::UI1 => integer!(u8),
            kind::I2 => integer!(i16),
            kind::UI2 => integer!(u16),
            kind::I4 | kind::INT => integer!(i32),
            kind::UI4 | kind::UINT => integer!(u32),
            kind::I8 => integer!(i64),
            kind::UI8 => integer!(u64),
            kind::R4 => data.cast::<f32>().write(value.single()?),
            kind::R8 => data.cast::<f64>().write(value.real()?),
            kind::CY => data.cast::<i64>().write(value.money()?),
            kind::DATE => data.cast::<f64>().write(value.date()?),
            kind::BOOL => data.cast::<i16>().write(-(value.boolean()? as i16)),
            kind::DECIMAL => value.decimal()?.write(target),
            kind::BSTR => {
                let text = value.text(flags & ALPHA_BOOL != 0)?;
                new[1] = crate::new_text(&text)? as u64;
            }
            kind if is_valid(kind) => return Err(TYPE_MISMATCH),
            _ => return Err(BAD_KIND),
        }
        (&raw mut new).cast::<u16>().write(wanted);
        Ok(new)
    }
}

pub unsafe extern "system" fn VariantChangeTypeEx(
    target: *mut u8,
    source: *const u8,
    language: u32,
    flags: u16,
    wanted: u16,
) -> i32 {
    if target.is_null() || source.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let result = follow(source).and_then(|source| {
            let source = (&raw const source).cast();
            crate::language::with(language, || convert(source, wanted, flags))
        });
        match result {
            Ok(new) => replace(target, S_OK, new),
            Err(status) => status,
        }
    }
}

pub unsafe extern "system" fn VariantChangeType(
    target: *mut u8,
    source: *const u8,
    flags: u16,
    wanted: u16,
) -> i32 {
    unsafe { VariantChangeTypeEx(target, source, 0, flags, wanted) }
}

pub unsafe fn compare(first: *const u8, second: *const u8) -> Result<core::cmp::Ordering, i32> {
    unsafe { read(first)?.compare(&read(second)?) }
}

/// Less, equal, greater, or that one of the two is nothing. A number goes before a text.
pub unsafe extern "system" fn VarCmp(
    first: *const u8,
    second: *const u8,
    language: u32,
    flags: u32,
) -> i32 {
    const LESS: i32 = 0;
    const GREATER: i32 = 2;
    const NOTHING: i32 = 3;
    unsafe {
        let (first, second) = match (follow(first), follow(second)) {
            (Ok(first), Ok(second)) => (first, second),
            (Err(status), _) | (_, Err(status)) => return status,
        };
        let (a, b) = ((&raw const first).cast(), (&raw const second).cast());
        match (kind_of(a), kind_of(b)) {
            (kind::NULL, _) | (_, kind::NULL) => NOTHING,
            (kind::BSTR, kind::BSTR) => {
                crate::errors::VarBstrCmp(content(a), content(b), language, flags)
            }
            (kind::BSTR, kind::EMPTY) => {
                crate::errors::VarBstrCmp(content(a), ptr::null(), language, flags)
            }
            (kind::EMPTY, kind::BSTR) => {
                crate::errors::VarBstrCmp(ptr::null(), content(b), language, flags)
            }
            (kind::BSTR, _) => GREATER,
            (_, kind::BSTR) => LESS,
            _ => compare(a, b).map_or_else(|status| status, |order| order as i32 + 1),
        }
    }
}

/// A `VARIANT` with a list, for `InitVariantFromBuffer`.
pub unsafe fn write_array(target: *mut u8, element: u16, array: *mut Array) {
    unsafe {
        VariantInit(target);
        target.cast::<u16>().write(kind::ARRAY | element);
        target.add(8).cast::<*mut Array>().write(array);
    }
}
