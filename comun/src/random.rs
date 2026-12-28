//! Random numbers, from the CPU if it can provide them.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::sync::atomic::{AtomicU64, Ordering};

/// From the CPU only: it is the only thing suitable for cryptography.
pub fn hardware() -> Option<u64> {
    if __cpuid(1).ecx & 1 << 30 == 0 {
        return None;
    }
    (0..10).find_map(|_| {
        let (value, valid): (u64, u8);
        // SAFETY: the instruction has just been checked to exist.
        unsafe { asm!("rdrand {}", "setc {}", out(reg) value, out(reg_byte) valid, options(nomem, nostack)) };
        (valid != 0).then_some(value)
    })
}

/// With no generator in the CPU, mixes the cycle counter. Good for spreading tables, not for
/// cryptography.
fn software() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    // SAFETY: all 64-bit CPUs have this counter.
    let clock = unsafe { _rdtsc() };
    let mut value = STATE.fetch_add(0x9E37_79B9_7F4A_7C15 ^ clock, Ordering::Relaxed) ^ clock;
    value = (value ^ value >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ value >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ value >> 31
}

pub fn next() -> u64 {
    hardware().unwrap_or_else(software)
}

pub fn fill(buffer: &mut [u8]) {
    for chunk in buffer.chunks_mut(8) {
        chunk.copy_from_slice(&next().to_le_bytes()[..chunk.len()]);
    }
}
