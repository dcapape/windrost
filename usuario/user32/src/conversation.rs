//! DDE, the old way for programs to talk to each other, with the library that handles it. It starts,
//! and keeps names and data, but a program never finds another one: each conversation that is asked
//! for is answered as if nobody offered that service.

use crate::text::wide;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const NO_ERROR: u32 = 0;
const NOT_INITIALIZED: u32 = 0x4003;
const INVALID_PARAMETER: u32 = 0x4006;
const NO_CONVERSATION: u32 = 0x400A;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
    fn GlobalGetAtomNameW(atom: u16, target: *mut u16, size: i32) -> u32;
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalReAlloc(block: u64, size: usize, flags: u32) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalUnlock(block: u64) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        other: u64,
        used: u64,
    ) -> i32;
}

/// How many times it has been started, which are the identifiers given.
static STARTED: AtomicU32 = AtomicU32::new(0);
static LAST_ERROR: AtomicU32 = AtomicU32::new(NO_ERROR);

/// Records why it could not be.
fn refuse(error: u32) -> u64 {
    let is_started = STARTED.load(Relaxed) != 0;
    LAST_ERROR.store(if is_started { error } else { NOT_INITIALIZED }, Relaxed);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeInitializeW(id: *mut u32, _: u64, _flags: u32, _: u32) -> u32 {
    if id.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it. The one that already has a number only changes its options.
    unsafe {
        if *id == 0 {
            *id = STARTED.fetch_add(1, Relaxed) + 1;
        }
    }
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeInitializeA(id: *mut u32, call: u64, flags: u32, _: u32) -> u32 {
    // SAFETY: the same.
    unsafe { DdeInitializeW(id, call, flags, 0) }
}

/// Asking for it forgets it.
#[unsafe(no_mangle)]
pub extern "system" fn DdeGetLastError(_id: u32) -> u32 {
    match STARTED.load(Relaxed) {
        0 => NOT_INITIALIZED,
        _ => LAST_ERROR.swap(NO_ERROR, Relaxed),
    }
}

macro_rules! done {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            TRUE
        }
    )* };
}

// The last one notifies whoever listens, which is nobody.
done! { DdeUninitialize DdeNameService DdeEnableCallback DdePostAdvise }

macro_rules! without_conversation {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            refuse(NO_CONVERSATION)
        }
    )* };
}

without_conversation! {
    DdeConnect DdeConnectList DdeDisconnect DdeDisconnectList DdeQueryNextServer DdeQueryConvInfo
    DdeClientTransaction DdeAbandonTransaction DdeReconnect DdeSetUserHandle DdeImpersonateClient
}

// --- Names, which are atoms ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeCreateStringHandleW(_id: u32, text: *const u16, _: i32) -> u64 {
    // SAFETY: the caller guarantees it.
    match text.is_null() {
        true => 0,
        false => unsafe { GlobalAddAtomW(text) as u64 },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeCreateStringHandleA(_id: u32, text: *const u8, _: i32) -> u64 {
    // SAFETY: the caller guarantees it, and the copy ends in a null.
    match text.is_null() {
        true => 0,
        false => unsafe { GlobalAddAtomW(wide(text).as_ptr()) as u64 },
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeFreeStringHandle(_id: u32, name: u64) -> Bool {
    // SAFETY: it has no requirements.
    (name != 0 && unsafe { GlobalDeleteAtom(name as u16) } == 0) as Bool
}

/// The text of a name, without its null.
fn text_of(name: u64) -> Vec<u16> {
    const LONGEST: usize = 256;
    let mut text = alloc::vec![0; LONGEST];
    // SAFETY: the size is that of the buffer.
    let length = unsafe { GlobalGetAtomNameW(name as u16, text.as_mut_ptr(), LONGEST as i32) };
    text.truncate(length as usize);
    text
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeKeepStringHandle(_id: u32, name: u64) -> Bool {
    let mut text = text_of(name);
    if text.is_empty() {
        return FALSE;
    }
    text.push(0);
    // SAFETY: it ends in a null. It is the same one, used once more.
    unsafe { GlobalAddAtomW(text.as_ptr()) };
    TRUE
}

/// Two that are equal except for their case are the same one.
#[unsafe(no_mangle)]
pub extern "system" fn DdeCmpStringHandles(first: u64, second: u64) -> i32 {
    match first.cmp(&second) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// Returns its length, and copies it if there is where to.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeQueryStringW(
    _id: u32,
    name: u64,
    target: *mut u16,
    room: u32,
    _: i32,
) -> u32 {
    let text = text_of(name);
    if target.is_null() {
        return text.len() as u32;
    }
    if room == 0 {
        return 0;
    }
    let length = text.len().min(room as usize - 1);
    // SAFETY: the caller guarantees the room.
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), length);
        target.add(length).write(0);
    }
    length as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeQueryStringA(
    _id: u32,
    name: u64,
    target: *mut u8,
    room: u32,
    _: i32,
) -> u32 {
    let text = text_of(name);
    // No character takes up more than four.
    let mut narrow = alloc::vec![0u8; text.len() * 4 + 1];
    let (length, size) = (text.len() as i32, narrow.len() as i32);
    // SAFETY: the sizes are those of the texts.
    let length = unsafe {
        WideCharToMultiByte(0, 0, text.as_ptr(), length, narrow.as_mut_ptr(), size, 0, 0)
    };
    if target.is_null() {
        return length as u32;
    }
    if room == 0 {
        return 0;
    }
    let length = (length as usize).min(room as usize - 1);
    // SAFETY: the caller guarantees the room.
    unsafe {
        target.copy_from_nonoverlapping(narrow.as_ptr(), length);
        target.add(length).write(0);
    }
    length as u32
}

// --- Data, which are memory blocks ---

const MOVABLE: u32 = 2;
const ZEROED: u32 = 0x40;

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn DdeCreateDataHandle(
    _id: u32,
    source: *const u8,
    size: u32,
    offset: u32,
    _item: u64,
    _format: u32,
    _flags: u32,
) -> u64 {
    // SAFETY: the block has the size asked for.
    unsafe {
        let whole = size as usize + offset as usize;
        let block = GlobalAlloc(MOVABLE | ZEROED, whole.max(1));
        if block != 0 && !source.is_null() {
            DdeAddData(block, source, size, offset);
        }
        block
    }
}

/// It grows if it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeAddData(
    data: u64,
    source: *const u8,
    size: u32,
    offset: u32,
) -> u64 {
    // SAFETY: the caller guarantees what is copied, and the block has room for it.
    unsafe {
        let end = size as usize + offset as usize;
        let data = match GlobalSize(data) < end {
            true => GlobalReAlloc(data, end, MOVABLE | ZEROED),
            false => data,
        };
        let target = GlobalLock(data);
        if target.is_null() {
            return refuse(INVALID_PARAMETER);
        }
        target
            .add(offset as usize)
            .copy_from_nonoverlapping(source, size as usize);
        GlobalUnlock(data);
        data
    }
}

/// How much there is, or how much has been copied.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeGetData(
    data: u64,
    target: *mut u8,
    room: u32,
    offset: u32,
) -> u32 {
    // SAFETY: the caller guarantees where it is copied to.
    unsafe {
        let size = GlobalSize(data);
        if target.is_null() {
            return size as u32;
        }
        let source = GlobalLock(data);
        if source.is_null() {
            return refuse(INVALID_PARAMETER) as u32;
        }
        let count = size.saturating_sub(offset as usize).min(room as usize);
        target.copy_from_nonoverlapping(source.add(offset as usize), count);
        GlobalUnlock(data);
        count as u32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DdeAccessData(data: u64, size: *mut u32) -> *const u8 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let start = GlobalLock(data);
        if start.is_null() {
            refuse(INVALID_PARAMETER);
            return ptr::null();
        }
        if !size.is_null() {
            *size = GlobalSize(data) as u32;
        }
        start
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeUnaccessData(data: u64) -> Bool {
    // SAFETY: a block that is not one is rejected.
    unsafe { GlobalUnlock(data) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeFreeDataHandle(data: u64) -> Bool {
    // SAFETY: the same.
    (unsafe { GlobalFree(data) } == 0) as Bool
}

/// Answers a message with the same block it arrived with, if both carry one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReuseDDElParam(
    packed: u64,
    message: u32,
    next: u32,
    low: u64,
    high: u64,
) -> u64 {
    const EXECUTE: u32 = 0x3E8;
    // WM_DDE_ADVISE, ACK, DATA and POKE.
    let uses_block = |message: u32| matches!(message, 0x3E2 | 0x3E4 | 0x3E5 | 0x3E7);
    if uses_block(next) && uses_block(message) {
        // SAFETY: it is the block of a message; nothing else can be read from.
        unsafe {
            let target = GlobalLock(packed).cast::<[u64; 2]>();
            if target.is_null() {
                return 0;
            }
            target.write_unaligned([low, high]);
            GlobalUnlock(packed);
        }
        return packed;
    }
    match next {
        EXECUTE => high,
        _ => low & 0xFFFF | (high & 0xFFFF) << 16,
    }
}
