//! The network cards with a cable that computers have: those of Intel, from the PRO/1000 to the I226,
//! and those of Realtek, from the RTL8169 to the RTL8126.
//!
//! It does not depend on how they are reached: whoever uses it brings a [`Slot`].
//!
//! They interrupt when something arrives or when the cable is plugged in or out, and then they keep quiet
//! until [`Card::rearm`].

#![no_std]

extern crate alloc;

pub mod intel;
pub mod realtek;

use alloc::vec::Vec;

pub type Mac = [u8; 6];

/// What a card needs of the computer: its registers, its configuration in the PCI bus, and memory in a
/// row that both see.
pub trait Slot {
    fn read_byte(&self, register: u32) -> u8;
    fn read_half(&self, register: u32) -> u16;
    fn read(&self, register: u32) -> u32;
    fn write_byte(&self, register: u32, value: u8);
    fn write_half(&self, register: u32, value: u16);
    fn write(&self, register: u32, value: u32);
    /// Four bytes of its configuration.
    fn config(&self, at: u8) -> u32;
    fn pause(&self, microseconds: u64);

    /// Where the card sees the memory, which takes up [`MEMORY`] bytes and starts at a multiple of 4096.
    fn address(&self) -> u64;
    /// What it reads is not older than what was read before.
    fn word(&self, at: usize) -> u32;
    /// The card does not see it before what was written earlier.
    fn set_word(&self, at: usize, value: u32);
    fn load(&self, at: usize, target: &mut [u8]);
    fn store(&self, at: usize, data: &[u8]);
}

/// What is asked of a card that has started.
pub trait Card {
    fn mac(&self) -> Mac;
    /// Whether the cable leads somewhere.
    fn is_up(&self) -> bool;
    /// Copies into `target` the next received frame, if there is one.
    fn receive(&mut self, target: &mut Vec<u8>) -> bool;
    /// False if there was no room for it, and it is lost.
    fn send(&mut self, frame: &[u8]) -> bool;
    /// It may interrupt again. If something has arrived meanwhile, it does so right away.
    fn rearm(&self);
    /// It no longer interrupts nor touches the memory.
    fn stop(&mut self);
}

const BUFFER: usize = 2048;
const RECEIVE_COUNT: usize = 256;
const TRANSMIT_COUNT: usize = 64;
/// All of them have entries of the same size.
const ENTRY: usize = 16;

// Where each thing is in the memory.
const RECEIVE_ENTRIES: usize = 0;
const TRANSMIT_ENTRIES: usize = 4096;
const RECEIVED: usize = 2 * 4096;
const SENT: usize = RECEIVED + RECEIVE_COUNT * BUFFER;
pub const MEMORY: usize = SENT + TRANSMIT_COUNT * BUFFER;

/// The shortest frame, without its checksum. Some cards do not fill in those that are shorter, or they do
/// it wrong.
const SHORTEST: usize = 60;
const CHECKSUM: usize = 4;

/// Waits for something, looking every so often. Returns whether it has happened.
fn wait(slot: &impl Slot, times: u32, microseconds: u64, is_done: impl Fn() -> bool) -> bool {
    for _ in 0..times {
        if is_done() {
            return true;
        }
        slot.pause(microseconds);
    }
    is_done()
}

/// Leaves a frame where it is sent from, and returns how long it is now.
fn put(slot: &impl Slot, index: usize, frame: &[u8]) -> usize {
    let at = SENT + index * BUFFER;
    slot.store(at, frame);
    if frame.len() < SHORTEST {
        slot.store(at + frame.len(), &[0; SHORTEST][frame.len()..]);
    }
    frame.len().max(SHORTEST)
}

/// Copies what has arrived.
fn take(slot: &impl Slot, index: usize, length: usize, target: &mut Vec<u8>) {
    target.resize(length, 0);
    slot.load(RECEIVED + index * BUFFER, target);
}
