//! What only the Windows explorer has. Change notifications and a few other things cannot be done
//! yet: they fail, and whoever asks for them goes on without them.

use crate::class::{give, keep};
use crate::lazy::lazy;
use crate::object::{Table, UNKNOWN, add_reference, guid};
use crate::{E_FAIL, E_INVALIDARG, S_FALSE, S_OK};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::AcqRel};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

lazy! { c"user32.dll":
    fn PostThreadMessageW(thread: u32, message: u32, wide: u64, long: u64) -> i32;
    fn PrivateExtractIconsW(name: *const u16, index: i32, width: i32, height: i32, icons: *mut u64, ids: *mut u32, count: u32, flags: u32) -> u32;
}

lazy! { c"comdlg32.dll":
    fn ChooseProgram(owner: u64, file: *const u16, how: u32) -> i32;
}

/// Asks which program to open a file with and waits for it to be chosen. The options are the
/// numbers of `IOpenWithLauncher`, and 0x100 to not offer to use it always.
pub unsafe fn choose_program(owner: u64, file: *const u16, how: u32) -> i32 {
    unsafe { ChooseProgram(owner, file, how) }
}

/// `OPENASINFO`.
#[repr(C)]
pub struct OpenAs {
    file: *const u16,
    class: *const u16,
    flags: u32,
}

/// The dialog for choosing which program to open something with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHOpenWithDialog(owner: u64, what: *const OpenAs) -> i32 {
    const OFFER_ALWAYS: u32 = 1;
    const OPEN: u32 = 4;
    const ONLY_DEFAULT: u32 = 4;
    const ONCE: u32 = 0x100;
    let Some(what) = (unsafe { what.as_ref() }).filter(|what| !what.file.is_null()) else {
        return E_INVALIDARG;
    };
    let how = match (what.flags & OPEN != 0, what.flags & OFFER_ALWAYS != 0) {
        (false, _) => ONLY_DEFAULT,
        (true, false) => ONCE,
        (true, true) => 0,
    };
    unsafe { choose_program(owner, what.file, how) }
}

/// `IOpenWithLauncher`, undocumented: the same as `SHOpenWithDialog`, but always offering to use
/// the program from now on. Explorers ask for it.
static LAUNCHER_TABLE: Table<4> = Table([
    launcher_ask as *const (),
    keep as *const (),
    keep as *const (),
    choose_program_for as *const (),
]);

static LAUNCHER: &Table<4> = &LAUNCHER_TABLE;

pub unsafe extern "system" fn launcher_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { launcher_ask(&raw const LAUNCHER as u64, id, target) }
}

unsafe extern "system" fn launcher_ask(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const OPEN_WITH: u128 = 0x6A283FE2_ECFA_4599_91C4_E80957137B26;
    unsafe {
        let is_own = matches!(guid(id), UNKNOWN | OPEN_WITH);
        give(is_own.then_some(this), target)
    }
}

unsafe extern "system" fn choose_program_for(
    _: u64,
    owner: u64,
    file: *const u16,
    how: i32,
) -> i32 {
    if file.is_null() {
        return E_INVALIDARG;
    }
    unsafe { choose_program(owner, file, how as u32) }
}

comun::numbered! {
    SHRestricted: SHRestricted = 100;
    SHDefExtractIconW: SHDefExtractIconW = 6;
    SHCreateStdEnumFmtEtc: SHCreateStdEnumFmtEtc = 74;
}

/// No restriction set by an administrator.
extern "system" fn SHRestricted(_which: u32) -> u32 {
    0
}

// --- Iconos ---

/// An icon of a file in two sizes, which go together in `sizes`.
pub unsafe extern "system" fn SHDefExtractIconW(
    path: *const u16,
    index: i32,
    _flags: u32,
    large: *mut u64,
    small: *mut u64,
    sizes: u32,
) -> i32 {
    if path.is_null() {
        return E_INVALIDARG;
    }
    let mut status = S_FALSE;
    for (target, side) in [(large, sizes & 0xFFFF), (small, sizes >> 16)] {
        if target.is_null() {
            continue;
        }
        let side = if side == 0 { 32 } else { side as i32 };
        // SAFETY: the caller guarantees it.
        unsafe {
            *target = 0;
            let count =
                PrivateExtractIconsW(path, index, side, side, target, ptr::null_mut(), 1, 0);
            match count {
                u32::MAX => return E_FAIL,
                0 => {}
                _ => status = S_OK,
            }
        }
    }
    status
}

// --- Arrastrar ---

#[link(name = "combase")]
unsafe extern "system" {
    fn CreateFormatEnumerator(
        count: u32,
        formats: *const crate::data::Format,
        target: *mut u64,
    ) -> i32;
    fn DoDragDrop(data: u64, source: u64, allowed: u32, effect: *mut u32) -> i32;
}

unsafe extern "system" fn SHCreateStdEnumFmtEtc(
    count: u32,
    formats: *const crate::data::Format,
    target: *mut u64,
) -> i32 {
    unsafe { CreateFormatEnumerator(count, formats, target) }
}

/// Without saying who drags, it drops when the button is released.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDoDragDrop(
    _window: u64,
    data: u64,
    source: u64,
    allowed: u32,
    effect: *mut u32,
) -> i32 {
    let source = match source {
        0 => crate::drop::source(),
        source => source,
    };
    unsafe { DoDragDrop(data, source, allowed, effect) }
}

// --- The count of a thread ---

/// An object whose reference count is a number of the program: that way it knows when nobody is
/// using the thread any more and it can end it.
#[repr(C)]
struct ThreadCount {
    table: *const [*const (); 3],
    count: *const AtomicU32,
    thread: u32,
}

struct CountTable([*const (); 3]);

// SAFETY: they are addresses of functions, which do not change.
unsafe impl Sync for CountTable {}

static COUNT_TABLE: CountTable = CountTable([
    count_query as *const (),
    count_add as *const (),
    count_release as *const (),
]);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

unsafe extern "system" fn count_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if guid(id) != UNKNOWN {
            return E_NOINTERFACE;
        }
        count_add(this);
        *target = this;
    }
    S_OK
}

unsafe extern "system" fn count_add(this: u64) -> u32 {
    // SAFETY: it is one of these, and the number lives as long as someone has it.
    unsafe { (*(*(this as *const ThreadCount)).count).fetch_add(1, AcqRel) + 1 }
}

unsafe extern "system" fn count_release(this: u64) -> u32 {
    const NOTHING: u32 = 0;
    // SAFETY: as above; on reaching zero nobody else has it any more.
    unsafe {
        let ThreadCount { count, thread, .. } = *(this as *const ThreadCount);
        let left = (*count).fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut ThreadCount));
            // Wakes the thread up, in case it is waiting for messages, so that it checks it.
            PostThreadMessageW(thread, NOTHING, 0, 0);
        }
        left
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateThreadRef(count: *mut u32, target: *mut u64) -> i32 {
    if count.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 1;
        *target = Box::into_raw(Box::new(ThreadCount {
            table: &COUNT_TABLE.0,
            count: count.cast(),
            thread: GetCurrentThreadId(),
        })) as u64;
    }
    S_OK
}

/// The one each thread has set. The reference is the program's, not ours.
static THREADS: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn SHSetThreadRef(object: u64) -> i32 {
    // SAFETY: it has no requirements.
    let this = unsafe { GetCurrentThreadId() };
    let mut threads = THREADS.lock();
    threads.retain(|&(thread, _)| thread != this);
    if object != 0 {
        threads.push((this, object));
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetThreadRef(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it, and the object lives as long as it is set.
    unsafe {
        *target = 0;
        let this = GetCurrentThreadId();
        let threads = THREADS.lock();
        let Some(&(_, object)) = threads.iter().find(|&&(thread, _)| thread == this) else {
            return E_NOINTERFACE;
        };
        add_reference(object);
        *target = object;
    }
    S_OK
}
