//! Random numbers, from the CPU if it can provide them, and if not, made here.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, _rdtsc};
use core::sync::atomic::{AtomicU64, Ordering};

/// From the CPU only: it is what cryptography demands.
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

/// The ChaCha20 permutation, of 20 rounds (RFC 8439, section 2.3).
fn permute(state: &mut [u32; 16]) {
    fn quarter(state: &mut [u32; 16], [a, b, c, d]: [usize; 4]) {
        for (x, y, z, turn) in [(a, b, d, 16), (c, d, b, 12), (a, b, d, 8), (c, d, b, 7)] {
            state[x] = state[x].wrapping_add(state[y]);
            state[z] = (state[z] ^ state[x]).rotate_left(turn);
        }
    }
    for _ in 0..10 {
        for i in 0..4 {
            quarter(state, [i, i + 4, i + 8, i + 12]);
        }
        for i in 0..4 {
            let at = |row: usize| row * 4 + (i + row) % 4;
            quarter(state, [at(0), at(1), at(2), at(3)]);
        }
    }
}

const CONSTANTS: [u32; 4] = [0x6170_7865, 0x3320_646E, 0x7962_2D32, 0x6B20_6574];

/// A block of the ChaCha20 stream. `place` is the counter and the nonce.
pub fn block(key: &[u64; 4], place: [u32; 4]) -> [u8; 64] {
    let mut start = [0; 16];
    start[..4].copy_from_slice(&CONSTANTS);
    for (index, word) in key.iter().enumerate() {
        start[4 + 2 * index] = *word as u32;
        start[5 + 2 * index] = (*word >> 32) as u32;
    }
    start[12..].copy_from_slice(&place);
    let mut state = start;
    permute(&mut state);
    let mut bytes = [0; 64];
    for (index, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        *chunk = state[index].wrapping_add(start[index]).to_le_bytes();
    }
    bytes
}

/// A key made from how long the CPU takes to do the same thing time after time, which changes with
/// its caches, its other work and the interrupts. Everything measured goes into a sponge, so
/// counting several times what does not vary does no harm.
fn measure() -> [u64; 4] {
    /// Even if each measurement only brought a quarter of a bit, twice what the key needs.
    const SAMPLES: usize = 2048;
    /// Words that take in measurements. The rest of the state never comes out.
    const RATE: usize = 8;
    let mut state = [0; 16];
    state[12..].copy_from_slice(&CONSTANTS);
    let mut scratch = [0_u8; 1024];
    // Where the stack is also differs from one program to another.
    state[15] ^= &raw const scratch as usize as u32;
    // SAFETY: all 64-bit CPUs have this counter.
    let clock = || unsafe { _rdtsc() };
    let mut before = clock();
    state[14] ^= (before >> 32) as u32;
    for sample in 0..SAMPLES {
        // It makes the CPU finish what it had half done, and in a virtual machine it goes out to
        // the host.
        let leaf = __cpuid(0).eax;
        let at = (before as usize ^ sample.wrapping_mul(61)) % scratch.len();
        // SAFETY: it is inside. Volatile, so that it is not optimized away.
        unsafe {
            let place = scratch.as_mut_ptr().add(at);
            place.write_volatile(place.read_volatile().wrapping_add(leaf as u8 | 1));
        }
        let now = clock();
        state[sample % RATE] ^= (now as u32).rotate_left(16) ^ now.wrapping_sub(before) as u32;
        before = now;
        if sample % RATE == RATE - 1 {
            permute(&mut state);
        }
    }
    // Without this, whoever knew the final state could go backwards.
    let kept: [u32; 8] = core::array::from_fn(|index| state[8 + index]);
    permute(&mut state);
    for (word, kept) in state[8..].iter_mut().zip(kept) {
        *word ^= kept;
    }
    core::array::from_fn(|i| state[2 * i] as u64 | (state[2 * i + 1] as u64) << 32)
}

/// The key of this program, or of the kernel. It is measured the first time.
fn key() -> [u64; 4] {
    static KEY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    let load = || KEY.each_ref().map(|word| word.load(Ordering::Acquire));
    if load().contains(&0) {
        // If several threads arrive at once, for each word the first one counts, and from there on
        // all of them see the same. There is no lock that a terminated thread could keep.
        for (word, new) in KEY.iter().zip(measure()) {
            let new = new.max(1);
            _ = word.compare_exchange(0, new, Ordering::AcqRel, Ordering::Acquire);
        }
    }
    load()
}

/// With no generator in the CPU: a ChaCha20 stream with a key that has been measured. It cannot be
/// predicted from what it has given, but how much chance there was in the measurements depends on
/// the machine and nobody has checked it: that is why TLS does not settle for it.
pub fn software(buffer: &mut [u8]) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let key = key();
    // Nobody else gets this number, so no block comes out twice.
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: all 64-bit CPUs have this counter.
    let clock = unsafe { _rdtsc() } as u32;
    for (index, chunk) in buffer.chunks_mut(64).enumerate() {
        let place = [index as u32, call as u32, (call >> 32) as u32, clock];
        chunk.copy_from_slice(&block(&key, place)[..chunk.len()]);
    }
}

pub fn next() -> u64 {
    let mut bytes = [0; 8];
    fill(&mut bytes);
    u64::from_le_bytes(bytes)
}

pub fn fill(buffer: &mut [u8]) {
    for at in (0..buffer.len()).step_by(8) {
        let end = buffer.len().min(at + 8);
        match hardware() {
            Some(value) => buffer[at..end].copy_from_slice(&value.to_le_bytes()[..end - at]),
            None => return software(&mut buffer[at..]),
        }
    }
}

/// A number below another one, which cannot be zero.
pub fn below(limit: u64) -> u64 {
    // The deviation is of one in 2^64 divided by the limit.
    (next() as u128 * limit as u128 >> 64) as u64
}
