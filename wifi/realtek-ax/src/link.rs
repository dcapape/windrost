//! What the chip needs of the way through which it is reached. There are two, PCI Express and USB,
//! and they differ in how they are prepared and in how things go and come; what is said to the chip is
//! the same.

use crate::{Model, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Pci,
    Usb,
}

/// Where what is sent waits, with the number that the guide gives to each one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Queue {
    Usual = 0,
    Background = 1,
    Video = 2,
    Voice = 3,
    Management = 8,
    /// Its program and the orders for it.
    Orders = 12,
}

pub trait Link: Clock {
    type Error;
    const WAY: Way;

    fn read_byte(&mut self, register: u32) -> Result<u8, Self::Error>;
    fn read_half(&mut self, register: u32) -> Result<u16, Self::Error>;
    fn read(&mut self, register: u32) -> Result<u32, Self::Error>;
    fn write_byte(&mut self, register: u32, value: u8) -> Result<(), Self::Error>;
    fn write_half(&mut self, register: u32, value: u16) -> Result<(), Self::Error>;
    fn write(&mut self, register: u32, value: u32) -> Result<(), Self::Error>;

    /// Whether it goes at the speed of USB 3.
    fn is_super(&self) -> bool {
        false
    }

    /// If its port can go faster, tells the chip to go away and to come back as something faster. Says
    /// whether it has done it.
    fn speed_up(&mut self, _model: Model) -> Result<bool, Self::Error> {
        Ok(false)
    }

    /// What its way needs once the chip has power and before it has its program. What was going and
    /// coming no longer matters.
    fn prepare(&mut self, model: Model, cut: u8) -> Result<(), Self::Error>;
    /// What its way needs once the program works and the queues are ready.
    fn open(&mut self, model: Model) -> Result<(), Self::Error>;
    /// Nothing else goes or comes. After this the chip can lose its power.
    fn close(&mut self) -> Result<(), Self::Error>;

    /// Sends something with what the chip has to know of it before it. If there is no room for a long
    /// time, it is lost.
    fn send(&mut self, queue: Queue, before: &[u8], data: &[u8]) -> Result<(), Self::Error>;
    /// The next thing that has arrived, if there is any. There may be several in a row.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Waits for so many microseconds, at least.
    fn pause(&mut self, microseconds: u32) -> Result<(), Self::Error>;
}
