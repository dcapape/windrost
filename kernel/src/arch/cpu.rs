use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};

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

/// Enables SSE, which every 64-bit program takes for granted, and forbids the kernel from executing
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
    }
}

/// x87 and SSE registers of a user thread. The kernel does not use them, so they are only saved
/// when switching threads.
#[derive(Clone)]
#[repr(C, align(16))]
pub struct FpuState([u8; 512]);

impl FpuState {
    /// Initial state of a 64-bit Windows process.
    pub fn new() -> Self {
        let mut state = [0; 512];
        state[..2].copy_from_slice(&0x027F_u16.to_le_bytes()); // FCW
        state[24..28].copy_from_slice(&0x1F80_u32.to_le_bytes()); // MXCSR
        Self(state)
    }

    /// From a `CONTEXT`, which may contain anything.
    pub fn from_bytes(mut state: [u8; 512], mxcsr: u32) -> Self {
        // The reserved bits would make `fxrstor` fault.
        state[24..28].copy_from_slice(&(mxcsr & 0xFFBF).to_le_bytes());
        Self(state)
    }

    pub fn into_bytes(self) -> [u8; 512] {
        self.0
    }

    pub fn mxcsr(&self) -> u32 {
        u32::from_le_bytes([self.0[24], self.0[25], self.0[26], self.0[27]])
    }

    pub fn save(&mut self) {
        // SAFETY: they are 512 bytes aligned to 16.
        unsafe { asm!("fxsave64 [{}]", in(reg) &raw mut self.0, options(nostack)) };
    }

    pub fn restore(&self) {
        // SAFETY: the content comes from `new` or from `save`.
        unsafe { asm!("fxrstor64 [{}]", in(reg) &raw const self.0, options(nostack)) };
    }
}
