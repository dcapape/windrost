//! What is left: the time, the versions, what the drivers ask to be told, and other small things.

use super::dispatcher;
use super::io;
use super::layout::{DeviceObject, Dpc, DriverObject, Timer};
use super::memory;
use crate::arch::{apic, cpu, processor};
use crate::println;
use crate::sync::{Mutex, SpinLock};
use crate::{scheduler, time};
use alloc::vec::Vec;
use comun::date::{Date, UNITS_PER_DAY};
use comun::nt::{Status, UnicodeString, WINDOWS_VERSION};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

/// How many units of time there are in a tick.
const UNITS_PER_TICK: u32 =
    (comun::date::UNITS_PER_SECOND / scheduler::TICKS_PER_SECOND as i64) as u32;

// `KUSER_SHARED_DATA`.

const MULTIPLIER: usize = 4;
const INTERRUPT_TIME: usize = 8;
const SYSTEM_TIME: usize = 0x14;
const TIME_ZONE: usize = 0x20;
const SYSTEM_ROOT: usize = 0x30;
const TICK_COUNT: usize = 0x320;

pub fn fill_shared(page: *mut u8) {
    let put = |at: usize, value: u32| {
        // SAFETY: the page is new, and nobody reads it yet.
        unsafe { page.add(at).cast::<u32>().write(value) };
    };
    // Milliseconds by tick, with 24 bits of fraction.
    put(MULTIPLIER, (UNITS_PER_TICK / 10_000) << 24);
    let [major, minor, build] = WINDOWS_VERSION;
    put(0x260, build);
    const WORKSTATION: u32 = 1;
    put(0x264, WORKSTATION);
    put(0x26C, major);
    put(0x270, minor);
    for (index, unit) in r"C:\Windows".encode_utf16().enumerate() {
        // SAFETY: as above.
        unsafe { page.add(SYSTEM_ROOT).cast::<u16>().add(index).write(unit) };
    }
    update_shared(page, scheduler::ticks());
}

/// Whoever reads it compares the two high parts: the second one is written before, and the first
/// one, at the end.
fn store_time(page: *mut u8, at: usize, value: u64) {
    // SAFETY: only the first processor writes, and each part at once.
    unsafe {
        let place = page.add(at).cast::<u32>();
        let high = (value >> 32) as u32;
        place.add(2).write_volatile(high);
        place.write_volatile(value as u32);
        place.add(1).write_volatile(high);
    }
}

pub fn update_shared(page: *mut u8, ticks: u64) {
    store_time(page, INTERRUPT_TIME, time::uptime() as u64);
    store_time(page, SYSTEM_TIME, time::now() as u64);
    store_time(page, TIME_ZONE, time_zone() as u64);
    // SAFETY: as in `store_time`.
    unsafe {
        let place = page.add(TICK_COUNT);
        place.cast::<u64>().write_volatile(ticks);
        place
            .add(8)
            .cast::<u32>()
            .write_volatile((ticks >> 32) as u32);
    }
}

/// What is taken from the world's time to have that of here. The kernel does not know the time zone,
/// which is in the registry: it counts in the world's.
fn time_zone() -> i64 {
    0
}

pub unsafe extern "win64" fn system_time(target: *mut i64) {
    unsafe { *target = time::now() };
}

pub extern "win64" fn interrupt_time() -> u64 {
    time::uptime() as u64
}

pub unsafe extern "win64" fn interrupt_time_precise(stamp: *mut u64) -> u64 {
    let now = time::uptime() as u64;
    unsafe { *stamp = now };
    now
}

pub unsafe extern "win64" fn performance_counter(frequency: *mut i64) -> i64 {
    if !frequency.is_null() {
        unsafe { *frequency = comun::date::UNITS_PER_SECOND };
    }
    time::uptime()
}

pub extern "win64" fn time_increment() -> u32 {
    UNITS_PER_TICK
}

pub unsafe extern "win64" fn to_local_time(world: *const i64, local: *mut i64) {
    unsafe { *local = *world - time_zone() };
}

pub unsafe extern "win64" fn from_local_time(local: *const i64, world: *mut i64) {
    unsafe { *world = *local + time_zone() };
}

/// `TIME_FIELDS`: year, month, day, hour, minute, second, millisecond and day of the week.
pub unsafe extern "win64" fn time_to_fields(time: *const i64, fields: *mut [i16; 8]) {
    const UNITS_PER_MS: i64 = 10_000;
    unsafe {
        let units = *time;
        let date = Date::from_units(units);
        let milliseconds = units.div_euclid(UNITS_PER_MS).rem_euclid(1000);
        // The first day was a Monday.
        let day = (units.div_euclid(UNITS_PER_DAY) + 1).rem_euclid(7);
        *fields = [
            date.year,
            date.month,
            date.day,
            date.hour,
            date.minute,
            date.second,
            milliseconds,
            day,
        ]
        .map(|number| number as i16);
    }
}

pub unsafe extern "win64" fn fields_to_time(fields: *const [i16; 8], time: *mut i64) -> u8 {
    let [year, month, day, hour, minute, second, milliseconds, _] =
        unsafe { *fields }.map(i64::from);
    let date = Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    };
    let units = date.to_units();
    let is_valid = (1601..=30827).contains(&year)
        && (0..1000).contains(&milliseconds)
        && Date::from_units(units) == date;
    if is_valid {
        unsafe { *time = units + milliseconds * 10_000 };
    }
    is_valid as u8
}

/// It waits doing nothing else. The ticks do not count: the processor that has them may be waiting for
/// a lock of whoever is here, and it gets none until then.
pub extern "win64" fn stall(microseconds: u32) {
    let (start, cycles) = (cpu::timestamp(), apic::cycles(microseconds));
    while cpu::timestamp().saturating_sub(start) < cycles {
        processor::serve();
        core::hint::spin_loop();
    }
}

// Processors and versions.

pub extern "win64" fn processor_number() -> u32 {
    processor::index() as u32
}

pub unsafe extern "win64" fn processor_number_ex(target: *mut [u8; 4]) -> u32 {
    let index = processor::index() as u32;
    if !target.is_null() {
        // The group is the first one, and there are fewer than 64.
        unsafe { *target = [0, 0, index as u8, 0] };
    }
    index
}

pub unsafe extern "win64" fn number_from_index(index: u32, target: *mut [u8; 4]) -> Status {
    if index as usize >= processor::count() {
        return Status::INVALID_PARAMETER;
    }
    unsafe { *target = [0, 0, index as u8, 0] };
    Status::SUCCESS
}

pub unsafe extern "win64" fn index_from_number(number: *const [u8; 4]) -> u32 {
    const NONE: u32 = u32::MAX;
    match unsafe { *number } {
        [0, 0, index, _] if usize::from(index) < processor::count() => index.into(),
        _ => NONE,
    }
}

pub unsafe extern "win64" fn processor_count(affinity: *mut u64) -> u32 {
    if !affinity.is_null() {
        unsafe { *affinity = processor::all() };
    }
    processor::count() as u32
}

pub extern "win64" fn processor_count_ex(_group: u16) -> u32 {
    processor::count() as u32
}

pub extern "win64" fn processors() -> u64 {
    processor::all()
}

/// `RTL_OSVERSIONINFOW` and, if there is room, `RTL_OSVERSIONINFOEXW`.
pub unsafe extern "win64" fn version(target: *mut u32) -> Status {
    const WITH_MORE: u32 = 284;
    const PRODUCT: usize = 282;
    const NT: u32 = 2;
    let [major, minor, build] = WINDOWS_VERSION;
    unsafe {
        let size = *target;
        target
            .add(1)
            .copy_from_nonoverlapping([major, minor, build, NT].as_ptr(), 4);
        *target.add(5).cast::<u16>() = 0;
        if size >= WITH_MORE {
            target.cast::<u8>().add(276).write_bytes(0, 8);
            *target.cast::<u8>().add(PRODUCT) = 1;
        }
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn old_version(
    major: *mut u32,
    minor: *mut u32,
    build: *mut u32,
    pack: *mut UnicodeString,
) -> u8 {
    unsafe {
        let targets = [major, minor, build].into_iter().zip(WINDOWS_VERSION);
        for (target, number) in targets.filter(|(target, _)| !target.is_null()) {
            *target = number;
        }
        if !pack.is_null() {
            (*pack).length = 0;
        }
    }
    1
}

/// Up to that of Windows 10 (`NTDDI_VERSION`).
pub extern "win64" fn is_nt_version(version: u32) -> u8 {
    const OWN: u32 = 0x0A00_0000;
    (version <= OWN | 0xFFFF) as u8
}

pub extern "win64" fn is_wdm_version(major: u8, minor: u8) -> u8 {
    (major < 6 || major == 6 && minor <= 0x30) as u8
}

pub extern "win64" fn system_size() -> u32 {
    const LARGE: u32 = 2;
    LARGE
}

/// The mode of whoever has called the driver.
pub extern "win64" fn previous_mode() -> u8 {
    scheduler::current_thread().is_some() as u8
}

/// `PF_...`: only those that every x64 processor has.
pub extern "win64" fn processor_feature(feature: u32) -> u8 {
    const COMPARE_EXCHANGE: u32 = 2;
    const MMX: u32 = 3;
    const SSE: u32 = 6;
    const TIMESTAMP: u32 = 8;
    const PAE: u32 = 9;
    const SSE2: u32 = 10;
    const NO_EXECUTE: u32 = 12;
    matches!(
        feature,
        COMPARE_EXCHANGE | MMX | SSE | TIMESTAMP | PAE | SSE2 | NO_EXECUTE
    ) as u8
}

// Being told.

struct Told(Vec<u64>);

static SHUTDOWN: Mutex<Told> = Mutex::new(Told(Vec::new()));

pub unsafe extern "win64" fn register_shutdown(device: *mut DeviceObject) -> Status {
    SHUTDOWN.lock().0.push(device as u64);
    Status::SUCCESS
}

pub extern "win64" fn unregister_shutdown(device: *mut DeviceObject) {
    SHUTDOWN.lock().0.retain(|&one| one != device as u64);
}

pub fn shut_down() {
    let devices = core::mem::take(&mut SHUTDOWN.lock().0);
    // The last one to ask is the first one to know.
    for device in devices.into_iter().rev() {
        // SAFETY: those that are deleted should have said so.
        unsafe { io::tell_shutdown(device as *mut DeviceObject) };
    }
}

type Reinitialize = unsafe extern "win64" fn(*mut DriverObject, u64, u32);

struct Again {
    driver: u64,
    routine: Reinitialize,
    context: u64,
}

static AGAIN: Mutex<Vec<Again>> = Mutex::new(Vec::new());

/// `IoRegisterDriverReinitialization`: it is called as soon as the driver has started.
pub extern "win64" fn register_reinitialize(
    driver: *mut DriverObject,
    routine: Reinitialize,
    context: u64,
) {
    AGAIN.lock().push(Again {
        driver: driver as u64,
        routine,
        context,
    });
}

pub fn reinitialize(driver: *mut DriverObject) {
    const MOST: u32 = 100;
    for count in 1..=MOST {
        let next = {
            let mut again = AGAIN.lock();
            let at = again.iter().position(|one| one.driver == driver as u64);
            at.map(|at| again.remove(at))
        };
        let Some(next) = next else { return };
        // SAFETY: it is the function of the driver, which has this form.
        super::enter(|| unsafe { (next.routine)(driver, next.context, count) });
    }
}

/// The blocks that the drivers keep by their driver.
struct Extension {
    driver: u64,
    id: u64,
    block: u64,
}

static EXTENSIONS: SpinLock<Vec<Extension>> = SpinLock::new(Vec::new());

pub unsafe extern "win64" fn allocate_extension(
    driver: u64,
    id: u64,
    size: u32,
    result: *mut u64,
) -> Status {
    if unsafe { extension(driver, id) } != 0 {
        return Status::OBJECT_NAME_COLLISION;
    }
    let block = memory::allocate(size as usize, true) as u64;
    if block == 0 {
        return Status::INSUFFICIENT_RESOURCES;
    }
    EXTENSIONS.lock().push(Extension { driver, id, block });
    unsafe { *result = block };
    Status::SUCCESS
}

pub unsafe extern "win64" fn extension(driver: u64, id: u64) -> u64 {
    let extensions = EXTENSIONS.lock();
    let found = extensions
        .iter()
        .find(|one| one.driver == driver && one.id == id);
    found.map_or(0, |one| one.block)
}

/// Forgets what was kept for a driver that has ended.
pub fn driver_ended(driver: *mut DriverObject) {
    AGAIN.lock().retain(|one| one.driver != driver as u64);
    let own: Vec<u64> = {
        let mut extensions = EXTENSIONS.lock();
        let taken = extensions.extract_if(.., |one| one.driver == driver as u64);
        taken.map(|one| one.block).collect()
    };
    for block in own {
        // SAFETY: it was allocated above, and its driver has ended.
        unsafe { memory::free(block as *mut u8) };
    }
}

// The timer of a device, which goes off every second.

struct DeviceTimer {
    device: u64,
    routine: unsafe extern "win64" fn(*mut DeviceObject, u64),
    context: u64,
    timer: Timer,
    dpc: Dpc,
}

unsafe extern "win64" fn device_timer_due(_dpc: *mut Dpc, context: u64, _: u64, _: u64) {
    // SAFETY: it is stopped, and those that are running are waited for, before it is freed.
    unsafe {
        let own = &*(context as *const DeviceTimer);
        (own.routine)(own.device as *mut DeviceObject, own.context);
    }
}

pub unsafe extern "win64" fn initialize_device_timer(
    device: *mut DeviceObject,
    routine: unsafe extern "win64" fn(*mut DeviceObject, u64),
    context: u64,
) -> Status {
    unsafe {
        if (*device).timer != 0 {
            return Status::SUCCESS;
        }
        let own = memory::allocate(size_of::<DeviceTimer>(), true).cast::<DeviceTimer>();
        if own.is_null() {
            return Status::INSUFFICIENT_RESOURCES;
        }
        (&raw mut (*own).device).write(device as u64);
        (&raw mut (*own).routine).write(routine);
        (&raw mut (*own).context).write(context);
        dispatcher::initialize_timer(&raw mut (*own).timer);
        dispatcher::initialize_dpc(&raw mut (*own).dpc, Some(device_timer_due), own as u64);
        (*device).timer = own as u64;
    }
    Status::SUCCESS
}

pub unsafe extern "win64" fn start_device_timer(device: *mut DeviceObject) {
    const SECOND_MS: i32 = 1000;
    unsafe {
        let own = (*device).timer as *mut DeviceTimer;
        if !own.is_null() {
            let (timer, dpc) = (&raw mut (*own).timer, &raw mut (*own).dpc);
            dispatcher::set_timer_ex(timer, -comun::date::UNITS_PER_SECOND, SECOND_MS, dpc);
        }
    }
}

pub unsafe extern "win64" fn halt_device_timer(device: *mut DeviceObject) {
    unsafe {
        let own = (*device).timer as *mut DeviceTimer;
        if !own.is_null() {
            dispatcher::cancel_timer(&raw mut (*own).timer);
        }
    }
}

/// The device goes away.
pub fn stop_device_timer(device: *mut DeviceObject) {
    unsafe {
        if (*device).timer == 0 {
            return;
        }
        halt_device_timer(device);
        dispatcher::remove_dpc(&raw mut (*((*device).timer as *mut DeviceTimer)).dpc);
        dispatcher::flush_dpcs();
        memory::free((*device).timer as *mut u8);
        (*device).timer = 0;
    }
}

// Stopping the system.

pub extern "win64" fn bug_check(code: u32) {
    bug_check_ex(code, 0, 0, 0, 0);
}

pub extern "win64" fn bug_check_ex(code: u32, one: u64, two: u64, three: u64, four: u64) {
    panic!("un controlador para el sistema: {code:#x} ({one:#x}, {two:#x}, {three:#x}, {four:#x})");
}

/// Someone has called a virtual function that nobody has written.
pub extern "win64" fn pure_call() {
    panic!("un controlador ha llamado a una función virtual pura");
}

pub extern "win64" fn assertion_failed(_what: *const u8, _file: *const u8, line: u32, _m: u64) {
    println!("Controlador: no se cumple lo que espera en su línea {line}.");
}

pub extern "win64" fn nothing() {}

/// What a driver writes for whoever traces it, which is nobody. They call it without looking at whether
/// it is there.
pub extern "win64" fn trace() -> Status {
    Status::INVALID_HANDLE
}

/// What answers "no" or "none".
pub extern "win64" fn zero() -> u64 {
    0
}

/// Those that note down that they will tell what happens to whoever listens: nobody does.
pub unsafe extern "win64" fn register_events(
    _provider: u64,
    _callback: u64,
    _context: u64,
    handle: *mut u64,
) -> Status {
    unsafe { *handle = 1 };
    Status::SUCCESS
}

// The stack.

pub unsafe extern "win64" fn stack_limits(low: *mut u64, high: *mut u64) {
    let (bottom, top) = scheduler::current_stack().unwrap_or((0, u64::MAX));
    unsafe { (*low, *high) = (bottom, top) };
}

pub extern "win64" fn remaining_stack() -> u64 {
    let here = 0u8;
    let (bottom, _) = scheduler::current_stack().unwrap_or((0, 0));
    (&raw const here as u64).saturating_sub(bottom)
}

// Random numbers.

pub unsafe extern "win64" fn random(seed: *mut u32) -> u32 {
    // Those of Lehmer, as documented for `RtlRandomEx`: below 2^31 - 1.
    const LARGEST: u64 = 0x7FFF_FFFF;
    unsafe {
        let next = (*seed as u64 * 0x7FFF_FFED + 0x7FFF_FFC3) % LARGEST;
        *seed = next as u32;
        next as u32
    }
}

// Maps of bits (`RTL_BITMAP`).

#[repr(C)]
pub struct Bitmap {
    size: u32,
    words: *mut u32,
}

impl Bitmap {
    fn get(&self, index: u32) -> bool {
        // SAFETY: whoever calls stays within its size.
        unsafe { *self.words.add(index as usize / 32) & 1 << (index % 32) != 0 }
    }

    fn put(&self, start: u32, count: u32, set: bool) {
        for index in start..start.saturating_add(count).min(self.size) {
            // SAFETY: as above.
            let word = unsafe { &mut *self.words.add(index as usize / 32) };
            match set {
                true => *word |= 1 << (index % 32),
                false => *word &= !(1 << (index % 32)),
            }
        }
    }

    fn are(&self, start: u32, count: u32, set: bool) -> bool {
        let end = start.checked_add(count).filter(|&end| end <= self.size);
        end.is_some_and(|end| (start..end).all(|index| self.get(index) == set))
    }

    /// The first run of that many, from the hint on and then from the start.
    fn find(&self, count: u32, hint: u32, set: bool) -> u32 {
        const NONE: u32 = u32::MAX;
        let hint = if hint < self.size { hint } else { 0 };
        let mut run = 0;
        for index in (hint..self.size).chain([NONE]).chain(0..self.size) {
            if index == NONE {
                run = 0;
                continue;
            }
            if count == 0 {
                return index;
            }
            run = if self.get(index) == set { run + 1 } else { 0 };
            if run == count {
                return index + 1 - count;
            }
        }
        NONE
    }

    fn count(&self, set: bool) -> u32 {
        (0..self.size)
            .filter(|&index| self.get(index) == set)
            .count() as u32
    }
}

pub unsafe extern "win64" fn bitmap_init(map: *mut Bitmap, words: *mut u32, size: u32) {
    unsafe { map.write(Bitmap { size, words }) };
}

pub unsafe extern "win64" fn bitmap_clear_all(map: *mut Bitmap) {
    unsafe {
        (*map)
            .words
            .write_bytes(0, (*map).size.div_ceil(32) as usize)
    };
}

pub unsafe extern "win64" fn bitmap_set_all(map: *mut Bitmap) {
    unsafe {
        (*map)
            .words
            .write_bytes(0xFF, (*map).size.div_ceil(32) as usize)
    };
}

pub unsafe extern "win64" fn bitmap_set(map: *mut Bitmap, start: u32, count: u32) {
    unsafe { (*map).put(start, count, true) };
}

pub unsafe extern "win64" fn bitmap_clear(map: *mut Bitmap, start: u32, count: u32) {
    unsafe { (*map).put(start, count, false) };
}

pub unsafe extern "win64" fn bitmap_set_one(map: *mut Bitmap, index: u32) {
    unsafe { (*map).put(index, 1, true) };
}

pub unsafe extern "win64" fn bitmap_clear_one(map: *mut Bitmap, index: u32) {
    unsafe { (*map).put(index, 1, false) };
}

pub unsafe extern "win64" fn bitmap_test(map: *const Bitmap, index: u32) -> u8 {
    unsafe { (*map).get(index) as u8 }
}

pub unsafe extern "win64" fn bitmap_are_set(map: *const Bitmap, start: u32, count: u32) -> u8 {
    unsafe { (*map).are(start, count, true) as u8 }
}

pub unsafe extern "win64" fn bitmap_are_clear(map: *const Bitmap, start: u32, count: u32) -> u8 {
    unsafe { (*map).are(start, count, false) as u8 }
}

pub unsafe extern "win64" fn bitmap_find_clear(map: *const Bitmap, count: u32, hint: u32) -> u32 {
    unsafe { (*map).find(count, hint, false) }
}

pub unsafe extern "win64" fn bitmap_find_set(map: *const Bitmap, count: u32, hint: u32) -> u32 {
    unsafe { (*map).find(count, hint, true) }
}

pub unsafe extern "win64" fn bitmap_find_clear_and_set(
    map: *const Bitmap,
    count: u32,
    hint: u32,
) -> u32 {
    unsafe {
        let found = (*map).find(count, hint, false);
        if found != u32::MAX {
            (*map).put(found, count, true);
        }
        found
    }
}

pub unsafe extern "win64" fn bitmap_count_set(map: *const Bitmap) -> u32 {
    unsafe { (*map).count(true) }
}

pub unsafe extern "win64" fn bitmap_count_clear(map: *const Bitmap) -> u32 {
    unsafe { (*map).count(false) }
}

/// `NtBuildNumber`, with the mark of the finished versions.
pub static BUILD: AtomicU32 = AtomicU32::new(WINDOWS_VERSION[2] | 0xF000_0000);
/// `KeNumberProcessors`.
pub static PROCESSORS: AtomicU32 = AtomicU32::new(1);

pub fn note_processors() {
    PROCESSORS.store(processor::count() as u32, SeqCst);
}

// What the drivers want to do when the system breaks.

/// `KBUGCHECK_CALLBACK_RECORD`, and the one that has a reason, which starts the same.
#[repr(C)]
pub struct Record {
    link: [u64; 2],
    routine: u64,
    rest: [u64; 4],
    state: u8,
}

const REGISTERED: u8 = 1;
static WHEN_BROKEN: SpinLock<Vec<u64>> = SpinLock::new(Vec::new());

/// `KeRegisterBugCheckCallback`.
pub unsafe extern "win64" fn register_broken(
    record: *mut Record,
    routine: u64,
    buffer: u64,
    length: u32,
    component: u64,
) -> u8 {
    let mut all = WHEN_BROKEN.lock();
    if all.contains(&(record as u64)) {
        return 0;
    }
    unsafe {
        (*record).routine = routine;
        (*record).rest = [buffer, length.into(), component, 0];
        (*record).state = REGISTERED;
    }
    all.push(record as u64);
    1
}

/// `KeDeregisterBugCheckCallback`.
pub unsafe extern "win64" fn unregister_broken(record: *mut Record) -> u8 {
    let mut all = WHEN_BROKEN.lock();
    let Some(at) = all.iter().position(|&one| one == record as u64) else {
        return 0;
    };
    all.swap_remove(at);
    unsafe { (*record).state = 0 };
    1
}

/// `KeRegisterBugCheckReasonCallback`. They are for what is saved in the memory dump, and here none is
/// made: they are never called.
pub unsafe extern "win64" fn register_reason(
    record: *mut Record,
    routine: u64,
    reason: u32,
    component: u64,
) -> u8 {
    unsafe {
        // `Component`, a checksum, and the reason with its state.
        (*record).routine = routine;
        (*record).rest = [component, 0, u64::from(reason) | 1 << 32, 0];
    }
    1
}

pub unsafe extern "win64" fn unregister_reason(record: *mut Record) -> u8 {
    unsafe {
        let was_registered = (*record).rest[2] >> 32 != 0;
        (*record).rest[2] &= 0xFFFF_FFFF;
        was_registered.into()
    }
}

/// The system has broken. Each one is called once, even if it is what breaks.
///
/// # Safety
/// Nothing else can be running.
pub unsafe fn tell_broken() {
    loop {
        // Whoever has broken may have it, but by now it is no longer waited for.
        let next = WHEN_BROKEN.lock().pop();
        let Some(record) = next else { return };
        unsafe {
            let record = record as *const Record;
            let routine: unsafe extern "win64" fn(u64, u32) =
                core::mem::transmute((*record).routine);
            let [buffer, length, ..] = (*record).rest;
            routine(buffer, length as u32);
        }
    }
}
