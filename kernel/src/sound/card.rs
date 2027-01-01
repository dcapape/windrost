//! What the sound cards have in common. Each one has a buffer that it goes round while it sounds,
//! and another one while it records.

use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::time;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicI64, Ordering::Relaxed};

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
    /// Its number on the PCI bus. None if there is no card behind it.
    fn device(&self) -> Option<u32>;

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

/// What takes the place of a card that has been disabled: it only keeps the time, so that whoever was
/// already sounding or recording does not wait for ever. Nothing is heard, and silence is recorded.
#[derive(Default)]
pub struct Silence {
    sounding: AtomicI64,
    recording: AtomicI64,
}

/// The frame where something that started then is.
fn since(start: &AtomicI64) -> usize {
    const UNITS: u64 = 10_000_000;
    let passed = (time::uptime() - start.load(Relaxed)).max(0) as u64;
    // In two parts, so that it fits however long it lasts.
    let frames = passed / UNITS * u64::from(RATE) + passed % UNITS * u64::from(RATE) / UNITS;
    (frames % FRAMES as u64) as usize
}

impl Card for Silence {
    fn name(&self) -> &'static str {
        ""
    }

    fn device(&self) -> Option<u32> {
        None
    }

    fn play(&self) -> Result {
        self.sounding.store(time::uptime(), Relaxed);
        Ok(())
    }

    fn stop(&self) {}

    fn position(&self) -> usize {
        since(&self.sounding)
    }

    fn put(&self, _: usize, _: Frame) {}

    fn can_record(&self) -> bool {
        false
    }

    fn record(&self) -> Result {
        self.recording.store(time::uptime(), Relaxed);
        Ok(())
    }

    fn stop_recording(&self) {}

    fn recorded(&self) -> usize {
        since(&self.recording)
    }

    fn take(&self, _: usize) -> Frame {
        [0; 2]
    }
}
