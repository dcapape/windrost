//! What Windows has in four smaller libraries, which came out later: the loader sends here those
//! who ask for `msvcp140_1.dll` (memory resources), `msvcp140_atomic_wait.dll` (waiting for
//! atomics, the threads of parallel algorithms and time zones) and `msvcp140_codecvt_ids.dll`. What
//! `msvcp140_2.dll` has is in `special.rs`.
//!
//! Adapted from `memory_resource.cpp`, `atomic_wait.cpp`, `parallel_algorithms.cpp`,
//! `syncstream.cpp` and `tzdb.cpp` of Microsoft's standard library.

use crate::crt::*;
use crate::throw::{_Xbad_alloc, allocate, boxed};
use alloc::collections::BTreeMap;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

// --- msvcp140_1: memory resources ---

core::arch::global_asm!(include_str!("resources.s"));

/// `std::pmr::memory_resource`, which is only its table of virtual functions.
#[repr(C)]
pub struct Resource(usize);

unsafe extern "C" {
    /// With alignment, without it, and the one that never has memory.
    #[link_name = "resource_objects"]
    static RESOURCES: [Resource; 3];
}

/// Alignment `malloc` always gives.
const USUAL_ALIGNMENT: usize = 16;

#[unsafe(export_name = "@resource::destroy")]
extern "C" fn destroy(this: *mut Resource, _flags: u32) -> *mut Resource {
    // They are always there.
    this
}

#[unsafe(export_name = "@resource::is_equal")]
extern "C" fn is_equal(this: *const Resource, other: *const Resource) -> bool {
    this == other
}

#[unsafe(export_name = "@resource::allocate_aligned")]
extern "C" fn allocate_aligned(_this: *const Resource, size: usize, alignment: usize) -> *mut u8 {
    if alignment <= USUAL_ALIGNMENT {
        return allocate(size);
    }
    loop {
        // SAFETY: they only receive numbers.
        unsafe {
            let block = _aligned_malloc(size.max(1), alignment);
            if !block.is_null() {
                return block;
            }
            if _callnewh(size) == 0 {
                _Xbad_alloc();
            }
        }
    }
}

#[unsafe(export_name = "@resource::free_aligned")]
unsafe extern "C" fn free_aligned(
    _this: *const Resource,
    block: *mut u8,
    _size: usize,
    alignment: usize,
) {
    if alignment <= USUAL_ALIGNMENT {
        free(block);
    } else {
        _aligned_free(block);
    }
}

#[unsafe(export_name = "@resource::allocate_unaligned")]
extern "C" fn allocate_unaligned(_this: *const Resource, size: usize, alignment: usize) -> *mut u8 {
    if alignment > USUAL_ALIGNMENT {
        _Xbad_alloc();
    }
    allocate(size)
}

#[unsafe(export_name = "@resource::free_unaligned")]
unsafe extern "C" fn free_unaligned(_this: *const Resource, block: *mut u8) {
    free(block);
}

#[unsafe(export_name = "@resource::allocate_null")]
extern "C" fn allocate_null(_this: *const Resource) -> *mut u8 {
    _Xbad_alloc()
}

#[unsafe(export_name = "@resource::free_null")]
extern "C" fn free_null(_this: *const Resource) {}

/// The one the program has chosen, or null.
static DEFAULT: AtomicPtr<Resource> = AtomicPtr::new(ptr::null_mut());

fn or_usual(chosen: *mut Resource, usual: *mut Resource) -> *mut Resource {
    if chosen.is_null() { usual } else { chosen }
}

fn resource(index: usize) -> *mut Resource {
    // SAFETY: only its address is taken, and it is never written.
    unsafe { (&raw const RESOURCES[index]).cast_mut() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _Aligned_new_delete_resource() -> *mut Resource {
    resource(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn _Unaligned_new_delete_resource() -> *mut Resource {
    resource(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn null_memory_resource() -> *mut Resource {
    resource(2)
}

#[unsafe(no_mangle)]
pub extern "C" fn _Aligned_get_default_resource() -> *mut Resource {
    or_usual(DEFAULT.load(Ordering::SeqCst), resource(0))
}

#[unsafe(no_mangle)]
pub extern "C" fn _Unaligned_get_default_resource() -> *mut Resource {
    or_usual(DEFAULT.load(Ordering::SeqCst), resource(1))
}

#[unsafe(no_mangle)]
pub extern "C" fn _Aligned_set_default_resource(new: *mut Resource) -> *mut Resource {
    or_usual(DEFAULT.swap(new, Ordering::SeqCst), resource(0))
}

#[unsafe(no_mangle)]
pub extern "C" fn _Unaligned_set_default_resource(new: *mut Resource) -> *mut Resource {
    or_usual(DEFAULT.swap(new, Ordering::SeqCst), resource(1))
}

// --- msvcp140_codecvt_ids: the numbers of four facets ---

/// `std::locale::id`: zero until it is used.
#[repr(transparent)]
pub struct Id(core::cell::UnsafeCell<usize>);

// SAFETY: who gives the numbers does it with the lock of the locales.
unsafe impl Sync for Id {}

macro_rules! ids {
    ($($id:ident $name:literal;)*) => { $(
        #[unsafe(export_name = $name)]
        pub static $id: Id = Id(core::cell::UnsafeCell::new(0));
    )* };
}

ids! {
    CHAR16_CHAR "?id@?$codecvt@_SDU_Mbstatet@@@std@@2V0locale@2@A";
    CHAR16_CHAR8 "?id@?$codecvt@_S_QU_Mbstatet@@@std@@2V0locale@2@A";
    CHAR32_CHAR "?id@?$codecvt@_UDU_Mbstatet@@@std@@2V0locale@2@A";
    CHAR32_CHAR8 "?id@?$codecvt@_U_QU_Mbstatet@@@std@@2V0locale@2@A";
}

// --- msvcp140_atomic_wait ---

const NO_DEADLINE: u64 = u64::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_wait_direct(
    place: *const u8,
    undesired: *const u8,
    size: usize,
    time: u32,
) -> i32 {
    WaitOnAddress(place, undesired, size, time)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_notify_one_direct(place: *const u8) {
    WakeByAddressSingle(place);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_notify_all_direct(place: *const u8) {
    WakeByAddressAll(place);
}

const PLACES: usize = 256;

fn place_of(address: *const u8) -> usize {
    let mut index = address as usize;
    index ^= index >> 16;
    index ^= index >> 8;
    index % PLACES
}

/// Those who wait for something larger than a word. The addresses that share a place wake each
/// other, and whoever wakes up for nothing waits again.
#[repr(align(64))]
struct Waiters {
    lock: u64,
    condition: u64,
}

static mut WAITERS: [Waiters; PLACES] = [const {
    Waiters {
        lock: 0,
        condition: 0,
    }
}; PLACES];

/// Someone who has the lock of a place.
struct Held(*mut u64);

impl Held {
    unsafe fn new(lock: *mut u64) -> Self {
        AcquireSRWLockExclusive(lock);
        Self(lock)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: it was acquired in `new`.
        unsafe { ReleaseSRWLockExclusive(self.0) };
    }
}

/// The comparison is made by the program: only it knows which bits count.
type StillEqual = unsafe extern "C" fn(*const u8, *const u8, usize, *mut u8) -> bool;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_wait_indirect(
    place: *const u8,
    undesired: *const u8,
    size: usize,
    data: *mut u8,
    still_equal: StillEqual,
    time: u32,
) -> i32 {
    let waiters = &raw mut WAITERS[place_of(place)];
    let _guard = Held::new(&raw mut (*waiters).lock);
    loop {
        // With the lock, so as not to miss who changes it now.
        if !still_equal(place, undesired, size, data) {
            return 1;
        }
        let condition = &raw mut (*waiters).condition;
        if SleepConditionVariableSRW(condition, &raw mut (*waiters).lock, time, 0) == 0 {
            return 0;
        }
        if time != INFINITE {
            // The program works out how much time is left.
            return 1;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_notify_all_indirect(place: *const u8) {
    let waiters = &raw mut WAITERS[place_of(place)];
    let _guard = Held::new(&raw mut (*waiters).lock);
    WakeAllConditionVariable(&raw mut (*waiters).condition);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_notify_one_indirect(place: *const u8) {
    // It is not known which of those waiting there does it for this address.
    __std_atomic_notify_all_indirect(place);
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_atomic_wait_get_deadline(time: u64) -> u64 {
    if time == NO_DEADLINE {
        NO_DEADLINE
    } else {
        // SAFETY: it receives nothing.
        unsafe { GetTickCount64() }.wrapping_add(time)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_atomic_wait_get_remaining_timeout(deadline: u64) -> u32 {
    const TEN_DAYS: u64 = 864_000_000;
    if deadline == NO_DEADLINE {
        INFINITE
    } else {
        // SAFETY: it receives nothing.
        let now = unsafe { GetTickCount64() };
        deadline.saturating_sub(now).min(TEN_DAYS) as u32
    }
}

/// Which functions there are to wait with. Always the best ones.
#[unsafe(no_mangle)]
pub extern "C" fn __std_atomic_set_api_level(_level: u32) -> u32 {
    const HAS_WAIT_ON_ADDRESS: u32 = 3;
    HAS_WAIT_ON_ADDRESS
}

#[repr(align(64))]
struct Alone(u64);

static mut MUTEXES: [Alone; PLACES] = [const { Alone(0) }; PLACES];

/// The lock with which the atomics that do not fit in a register are protected.
#[unsafe(no_mangle)]
pub extern "C" fn __std_atomic_get_mutex(key: *const u8) -> *mut u64 {
    // SAFETY: only its address is taken.
    unsafe { &raw mut MUTEXES[place_of(key)].0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_atomic_compare_exchange_128(
    place: *mut u8,
    high: u64,
    low: u64,
    expected: *mut [u64; 2],
) -> u8 {
    let [mut old_low, mut old_high] = *expected;
    let done: u8;
    core::arch::asm!(
        // The compiler keeps `rbx` for itself.
        "xchg rsi, rbx",
        "lock cmpxchg16b [rdi]",
        "sete r8b",
        "mov rbx, rsi",
        inout("rsi") low => _,
        in("rdi") place,
        out("r8b") done,
        inout("rax") old_low,
        inout("rdx") old_high,
        in("rcx") high,
        options(nostack),
    );
    *expected = [old_low, old_high];
    done
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_atomic_has_cmpxchg16b() -> i8 {
    1
}

// --- The threads of the parallel algorithms ---

#[unsafe(no_mangle)]
pub extern "C" fn __std_parallel_algorithms_hw_threads() -> u32 {
    crate::thread::_Thrd_hardware_concurrency()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_create_threadpool_work(
    callback: u64,
    data: *mut u8,
    environment: u64,
) -> u64 {
    CreateThreadpoolWork(callback, data, environment)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_submit_threadpool_work(work: u64) {
    SubmitThreadpoolWork(work);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_bulk_submit_threadpool_work(work: u64, count: usize) {
    for _ in 0..count {
        SubmitThreadpoolWork(work);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_close_threadpool_work(work: u64) {
    CloseThreadpoolWork(work);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_wait_for_threadpool_work_callbacks(work: u64, cancel: i32) {
    WaitForThreadpoolWorkCallbacks(work, cancel);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_execution_wait_on_uchar(place: *const u8, undesired: u8) {
    WaitOnAddress(place, &raw const undesired, 1, INFINITE);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_execution_wake_by_address_all(place: *const u8) {
    WakeByAddressAll(place);
}

// --- The locks of `<syncstream>`: one for each buffer that several share ---

struct Shared {
    /// Address of a block of its own, since the programs keep it.
    mutex: usize,
    users: usize,
}

static SHARED: Lock<BTreeMap<usize, Shared>> = Lock::new(BTreeMap::new());

#[unsafe(no_mangle)]
pub extern "C" fn __std_acquire_shared_mutex_for_instance(buffer: usize) -> *mut u64 {
    let mut all = SHARED.lock();
    let shared = all.entry(buffer).or_insert_with(|| Shared {
        mutex: boxed(0_u64) as usize,
        users: 0,
    });
    shared.users += 1;
    shared.mutex as *mut u64
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_release_shared_mutex_for_instance(buffer: usize) {
    let mut all = SHARED.lock();
    if let Some(shared) = all.get_mut(&buffer) {
        shared.users -= 1;
        if shared.users == 0 {
            free(shared.mutex as *mut u8);
            all.remove(&buffer);
        }
    }
}

// --- Time zones ---
//
// Windows takes them from `icu.dll`, which windrost does not have: the answer is that of the Windows
// versions without it, and the headers turn it into an exception.

const WINDOWS_ERROR: i32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TimeZones {
    error: i32,
    version: *const u8,
    count: usize,
    names: *const *const u8,
    links: *const *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CurrentZone {
    error: i32,
    name: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ZoneAt {
    error: i32,
    begin: f64,
    end: f64,
    offset: i32,
    save: i32,
    abbreviation: *const u8,
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_tzdb_get_time_zones() -> *mut TimeZones {
    boxed(TimeZones {
        error: WINDOWS_ERROR,
        version: ptr::null(),
        count: 0,
        names: ptr::null(),
        links: ptr::null(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_tzdb_get_current_zone() -> *mut CurrentZone {
    boxed(CurrentZone {
        error: WINDOWS_ERROR,
        name: ptr::null(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_tzdb_get_sys_info(
    _name: *const u8,
    _length: usize,
    _time: f64,
) -> *mut ZoneAt {
    boxed(ZoneAt {
        error: WINDOWS_ERROR,
        begin: 0.0,
        end: 0.0,
        offset: 0,
        save: 0,
        abbreviation: ptr::null(),
    })
}

/// The leap seconds after the ones the headers know. There have been none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_tzdb_get_leap_seconds(_known: usize, count: *mut usize) -> *mut u8 {
    *count = 0;
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_tzdb_delete_time_zones(zones: *mut TimeZones) {
    free(zones.cast());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_tzdb_delete_current_zone(zone: *mut CurrentZone) {
    free(zone.cast());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_tzdb_delete_sys_info(zone: *mut ZoneAt) {
    free(zone.cast());
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_tzdb_delete_leap_seconds(seconds: *mut u8) {
    free(seconds);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_calloc_crt(count: usize, size: usize) -> *mut u8 {
    calloc(count, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_free_crt(block: *mut u8) {
    free(block);
}
