//! APIC local: el temporizador que mueve el planificador.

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

/// Las peticiones de LINT0 vienen de los 8259, que ponen el vector.
const LVT_EXTERNAL: u32 = 0b111 << 8;
const LVT_MASKED: u32 = 1 << 16;
const LVT_PERIODIC: u32 = 1 << 17;
const DIVIDE_BY_16: u32 = 0b0011;

/// Del registro de órdenes.
const ASSERT: u32 = 1 << 14;
const SENDING: u32 = 1 << 12;
const DELIVER_NMI: u32 = 0b100 << 8;

const PIT_HZ: u64 = 1_193_182;
const CALIBRATION_MS: u64 = 10;

/// En modo x2APIC los registros son MSR; en el clásico, memoria.
static X2APIC: AtomicBool = AtomicBool::new(false);
/// Valor desde el que baja el contador en cada tic.
static TICK_COUNT: AtomicU32 = AtomicU32::new(1);
/// Cuánto avanza `cpu::timestamp` en cada tic.
static TICK_CYCLES: AtomicU64 = AtomicU64::new(1);
/// Cuánto marcaba al empezar los dos últimos tics, el par y el impar. Con dos, quien esté
/// leyendo el de un tic no se encuentra el del siguiente.
static STARTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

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

/// Identificador del procesador actual.
pub fn id() -> u32 {
    match X2APIC.load(Ordering::Relaxed) {
        true => read(ID),
        false => read(ID) >> 24,
    }
}

/// Provoca una interrupción en otro procesador.
pub fn send(target: u32, vector: u8) {
    command(target, vector as u32);
}

/// Provoca una interrupción que no se puede desactivar.
pub fn send_nmi(target: u32) {
    command(target, DELIVER_NMI);
}

fn command(target: u32, what: u32) {
    let what = what | ASSERT;
    if X2APIC.load(Ordering::Relaxed) {
        // Esta escritura no espera a las anteriores a la memoria, y el otro debe verlas.
        fence(Ordering::SeqCst);
        // SAFETY: manda una interrupción que el núcleo sabe atender.
        unsafe { cpu::write_msr(0x800 + (COMMAND >> 4), (target as u64) << 32 | what as u64) };
        return;
    }
    // Son dos escrituras: no puede colarse otra entre medias.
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
    let Sample { count, cycles, .. } = Sample::best();
    let hz = count as u64 * 1000 / CALIBRATION_MS;
    TICK_COUNT.store((hz / TICKS_PER_SECOND) as u32, Ordering::Relaxed);
    let cycles = cycles * 1000 / CALIBRATION_MS / TICKS_PER_SECOND;
    TICK_CYCLES.store(cycles.max(1), Ordering::Relaxed);
    note_tick(0);

    // Solo a este procesador le llegan las interrupciones de los dispositivos.
    write(LVT_LINT0, LVT_EXTERNAL);
    start_timer();
    Ok(hz)
}

/// Pone en marcha el temporizador de este procesador, al ritmo que midió `init`.
pub fn start_timer() {
    write(DIVIDE, DIVIDE_BY_16);
    write(LVT_TIMER, LVT_PERIODIC | interrupts::TIMER as u32);
    write(INITIAL_COUNT, TICK_COUNT.load(Ordering::Relaxed));
}

/// Apunta cuándo empieza un tic, antes de contarlo. Solo lo hace el primer procesador.
pub fn note_tick(tick: u64) {
    STARTS[tick as usize % 2].store(cpu::timestamp(), Ordering::Release);
}

/// Tiempo desde el arranque, con más precisión que la de los tics, e igual desde
/// cualquier procesador.
pub fn elapsed_units(units_per_second: u64) -> u64 {
    let (tick, start) = loop {
        let before = ticks();
        let start = STARTS[before as usize % 2].load(Ordering::Acquire);
        if ticks() == before {
            break (before, start);
        }
    };
    let cycles = TICK_CYCLES.load(Ordering::Relaxed);
    // Los contadores de dos procesadores podrían no ir del todo a la vez, y el tic que
    // viene puede retrasarse: nunca se sale del que está en curso.
    let inside = cpu::timestamp().saturating_sub(start).min(cycles);
    let units_per_tick = units_per_second / TICKS_PER_SECOND;
    tick * units_per_tick + inside * units_per_tick / cycles
}

/// Lo que ha pasado mientras el PIT, de frecuencia conocida, mide un plazo.
struct Sample {
    /// Cuánto ha bajado el contador.
    count: u32,
    /// Cuánto ha avanzado `cpu::timestamp`.
    cycles: u64,
    /// Lo que puede sobrar o faltar, en lo mismo que `cycles`: lo que se tardó en empezar a
    /// contar y en ver que el plazo había acabado.
    doubt: u64,
}

impl Sample {
    fn take() -> Self {
        let pit_count = PIT_HZ * CALIBRATION_MS / 1000;
        // SAFETY: usa el canal 2 del PIT (el del altavoz, que queda en silencio).
        unsafe {
            outb(0x61, inb(0x61) & !0b10 | 1);
            outb(0x43, 0b1011_0000); // canal 2, byte bajo y alto, un solo disparo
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

    /// Mide hasta tener varias veces buenas, si el anfitrión no para la máquina virtual a
    /// cada momento, y se queda con la central de las mejores.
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
