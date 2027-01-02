//! Threads: their local storage (TLS and FLS), their start and their end.

use crate::loader::{self, THREAD_ATTACH, THREAD_DETACH};
use crate::sync::Lock;
use crate::syscalls::{NtTerminateProcess, NtTerminateThread};
use crate::{sync, teb};
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, CURRENT_THREAD, Status, Teb};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::Release};

/// Modules with TLS that fit at first in each thread's table. With more, all the tables grow.
const FIRST_MODULES: usize = 128;
const TLS_SLOTS: usize = 64;
const TLS_EXTRA: usize = 1024;
const FLS_SLOTS: usize = 128;
const NO_INDEX: u32 = u32::MAX;

/// What has to be copied in each thread for a module with TLS.
struct Template {
    start: *const u8,
    initialized: usize,
    zeroed: usize,
    align: usize,
}

type FlsCallback = unsafe extern "system" fn(u64);

struct State {
    /// Environment blocks of the live threads.
    threads: Vec<*mut Teb>,
    templates: Vec<Template>,
    /// How many fit in the table of each thread.
    room: usize,
    tls_used: [bool; TLS_SLOTS + TLS_EXTRA],
    fls: [Option<Option<FlsCallback>>; FLS_SLOTS],
    /// FLS tables that exist: those of the threads and those of the stopped fibers.
    fls_tables: Vec<*mut u64>,
}

static STATE: Lock<State> = Lock::new(State {
    threads: Vec::new(),
    templates: Vec::new(),
    room: FIRST_MODULES,
    tls_used: [false; TLS_SLOTS + TLS_EXTRA],
    fls: [None; FLS_SLOTS],
    fls_tables: Vec::new(),
});

/// Block of a module for a thread. In front it has the address to be freed.
unsafe fn new_block(template: &Template) -> *mut u8 {
    let size = template.initialized + template.zeroed;
    let memory = crate::heap::allocate(size + template.align + 8);
    assert!(!memory.is_null(), "sin memoria para el TLS");
    unsafe {
        let block =
            memory.add((memory as usize + 8).next_multiple_of(template.align) - memory as usize);
        block.sub(8).cast::<*mut u8>().write_unaligned(memory);
        block.copy_from_nonoverlapping(template.start, template.initialized);
        block
            .add(template.initialized)
            .write_bytes(0, template.zeroed);
        block
    }
}

impl State {
    /// Doubles the table of each thread. The old ones are not freed: a thread may have just read
    /// where its own is, and be about to look in it. What they have does not change any more.
    fn grow(&mut self) {
        let old = self.room;
        self.room *= 2;
        for &thread in &self.threads {
            let mut table: Vec<*mut u8> = alloc::vec![ptr::null_mut(); self.room];
            // SAFETY: the thread is alive, its table has the previous room, and it reads the
            // address of the table in a single step.
            unsafe {
                let place = &raw mut (*thread).tls_pointer;
                let current = core::slice::from_raw_parts(*place as *const *mut u8, old);
                table[..old].copy_from_slice(current);
                AtomicU64::from_ptr(place).store(table.leak().as_mut_ptr() as u64, Release);
            }
        }
    }
}

/// Gives an index to a module with TLS and prepares its block in all threads.
pub unsafe fn add_template(
    start: *const u8,
    initialized: usize,
    zeroed: usize,
    align: usize,
) -> u32 {
    let mut state = STATE.lock();
    let index = state.templates.len();
    if index == state.room {
        state.grow();
    }
    let template = Template {
        start,
        initialized,
        zeroed,
        align: align.max(16),
    };
    for &thread in &state.threads {
        unsafe { *((*thread).tls_pointer as *mut *mut u8).add(index) = new_block(&template) };
    }
    state.templates.push(template);
    index as u32
}

/// Prepares the local storage of the current thread.
pub fn attach() {
    let mut state = STATE.lock();
    let mut table: Vec<*mut u8> = alloc::vec![ptr::null_mut(); state.room];
    for (entry, template) in table.iter_mut().zip(&state.templates) {
        *entry = unsafe { new_block(template) };
    }
    // SAFETY: it is the environment block of this thread.
    unsafe { (*teb()).tls_pointer = table.leak().as_mut_ptr() as u64 };
    state.threads.push(teb());
    drop(state);
    loader::translated::attach();
}

/// Frees the local storage of the current thread.
fn detach() {
    loader::translated::detach();
    // SAFETY: the table belongs to this thread, which no longer uses it.
    unsafe {
        free_fls(
            field(teb(), Teb::FLS_SLOTS)
                .cast::<*mut u64>()
                .replace(ptr::null_mut()),
        )
    };
    let mut state = STATE.lock();
    let current = teb();
    state.threads.retain(|&thread| thread != current);
    // SAFETY: everything came from `attach` and `TlsSetValue`, and nobody else uses it.
    unsafe {
        let table = (*current).tls_pointer as *mut *mut u8;
        for index in 0..state.templates.len() {
            let block = *table.add(index);
            crate::heap::free(block.sub(8).cast::<*mut u8>().read_unaligned());
        }
        (*current).tls_pointer = 0;
        drop(Vec::from_raw_parts(table, state.room, state.room));
        let table = field(current, Teb::TLS_EXPANSION).cast::<*mut u64>();
        if !(*table).is_null() {
            drop(Vec::from_raw_parts(*table, TLS_EXTRA, TLS_EXTRA));
            *table = ptr::null_mut();
        }
    }
}

fn field(teb: *mut Teb, offset: usize) -> *mut u64 {
    teb.cast::<u8>().wrapping_add(offset).cast()
}

/// Additional TLS table, which is created the first time it is used.
unsafe fn tls_table(teb: *mut Teb, create: bool) -> *mut u64 {
    let pointer = field(teb, Teb::TLS_EXPANSION).cast::<*mut u64>();
    unsafe {
        if (*pointer).is_null() && create {
            *pointer = alloc::vec![0u64; TLS_EXTRA].leak().as_mut_ptr();
        }
        *pointer
    }
}

/// TLS slot of a thread, if it exists.
unsafe fn tls_slot(teb: *mut Teb, index: usize, create: bool) -> Option<*mut u64> {
    if index < TLS_SLOTS {
        return Some(field(teb, Teb::TLS_SLOTS).wrapping_add(index));
    }
    let extra = index - TLS_SLOTS;
    if extra >= TLS_EXTRA {
        return None;
    }
    let table = unsafe { tls_table(teb, create) };
    (!table.is_null()).then(|| table.wrapping_add(extra))
}

/// Returns `u32::MAX` if there are no slots left.
#[unsafe(no_mangle)]
pub extern "system" fn RtlTlsAlloc() -> u32 {
    let mut state = STATE.lock();
    let Some(index) = state.tls_used.iter().position(|used| !used) else {
        return NO_INDEX;
    };
    state.tls_used[index] = true;
    index as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlTlsFree(index: u32) -> u8 {
    let mut state = STATE.lock();
    let Some(true) = state.tls_used.get(index as usize) else {
        return 0;
    };
    state.tls_used[index as usize] = false;
    for &thread in &state.threads {
        // The next time the slot is used it must be zero in all threads. SAFETY: the threads in the
        // list are still alive.
        unsafe {
            if let Some(slot) = tls_slot(thread, index as usize, false) {
                *slot = 0;
            }
        }
    }
    1
}

/// `None` if the index cannot exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTlsSetValue(index: u32, value: u64) -> u8 {
    match unsafe { tls_slot(teb(), index as usize, true) } {
        Some(slot) => {
            unsafe { *slot = value };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTlsGetValue(index: u32, value: *mut u64) -> u8 {
    let slot = unsafe { tls_slot(teb(), index as usize, false) };
    unsafe { *value = slot.map_or(0, |slot| *slot) };
    ((index as usize) < TLS_SLOTS + TLS_EXTRA) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlFlsAlloc(callback: Option<FlsCallback>, index: *mut u32) -> Status {
    let mut state = STATE.lock();
    // Slot zero is not used: some programs take it for an error.
    let Some(free) = (1..FLS_SLOTS).find(|&i| state.fls[i].is_none()) else {
        return Status::NO_MEMORY;
    };
    state.fls[free] = Some(callback);
    // SAFETY: the caller guarantees it.
    unsafe { *index = free as u32 };
    Status::SUCCESS
}

/// FLS slot of the current fiber or, if the thread does not use them, of the thread.
unsafe fn fls_slot(index: usize, create: bool) -> Option<*mut u64> {
    if index >= FLS_SLOTS {
        return None;
    }
    let pointer = field(teb(), Teb::FLS_SLOTS).cast::<*mut u64>();
    unsafe {
        if (*pointer).is_null() && create {
            *pointer = alloc::vec![0u64; FLS_SLOTS].leak().as_mut_ptr();
            STATE.lock().fls_tables.push(*pointer);
        }
        (!(*pointer).is_null()).then(|| (*pointer).wrapping_add(index))
    }
}

/// Frees an FLS table, or nothing if it is null.
unsafe fn free_fls(table: *mut u64) {
    if table.is_null() {
        return;
    }
    STATE.lock().fls_tables.retain(|&other| other != table);
    // SAFETY: it came from `fls_slot` and the caller no longer uses it.
    drop(unsafe { Vec::from_raw_parts(table, FLS_SLOTS, FLS_SLOTS) });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsFree(index: u32) -> Status {
    let (callback, values) = {
        let mut state = STATE.lock();
        let Some(slot) = state.fls.get_mut(index as usize) else {
            return Status::INVALID_PARAMETER;
        };
        let Some(callback) = slot.take() else {
            return Status::INVALID_PARAMETER;
        };
        let mut values = Vec::new();
        for &table in &state.fls_tables {
            // SAFETY: the tables in the list are still alive.
            values.push(unsafe { core::mem::take(&mut *table.add(index as usize)) });
        }
        (callback, values)
    };
    if let Some(callback) = callback {
        for value in values.into_iter().filter(|&value| value != 0) {
            unsafe { callback(value) };
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsSetValue(index: u32, value: u64) -> Status {
    match unsafe { fls_slot(index as usize, true) } {
        Some(slot) if index != 0 => {
            unsafe { *slot = value };
            Status::SUCCESS
        }
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsGetValue(index: u32, value: *mut u64) -> Status {
    let slot = unsafe { fls_slot(index as usize, false) };
    unsafe { *value = slot.map_or(0, |slot| *slot) };
    if index == 0 || index as usize >= FLS_SLOTS {
        return Status::INVALID_PARAMETER;
    }
    Status::SUCCESS
}

/// Notifies whoever stored something in an FLS table, and empties it.
unsafe fn run_fls_callbacks(table: *mut u64) {
    if table.is_null() {
        return;
    }
    for index in 1..FLS_SLOTS {
        let callback = STATE.lock().fls[index].flatten();
        // SAFETY: the caller guarantees the table.
        unsafe {
            let value = core::mem::take(&mut *table.add(index));
            if value != 0
                && let Some(callback) = callback
            {
                callback(value);
            }
        }
    }
}

/// The FLS table in use, which may not exist.
fn current_fls() -> *mut u64 {
    // SAFETY: it is the environment block of this thread.
    unsafe { *field(teb(), Teb::FLS_SLOTS).cast::<*mut u64>() }
}

/// For whoever deletes a fiber: with 1 it notifies the owners of what its table stores, and with 2
/// it frees it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlProcessFlsData(table: *mut u64, flags: u32) {
    unsafe {
        if flags & 1 != 0 {
            run_fls_callbacks(table);
        }
        if flags & 2 != 0 {
            free_fls(table);
        }
    }
}

/// Any thread other than the first starts here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUserThreadStart(
    start: extern "system" fn(u64) -> u32,
    argument: u64,
) -> ! {
    attach();
    if let Err(status) = loader::start_if_needed() {
        unsafe { RtlExitUserProcess(status.0) };
    }
    loader::notify(THREAD_ATTACH);
    let status = start(argument);
    unsafe { RtlExitUserThread(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExitUserThread(status: u32) -> ! {
    crate::debugger::leave();
    // One that someone has put there before the first one starts does not end the program.
    if STATE.lock().threads.len() == 1 && loader::has_main_thread() {
        unsafe { RtlExitUserProcess(status) };
    }
    unsafe { run_fls_callbacks(current_fls()) };
    loader::notify(THREAD_DETACH);
    detach();
    unsafe { NtTerminateThread(CURRENT_THREAD, status) };
    unreachable!()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExitUserProcess(status: u32) -> ! {
    // First the other threads end: the DLLs say goodbye with nobody else around.
    unsafe { NtTerminateProcess(0, status) };
    sync::shut_down();
    // Its memory is gone, and when saying goodbye many DLLs release their TLS slots.
    let current = teb();
    STATE.lock().threads.retain(|&thread| thread == current);
    unsafe { run_fls_callbacks(current_fls()) };
    loader::shut_down();
    unsafe { NtTerminateProcess(CURRENT_PROCESS, status) };
    unreachable!()
}
