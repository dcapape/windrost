//! Local APIC: the timer that drives the scheduler.

use super::port::{inb, outb};
use super::{cpu, interrupts};
use crate::memory::paging::{self, NO_CACHE, NO_EXECUTE, WRITE};
use crate::memory::{APIC_BASE, OutOfMemory};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, fence};

const MSR_APIC_BASE: u32 = 0x1B;
const X2APIC_ENABLED: u64 = 1 << 10;

const ID: u32 = 0x20;
const END_OF_INTERRUPT: u32 = 0xB0;
const COMMAND: u32 = 0x300;
const COMMAND_TARGET: u32 = 0x310;
const LVT_TIMER: u32 = 0x320;
const LVT_LINT0: u32 = 0x350;
const INITIAL_COUNT: u32 = 0x380;
const CURRENT_COUNT: u32 = 0x390;
const DIVIDE: u32 = 0x3E0;

/// LINT0 requests come from the 8259s, which supply the vector.
const LVT_EXTERNAL: u32 = 0b111 << 8;
const LVT_MASKED: u32 = 1 << 16;
const LVT_PERIODIC: u32 = 1 << 17;
const DIVIDE_BY_16: u32 = 0b0011;

/// Of the command register.
const ASSERT: u32 = 1 << 14;
const SENDING: u32 = 1 << 12;
const DELIVER_NMI: u32 = 0b100 << 8;

const PIT_HZ: u64 = 1_193_182;
const CALIBRATION_MS: u64 = 10;

/// In x2APIC mode the registers are MSRs; in the classic one, memory.
static X2APIC: AtomicBool = AtomicBool::new(false);
/// Value the counter goes down from on each tick.
static TICK_COUNT: AtomicU32 = AtomicU32::new(1);
/// How much `cpu::timestamp` advances on each tick.
static TICK_CYCLES: AtomicU64 = AtomicU64::new(1);
/// What it read at the start of the last two ticks, the even and the odd one. With two, whoever is
/// reading that of one tick does not run into that of the next.
static STARTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn read(register: u32) -> u32 {
    // SAFETY: `init` has detected the mode and mapped the registers.
    unsafe {
        if X2APIC.load(Ordering::Relaxed) {
            cpu::read_msr(0x800 + (register >> 4)) as u32
        } else {
            ptr::read_volatile((APIC_BASE + register as u64) as *const u32)
        }
    }
}

fn write(register: u32, value: u32) {
    // SAFETY: same as `read`.
    unsafe {
        if X2APIC.load(Ordering::Relaxed) {
            cpu::write_msr(0x800 + (register >> 4), value as u64);
        } else {
            ptr::write_volatile((APIC_BASE + register as u64) as *mut u32, value);
        }
    }
}

pub fn end_of_interrupt() {
    write(END_OF_INTERRUPT, 0);
}

/// Identifier of the current processor.
pub fn id() -> u32 {
    match X2APIC.load(Ordering::Relaxed) {
        true => read(ID),
        false => read(ID) >> 24,
    }
}

/// Triggers an interrupt on another processor.
pub fn send(target: u32, vector: u8) {
    command(target, vector as u32);
}

/// Triggers an interrupt that cannot be disabled.
pub fn send_nmi(target: u32) {
    command(target, DELIVER_NMI);
}

fn command(target: u32, what: u32) {
    let what = what | ASSERT;
    if X2APIC.load(Ordering::Relaxed) {
        // This write does not wait for earlier ones to memory, and the other processor must see
        // them.
        fence(Ordering::SeqCst);
        // SAFETY: it sends an interrupt the kernel knows how to handle.
        unsafe { cpu::write_msr(0x800 + (COMMAND >> 4), (target as u64) << 32 | what as u64) };
        return;
    }
    // They are two writes: no other can slip in between.
    let interrupts = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    while read(COMMAND) & SENDING != 0 {
        spin_loop();
    }
    write(COMMAND_TARGET, target << 24);
    write(COMMAND, what);
    if interrupts {
        // SAFETY: estaban activadas.
        unsafe { cpu::enable_interrupts() };
    }
}

/// Starts the timer and returns its frequency in Hz.
pub fn init() -> Result<u64, OutOfMemory> {
    // SAFETY: all 64-bit CPUs have this MSR.
    let base = unsafe { cpu::read_msr(MSR_APIC_BASE) };
    if base & X2APIC_ENABLED != 0 {
        X2APIC.store(true, Ordering::Relaxed);
    } else {
        let phys = base & 0x000F_FFFF_FFFF_F000;
        paging::map(
            paging::current_root(),
            APIC_BASE,
            phys,
            WRITE | NO_EXECUTE | NO_CACHE,
        )?;
    }

    write(LVT_TIMER, LVT_MASKED);
    write(DIVIDE, DIVIDE_BY_16);
    let Sample { count, cycles, .. } = Sample::best();
    let hz = count as u64 * 1000 / CALIBRATION_MS;
    TICK_COUNT.store((hz / TICKS_PER_SECOND) as u32, Ordering::Relaxed);
    let cycles = cycles * 1000 / CALIBRATION_MS / TICKS_PER_SECOND;
    TICK_CYCLES.store(cycles.max(1), Ordering::Relaxed);
    note_tick(0);

    // Only this processor receives the device interrupts.
    write(LVT_LINT0, LVT_EXTERNAL);
    start_timer();
    Ok(hz)
}

/// Starts this processor's timer, at the rate measured by `init`.
pub fn start_timer() {
    write(DIVIDE, DIVIDE_BY_16);
    write(LVT_TIMER, LVT_PERIODIC | interrupts::TIMER as u32);
    write(INITIAL_COUNT, TICK_COUNT.load(Ordering::Relaxed));
}

/// Records when a tick begins, before counting it. Only the first processor does it.
pub fn note_tick(tick: u64) {
    STARTS[tick as usize % 2].store(cpu::timestamp(), Ordering::Release);
}

/// Time since boot, with more precision than that of the ticks, and the same from any processor.
pub fn elapsed_units(units_per_second: u64) -> u64 {
    let (tick, start) = loop {
        let before = ticks();
        let start = STARTS[before as usize % 2].load(Ordering::Acquire);
        if ticks() == before {
            break (before, start);
        }
    };
    let cycles = TICK_CYCLES.load(Ordering::Relaxed);
    // The counters of two processors might not be entirely in step, and the coming tick may be
    // delayed: it never goes outside the one in progress.
    let inside = cpu::timestamp().saturating_sub(start).min(cycles);
    let units_per_tick = units_per_second / TICKS_PER_SECOND;
    tick * units_per_tick + inside * units_per_tick / cycles
}

/// What has elapsed while the PIT, of known frequency, measures an interval.
struct Sample {
    /// How far the counter has gone down.
    count: u32,
    /// How far `cpu::timestamp` has advanced.
    cycles: u64,
    /// How much it may be over or under, in the same units as `cycles`: what it took to start
    /// counting and to see that the interval had ended.
    doubt: u64,
}

impl Sample {
    fn take() -> Self {
        let pit_count = PIT_HZ * CALIBRATION_MS / 1000;
        // SAFETY: it uses channel 2 of the PIT (the speaker's, which stays silent).
        unsafe {
            outb(0x61, inb(0x61) & !0b10 | 1);
            outb(0x43, 0b1011_0000); // channel 2, low and high byte, one-shot
            outb(0x42, pit_count as u8);
            let before = cpu::timestamp();
            outb(0x42, (pit_count >> 8) as u8);
            write(INITIAL_COUNT, u32::MAX);
            let start = cpu::timestamp();
            let mut unfinished = start;
            while inb(0x61) & 1 << 5 == 0 {
                unfinished = cpu::timestamp();
                spin_loop();
            }
            let count = u32::MAX - read(CURRENT_COUNT);
            let end = cpu::timestamp();
            write(INITIAL_COUNT, 0);
            Self {
                count,
                cycles: end - start,
                doubt: (start - before) + (end - unfinished),
            }
        }
    }

    /// Measures until it has several good ones, provided the host does not stop the virtual machine
    /// at every moment, and keeps the median of the best.
    fn best() -> Self {
        const WANTED: usize = 5;
        const TRIES: usize = 25;
        let is_good = |sample: &Self| sample.doubt * 100 < sample.cycles;
        let mut samples = Vec::with_capacity(TRIES);
        while samples.len() < TRIES && samples.iter().filter(|s| is_good(s)).count() < WANTED {
            samples.push(Self::take());
        }
        samples.sort_unstable_by_key(|sample| sample.doubt);
        samples.truncate(WANTED);
        samples.sort_unstable_by_key(|sample| sample.count);
        samples.swap_remove(WANTED / 2)
    }
}
