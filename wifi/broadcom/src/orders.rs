//! What the chip can be told and asked, whatever the way. Each order has a number, and most of them are
//! under only two of them, with a name.

use crate::{Failure, Result};
use alloc::vec::Vec;
use wifi_card::Clock;

/// What the chip has answered, or the number of its error.
pub(crate) type Answer = core::result::Result<Vec<u8>, i32>;

/// The chip does not know that order.
pub(crate) const UNKNOWN: i32 = -23;

/// What comes from the chip without being asked.
pub(crate) enum Came {
    /// Something that has happened to it, as an Ethernet frame.
    News(Vec<u8>),
    /// An Ethernet frame of the network.
    Frame(Vec<u8>),
}

/// The way there is to the chip.
pub(crate) trait Carrier: Clock {
    type Error;
    /// Gives it an order and waits for its answer, which has at most `size` bytes.
    fn ask(
        &mut self,
        number: u32,
        is_change: bool,
        data: &[u8],
        size: usize,
    ) -> Result<Answer, Self::Error>;
    /// Sends an Ethernet frame. If there is no room for more, it is lost.
    fn send(&mut self, frame: &[u8], priority: u8) -> Result<(), Self::Error>;
    /// Looks at what has come, and says whether there was anything.
    fn look(&mut self) -> Result<bool, Self::Error>;
    /// The next thing of what has already come.
    fn next(&mut self) -> Option<Came>;
    /// Whether there is some message about keys that has not gone out yet.
    fn has_keys_to_send(&self) -> bool;
    /// Whether everything has gone out.
    fn is_idle(&self) -> bool;
}

pub(crate) mod number {
    pub const DIALECT: u32 = 1;
    pub const UP: u32 = 2;
    pub const DOWN: u32 = 3;
    pub const IS_IN_NETWORKS: u32 = 20;
    pub const NAME: u32 = 26;
    pub const SEARCH: u32 = 50;
    pub const LEAVE: u32 = 52;
    pub const SAVE_POWER: u32 = 86;
    pub const SIGNAL: u32 = 127;
    pub const SEARCH_TIME: u32 = 185;
    pub const SEARCH_TIME_OUT: u32 = 187;
    pub const FAST_FRAMES: u32 = 219;
    pub const LISTEN_TIME: u32 = 258;
    pub const GET: u32 = 262;
    pub const SET: u32 = 263;
}

fn named(name: &str, data: &[u8]) -> Vec<u8> {
    let mut all = Vec::from(name.as_bytes());
    all.push(0);
    all.extend(data);
    all
}

/// The orders, as they are used.
pub(crate) trait Orders: Carrier {
    /// Changes something that has a number, and says whether it has wanted to.
    fn change(&mut self, number: u32, data: &[u8]) -> Result<Answer, Self::Error> {
        self.ask(number, true, data, data.len())
    }

    /// The same, but it has to want.
    fn must(&mut self, number: u32, value: u32) -> Result<(), Self::Error> {
        self.change(number, &value.to_le_bytes())?
            .map(|_| ())
            .map_err(|_| Failure::Refused)
    }

    fn set(&mut self, name: &str, data: &[u8]) -> Result<Answer, Self::Error> {
        self.change(number::SET, &named(name, data))
    }

    fn set_number(&mut self, name: &str, value: u32) -> Result<Answer, Self::Error> {
        self.set(name, &value.to_le_bytes())
    }

    fn must_set(&mut self, name: &str, data: &[u8]) -> Result<(), Self::Error> {
        self.set(name, data)?
            .map(|_| ())
            .map_err(|_| Failure::Refused)
    }

    /// Asks for something that has a name, giving it something to know what.
    fn get(&mut self, name: &str, given: &[u8], size: usize) -> Result<Answer, Self::Error> {
        let given = named(name, given);
        let size = size.max(given.len());
        self.ask(number::GET, false, &given, size)
    }

    fn get_number(
        &mut self,
        name: &str,
        given: u32,
    ) -> Result<core::result::Result<u32, i32>, Self::Error> {
        let answer = self.get(name, &given.to_le_bytes(), 4)?;
        Ok(answer.map(|data| word(&data, 0).unwrap_or_default()))
    }
}

impl<C: Carrier> Orders for C {}

pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

pub(crate) fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}
