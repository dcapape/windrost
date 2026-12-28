//! The Windows Runtime texts (`HSTRING`) and their errors. They do not change once made, so copying
//! them is counting one more reference.

use crate::{E_INVALIDARG, S_FALSE, S_OK};
use comun::user::process_heap;
use core::sync::atomic::{AtomicU32, Ordering::*};
use core::{ptr, slice};

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_BOUNDS: i32 = 0x8000_000B_u32 as i32;
const TOO_LONG: i32 = 0x8007_0216_u32 as i32;
const BAD_BUFFER: i32 = 0x8007_010B_u32 as i32;

/// It goes before the letters, except in those that only point to a text of the program: those are
/// entirely in the 24 bytes that it provides.
#[repr(C)]
struct Header {
    /// One if the letters belong to someone else.
    borrowed: u32,
    length: u32,
    references: AtomicU32,
    mark: u32,
    text: *const u16,
}

const BUFFER_MARK: u32 = u32::from_le_bytes(*b"TEXT");

unsafe fn header<'a>(string: u64) -> Option<&'a Header> {
    unsafe { (string as *const Header).as_ref() }
}

/// The letters, without the null. An empty text is a null pointer.
pub unsafe fn units<'a>(string: u64) -> &'a [u16] {
    match unsafe { header(string) } {
        Some(header) => unsafe { slice::from_raw_parts(header.text, header.length as usize) },
        None => &[],
    }
}

/// A new one, with room for that many letters and its null.
unsafe fn reserve(length: u32) -> Result<*mut Header, i32> {
    const ZEROED: u32 = 8;
    let size = size_of::<Header>() + (length as usize + 1) * 2;
    unsafe {
        let block = crate::HeapAlloc(process_heap(), ZEROED, size).cast::<Header>();
        if block.is_null() {
            return Err(E_OUTOFMEMORY);
        }
        block.write(Header {
            borrowed: 0,
            length,
            references: AtomicU32::new(1),
            mark: BUFFER_MARK,
            text: block.add(1).cast(),
        });
        Ok(block)
    }
}

unsafe fn create(parts: &[&[u16]], target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let length: usize = parts.iter().map(|part| part.len()).sum();
    unsafe {
        *target = 0;
        if length == 0 {
            return S_OK;
        }
        let Ok(length) = u32::try_from(length) else {
            return TOO_LONG;
        };
        let block = match reserve(length) {
            Ok(block) => block,
            Err(status) => return status,
        };
        let mut at = block.add(1).cast::<u16>();
        for part in parts {
            at.copy_from_nonoverlapping(part.as_ptr(), part.len());
            at = at.add(part.len());
        }
        *target = block as u64;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCreateString(
    source: *const u16,
    length: u32,
    target: *mut u64,
) -> i32 {
    if source.is_null() && length > 0 {
        return E_POINTER;
    }
    let source = match length {
        0 => &[][..],
        length => unsafe { slice::from_raw_parts(source, length as usize) },
    };
    unsafe { create(&[source], target) }
}

/// Copies nothing: it is valid while the text and the header that the program gives live.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCreateStringReference(
    source: *const u16,
    length: u32,
    place: *mut u8,
    target: *mut u64,
) -> i32 {
    if place.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if source.is_null() {
            return if length == 0 { S_OK } else { E_POINTER };
        }
        if *source.add(length as usize) != 0 {
            const E_STRING_NOT_NULL_TERMINATED: i32 = 0x8000_0017_u32 as i32;
            return E_STRING_NOT_NULL_TERMINATED;
        }
        if length == 0 {
            return S_OK;
        }
        let header = place.cast::<Header>();
        header.write(Header {
            borrowed: 1,
            length,
            references: AtomicU32::new(0),
            mark: 0,
            text: source,
        });
        *target = header as u64;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDeleteString(string: u64) -> i32 {
    unsafe {
        if let Some(header) = header(string)
            && header.borrowed == 0
            && header.references.fetch_sub(1, AcqRel) == 1
        {
            crate::HeapFree(process_heap(), 0, string as *mut u8);
        }
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDuplicateString(string: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        match header(string) {
            Some(header) if header.borrowed != 0 => create(&[units(string)], target),
            Some(header) => {
                header.references.fetch_add(1, Relaxed);
                *target = string;
                S_OK
            }
            None => {
                *target = 0;
                S_OK
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsGetStringLen(string: u64) -> u32 {
    unsafe { units(string) }.len() as u32
}

/// It is never null: that of an empty text points to a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsGetStringRawBuffer(
    string: u64,
    length: *mut u32,
) -> *const u16 {
    static EMPTY: u16 = 0;
    unsafe {
        if !length.is_null() {
            *length = WindowsGetStringLen(string);
        }
        header(string).map_or(&raw const EMPTY, |header| header.text)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsIsStringEmpty(string: u64) -> i32 {
    unsafe { units(string) }.is_empty() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsStringHasEmbeddedNull(string: u64, answer: *mut i32) -> i32 {
    if answer.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *answer = units(string).contains(&0) as i32 };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsCompareStringOrdinal(
    left: u64,
    right: u64,
    answer: *mut i32,
) -> i32 {
    if answer.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *answer = units(left).cmp(units(right)) as i32 };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsConcatString(left: u64, right: u64, target: *mut u64) -> i32 {
    unsafe { create(&[units(left), units(right)], target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsSubstring(string: u64, start: u32, target: *mut u64) -> i32 {
    unsafe {
        match units(string).get(start as usize..) {
            Some(part) => create(&[part], target),
            None => E_BOUNDS,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsSubstringWithSpecifiedLength(
    string: u64,
    start: u32,
    length: u32,
    target: *mut u64,
) -> i32 {
    let (start, length) = (start as usize, length as usize);
    unsafe {
        match units(string).get(start..start + length) {
            Some(part) => create(&[part], target),
            None => E_BOUNDS,
        }
    }
}

// --- Texts that the program fills in ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsPreallocateStringBuffer(
    length: u32,
    text: *mut *mut u16,
    buffer: *mut u64,
) -> i32 {
    if text.is_null() || buffer.is_null() {
        return E_POINTER;
    }
    if length > i32::MAX as u32 {
        return TOO_LONG;
    }
    unsafe {
        match reserve(length) {
            Ok(block) => {
                *text = block.add(1).cast();
                *buffer = block as u64;
                S_OK
            }
            Err(status) => {
                (*text, *buffer) = (ptr::null_mut(), 0);
                status
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsPromoteStringBuffer(buffer: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let Some(header) = header(buffer) else {
            return S_OK;
        };
        if header.mark != BUFFER_MARK || *header.text.add(header.length as usize) != 0 {
            return BAD_BUFFER;
        }
        if header.length == 0 {
            return WindowsDeleteString(buffer);
        }
        *target = buffer;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsDeleteStringBuffer(buffer: u64) -> i32 {
    unsafe { WindowsDeleteString(buffer) }
}

/// Removes from one side the letters that are in `extra`.
unsafe fn trim(string: u64, extra: u64, target: *mut u64, from_start: bool) -> i32 {
    unsafe {
        let extra = units(extra);
        if extra.is_empty() {
            return E_INVALIDARG;
        }
        let mut left = units(string);
        let edge = |left: &[u16]| {
            if from_start {
                left.first()
            } else {
                left.last()
            }
            .copied()
        };
        while edge(left).is_some_and(|unit| extra.contains(&unit)) {
            left = if from_start {
                &left[1..]
            } else {
                &left[..left.len() - 1]
            };
        }
        create(&[left], target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsTrimStringStart(
    string: u64,
    extra: u64,
    target: *mut u64,
) -> i32 {
    unsafe { trim(string, extra, target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindowsTrimStringEnd(
    string: u64,
    extra: u64,
    target: *mut u64,
) -> i32 {
    unsafe { trim(string, extra, target, false) }
}

// --- Errores ---

/// An error with its explanation, which is not stored. Answers yes if it is an error.
#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateError(error: i32, _message: u64) -> i32 {
    (error < 0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn RoOriginateLanguageException(
    error: i32,
    _message: u64,
    _exception: u64,
) -> i32 {
    (error < 0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn RoTransformError(old: i32, new: i32, _message: u64) -> i32 {
    (old != new && (old < 0 || new < 0)) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRestrictedErrorInfo(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetRestrictedErrorInfo(_error: u64) -> i32 {
    S_OK
}

/// The program has decided that it cannot go on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoFailFastWithErrorContext(_error: i32) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn RaiseFailFastException(record: u64, context: u64, flags: u32);
    }
    unsafe { RaiseFailFastException(0, 0, 0) };
}

/// Where each error came from is not stored, so there is nothing to tell.
#[unsafe(no_mangle)]
pub extern "system" fn RoReportUnhandledError(_error: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoReportFailedDelegate(_delegate: u64, _error: u64) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoCaptureErrorContext(_error: i32) -> i32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoClearError() {}

#[unsafe(no_mangle)]
pub extern "system" fn IsErrorPropagationEnabled() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetMatchingRestrictedErrorInfo(
    _error: i32,
    target: *mut u64,
) -> i32 {
    unsafe { GetRestrictedErrorInfo(target) }
}

/// How errors are reported: always as if nothing had been requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetErrorReportingFlags(target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = 0 };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoSetErrorReportingFlags(_flags: u32) -> i32 {
    S_OK
}

/// Sending them to another program, which is not done here.
macro_rules! cannot_write {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const u64);
            }
            const BAD_STUB_DATA: u32 = 1783;
            // SAFETY: no lleva argumentos.
            unsafe { RaiseException(BAD_STUB_DATA, 0, 0, ptr::null()) };
            0
        }
    )* };
}

cannot_write! { HSTRING_UserSize HSTRING_UserMarshal HSTRING_UserUnmarshal HSTRING_UserFree
HSTRING_UserSize64 HSTRING_UserMarshal64 HSTRING_UserUnmarshal64 HSTRING_UserFree64 }
