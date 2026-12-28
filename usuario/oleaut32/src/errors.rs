//! The explanation of the last error of each thread (`IErrorInfo`), which an object leaves for its
//! caller.

use crate::object::{add_reference, guid, release};
use crate::{E_INVALIDARG, S_FALSE, S_OK, SysFreeString, TlsAlloc, TlsGetValue, TlsSetValue};
use crate::{new_text, variant::text};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::*};

const UNKNOWN: u128 = 0xC000_0000_0000_0046;
const ERROR_INFO: u128 = 0x1CF2B120_547D_101B_8E65_08002B2BD119;
const CREATE_ERROR_INFO: u128 = 0x22F03340_547D_101B_8E65_08002B2BD119;

static INDEX: AtomicU32 = AtomicU32::new(0);

pub fn start() {
    // SAFETY: it has no requirements.
    INDEX.store(unsafe { TlsAlloc() }, Relaxed);
}

/// Leaves an object in this thread and returns the one there was, each with its reference.
pub fn exchange(new: u64) -> u64 {
    let index = INDEX.load(Relaxed);
    // SAFETY: the index belongs to this DLL.
    unsafe {
        let old = TlsGetValue(index);
        TlsSetValue(index, new);
        old
    }
}

pub unsafe extern "system" fn SetErrorInfo(reserved: u32, error: u64) -> i32 {
    if reserved != 0 {
        return E_INVALIDARG;
    }
    unsafe {
        if error != 0 {
            add_reference(error);
        }
        release(exchange(error));
    }
    S_OK
}

/// Whoever asks for it takes it: the next time it is no longer there.
pub unsafe extern "system" fn GetErrorInfo(reserved: u32, target: *mut u64) -> i32 {
    if reserved != 0 || target.is_null() {
        return E_INVALIDARG;
    }
    let found = exchange(0);
    unsafe { *target = found };
    if found == 0 { S_FALSE } else { S_OK }
}

// --- The object that is filled in ---

#[derive(Default)]
struct Data {
    interface: [u8; 16],
    /// Who, what has happened and in which file it is explained.
    texts: [Option<Vec<u16>>; 3],
    topic: u32,
}

/// It has two interfaces, one to read it and another to write it, each with its table.
#[repr(C)]
struct Error {
    reading: &'static Reading,
    writing: &'static Writing,
    references: AtomicU32,
    data: Lock<Data>,
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
type Count = unsafe extern "system" fn(u64) -> u32;
type GetText = unsafe extern "system" fn(u64, *mut *mut u16) -> i32;
type SetText = unsafe extern "system" fn(u64, *const u16) -> i32;

#[repr(C)]
struct Reading {
    query: Query,
    add: Count,
    release: Count,
    interface: unsafe extern "system" fn(u64, *mut [u8; 16]) -> i32,
    source: GetText,
    description: GetText,
    file: GetText,
    topic: unsafe extern "system" fn(u64, *mut u32) -> i32,
}

#[repr(C)]
struct Writing {
    query: Query,
    add: Count,
    release: Count,
    interface: unsafe extern "system" fn(u64, *const [u8; 16]) -> i32,
    source: SetText,
    description: SetText,
    file: SetText,
    topic: unsafe extern "system" fn(u64, u32) -> i32,
}

static READING: Reading = Reading {
    query: query::<0>,
    add: add::<0>,
    release: drop_one::<0>,
    interface: get_interface,
    source: get_text::<0>,
    description: get_text::<1>,
    file: get_text::<2>,
    topic: get_topic,
};

static WRITING: Writing = Writing {
    query: query::<1>,
    add: add::<1>,
    release: drop_one::<1>,
    interface: set_interface,
    source: set_text::<0>,
    description: set_text::<1>,
    file: set_text::<2>,
    topic: set_topic,
};

/// What is given to the program is the address of one of the two tables.
const STEP: u64 = size_of::<u64>() as u64;

unsafe fn at<'a, const TABLE: u64>(this: u64) -> &'a Error {
    unsafe { &*((this - TABLE * STEP) as *const Error) }
}

unsafe extern "system" fn query<const TABLE: u64>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let start = this - TABLE * STEP;
        *target = match guid(id) {
            UNKNOWN | ERROR_INFO => start,
            CREATE_ERROR_INFO => start + STEP,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        add::<TABLE>(this);
    }
    S_OK
}

unsafe extern "system" fn add<const TABLE: u64>(this: u64) -> u32 {
    unsafe { at::<TABLE>(this) }
        .references
        .fetch_add(1, Relaxed)
        + 1
}

unsafe extern "system" fn drop_one<const TABLE: u64>(this: u64) -> u32 {
    let error = unsafe { at::<TABLE>(this) };
    let left = error.references.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        // SAFETY: it was the last reference.
        drop(unsafe { Box::from_raw((this - TABLE * STEP) as *mut Error) });
    }
    left
}

unsafe extern "system" fn get_interface(this: u64, target: *mut [u8; 16]) -> i32 {
    unsafe { *target = at::<0>(this).data.lock().interface };
    S_OK
}

unsafe extern "system" fn set_interface(this: u64, id: *const [u8; 16]) -> i32 {
    unsafe { at::<1>(this).data.lock().interface = *id };
    S_OK
}

unsafe extern "system" fn get_text<const WHICH: usize>(this: u64, target: *mut *mut u16) -> i32 {
    unsafe {
        let data = at::<0>(this).data.lock();
        let copy = data.texts[WHICH].as_deref().map(new_text).transpose();
        *target = copy.unwrap_or_default().unwrap_or(core::ptr::null_mut());
        copy.err().unwrap_or(S_OK)
    }
}

unsafe extern "system" fn set_text<const WHICH: usize>(this: u64, new: *const u16) -> i32 {
    unsafe {
        // It is an ordinary text, not a COM one.
        let copy = (!new.is_null()).then(|| {
            let length = crate::lstrlenW(new) as usize;
            core::slice::from_raw_parts(new, length).to_vec()
        });
        at::<1>(this).data.lock().texts[WHICH] = copy;
    }
    S_OK
}

unsafe extern "system" fn get_topic(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = at::<0>(this).data.lock().topic };
    S_OK
}

unsafe extern "system" fn set_topic(this: u64, topic: u32) -> i32 {
    unsafe { at::<1>(this).data.lock().topic = topic };
    S_OK
}

pub unsafe extern "system" fn CreateErrorInfo(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let error = Box::new(Error {
        reading: &READING,
        writing: &WRITING,
        references: AtomicU32::new(1),
        data: Lock::new(Data::default()),
    });
    unsafe { *target = Box::into_raw(error) as u64 + STEP };
    S_OK
}

// --- Textos juntos ---

pub unsafe extern "system" fn VarBstrCat(
    left: *const u16,
    right: *const u16,
    target: *mut *mut u16,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let joined = unsafe { [text(left), text(right)] }.concat();
    match new_text(&joined) {
        Ok(new) => {
            unsafe { *target = new };
            S_OK
        }
        Err(status) => status,
    }
}

/// Less, equal or greater. A null text is like an empty one.
pub unsafe extern "system" fn VarBstrCmp(
    left: *const u16,
    right: *const u16,
    language: u32,
    flags: u32,
) -> i32 {
    unsafe {
        let (left, right) = (text(left), text(right));
        if left.is_empty() || right.is_empty() || language == 0 {
            // Without language, by the value of each letter.
            return left.cmp(right) as i32 + 1;
        }
        let (a, b) = (left.len() as i32, right.len() as i32);
        crate::CompareStringW(language, flags, left.as_ptr(), a, right.as_ptr(), b) - 1
    }
}

/// A thread that ends releases its own.
pub fn finish_thread() {
    // SAFETY: it is the reference that was stored.
    unsafe { release(exchange(0)) };
}

/// Frees a text that is no longer needed and sets another.
pub unsafe fn put_text(target: *mut *mut u16, new: Result<*mut u16, i32>) -> i32 {
    match new {
        _ if target.is_null() => {
            if let Ok(text) = new {
                unsafe { SysFreeString(text) };
            }
            E_INVALIDARG
        }
        Ok(text) => {
            unsafe { *target = text };
            S_OK
        }
        Err(status) => status,
    }
}
