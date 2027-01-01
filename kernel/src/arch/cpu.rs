use comun::nt::ExtendedRegisters;
use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};
use core::sync::atomic::{AtomicBool, Ordering};

const RFLAGS_IF: u64 = 1 << 9;
pub const MSR_GS_BASE: u32 = 0xC000_0101;

pub fn interrupts_enabled() -> bool {
    let flags: u64;
    // SAFETY: it only reads RFLAGS.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags)) };
    flags & RFLAGS_IF != 0
}

// `cli` and `sti` carry an implicit memory barrier for the compiler (they do not declare `nomem`):
// what they protect cannot move out from between the two.

pub fn disable_interrupts() {
    // SAFETY: no toca memoria ni registros.
    unsafe { asm!("cli", options(nostack)) };
}

/// # Safety
/// The IDT must be loaded and no `SpinLock` may be held.
pub unsafe fn enable_interrupts() {
    unsafe { asm!("sti", options(nostack)) };
}

/// The priority of what the processor is doing (IRQL). It is 0 except in the drivers: from
/// `DISPATCH_LEVEL` on, the thread is not switched.
pub fn irql() -> u8 {
    let level: u64;
    // SAFETY: it only reads CR8.
    unsafe { asm!("mov {}, cr8", out(reg) level, options(nomem, nostack, preserves_flags)) };
    level as u8
}

pub const DISPATCH_LEVEL: u8 = 2;

/// The interrupts that are not above that level wait until it goes down.
pub fn set_irql(level: u8) {
    let enabled = interrupts_enabled();
    disable_interrupts();
    let before = irql();
    // SAFETY: any level from 0 to 15 is valid.
    unsafe { asm!("mov cr8, {}", in(reg) level as u64 & 15, options(nostack, preserves_flags)) };
    levels::note(level);
    if level < before {
        let found = super::apic::settle_priority(level);
        levels::settled(before, found == level);
    }
    if enabled {
        // SAFETY: they were enabled.
        unsafe { enable_interrupts() };
    }
}

/// The last levels that each processor has been given, to find out who leaves one behind.
pub mod levels {
    use super::irql;
    use crate::arch::processor;
    use crate::println;
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

    const KEPT: usize = 12;

    struct Last {
        count: AtomicU64,
        /// The time, what was written and what was read right after.
        entries: [[AtomicU64; 2]; KEPT],
    }

    static LAST: [Last; 64] = [const {
        Last {
            count: AtomicU64::new(0),
            entries: [const { [AtomicU64::new(0), AtomicU64::new(0)] }; KEPT],
        }
    }; 64];

    pub(super) fn note(written: u8) {
        let last = &LAST[processor::index()];
        let count = last.count.fetch_add(1, Relaxed);
        let [when, what] = &last.entries[count as usize % KEPT];
        when.store(super::timestamp(), Relaxed);
        what.store((written as u64) << 8 | irql() as u64, Relaxed);
    }

    static SETTLED: [[AtomicU64; 2]; 16] = [const { [AtomicU64::new(0), AtomicU64::new(0)] }; 16];

    /// Whether the APIC knew that it had been lowered from that level.
    pub(super) fn settled(from: u8, knew: bool) {
        let count = SETTLED[from as usize][knew as usize].fetch_add(1, Relaxed);
        if !knew && count.is_power_of_two() {
            let all = SETTLED[from as usize][1].load(Relaxed) + count + 1;
            println!(
                "CR8: el APIC no sabía que se bajaba de {from}: {} de {all}",
                count + 1
            );
        }
    }

    pub fn describe() {
        println!(
            "CR8 {} en el procesador {}, instante {}",
            irql(),
            processor::index(),
            super::timestamp()
        );
        for (index, last) in LAST.iter().enumerate().take(processor::count()) {
            let count = last.count.load(Relaxed);
            println!("Niveles del procesador {index}: {count}");
            for at in count.saturating_sub(KEPT as u64)..count {
                let [when, what] = &last.entries[at as usize % KEPT];
                let what = what.load(Relaxed);
                println!(
                    "  {}: escrito {}, leído {}",
                    when.load(Relaxed),
                    what >> 8,
                    what & 0xFF
                );
            }
        }
    }
}

/// Set while a driver runs, which does touch the memory of the programs on its own.
pub const RFLAGS_USER_ACCESS: u64 = 1 << 18;

/// Changes it, and returns whether it was set.
pub fn set_user_access(allowed: bool) -> bool {
    let before: u64;
    // SAFETY: that bit only decides what the kernel can touch.
    unsafe {
        asm!("pushfq", "pop {}", out(reg) before, options(preserves_flags));
        let after = before & !RFLAGS_USER_ACCESS | (allowed as u64) << 18;
        asm!("push {}", "popfq", in(reg) after);
    }
    before & RFLAGS_USER_ACCESS != 0
}

/// Waits for the next interrupt.
///
/// # Safety
/// The same conditions as `enable_interrupts`.
pub unsafe fn wait_for_interrupt() {
    // `sti` does not take effect until after the following instruction: an interrupt cannot slip in
    // before the `hlt`.
    unsafe { asm!("sti", "hlt", options(nostack)) };
}

pub fn halt() -> ! {
    loop {
        // SAFETY: halting the CPU does not touch memory.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

/// Address that caused the last page fault.
/// Loads the debug registers of a program: its four addresses, what has happened and what is
/// watched.
pub fn set_debug_registers(new: &[u64; 6]) {
    // SAFETY: they only watch addresses of the program, and first of all nothing is watched.
    unsafe {
        asm!("mov dr7, {}", in(reg) 0u64, options(nostack));
        asm!("mov dr0, {}", "mov dr1, {}", "mov dr2, {}", "mov dr3, {}", "mov dr6, {}",
            "mov dr7, {}", in(reg) new[0], in(reg) new[1], in(reg) new[2], in(reg) new[3],
            in(reg) new[4], in(reg) new[5], options(nostack));
    }
}

/// What has made a debug exception happen, which is then forgotten.
pub fn take_debug_status() -> u64 {
    let value;
    // SAFETY: it changes nothing else.
    unsafe {
        asm!("mov {}, dr6", out(reg) value, options(nostack));
        asm!("mov dr6, {}", in(reg) 0u64, options(nostack));
    }
    value
}

pub fn cr2() -> u64 {
    let value;
    // SAFETY: it only reads CR2.
    unsafe { asm!("mov {}, cr2", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value
}

/// Physical address of the active page table.
pub fn cr3() -> u64 {
    let value: u64;
    // SAFETY: it only reads CR3.
    unsafe { asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags)) };
    value & 0x000F_FFFF_FFFF_F000
}

/// Forgets the cached translation of a page.
pub fn flush_page(virt: u64) {
    // SAFETY: flushing a TLB entry never invalidates valid memory.
    unsafe { asm!("invlpg [{}]", in(reg) virt, options(nostack, preserves_flags)) };
}

/// # Safety
/// The register must exist on this CPU.
pub unsafe fn read_msr(msr: u32) -> u64 {
    let (low, high): (u32, u32);
    unsafe {
        asm!("rdmsr", in("ecx") msr, out("eax") low, out("edx") high,
            options(nomem, nostack, preserves_flags))
    };
    (high as u64) << 32 | low as u64
}

/// # Safety
/// The register must exist and accept the value.
pub unsafe fn write_msr(msr: u32, value: u64) {
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") value as u32, in("edx") (value >> 32) as u32,
            options(nostack, preserves_flags))
    };
}

/// # Safety
/// `root` must be a root table with the kernel's upper half.
pub unsafe fn set_cr3(root: u64) {
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

/// Forgets all cached translations. No page is marked as global, so reloading the root is enough.
pub fn flush_all() {
    // SAFETY: it is the root that was already active.
    unsafe { set_cr3(cr3()) };
}

/// GS base address while in the kernel.
///
/// # Safety
/// It must be that of this processor's `Processor`.
pub unsafe fn set_kernel_gs(base: u64) {
    unsafe { write_msr(MSR_GS_BASE, base) };
}

/// The one it will have on returning to user mode: the thread's environment block.
pub fn set_user_gs(base: u64) {
    const MSR_KERNEL_GS_BASE: u32 = 0xC000_0102;
    // SAFETY: the kernel does not use that value; `swapgs` sets it on exit.
    unsafe { write_msr(MSR_KERNEL_GS_BASE, base) };
}

/// Counter that always advances at the same rate.
pub fn timestamp() -> u64 {
    // SAFETY: all 64-bit CPUs have it.
    unsafe { core::arch::x86_64::_rdtsc() }
}

/// Enables SSE, which every 64-bit program takes for granted, and AVX, and forbids the kernel from executing
/// or touching user memory, if the CPU can do so.
///
/// # Safety
/// Before executing user code.
pub unsafe fn enable_user_features() {
    const CR0_MONITOR: u64 = 1 << 1;
    const CR0_EMULATION: u64 = 1 << 2;
    const CR0_NUMERIC_ERROR: u64 = 1 << 5;
    const CR4_FXSAVE: u64 = 1 << 9;
    const CR4_SIMD_EXCEPTIONS: u64 = 1 << 10;
    const CR4_SMEP: u64 = 1 << 20;
    const CR4_SMAP: u64 = 1 << 21;

    let features = if __cpuid(0).eax >= 7 {
        __cpuid_count(7, 0).ebx
    } else {
        0
    };
    unsafe {
        let (mut cr0, mut cr4): (u64, u64);
        asm!("mov {}, cr0", "mov {}, cr4", out(reg) cr0, out(reg) cr4);
        cr0 = cr0 & !CR0_EMULATION | CR0_MONITOR | CR0_NUMERIC_ERROR;
        cr4 |= CR4_FXSAVE | CR4_SIMD_EXCEPTIONS;
        if features & 1 << 7 != 0 {
            cr4 |= CR4_SMEP;
        }
        if features & 1 << 20 != 0 {
            cr4 |= CR4_SMAP;
        }
        asm!("mov cr0, {}", "mov cr4, {}", in(reg) cr0, in(reg) cr4);
        enable_avx();
    }
}

/// Whether programs can use the AVX registers. All the processors of a machine are the same.
static AVX: AtomicBool = AtomicBool::new(false);

pub fn has_avx() -> bool {
    AVX.load(Ordering::Relaxed)
}

/// Lets programs use the AVX registers, if the CPU has them and saves them where it is expected.
///
/// # Safety
/// The same condition as `enable_user_features`.
unsafe fn enable_avx() {
    const XSAVE: u32 = 1 << 26;
    const AVX_REGISTERS: u32 = 1 << 28;
    const CR4_XSAVE: u64 = 1 << 18;
    const STATE_LEAF: u32 = 0xD;

    let wanted = XSAVE | AVX_REGISTERS;
    if __cpuid(1).ecx & wanted != wanted || __cpuid(0).eax < STATE_LEAF {
        return;
    }
    let place = __cpuid_count(STATE_LEAF, 2);
    if (place.eax, place.ebx) != (256, FpuState::EXTENDED as u32 + 64) {
        return;
    }
    unsafe {
        let mut cr4: u64;
        asm!("mov {}, cr4", out(reg) cr4);
        cr4 |= CR4_XSAVE;
        asm!("mov cr4, {}", in(reg) cr4);
        // XCR0 chooses which registers are used and saved.
        asm!("xsetbv", in("ecx") 0, in("eax") FpuState::ALL, in("edx") 0, options(nostack));
    }
    AVX.store(true, Ordering::Relaxed);
}

/// x87, SSE and AVX registers of a user thread, as `xsave` leaves them or, without AVX, `fxsave`.
/// The kernel does not use them, so they are only saved when switching threads.
#[derive(Clone)]
#[repr(C, align(64))]
pub struct FpuState {
    legacy: [u8; 512],
    extended: ExtendedRegisters,
}

impl FpuState {
    const EXTENDED: usize = size_of::<[u8; 512]>();
    /// The bits of the x87 and SSE registers.
    const LEGACY: u32 = 3;
    const ALL: u32 = Self::LEGACY | ExtendedRegisters::AVX as u32;

    /// Initial state of a 64-bit Windows process.
    pub fn new() -> Self {
        let mut legacy = [0; 512];
        legacy[..2].copy_from_slice(&0x027F_u16.to_le_bytes()); // FCW
        legacy[24..28].copy_from_slice(&0x1F80_u32.to_le_bytes()); // MXCSR
        Self {
            legacy,
            extended: ExtendedRegisters {
                // Without them, `xrstor` would ignore what is above.
                mask: Self::LEGACY as u64,
                ..ExtendedRegisters::default()
            },
        }
    }

    /// The registers of the program that is running.
    pub fn current() -> Self {
        let mut state = Self::new();
        state.save();
        state
    }

    /// Changes what is given, which may contain anything.
    pub fn set(&mut self, legacy: Option<([u8; 512], u32)>, extended: Option<&ExtendedRegisters>) {
        if let Some((legacy, mxcsr)) = legacy {
            self.legacy = legacy;
            // The reserved bits would make `fxrstor` and `xrstor` fault, and so would the rest of
            // the header.
            self.legacy[24..28].copy_from_slice(&(mxcsr & 0xFFBF).to_le_bytes());
            self.extended.mask |= Self::LEGACY as u64;
        }
        if let Some(extended) = extended.filter(|_| has_avx()) {
            self.extended.mask |= extended.mask & ExtendedRegisters::AVX;
            self.extended.high = extended.high;
        }
    }

    pub fn legacy(&self) -> [u8; 512] {
        self.legacy
    }

    /// The AVX ones, if there are any.
    pub fn extended(&self) -> Option<ExtendedRegisters> {
        has_avx().then(|| ExtendedRegisters {
            mask: self.extended.mask & ExtendedRegisters::AVX,
            high: self.extended.high,
            ..ExtendedRegisters::default()
        })
    }

    pub fn mxcsr(&self) -> u32 {
        let bytes = &self.legacy[24..28];
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    pub fn save(&mut self) {
        let state = &raw mut *self;
        // SAFETY: there is room for all of them, aligned to 64, and the header is valid.
        unsafe {
            match has_avx() {
                true => asm!("xsave64 [{}]", in(reg) state, in("eax") Self::ALL, in("edx") 0,
                    options(nostack)),
                false => asm!("fxsave64 [{}]", in(reg) state, options(nostack)),
            }
        }
    }

    pub fn restore(&self) {
        if !has_avx() {
            return self.restore_legacy();
        }
        // SAFETY: the content comes from `new`, from `save` or from `load`.
        unsafe {
            asm!("xrstor64 [{}]", in(reg) &raw const *self, in("eax") Self::ALL, in("edx") 0,
                options(nostack));
        }
    }

    fn restore_legacy(&self) {
        // SAFETY: the same as in `restore`.
        unsafe { asm!("fxrstor64 [{}]", in(reg) &raw const *self, options(nostack)) };
    }
}
