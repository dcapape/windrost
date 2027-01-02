//! What the libraries of the wifi cards have in common, whoever makes them: what they need of the
//! computer, what they remember of the network, and what is said of it to all of them.

#![no_std]

extern crate alloc;

pub mod air;
pub mod ccmp;
mod driver;
pub mod ends;
pub mod group;
pub mod network;
mod state;
pub mod tkip;
pub mod wide;

pub use driver::Driver;
pub use state::{Due, Joined, State};

/// The time, for whoever has to wait for a card.
pub trait Clock {
    /// In milliseconds, from any moment.
    fn now(&self) -> u64;
    /// The time between two questions, when so many milliseconds have already been waited.
    fn rest(&mut self, waited: u64);
    fn sleep(&mut self, milliseconds: u64);
}

/// What a card needs of the computer where it is.
pub trait Slot: Clock {
    /// One of its registers, counted from where they start.
    fn read(&mut self, register: u32) -> u32;
    /// Everything that has been stored has to be seen by the card before this.
    fn write(&mut self, register: u32, value: u32);
    /// Where the card sees the memory that they share. It is always among the first four gigabytes.
    fn address(&self) -> u32;
    /// A number of that memory, read at once and before anything that is read later.
    fn word(&mut self, at: usize) -> u32;
    fn set_word(&mut self, at: usize, value: u32);
    fn load(&mut self, at: usize, target: &mut [u8]);
    fn store(&mut self, at: usize, data: &[u8]);
}

/// The card does not answer: it has been taken out, or its bus has failed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gone;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure<E> {
    Bus(E),
    /// A model that is not known, or whose firmware is another one.
    Model(u32),
    /// The file is not a firmware, or is cut.
    File,
    /// It does not do what it is told, or does not say so.
    Silent,
    /// It answers something that does not fit.
    Nonsense,
    /// It does not want the firmware.
    Refused,
    /// Its own program has failed.
    Fallen,
    /// Its radio has been switched off with a switch of the computer.
    SwitchedOff,
}

impl<E> From<E> for Failure<E> {
    fn from(error: E) -> Self {
        Self::Bus(error)
    }
}

pub type Result<T, E> = core::result::Result<T, Failure<E>>;
