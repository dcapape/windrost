//! APIC local: el temporizador que mueve el planificador.

use super::port::{inb, outb};
use super::{cpu, interrupts};
use crate::memory::paging::{self, NO_CACHE, NO_EXECUTE, WRITE};
use crate::memory::{APIC_BASE, OutOfMemory};
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use core::hint::spin_loop;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const MSR_APIC_BASE: u32 = 0x1B;
const X2APIC_ENABLED: u64 = 1 << 10;

const END_OF_INTERRUPT: u32 = 0xB0;
const LVT_TIMER: u32 = 0x320;
const LVT_LINT0: u32 = 0x350;
const INITIAL_COUNT: u32 = 0x380;
const CURRENT_COUNT: u32 = 0x390;
const DIVIDE: u32 = 0x3E0;

/// Las peticiones de LINT0 vienen de los 8259, que ponen el vector.
const LVT_EXTERNAL: u32 = 0b111 << 8;
const LVT_MASKED: u32 = 1 << 16;
const LVT_PERIODIC: u32 = 1 << 17;
const DIVIDE_BY_16: u32 = 0b0011;

const PIT_HZ: u64 = 1_193_182;
const CALIBRATION_MS: u64 = 10;

/// En modo x2APIC los registros son MSR; en el clásico, memoria.
static X2APIC: AtomicBool = AtomicBool::new(false);
/// Valor desde el que baja el contador en cada tic.
static TICK_COUNT: AtomicU32 = AtomicU32::new(1);

fn read(register: u32) -> u32 {
    // SAFETY: `init` ha detectado el modo y mapeado los registros.
    unsafe {
        if X2APIC.load(Ordering::Relaxed) {
            cpu::read_msr(0x800 + (register >> 4)) as u32
        } else {
            ptr::read_volatile((APIC_BASE + register as u64) as *const u32)
        }
    }
}

fn write(register: u32, value: u32) {
    // SAFETY: igual que `read`.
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

/// Pone en marcha el temporizador y devuelve su frecuencia en Hz.
pub fn init() -> Result<u64, OutOfMemory> {
    // SAFETY: todas las CPU de 64 bits tienen este MSR.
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
    // La mediana descarta una medida suelta en la que el anfitrión parase la VM.
    let mut samples = [(); 5].map(|_| count_during_calibration());
    samples.sort_unstable();
    let hz = samples[2] as u64 * 1000 / CALIBRATION_MS;

    write(LVT_LINT0, LVT_EXTERNAL);
    write(LVT_TIMER, LVT_PERIODIC | interrupts::TIMER as u32);
    let count = (hz / TICKS_PER_SECOND) as u32;
    TICK_COUNT.store(count, Ordering::Relaxed);
    write(INITIAL_COUNT, count);
    Ok(hz)
}

/// Tiempo desde el arranque, con la precisión del contador y no solo de los tics.
pub fn elapsed_units(units_per_second: u64) -> u64 {
    let total = TICK_COUNT.load(Ordering::Relaxed);
    let (tick, current) = loop {
        let before = ticks();
        let current = read(CURRENT_COUNT);
        if ticks() == before {
            break (before, current);
        }
    };
    let units_per_tick = units_per_second / TICKS_PER_SECOND;
    let inside = total.saturating_sub(current) as u64 * units_per_tick / total as u64;
    tick * units_per_tick + inside
}

/// Cuánto baja el contador mientras el PIT, de frecuencia conocida, mide un plazo.
fn count_during_calibration() -> u32 {
    let pit_count = PIT_HZ * CALIBRATION_MS / 1000;
    // SAFETY: usa el canal 2 del PIT (el del altavoz, que queda en silencio).
    unsafe {
        outb(0x61, inb(0x61) & !0b10 | 1);
        outb(0x43, 0b1011_0000); // canal 2, byte bajo y alto, un solo disparo
        outb(0x42, pit_count as u8);
        outb(0x42, (pit_count >> 8) as u8);
        write(INITIAL_COUNT, u32::MAX);
        while inb(0x61) & 1 << 5 == 0 {
            spin_loop();
        }
    }
    let elapsed = u32::MAX - read(CURRENT_COUNT);
    write(INITIAL_COUNT, 0);
    elapsed
}
