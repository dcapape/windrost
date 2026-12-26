//! Números aleatorios, de la CPU si sabe darlos.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::sync::atomic::{AtomicU64, Ordering};

/// Solo de la CPU: es lo único que sirve para criptografía.
pub fn hardware() -> Option<u64> {
    if __cpuid(1).ecx & 1 << 30 == 0 {
        return None;
    }
    (0..10).find_map(|_| {
        let (value, valid): (u64, u8);
        // SAFETY: se acaba de comprobar que la instrucción existe.
        unsafe { asm!("rdrand {}", "setc {}", out(reg) value, out(reg_byte) valid, options(nomem, nostack)) };
        (valid != 0).then_some(value)
    })
}

/// Sin generador en la CPU, mezcla el contador de ciclos. Sirve para repartir
/// tablas, no para criptografía.
fn software() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    // SAFETY: todas las CPU de 64 bits tienen este contador.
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
