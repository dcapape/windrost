//! What the sound cards have in common. Each one has a buffer that it goes round while it sounds,
//! and another one while it records.

use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::time;
use core::hint::spin_loop;

/// Left and right.
pub type Frame = [i16; 2];

pub const RATE: u32 = 48_000;
/// Pages of a buffer, and pieces it is given to the card in.
pub const PAGES: usize = 16;
/// Frames in a buffer: about a third of a second.
pub const FRAMES: usize = PAGES * PAGE_SIZE as usize / size_of::<Frame>();

pub enum Failure {
    NoMemory,
    /// It does not answer as it should, or has no output.
    Broken(&'static str),
}

impl From<OutOfMemory> for Failure {
    fn from(_: OutOfMemory) -> Self {
        Self::NoMemory
    }
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

/// Waits for the card to do something, which usually takes it microseconds.
pub fn wait(what: &'static str, done: impl Fn() -> bool) -> Result {
    const PATIENCE: i64 = 1_000_000; // 100 ms
    let start = time::uptime();
    while !done() {
        if time::uptime() - start > PATIENCE {
            return Err(Failure::Broken(what));
        }
        spin_loop();
    }
    Ok(())
}

pub trait Card: Send {
    fn name(&self) -> &'static str;

    /// Starts to sound from the beginning of the buffer.
    fn play(&self) -> Result;
    fn stop(&self);
    /// The frame of the buffer that is sounding.
    fn position(&self) -> usize;
    /// Leaves a frame in its place in the buffer.
    fn put(&self, index: usize, frame: Frame);

    fn can_record(&self) -> bool;
    /// Starts to record from the beginning of its buffer.
    fn record(&self) -> Result;
    fn stop_recording(&self);
    /// The frame of the buffer that is being recorded.
    fn recorded(&self) -> usize;
    fn take(&self, index: usize) -> Frame;
}
