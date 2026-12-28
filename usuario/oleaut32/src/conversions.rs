//! The rest of the conversions of `propsys.dll`: lists of numbers and of texts, single elements and
//! values with a fallback. A `VARIANT` and a `PROPVARIANT` are read the same way.

use crate::array::{SafeArrayAccessData, SafeArrayCreateVector, SafeArrayUnaccessData};
use crate::properties::*;
use crate::values::convert;
use crate::variant::{VariantInit, kind, kind_of, write_array};
use crate::{E_INVALIDARG, E_OUTOFMEMORY, S_OK, TYPE_MISMATCH, new_text};
use alloc::vec::Vec;
use core::ptr;

crate::lazy::lazy! { c"ole32.dll":
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
    fn PropVariantClear(value: *mut u8) -> i32;
}

/// Something that can be extracted from a single value.
trait Plain: Copy + Default {
    unsafe fn read(value: *const u8) -> Result<Self>;
}

macro_rules! plain {
    ($($type:ty)*) => { $(
        impl Plain for $type {
            unsafe fn read(value: *const u8) -> Result<Self> {
                let mut target = Default::default();
                // SAFETY: the caller guarantees it.
                match unsafe { convert(value, &mut target) } {
                    S_OK => Ok(target),
                    error => Err(error),
                }
            }
        }
    )* };
}

plain!(i16 u16 u32 i64 u64);

/// `BOOL`, which takes the same as an `i32` but is not read the same way.
#[repr(transparent)]
#[derive(Clone, Copy, Default)]
pub struct Bool(i32);

/// `LONG`.
#[repr(transparent)]
#[derive(Clone, Copy, Default)]
pub struct Long(i32);

/// `FILETIME`, which only requires alignment to four.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Time([u32; 2]);

impl Plain for Long {
    unsafe fn read(value: *const u8) -> Result<Self> {
        let mut target = 0;
        // SAFETY: the same, here and in the others.
        match unsafe { convert(value, &mut target) } {
            S_OK => Ok(Self(target)),
            error => Err(error),
        }
    }
}

impl Plain for Bool {
    unsafe fn read(value: *const u8) -> Result<Self> {
        unsafe { boolean(value).map(|flag| Self(flag as i32)) }
    }
}

impl Plain for f64 {
    unsafe fn read(value: *const u8) -> Result<Self> {
        // Those of this type do not have to be released.
        unsafe {
            match kind_of(value) {
                kind::EMPTY => Ok(0.0),
                _ => change(value, kind::R8, 0).map(|new| f64::from_bits(new[1])),
            }
        }
    }
}

impl Plain for Time {
    unsafe fn read(value: *const u8) -> Result<Self> {
        unsafe {
            let new = change(value, TIME, 0)?;
            Ok(Self([new[1] as u32, (new[1] >> 32) as u32]))
        }
    }
}

/// All the elements, in another type.
unsafe fn all<T: Plain>(value: *const u8) -> Result<Vec<T>> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let each = (0..count(value)).map(|at| {
            let one = element(value, at)?;
            T::read((&raw const one).cast())
        });
        each.collect()
    }
}

/// In the program's space. If they do not all fit, it fails.
unsafe fn fill<T: Plain>(value: *const u8, target: *mut T, room: u32, given: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *given = 0;
        let found = match all::<T>(value) {
            Ok(found) => found,
            Err(error) => return error,
        };
        if found.len() > room as usize {
            return TOO_SHORT;
        }
        target.copy_from_nonoverlapping(found.as_ptr(), found.len());
        *given = found.len() as u32;
    }
    S_OK
}

/// In a new one, which the program frees with `CoTaskMemFree`.
unsafe fn fresh<T: Plain>(value: *const u8, target: *mut *mut T, given: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        (*target, *given) = (ptr::null_mut(), 0);
        let found = match all::<T>(value) {
            Ok(found) if found.is_empty() => return TYPE_MISMATCH,
            Ok(found) => found,
            Err(error) => return error,
        };
        let size = size_of_val(&found[..]);
        match block(core::slice::from_raw_parts(found.as_ptr().cast(), size)) {
            Ok(new) => (*target, *given) = (new.cast(), found.len() as u32),
            Err(error) => return error,
        }
    }
    S_OK
}

unsafe fn nth<T: Plain>(value: *const u8, at: u32, target: *mut T) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let found = element(value, at as usize).and_then(|one| T::read((&raw const one).cast()));
        *target = found.unwrap_or_default();
        status(found.map(drop))
    }
}

unsafe fn give<T: Plain>(value: *const u8, target: *mut T) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let found = T::read(value);
        *target = found.unwrap_or_default();
        status(found.map(drop))
    }
}

macro_rules! lists {
    ($($type:ty: $($fill:ident)* | $($fresh:ident)* | $($nth:ident)*;)*) => { $(
        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $fill(
            value: *const u8,
            target: *mut $type,
            room: u32,
            given: *mut u32,
        ) -> i32 {
            // SAFETY: the caller guarantees it, here and in the others.
            unsafe { fill(value, target, room, given) }
        })*
        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $fresh(
            value: *const u8,
            target: *mut *mut $type,
            given: *mut u32,
        ) -> i32 {
            unsafe { fresh(value, target, given) }
        })*
        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $nth(value: *const u8, at: u32, target: *mut $type) -> i32 {
            unsafe { nth(value, at, target) }
        })*
    )* };
}

lists! {
    Bool: PropVariantToBooleanVector VariantToBooleanArray
        | PropVariantToBooleanVectorAlloc VariantToBooleanArrayAlloc
        | PropVariantGetBooleanElem VariantGetBooleanElem;
    i16: PropVariantToInt16Vector VariantToInt16Array
        | PropVariantToInt16VectorAlloc VariantToInt16ArrayAlloc
        | PropVariantGetInt16Elem VariantGetInt16Elem;
    u16: PropVariantToUInt16Vector VariantToUInt16Array
        | PropVariantToUInt16VectorAlloc VariantToUInt16ArrayAlloc
        | PropVariantGetUInt16Elem VariantGetUInt16Elem;
    Long: PropVariantToInt32Vector VariantToInt32Array
        | PropVariantToInt32VectorAlloc VariantToInt32ArrayAlloc
        | PropVariantGetInt32Elem VariantGetInt32Elem;
    u32: PropVariantToUInt32Vector VariantToUInt32Array
        | PropVariantToUInt32VectorAlloc VariantToUInt32ArrayAlloc
        | PropVariantGetUInt32Elem VariantGetUInt32Elem;
    i64: PropVariantToInt64Vector VariantToInt64Array
        | PropVariantToInt64VectorAlloc VariantToInt64ArrayAlloc
        | PropVariantGetInt64Elem VariantGetInt64Elem;
    u64: PropVariantToUInt64Vector VariantToUInt64Array
        | PropVariantToUInt64VectorAlloc VariantToUInt64ArrayAlloc
        | PropVariantGetUInt64Elem VariantGetUInt64Elem;
    f64: PropVariantToDoubleVector VariantToDoubleArray
        | PropVariantToDoubleVectorAlloc VariantToDoubleArrayAlloc
        | PropVariantGetDoubleElem VariantGetDoubleElem;
    Time: PropVariantToFileTimeVector
        | PropVariantToFileTimeVectorAlloc
        | PropVariantGetFileTimeElem;
}

macro_rules! singles {
    ($($type:ty: $($give:ident)* | $($default:ident)*;)*) => { $(
        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $give(value: *const u8, target: *mut $type) -> i32 {
            unsafe { give(value, target) }
        })*
        // With nothing inside, the fallback counts, and not a zero.
        $(#[unsafe(no_mangle)]
        pub unsafe extern "system" fn $default(value: *const u8, default: $type) -> $type {
            unsafe {
                match kind_of(value) {
                    kind::EMPTY => default,
                    _ => <$type>::read(value).unwrap_or(default),
                }
            }
        })*
    )* };
}

singles! {
    Bool: VariantToBoolean | VariantToBooleanWithDefault PropVariantToBooleanWithDefault;
    i16: VariantToInt16 | VariantToInt16WithDefault PropVariantToInt16WithDefault;
    u16: VariantToUInt16 | VariantToUInt16WithDefault PropVariantToUInt16WithDefault;
    Long: VariantToInt32 | VariantToInt32WithDefault PropVariantToInt32WithDefault;
    u32: VariantToUInt32 | VariantToUInt32WithDefault PropVariantToUInt32WithDefault;
    i64: VariantToInt64 | VariantToInt64WithDefault PropVariantToInt64WithDefault;
    u64: VariantToUInt64 | VariantToUInt64WithDefault PropVariantToUInt64WithDefault;
    f64: PropVariantToDouble VariantToDouble
        | VariantToDoubleWithDefault PropVariantToDoubleWithDefault;
}

// --- Textos ---

/// The elements in written form, each in its block.
unsafe fn texts(value: *const u8) -> Result<Vec<*mut u8>> {
    let mut found = Vec::new();
    // SAFETY: the caller guarantees it. The blocks are from here.
    unsafe {
        for at in 0..count(value) {
            let text = element(value, at)
                .and_then(|one| whole_text((&raw const one).cast(), 0))
                .and_then(|text| wide_block(&text));
            match text {
                Ok(text) => found.push(text),
                Err(error) => {
                    for text in found {
                        CoTaskMemFree(text);
                    }
                    return Err(error);
                }
            }
        }
    }
    Ok(found)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToStringVector(
    value: *const u8,
    target: *mut *mut u8,
    room: u32,
    given: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *given = 0;
        if count(value) > room as usize {
            return TOO_SHORT;
        }
        match texts(value) {
            Ok(found) => {
                target.copy_from_nonoverlapping(found.as_ptr(), found.len());
                *given = found.len() as u32;
                S_OK
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToStringArray(
    value: *const u8,
    target: *mut *mut u8,
    room: u32,
    given: *mut u32,
) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantToStringVector(value, target, room, given) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropVariantToStringVectorAlloc(
    value: *const u8,
    target: *mut *mut u8,
    given: *mut u32,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        (*target, *given) = (ptr::null_mut(), 0);
        let count = count(value);
        if count == 0 {
            return TYPE_MISMATCH;
        }
        let list = CoTaskMemAlloc(count * 8);
        if list.is_null() {
            return E_OUTOFMEMORY;
        }
        match PropVariantToStringVector(value, list.cast(), count as u32, given) {
            S_OK => *target = list,
            error => {
                CoTaskMemFree(list);
                return error;
            }
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToStringArrayAlloc(
    value: *const u8,
    target: *mut *mut u8,
    given: *mut u32,
) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantToStringVectorAlloc(value, target, given) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantGetStringElem(
    value: *const u8,
    at: u32,
    target: *mut *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantGetStringElem(value, at, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToStringAlloc(value: *const u8, target: *mut *mut u8) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantToStringAlloc(value, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToStringWithDefault(
    value: *const u8,
    default: *const u16,
) -> *const u16 {
    // SAFETY: igual.
    unsafe { PropVariantToStringWithDefault(value, default) }
}

/// `STRRET`: where a text given by a folder comes from.
#[repr(C)]
pub struct Returned {
    kind: u32,
    text: u64,
    rest: [u64; 32],
}

const AS_TEXT: u32 = 0;
const INSIDE_ITEM: u32 = 1;
const AS_BYTES: u32 = 2;

unsafe fn returned(value: *const u8, target: *mut Returned) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match whole_text(value, 0).and_then(|text| wide_block(&text)) {
            Ok(text) => {
                (*target).kind = AS_TEXT;
                (*target).text = text as u64;
                S_OK
            }
            Err(error) => error,
        }
    }
}

/// The text. If it comes in its own block, that is freed.
unsafe fn from_returned(from: *const Returned, item: *const u8) -> Result<Vec<u16>> {
    let narrow = |start: *const u8| {
        // SAFETY: it ends in a null.
        let text = unsafe { core::ffi::CStr::from_ptr(start.cast()) };
        let text = alloc::string::String::from_utf8_lossy(text.to_bytes());
        text.encode_utf16().collect::<Vec<u16>>()
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let inside = (&raw const (*from).text).cast::<u8>();
        match (*from).kind {
            AS_TEXT => {
                let start = (*from).text as *const u16;
                let text = crate::text(start).to_vec();
                CoTaskMemFree(start as *mut u8);
                Ok(text)
            }
            INSIDE_ITEM => Ok(narrow(item.add((*from).text as u32 as usize))),
            AS_BYTES => Ok(narrow(inside)),
            _ => Err(E_INVALIDARG),
        }
    }
}

macro_rules! to_returned {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(value: *const u8, target: *mut Returned) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { returned(value, target) }
        }
    )* };
}
to_returned!(PropVariantToStrRet VariantToStrRet);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromStrRet(
    from: *const Returned,
    item: *const u8,
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let text = from_returned(from, item).and_then(|text| wide_block(&text));
        put(target, text.map(|text| whole(WIDE_TEXT, text as u64, 0)))
    }
}

unsafe fn put_text(text: Result<Vec<u16>>, target: *mut u8) -> i32 {
    let text = text.and_then(|text| new_text(&text));
    // SAFETY: the caller guarantees it.
    unsafe { put(target, text.map(|text| whole(kind::BSTR, text as u64, 0))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromStrRet(
    from: *const Returned,
    item: *const u8,
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe { put_text(from_returned(from, item), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromResource(
    module: u64,
    number: u32,
    target: *mut u8,
) -> i32 {
    let mut text = [0u64; 3];
    // SAFETY: the same. The temporary one is released.
    unsafe {
        let place = (&raw mut text).cast();
        let status = InitPropVariantFromResource(module, number, place);
        if status != S_OK {
            return status;
        }
        let done = put_text(whole_text(place, 0), target);
        PropVariantClear(place);
        done
    }
}

// --- Identificadores ---

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
pub fn read_class(text: &[u16]) -> Option<[u8; 16]> {
    let text = alloc::string::String::from_utf16(text).ok()?;
    let text = text.strip_prefix('{')?.strip_suffix('}')?;
    let mut parts = text.split('-');
    let mut next = |digits: usize| {
        let part = parts.next().filter(|part| part.len() == digits)?;
        u64::from_str_radix(part, 16).ok()
    };
    let (first, second, third) = (next(8)?, next(4)?, next(4)?);
    let last = next(4)? << 48 | next(12)?;
    let mut id = [0; 16];
    id[..4].copy_from_slice(&(first as u32).to_le_bytes());
    id[4..6].copy_from_slice(&(second as u16).to_le_bytes());
    id[6..8].copy_from_slice(&(third as u16).to_le_bytes());
    id[8..].copy_from_slice(&last.to_be_bytes());
    Some(id)
}

pub unsafe fn class(value: *const u8) -> Result<[u8; 16]> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = element(value, 0)?;
        if one[0] as u16 == CLASS && one[1] != 0 {
            return Ok((one[1] as *const [u8; 16]).read_unaligned());
        }
        let text = own_text(&one).ok_or(TYPE_MISMATCH)?;
        read_class(&text).ok_or(E_INVALIDARG)
    }
}

macro_rules! to_class {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(value: *const u8, target: *mut [u8; 16]) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let found = class(value);
                *target = found.unwrap_or_default();
                status(found.map(drop))
            }
        }
    )* };
}
to_class!(PropVariantToGUID VariantToGUID);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromGUIDAsString(
    id: *const [u8; 16],
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let text = wide_block(&class_text(&*id));
        put(target, text.map(|text| whole(WIDE_TEXT, text as u64, 0)))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromGUIDAsString(
    id: *const [u8; 16],
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe { put_text(Ok(class_text(&*id)), target) }
}

// --- Fechas ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToFileTime(
    value: *const u8,
    wanted: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantToFileTime(value, wanted, target) }
}

/// Days since 1900, for COM.
fn date_of(time: [u32; 2]) -> u64 {
    const DAY: f64 = 864e9;
    const START: f64 = 109_205.0;
    let time = (time[1] as u64) << 32 | time[0] as u64;
    (time as f64 / DAY - START).to_bits()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromFileTime(time: *const Time, target: *mut u8) -> i32 {
    // SAFETY: igual.
    unsafe { put(target, Ok(whole(kind::DATE, date_of((*time).0), 0))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToDosDateTime(
    value: *const u8,
    date: *mut u16,
    time: *mut u16,
) -> i32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FileTimeToDosDateTime(from: *const Time, date: *mut u16, time: *mut u16) -> i32;
    }
    // SAFETY: igual.
    unsafe {
        match Time::read(value) {
            Ok(found) if FileTimeToDosDateTime(&found, date, time) != 0 => S_OK,
            Ok(_) => E_INVALIDARG,
            Err(error) => error,
        }
    }
}

// --- Hacer `VARIANT` ---

/// One with a `SAFEARRAY` of those elements.
unsafe fn new_array<T: Copy>(kind: u16, data: &[T], target: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        VariantInit(target);
        let array = SafeArrayCreateVector(kind, 0, data.len() as u32);
        let mut start = ptr::null_mut();
        if array.is_null() || SafeArrayAccessData(array, &mut start) != S_OK {
            return E_OUTOFMEMORY;
        }
        start
            .cast::<T>()
            .copy_from_nonoverlapping(data.as_ptr(), data.len());
        SafeArrayUnaccessData(array);
        write_array(target, kind, array);
    }
    S_OK
}

unsafe fn given<'a, T>(data: *const T, count: u32) -> &'a [T] {
    match count {
        0 => &[],
        // SAFETY: the caller guarantees it.
        count => unsafe { core::slice::from_raw_parts(data, count as usize) },
    }
}

macro_rules! arrays {
    ($($name:ident: $type:ty = $kind:expr $(, $convert:expr)?;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            data: *const $type,
            count: u32,
            target: *mut u8,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let data = given(data, count);
                $(let data = &data.iter().map($convert).collect::<Vec<_>>()[..];)?
                new_array($kind, data, target)
            }
        }
    )* };
}

arrays! {
    InitVariantFromBooleanArray: i32 = kind::BOOL, |&flag| -((flag != 0) as i16);
    InitVariantFromInt16Array: i16 = kind::I2;
    InitVariantFromUInt16Array: u16 = kind::UI2;
    InitVariantFromInt32Array: i32 = kind::I4;
    InitVariantFromUInt32Array: u32 = kind::UI4;
    InitVariantFromInt64Array: i64 = kind::I8;
    InitVariantFromUInt64Array: u64 = kind::UI8;
    InitVariantFromDoubleArray: f64 = kind::R8;
    InitVariantFromFileTimeArray: Time = kind::DATE, |time| date_of(time.0);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromStringArray(
    texts: *const *const u16,
    count: u32,
    target: *mut u8,
) -> i32 {
    // SAFETY: the same. The texts become property of the list.
    unsafe {
        let copies = given(texts, count)
            .iter()
            .map(|&text| new_text(crate::text(text)));
        match copies.collect::<Result<Vec<_>>>() {
            Ok(copies) => new_array(kind::BSTR, &copies, target),
            Err(error) => error,
        }
    }
}

// --- From one to the other ---

/// An element as a single value, copied.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantFromPropVariantVectorElem(
    value: *const u8,
    at: u32,
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let one = element(value, at as usize);
        let copy = one.and_then(|one| change((&raw const one).cast(), one[0] as u16, 0));
        put(target, copy)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitVariantFromVariantArrayElem(
    value: *const u8,
    at: u32,
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe { InitPropVariantFromPropVariantVectorElem(value, at, target) }
}

/// A single one becomes a list of one, and a list is copied.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitPropVariantVectorFromPropVariant(
    value: *const u8,
    target: *mut u8,
) -> i32 {
    // SAFETY: igual.
    unsafe {
        let own = kind_of(value);
        let wanted = if own & kind::ARRAY != 0 {
            own
        } else {
            own | VECTOR
        };
        put(target, change(value, wanted, 0))
    }
}

/// The reverse of `PropVariantToVariant`: `SAFEARRAY` become lists, and texts, Windows ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToPropVariant(value: *const u8, target: *mut u8) -> i32 {
    // SAFETY: igual.
    unsafe {
        let own = kind_of(value);
        let wanted = match own & !(kind::ARRAY | kind::BY_REFERENCE) {
            kind::BSTR => WIDE_TEXT,
            kind::DATE => TIME,
            same => same,
        };
        if own & kind::ARRAY != 0 {
            return put(target, change(value, wanted | VECTOR, 0));
        }
        let one = if own & kind::BY_REFERENCE != 0 {
            element(value, 0)
        } else {
            Ok(value.cast::<Whole>().read_unaligned())
        };
        put(
            target,
            one.and_then(|one| change((&raw const one).cast(), wanted, 0)),
        )
    }
}

macro_rules! clear {
    ($($name:ident = $clear:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(values: *mut Whole, count: u32) {
            for at in 0..count as usize {
                // SAFETY: the caller guarantees it.
                unsafe { _ = $clear(values.add(at).cast()) };
            }
        }
    )* };
}

clear! {
    ClearVariantArray = crate::variant::VariantClear;
    ClearPropVariantArray = PropVariantClear;
}

/// The first bytes of a list, or of a byte text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VariantToBuffer(value: *const u8, target: *mut u8, size: u32) -> i32 {
    // SAFETY: igual.
    unsafe { PropVariantToBuffer(value, target, size) }
}
