//! The locks of the library itself: one for the locales, another for the streams...

use crate::crt::*;
use comun::user::Lock;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

pub const LOCALE: i32 = 0;
pub const STREAM: i32 = 2;
const COUNT: usize = 8;

/// A `CRITICAL_SECTION`.
const SECTION: usize = 40;

#[repr(C, align(8))]
struct Section(UnsafeCell<[u8; SECTION]>);

// SAFETY: the system takes care of the threads.
unsafe impl Sync for Section {}

static SECTIONS: [Section; COUNT] = [const { Section(UnsafeCell::new([0; SECTION])) }; COUNT];
static READY: AtomicBool = AtomicBool::new(false);
static PREPARING: Lock<()> = Lock::new(());

fn section(kind: i32) -> Option<*mut u8> {
    let section = SECTIONS.get(kind as usize)?;
    if !READY.load(Ordering::Acquire) {
        prepare();
    }
    Some(section.0.get().cast())
}

fn prepare() {
    let _guard = PREPARING.lock();
    if !READY.load(Ordering::Acquire) {
        for section in &SECTIONS {
            _Mtxinit(section.0.get().cast());
        }
        READY.store(true, Ordering::Release);
    }
}

pub fn acquire(kind: i32) {
    if let Some(section) = section(kind) {
        _Mtxlock(section);
    }
}

pub fn release(kind: i32) {
    if let Some(section) = section(kind) {
        _Mtxunlock(section);
    }
}

/// Runs something with a lock held. If it throws, the lock is released too.
pub fn with<T>(kind: i32, mut body: impl FnMut() -> T) -> T {
    let mut result = None;
    acquire(kind);
    crate::seh::finally(|| result = Some(body()), || release(kind));
    // If it did not finish, this is not reached.
    result.unwrap()
}

//= _Mtxinit
pub extern "C" fn _Mtxinit(section: *mut u8) {
    // SAFETY: the caller guarantees the four.
    unsafe { InitializeCriticalSectionEx(section, 4000, 0) };
}

//= _Mtxdst
pub extern "C" fn _Mtxdst(section: *mut u8) {
    unsafe { DeleteCriticalSection(section) };
}

//= _Mtxlock
pub extern "C" fn _Mtxlock(section: *mut u8) {
    unsafe { EnterCriticalSection(section) };
}

//= _Mtxunlock
pub extern "C" fn _Mtxunlock(section: *mut u8) {
    unsafe { LeaveCriticalSection(section) };
}

// --- `std::_Lockit`: holds one while it lives ---

//= _Lockit::ctor()
pub unsafe extern "C" fn lockit(this: *mut i32) -> *mut i32 {
    unsafe { lockit_kind(this, LOCALE) }
}

//= _Lockit::ctor(int)
pub unsafe extern "C" fn lockit_kind(this: *mut i32, kind: i32) -> *mut i32 {
    unsafe { this.write(kind) };
    acquire(kind);
    this
}

//= _Lockit::dtor()
pub unsafe extern "C" fn lockit_end(this: *mut i32) {
    release(unsafe { *this });
}

//= static void _Lockit::_Lockit_ctor(_Lockit*)
pub unsafe extern "C" fn lockit_start(_this: *mut i32) {
    acquire(LOCALE);
}

//= static void _Lockit::_Lockit_ctor(_Lockit*,int)
pub unsafe extern "C" fn lockit_start_kind(this: *mut i32, kind: i32) {
    let kind = kind & (COUNT as i32 - 1);
    if kind != LOCALE {
        unsafe { this.write(kind) };
    }
    acquire(kind);
}

//= static void _Lockit::_Lockit_ctor(int)
pub extern "C" fn lockit_acquire(kind: i32) {
    acquire(kind & (COUNT as i32 - 1));
}

//= static void _Lockit::_Lockit_dtor(_Lockit*)
pub unsafe extern "C" fn lockit_stop(this: *mut i32) {
    release(unsafe { *this });
}

//= static void _Lockit::_Lockit_dtor(int)
pub extern "C" fn lockit_release(kind: i32) {
    release(kind & (COUNT as i32 - 1));
}

// --- `std::_Init_locks`: they are prepared by themselves ---

//= _Init_locks::ctor() | _Init_locks& _Init_locks::operator=(const _Init_locks&)
pub extern "C" fn init_locks(this: *mut u8) -> *mut u8 {
    this
}

//= _Init_locks::dtor() | static void _Init_locks::_Init_locks_ctor(_Init_locks*)
//= static void _Init_locks::_Init_locks_dtor(_Init_locks*)
pub extern "C" fn init_locks_nothing(_this: *mut u8) {}

// --- `stdext::threads` ---

//= void stdext::threads::_Mtx_new(void*&)
pub unsafe extern "C" fn section_new(to: *mut *mut u8) {
    let section = crate::throw::allocate(SECTION);
    unsafe { to.write(section) };
    _Mtxinit(section);
}

//= void stdext::threads::_Mtx_delete(void*)
pub unsafe extern "C" fn section_delete(section: *mut u8) {
    _Mtxdst(section);
    unsafe { free(section) };
}

//= void stdext::threads::_Mtx_lock(void*)
pub extern "C" fn section_lock(section: *mut u8) {
    _Mtxlock(section);
}

//= void stdext::threads::_Mtx_unlock(void*)
pub extern "C" fn section_unlock(section: *mut u8) {
    _Mtxunlock(section);
}
