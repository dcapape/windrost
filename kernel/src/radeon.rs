//! The graphics driver of the Radeon. It is that of Linux, with the layer in `amdgpu/`, and it comes in a
//! file of its own: without it, everything else works the same.
//!
//! Here it is loaded, and it is given what it asks of the kernel. The table is that of
//! `amdgpu/host.h`: both change together, and the version with them.

use crate::arch::cpu::FpuState;
use crate::arch::pci::{self, Device};
use crate::arch::{apic, cpu, messages, processor};
use crate::display::{self, Lines};
use crate::memory::paging::{self, NO_CACHE, NO_EXECUTE, WRITE, WRITE_COMBINING};
use crate::memory::{OutOfMemory, PAGE_SIZE, RADEON_BASE, STACKS_BASE, frames, phys_to_virt};
use crate::scheduler::{self, NORMAL, WaitFor};
use crate::sync::SpinLock;
use crate::{drm, firmware, limine, power, println, report, time};
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::vec::Vec;
use comun::random;
use core::alloc::Layout;
use core::ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void};
use core::slice;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

const VERSION: u64 = 6;
/// How the folder of its files is called, which is that of Linux.
const MAKER: &str = "amdgpu";
const FILE: &str = "amdgpu.elf";
/// Without this option at boot, the card is not touched.
pub const ALLOWED: &str = "radeon";
/// The driver with a card made only of memory, for the checks.
pub const PRETEND: &str = "radeon=pretend";
/// With either of them, the screen is also of the driver. Otherwise it stays as the bootloader leaves it.
pub const SCREEN: &str = "radeon-screen";
pub const TEST: &str = "prueba=radeon";

const NOTHING: u64 = u64::MAX;
const FOREVER: u64 = u64::MAX;

#[repr(C)]
struct Host {
    version: u64,
    direct: u64,
    memory_end: u64,
    vfct: *const u8,
    screen: u64,
    screen_size: u64,
    screen_pitch: u64,
    print: extern "C" fn(*const u8, c_ulong),
    panic: extern "C" fn(*const u8, c_ulong) -> !,
    allocate: extern "C" fn(c_ulong) -> *mut u8,
    free: extern "C" fn(*mut u8, c_ulong),
    frames: extern "C" fn(c_ulong, u64) -> u64,
    free_frames: extern "C" fn(u64, c_ulong),
    reserve: extern "C" fn(c_ulong) -> u64,
    release: extern "C" fn(u64, c_ulong),
    map: extern "C" fn(u64, u64, c_uint) -> c_int,
    unmap: extern "C" fn(u64, c_ulong),
    translate: extern "C" fn(u64) -> u64,
    uptime: extern "C" fn() -> u64,
    date: extern "C" fn() -> u64,
    thread: extern "C" fn() -> u64,
    processor: extern "C" fn() -> c_uint,
    serve: extern "C" fn(),
    sleep: extern "C" fn(*const c_int, u64),
    wake: extern "C" fn(*const c_int),
    spawn: extern "C" fn(extern "C" fn(*mut c_void), *mut c_void) -> c_int,
    exit: extern "C" fn() -> !,
    give_way: extern "C" fn(),
    start_float: extern "C" fn() -> *mut FpuState,
    end_float: extern "C" fn(*mut FpuState),
    pci_read: extern "C" fn(c_uint, c_uint) -> c_uint,
    pci_write: extern "C" fn(c_uint, c_uint, c_uint),
    listen: extern "C" fn(c_uint, extern "C" fn(*mut c_void), *mut c_void) -> c_int,
    copy_in: extern "C" fn(*mut u8, *const u8, c_ulong) -> c_int,
    copy_out: extern "C" fn(*mut u8, *const u8, c_ulong) -> c_int,
    random: extern "C" fn(*mut u8, c_ulong),
    firmware: extern "C" fn(*const c_char, *mut u8, c_ulong) -> c_ulong,
    show: extern "C" fn(u64, u64, u64, c_uint) -> c_int,
    hide: extern "C" fn(u64),
}

// SAFETY: it only has functions and the address of a table that does not change.
unsafe impl Send for Host {}
// SAFETY: as above.
unsafe impl Sync for Host {}

#[repr(C)]
pub struct Driver {
    version: u64,
    start: extern "C" fn(*const Host) -> c_int,
    tick: extern "C" fn(),
    test: extern "C" fn() -> c_int,
    knows: extern "C" fn(c_uint) -> c_int,
    attach: extern "C" fn(c_uint, c_int) -> c_int,
    pretend: extern "C" fn(c_int) -> c_int,
    sizes: extern "C" fn(*mut [c_uint; 2], c_uint) -> c_uint,
    resize: extern "C" fn(c_uint, c_uint, *mut u64, *mut c_uint) -> c_int,
    picture: extern "C" fn(*mut c_void, u64, c_uint, c_uint, c_uint) -> c_int,
    stop: extern "C" fn(),
    pub open: extern "C" fn(c_uint) -> c_uint,
    pub close: extern "C" fn(c_uint),
    pub control: extern "C" fn(c_uint, c_uint, *mut u8, c_ulong) -> c_int,
    pub look: extern "C" fn(c_uint, u64, c_ulong) -> *mut c_void,
    pub forget: extern "C" fn(*mut c_void),
    pub fault: extern "C" fn(*mut c_void, u64, u64, c_ulong, u64, u64, c_int) -> c_int,
}

/// Set once it has started.
static DRIVER: AtomicPtr<Driver> = AtomicPtr::new(core::ptr::null_mut());

fn driver() -> Option<&'static Driver> {
    // SAFETY: `load` sets it once, and it is never unloaded.
    unsafe { DRIVER.load(Ordering::Acquire).as_ref() }
}

/// Whether the card has started, and programs can use it.
static READY: AtomicBool = AtomicBool::new(false);

/// The driver, if programs can draw with it.
pub fn ready() -> Option<&'static Driver> {
    READY.load(Ordering::Acquire).then(driver)?
}

/// Loads the driver if there is a card for it and it has been asked for, and starts the card. If what is
/// found is being recorded, only once it is, and without anybody waiting: should it hang the computer,
/// the record says where.
pub fn init() {
    if limine::has(PRETEND) {
        let failed = load().map(|driver| (driver.pretend)(with_screen()));
        show_text();
        assert_eq!(failed, Ok(0), "la tarjeta fingida no arranca");
        start_programs();
        return;
    }
    if !limine::has(ALLOWED) {
        return;
    }
    const AMD: u16 = 0x1002;
    const DISPLAY: u16 = 0x03;
    let card =
        pci::devices().find(|device| device.id().0 == AMD && device.class().0 >> 8 == DISPLAY);
    let Some(card) = card else {
        println!("Radeon: no hay");
        return;
    };
    let later = move || {
        report::wait_until_saved();
        report::step("Radeon");
        start(card);
    };
    if !report::is_on() {
        start(card);
    } else if scheduler::spawn("Radeon", NORMAL, later).is_err() {
        println!("Radeon: no hay memoria");
    }
}

fn start(card: Device) {
    match load() {
        Ok(driver) if (driver.knows)(card.read(0)) == 0 => {
            println!("Radeon: el controlador no conoce esta tarjeta");
        }
        Ok(driver) => match (driver.attach)(card.number(), with_screen()) {
            0 => {
                println!("Radeon: en marcha");
                start_programs();
            }
            error => println!("Radeon: no arranca (error {error})"),
        },
        Err(error) => println!("Radeon: {error}"),
    }
    show_text();
}

fn with_screen() -> c_int {
    limine::has(SCREEN) as c_int
}

/// The sizes that the screen can have, with the one it prefers first. None if it is not of the driver.
pub fn screen_sizes() -> Vec<(u32, u32)> {
    let mut sizes = [[0; 2]; 64];
    let count = driver().map_or(0, |driver| {
        (driver.sizes)(sizes.as_mut_ptr(), sizes.len() as c_uint)
    });
    let found = sizes[..count as usize].iter();
    found.map(|&[width, height]| (width, height)).collect()
}

/// Changes the size of the screen. What there was before is no longer there, unless it fails.
pub fn resize_screen(width: u32, height: u32) -> Option<Lines> {
    let (mut address, mut pitch) = (0, 0);
    let error = (driver()?.resize)(width, height, &mut address, &mut pitch);
    (error == 0).then_some(Lines {
        address: address as *mut u8,
        width,
        height,
        pitch: pitch as usize,
    })
}

/// Whether the screen is of the driver.
pub fn has_screen() -> bool {
    with_screen() != 0 && ready().is_some()
}

/// The screen shows what there is in one of the objects of the driver, from that place on, until it is told
/// something else. The object may be forgotten meanwhile. The error is one of Unix, or zero.
pub fn show_picture(object: usize, from: u64, (width, height): (u32, u32), pitch: u32) -> c_int {
    const ENXIO: c_int = 6;
    ready().map_or(ENXIO, |driver| {
        (driver.picture)(object as *mut c_void, from, width, height, pitch)
    })
}

/// The screen shows again what the kernel draws.
pub fn show_windows() -> c_int {
    ready().map_or(0, |driver| {
        (driver.picture)(core::ptr::null_mut(), 0, 0, 0, 0)
    })
}

fn start_programs() {
    if with_screen() != 0 {
        display::take_over();
    }
    match drm::init() {
        Ok(()) => READY.store(true, Ordering::Release),
        Err(OutOfMemory) => println!("Radeon: no hay memoria para los programas"),
    }
}

/// Leaves the card at rest, so that the next system finds it so. Whatever happens to it, the computer
/// has to turn off: it is not waited for longer than that.
pub fn stop() {
    const PATIENCE_MS: u64 = 5000;
    static STOPPED: AtomicBool = AtomicBool::new(false);
    if !READY.swap(false, Ordering::AcqRel) {
        return;
    }
    let Some(driver) = driver() else { return };
    let work = || {
        (driver.stop)();
        STOPPED.store(true, Ordering::Release);
    };
    if scheduler::spawn("Radeon", NORMAL, work).is_err() {
        return;
    }
    let limit = scheduler::deadline(PATIENCE_MS);
    while !STOPPED.load(Ordering::Acquire) && scheduler::ticks() < limit {
        scheduler::sleep_ms(10);
    }
    show_text();
    match STOPPED.load(Ordering::Acquire) {
        true => println!("Radeon: parada"),
        false => println!("Radeon: no se para"),
    }
}

/// Checks the layer, without any card.
pub fn test() {
    if firmware::read(MAKER, FILE).is_none() {
        println!("Radeon: esta imagen no lleva el controlador");
        return;
    }
    let driver = load().unwrap_or_else(|error| panic!("{error}"));
    let failed = (driver.test)();
    show_text();
    assert_eq!(failed, 0, "la capa del controlador falla");
}

/// In the interrupt of the clock.
pub fn tick() {
    if let Some(driver) = driver() {
        (driver.tick)();
    }
}

type Result<T> = core::result::Result<T, &'static str>;

impl From<OutOfMemory> for &'static str {
    fn from(_: OutOfMemory) -> Self {
        "no hay memoria"
    }
}

fn load() -> Result<&'static Driver> {
    if let Some(driver) = driver() {
        return Ok(driver);
    }
    let file = firmware::read(MAKER, FILE).ok_or("no está el controlador")?;
    let place = map_image(&file)? as *mut Driver;
    // SAFETY: the entry of the file is this structure (see `amdgpu/build.py`).
    let driver = unsafe { &*place };
    if driver.version != VERSION {
        return Err("el controlador es de otra versión");
    }
    START_TIME.store(time::uptime() as u64 * 100, Ordering::Relaxed);
    START_COUNTER.store(cpu::timestamp(), Ordering::Relaxed);
    if (driver.start)(Box::leak(Box::new(host()))) == 0 {
        return Err("el controlador no arranca");
    }
    DRIVER.store(place, Ordering::Release);
    Ok(driver)
}

/// Puts each part of the file at its address, and returns that of its entry.
fn map_image(file: &[u8]) -> Result<u64> {
    const BROKEN: &str = "el archivo del controlador está dañado";
    const START: u64 = 0xFFFF_FFFF_A000_0000;
    const END: u64 = 0xFFFF_FFFF_C000_0000;
    let number = |at: usize, size: usize| -> Result<u64> {
        let bytes = file.get(at..at + size).ok_or(BROKEN)?;
        let number = |sum, &byte| sum << 8 | byte as u64;
        Ok(bytes.iter().rev().fold(0, number))
    };
    if file.get(..6) != Some(b"\x7FELF\x02\x01") {
        return Err(BROKEN);
    }
    let (entry, table) = (number(24, 8)?, number(32, 8)? as usize);
    let count = number(56, 2)? as usize;
    for header in (0..count).map(|index| table + index * 56) {
        const LOAD: u64 = 1;
        if number(header, 4)? != LOAD {
            continue;
        }
        let flags = number(header + 4, 4)?;
        let (offset, start) = (number(header + 8, 8)? as usize, number(header + 16, 8)?);
        let (length, size) = (number(header + 32, 8)? as usize, number(header + 40, 8)?);
        let data = file.get(offset..offset + length).ok_or(BROKEN)?;
        let fits = start >= START && size <= END - START && start + size <= END;
        if !fits || !start.is_multiple_of(PAGE_SIZE) || (length as u64) > size {
            return Err(BROKEN);
        }
        let mut access = 0;
        if flags & 1 == 0 {
            access |= NO_EXECUTE;
        }
        if flags & 2 != 0 {
            access |= WRITE;
        }
        for at in (0..size).step_by(PAGE_SIZE as usize) {
            let frame = frames::allocate()?;
            let from = (at as usize).min(length);
            let piece = &data[from..(from + PAGE_SIZE as usize).min(length)];
            // SAFETY: the frame is new, and a piece is never longer.
            unsafe {
                phys_to_virt::<u8>(frame).copy_from_nonoverlapping(piece.as_ptr(), piece.len());
            }
            paging::map(paging::current_root(), start + at, frame, access)?;
        }
    }
    Ok(entry)
}

fn host() -> Host {
    /// Ordinary memory, and that of the bootloader, which is also mapped.
    const OF_COMPUTER: [u64; 4] = [0, 5, 6, 7];
    let ends = limine::memory_map()
        .filter(|region| OF_COMPUTER.contains(&region.kind))
        .map(|region| region.base + region.length);
    let direct = phys_to_virt::<u8>(0) as u64;
    let screen = limine::framebuffer().map(|screen| {
        let start = paging::translate(paging::current_root(), screen.address as u64);
        (
            start.unwrap_or(0),
            screen.pitch * screen.height,
            screen.pitch,
        )
    });
    let (screen, screen_size, screen_pitch) = screen.unwrap_or((0, 0, 0));
    Host {
        version: VERSION,
        direct,
        memory_end: ends.max().unwrap_or(0).next_multiple_of(PAGE_SIZE),
        vfct: power::table(b"VFCT").map_or(core::ptr::null(), <[u8]>::as_ptr),
        screen,
        screen_size,
        screen_pitch,
        print,
        panic: fail,
        allocate,
        free,
        frames: allocate_frames,
        free_frames,
        reserve,
        release,
        map,
        unmap,
        translate,
        uptime,
        date,
        thread,
        processor,
        serve,
        sleep,
        wake,
        spawn,
        exit,
        give_way,
        start_float,
        end_float,
        pci_read,
        pci_write,
        listen,
        copy_in,
        copy_out,
        random: fill,
        firmware: read_firmware,
        show: drm::show,
        hide: drm::hide,
    }
}

/// What the driver has said and is not on the screen yet: it may say it with interrupts disabled, and
/// the console waits.
static TEXT: SpinLock<String> = SpinLock::new(String::new());

/// It is also called before saying why everything stops.
pub fn show_text() {
    let text = core::mem::take(&mut *TEXT.lock());
    for line in text.lines() {
        println!("{line}");
    }
}

extern "C" fn print(text: *const u8, size: c_ulong) {
    /// If nobody shows it, the rest is lost.
    const MOST: usize = 64 << 10;
    // SAFETY: the driver gives a valid text.
    let bytes = unsafe { slice::from_raw_parts(text, size as usize) };
    let ends = {
        let mut text = TEXT.lock();
        if text.len() < MOST {
            // The levels of the messages of Linux.
            let shown = bytes
                .iter()
                .filter(|&&b| b == b'\n' || !b.is_ascii_control());
            text.extend(shown.map(|&byte| byte as char));
        }
        text.ends_with('\n')
    };
    if ends && cpu::interrupts_enabled() {
        show_text();
    }
}

extern "C" fn fail(text: *const u8, size: c_ulong) -> ! {
    // SAFETY: as in `print`.
    let bytes = unsafe { slice::from_raw_parts(text, size as usize) };
    let before = core::mem::take(&mut *TEXT.lock());
    panic!("controlador: {before}{}", String::from_utf8_lossy(bytes));
}

fn layout(size: c_ulong) -> Layout {
    Layout::from_size_align(size as usize, 16).expect("un tamaño normal")
}

extern "C" fn allocate(size: c_ulong) -> *mut u8 {
    // SAFETY: the driver never asks for zero bytes: it adds a header.
    unsafe { alloc::alloc::alloc_zeroed(layout(size)) }
}

extern "C" fn free(piece: *mut u8, size: c_ulong) {
    // SAFETY: it comes from `allocate`, with the same size.
    unsafe { alloc::alloc::dealloc(piece, layout(size)) };
}

extern "C" fn allocate_frames(count: c_ulong, limit: u64) -> u64 {
    let size = count * PAGE_SIZE;
    let Ok(start) = frames::allocate_together(count as usize) else {
        return NOTHING;
    };
    // The lowest free ones are given first: if these are not good, there are none.
    if start.saturating_add(size) > limit {
        free_frames(start, count);
        return NOTHING;
    }
    start
}

extern "C" fn free_frames(start: u64, count: c_ulong) {
    // SAFETY: the driver gives back what it no longer uses.
    unsafe { frames::free_together(start, count as usize) };
}

/// How much there is to give out, from `RADEON_BASE` on.
const REGION: u64 = 1 << 39;

/// The addresses that are not given out: where each piece starts, and its pages.
static HOLES: SpinLock<BTreeMap<u64, u64>> = SpinLock::new(BTreeMap::new());

extern "C" fn reserve(pages: c_ulong) -> u64 {
    let mut holes = HOLES.lock();
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Ordering::Relaxed) {
        holes.insert(RADEON_BASE, REGION / PAGE_SIZE);
    }
    // One more, which stays empty: whoever goes too far does not touch the next one.
    let wanted = pages + 1;
    let found = holes.iter().find(|&(_, &size)| size >= wanted);
    let Some((&start, &size)) = found else {
        return 0;
    };
    holes.remove(&start);
    if size > wanted {
        holes.insert(start + wanted * PAGE_SIZE, size - wanted);
    }
    start
}

extern "C" fn release(start: u64, pages: c_ulong) {
    let (mut start, mut size) = (start, pages + 1);
    let mut holes = HOLES.lock();
    if let Some(next) = holes.remove(&(start + size * PAGE_SIZE)) {
        size += next;
    }
    if let Some((&before, &length)) = holes.range(..start).next_back()
        && before + length * PAGE_SIZE == start
    {
        (start, size) = (before, length + size);
    }
    holes.insert(start, size);
}

extern "C" fn map(place: u64, frame: u64, kind: c_uint) -> c_int {
    let mut flags = NO_EXECUTE;
    if kind & 1 != 0 {
        flags |= WRITE;
    }
    if kind & 2 != 0 {
        flags |= NO_CACHE;
    } else if kind & 4 != 0 {
        flags |= WRITE_COMBINING;
    }
    paging::map(paging::current_root(), place, frame, flags).is_ok() as c_int
}

extern "C" fn unmap(place: u64, pages: c_ulong) {
    let end = place + pages * PAGE_SIZE;
    assert!(
        place >= RADEON_BASE && end <= RADEON_BASE + REGION,
        "el controlador quita direcciones que no son suyas: {place:#x}"
    );
    // SAFETY: the driver no longer uses those addresses.
    unsafe { paging::unmap_all(paging::current_root(), place..end) };
}

extern "C" fn translate(place: u64) -> u64 {
    paging::translate(paging::current_root(), place).unwrap_or(NOTHING)
}

/// The time of the kernel needs the ticks, which the first processor counts in an interrupt. The driver
/// waits with interrupts disabled, and there that time would stop, and the wait would never end: this one
/// only needs the counter of the processor.
extern "C" fn uptime() -> u64 {
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let passed = cpu::timestamp().saturating_sub(START_COUNTER.load(Ordering::Relaxed));
    let passed = passed as u128 * 1_000_000_000 / apic::timestamps_per_second() as u128;
    let now = START_TIME.load(Ordering::Relaxed) + passed as u64;
    // The counters of two processors might not be entirely in step.
    now.max(LATEST.fetch_max(now, Ordering::Relaxed))
}

/// When the driver was loaded, in nanoseconds, and what the counter read.
static START_TIME: AtomicU64 = AtomicU64::new(0);
static START_COUNTER: AtomicU64 = AtomicU64::new(0);

extern "C" fn date() -> u64 {
    /// From 1601 to 1970, in the units of the kernel.
    const TO_UNIX: i64 = 116_444_736_000_000_000;
    (time::now() - TO_UNIX).max(0) as u64 * 100
}

/// Each thread has its own stack: which one it is needs no locks, not even in an interrupt.
extern "C" fn thread() -> u64 {
    let here = 0_u8;
    let address = (&raw const here) as u64;
    match address.checked_sub(STACKS_BASE) {
        Some(offset) if offset < 1 << 39 => offset / crate::stack::STRIDE,
        // That of the boot, which is one.
        _ => 1 << 40,
    }
}

extern "C" fn processor() -> c_uint {
    processor::index() as c_uint
}

extern "C" fn serve() {
    processor::serve();
}

extern "C" fn sleep(asleep: *const c_int, until: u64) {
    // SAFETY: the driver keeps it while someone waits.
    let is_asleep = || unsafe { asleep.read_volatile() } != 0;
    while is_asleep() {
        let deadline = match until {
            FOREVER => None,
            until => match until.saturating_sub(uptime() / 1_000_000) {
                0 => return,
                left => Some(scheduler::deadline(left)),
            },
        };
        scheduler::block(WaitFor::Key(asleep as usize), deadline, is_asleep);
    }
}

extern "C" fn wake(asleep: *const c_int) {
    scheduler::wake(asleep as usize);
}

extern "C" fn spawn(function: extern "C" fn(*mut c_void), argument: *mut c_void) -> c_int {
    let argument = argument as usize;
    let entry = move || function(argument as *mut c_void);
    scheduler::spawn("controlador", NORMAL, entry).is_ok() as c_int
}

extern "C" fn exit() -> ! {
    scheduler::exit()
}

extern "C" fn give_way() {
    scheduler::yield_now();
}

extern "C" fn start_float() -> *mut FpuState {
    scheduler::start_float().map_or(core::ptr::null_mut(), Box::into_raw)
}

extern "C" fn end_float(before: *mut FpuState) {
    // SAFETY: it is what `start_float` has given, and it is only given back once.
    scheduler::end_float((!before.is_null()).then(|| unsafe { Box::from_raw(before) }));
}

extern "C" fn pci_read(place: c_uint, register: c_uint) -> c_uint {
    match u8::try_from(register) {
        Ok(register) => Device::from_number(place).read(register),
        // The long part of the configuration is not reached: as if it had nothing.
        Err(_) => 0,
    }
}

extern "C" fn pci_write(place: c_uint, register: c_uint, value: c_uint) {
    if let Ok(register) = u8::try_from(register) {
        Device::from_number(place).write(register, value);
    }
}

extern "C" fn listen(
    place: c_uint,
    function: extern "C" fn(*mut c_void),
    argument: *mut c_void,
) -> c_int {
    let device = Device::from_number(place);
    device.enable();
    let argument = argument as usize;
    let attend = move || function(argument as *mut c_void);
    matches!(messages::listen(device, Box::new(attend)), Ok(Some(_))) as c_int
}

extern "C" fn copy_in(target: *mut u8, source: *const u8, size: c_ulong) -> c_int {
    let Some(thread) = scheduler::current_thread() else {
        return 0;
    };
    // SAFETY: the target is of the driver, with that size.
    let target = unsafe { slice::from_raw_parts_mut(target, size as usize) };
    let memory = thread.process.space.lock();
    memory.read(source as u64, target).is_ok() as c_int
}

extern "C" fn copy_out(target: *mut u8, source: *const u8, size: c_ulong) -> c_int {
    let Some(thread) = scheduler::current_thread() else {
        return 0;
    };
    // SAFETY: the source is of the driver, with that size.
    let source = unsafe { slice::from_raw_parts(source, size as usize) };
    let memory = thread.process.space.lock();
    memory.write(target as u64, source).is_ok() as c_int
}

extern "C" fn fill(buffer: *mut u8, size: c_ulong) {
    // SAFETY: the driver gives a buffer of that size.
    random::fill(unsafe { slice::from_raw_parts_mut(buffer, size as usize) });
}

/// The last ones, because each one is asked for twice: for its size and for its content.
static FILES: SpinLock<VecDeque<(String, Vec<u8>)>> = SpinLock::new(VecDeque::new());

extern "C" fn read_firmware(name: *const c_char, buffer: *mut u8, size: c_ulong) -> c_ulong {
    // SAFETY: the driver gives a string.
    let Ok(name) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return 0;
    };
    let kept = {
        let mut files = FILES.lock();
        let index = files.iter().position(|(kept, _)| kept == name);
        index.and_then(|index| files.remove(index))
    };
    let short = name.strip_prefix("amdgpu/").unwrap_or(name);
    let data = match kept {
        Some((_, data)) => data,
        None => match firmware::read(MAKER, short) {
            Some(data) => data,
            None => {
                println!("Radeon: falta el firmware {short}, o está dañado");
                return 0;
            }
        },
    };
    let length = data.len() as c_ulong;
    if !buffer.is_null() && length <= size {
        // SAFETY: it fits, and the buffer is of the driver.
        unsafe { buffer.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    } else {
        FILES.lock().push_back((name.into(), data));
    }
    length
}
