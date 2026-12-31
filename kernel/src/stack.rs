//! Thread stacks. Below each one there is an unmapped area: on overflow, the CPU raises a fault
//! instead of overwriting someone else's memory.

use crate::memory::paging::{NO_EXECUTE, WRITE};
use crate::memory::{OutOfMemory, PAGE_SIZE, STACKS_BASE, paging};
use crate::sync::SpinLock;
use alloc::vec::Vec;

const SIZE: u64 = 32 * 1024;
const GUARD: u64 = 32 * 1024;
pub const STRIDE: u64 = GUARD + SIZE;
const REGION: u64 = 1 << 39;

struct Slots {
    next: u64,
    free: Vec<u64>,
}

static SLOTS: SpinLock<Slots> = SpinLock::new(Slots {
    next: 0,
    free: Vec::new(),
});

pub struct KernelStack {
    slot: u64,
}

impl KernelStack {
    pub fn new() -> Result<Self, OutOfMemory> {
        let slot = {
            let mut slots = SLOTS.lock();
            match slots.free.pop() {
                Some(slot) => slot,
                None if slots.next < REGION / STRIDE => {
                    slots.next += 1;
                    slots.next - 1
                }
                None => return Err(OutOfMemory),
            }
        };
        // If it fails halfway, `drop` frees the pages already mapped.
        let stack = Self { slot };
        for page in stack.pages() {
            paging::map_new(paging::current_root(), page, WRITE | NO_EXECUTE)?;
        }
        Ok(stack)
    }

    pub fn top(&self) -> u64 {
        STACKS_BASE + (self.slot + 1) * STRIDE
    }

    pub fn bottom(&self) -> u64 {
        self.top() - SIZE
    }

    fn pages(&self) -> impl Iterator<Item = u64> + use<> {
        (self.top() - SIZE..self.top()).step_by(PAGE_SIZE as usize)
    }
}

impl Drop for KernelStack {
    fn drop(&mut self) {
        // SAFETY: the thread has finished; nobody uses its stack any more.
        unsafe { paging::release(paging::current_root(), self.top() - SIZE..self.top()) };
        SLOTS.lock().free.push(self.slot);
    }
}

/// Does the address fall in the unmapped area of some stack?
pub fn is_guard(address: u64) -> bool {
    (STACKS_BASE..STACKS_BASE + REGION).contains(&address)
        && (address - STACKS_BASE) % STRIDE < GUARD
}
