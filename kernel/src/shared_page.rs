//! The page that Windows shows to all programs at the same address, `KUSER_SHARED_DATA`: the time,
//! the version and a few facts of the machine, without calling the kernel. Programs made with Go
//! read the time only from there. Its layout is documented in `ntddk.h`.
//!
//! What windrost does not know is left at zero: the time zone, which is in the registry, which
//! instructions the processor has (`IsProcessorFeaturePresent` does say it), and the shortcut for
//! `QueryPerformanceCounter`, which Windows also leaves turned off on some machines.

use crate::arch::processor;
use crate::memory::user::AddressSpace;
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler::{self, TICKS_PER_SECOND};
use crate::section::Section;
use crate::sync::Mutex;
use crate::time;
use alloc::sync::Arc;
use comun::nt::{Status, WINDOWS_VERSION, memory};
use core::arch::asm;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

pub const ADDRESS: u64 = 0x7FFE_0000;

// Where each thing is.
const TICK_MULTIPLIER: usize = 0x004;
const INTERRUPT_TIME: usize = 0x008;
const SYSTEM_TIME: usize = 0x014;
const IMAGE_NUMBERS: [usize; 2] = [0x02C, 0x02E];
const SYSTEM_ROOT: usize = 0x030;
const BUILD_NUMBER: usize = 0x260;
const PRODUCT_TYPE: usize = 0x264;
const PRODUCT_TYPE_IS_VALID: usize = 0x268;
const ARCHITECTURE: usize = 0x26A;
const MAJOR_VERSION: usize = 0x26C;
const MINOR_VERSION: usize = 0x270;
const PHYSICAL_PAGES: usize = 0x2E8;
const TICK_COUNT: usize = 0x320;
/// A number that nobody can guess, with which programs hide the addresses that they share.
const COOKIE: usize = 0x330;
const PROCESSORS: usize = 0x3C0;

/// The page, as the kernel sees it. Null until it is ready.
static PAGE: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
static SECTION: Mutex<Option<Arc<Section>>> = Mutex::new(None);

/// Prepares it. The processors have to be running already, and the clock set.
pub fn init() -> Result<(), Status> {
    const MACHINE_AMD64: u16 = 0x8664;
    const WORKSTATION: u32 = 1;
    const ARCHITECTURE_AMD64: u16 = 9;
    let section = Section::new(None, PAGE_SIZE, memory::READ_ONLY, 0)?;
    // It is never freed: the section is kept below.
    let page = phys_to_virt::<u8>(section.body.frame(0, true)?);
    // SAFETY: the frame is new, nobody else sees it yet, and all the offsets are inside it and
    // aligned.
    unsafe {
        page.write_bytes(0, PAGE_SIZE as usize);
        let double = |at: usize, value: u32| page.add(at).cast::<u32>().write(value);
        let word = |at: usize, value: u16| page.add(at).cast::<u16>().write(value);
        // Milliseconds of each tick, with 24 bits of fraction.
        let tick_ms = 1000 / TICKS_PER_SECOND;
        double(TICK_MULTIPLIER, (tick_ms << 24) as u32);
        IMAGE_NUMBERS.iter().for_each(|&at| word(at, MACHINE_AMD64));
        for (index, unit) in r"C:\Windows".encode_utf16().enumerate() {
            word(SYSTEM_ROOT + index * 2, unit);
        }
        let [major, minor, build] = WINDOWS_VERSION;
        double(BUILD_NUMBER, build);
        double(PRODUCT_TYPE, WORKSTATION);
        page.add(PRODUCT_TYPE_IS_VALID).write(1);
        word(ARCHITECTURE, ARCHITECTURE_AMD64);
        double(MAJOR_VERSION, major);
        double(MINOR_VERSION, minor);
        double(PHYSICAL_PAGES, frames::stats().1 as u32);
        double(COOKIE, comun::random::next() as u32 | 1);
        double(PROCESSORS, processor::count() as u32);
        fill_times(page);
    }
    *SECTION.lock() = Some(Arc::new(section));
    PAGE.store(page, Ordering::Release);
    Ok(())
}

/// Shows it to a process, which can only read it. It has to be the first thing in its memory.
pub fn attach(space: &mut AddressSpace) -> Result<(), Status> {
    let section = SECTION.lock().clone().ok_or(Status::NO_MEMORY)?;
    space.attach_section(
        Some(ADDRESS),
        &section,
        0,
        PAGE_SIZE,
        memory::READ_ONLY,
        false,
        false,
    )?;
    Ok(())
}

/// How many times what the traces listen to has changed. Only here: Windows does not have it.
pub fn set_trace_generation(number: u32) {
    let page = PAGE.load(Ordering::Acquire);
    if !page.is_null() {
        // SAFETY: `init` has prepared the page, it is never freed, and it is inside and aligned.
        let place = unsafe { &*page.add(comun::trace::GENERATION_AT).cast::<AtomicU32>() };
        place.fetch_max(number, Ordering::Release);
    }
}

/// Updates the time. Only the first processor calls it, on each tick, so nobody else writes at the
/// same time.
pub fn update() {
    let page = PAGE.load(Ordering::Acquire);
    if !page.is_null() {
        // SAFETY: `init` has prepared the page, and it is never freed.
        unsafe { fill_times(page) };
    }
}

/// # Safety
/// It has to be a whole page, that nobody else is writing to.
unsafe fn fill_times(page: *mut u8) {
    unsafe {
        write_time(page.add(INTERRUPT_TIME), time::uptime() as u64);
        write_time(page.add(SYSTEM_TIME), time::now() as u64);
        write_time(page.add(TICK_COUNT), scheduler::ticks());
    }
}

/// Writes a `KSYSTEM_TIME`: the low half, the high one, and the high one again. Those who read by
/// halves know that they have caught it changing if the last two are different. Those who read the
/// first two at once, like Go, need them to be written at once too.
///
/// # Safety
/// There must be twelve bytes there, without crossing a cache line.
unsafe fn write_time(target: *mut u8, value: u64) {
    // SAFETY: a single `mov` inside a cache line cannot be seen halfway, even if it is not aligned.
    // Writes are seen in order.
    unsafe {
        asm!(
            "mov dword ptr [{target} + 8], {high:e}",
            "mov qword ptr [{target}], {value}",
            target = in(reg) target,
            high = in(reg) value >> 32,
            value = in(reg) value,
            options(nostack, preserves_flags),
        );
    }
}
