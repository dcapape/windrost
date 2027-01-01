//! What USB is like whatever the controller: where each device is plugged in, and the hubs. Based on
//! the public specifications (Universal Serial Bus, revisions 2.0 and 3.2, chapters 10 and 11).

#![no_std]

extern crate alloc;

pub mod configuration;
pub mod hid;
pub mod hub;
pub mod msos;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Speed {
    Full = 1,
    Low = 2,
    High = 3,
    Super = 4,
}

impl Speed {
    /// Whether, behind a fast hub, the hub has to speak to it in its own way.
    pub fn is_slow(self) -> bool {
        matches!(self, Self::Low | Self::Full)
    }
}

/// What goes wrong with a device that does answer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wrong {
    /// What it says of itself does not make sense.
    Nonsense,
    /// It does not do what it is told.
    Silent,
    /// What was plugged into it is no longer there.
    Gone,
}

/// How a device is spoken to.
pub trait Talk {
    type Error: From<Wrong>;
    /// Through its control endpoint. The direction and the size are in the request itself. Returns how
    /// many bytes there have been.
    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Self::Error>;
    fn sleep(&mut self, milliseconds: u64);
}

/// The hub that speaks to a slow device: how the controller knows it, and in which of its ports it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Translator {
    pub slot: u8,
    pub port: u8,
}

/// Where something is plugged in.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place {
    /// The port of the computer, from one.
    pub port: u8,
    /// The port of each of the hubs on the way, from one and with four bits each. The first one is that
    /// of the hub that is plugged into the computer.
    pub route: u32,
    /// Who would speak to it if it were slow.
    pub translator: Option<Translator>,
}

impl Place {
    const BITS: u32 = 4;
    /// How many hubs there can be in a row.
    const DEEPEST: u32 = 5;
    /// The last port of a hub that can be said.
    pub const LAST_PORT: u8 = 15;

    pub fn of_computer(port: u8) -> Self {
        Self {
            port,
            route: 0,
            translator: None,
        }
    }

    /// How many hubs there are on the way.
    pub fn depth(&self) -> u32 {
        (u32::BITS - self.route.leading_zeros()).div_ceil(Self::BITS)
    }

    /// In a port of the hub that is here, which the controller knows by that slot. `None` if it is too
    /// far away.
    pub fn inside(&self, port: u8, slot: u8, speed: Speed) -> Option<Self> {
        let depth = self.depth();
        if depth == Self::DEEPEST || !(1..=Self::LAST_PORT).contains(&port) {
            return None;
        }
        Some(Self {
            port: self.port,
            route: self.route | u32::from(port) << (depth * Self::BITS),
            translator: match speed {
                Speed::High => Some(Translator { slot, port }),
                // Behind a slow hub, whoever speaks to the hub also speaks to what it has.
                _ => self.translator,
            },
        })
    }

    pub fn is_same(&self, other: &Self) -> bool {
        (self.port, self.route) == (other.port, other.route)
    }

    /// Whether it is in a hub that is there, or in one plugged into it.
    pub fn is_behind(&self, hub: &Self) -> bool {
        let depth = hub.depth();
        let known = (1 << (depth * Self::BITS)) - 1;
        self.port == hub.port && self.depth() > depth && self.route & known == hub.route
    }

    /// The port of the last hub where it is, and where that hub is. `None` in the computer itself.
    pub fn hub(&self) -> Option<(Self, u8)> {
        let last = self.depth().checked_sub(1)? * Self::BITS;
        let hub = Self {
            route: self.route & ((1 << last) - 1),
            ..*self
        };
        Some((hub, (self.route >> last) as u8))
    }
}

impl core::fmt::Display for Place {
    /// As in `3.1.4`: port 4 of the hub that is in port 1 of the one that is in port 3.
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        write!(f, "{}", self.port)?;
        (0..self.depth()).try_for_each(|at| write!(f, ".{}", self.route >> (at * Self::BITS) & 0xF))
    }
}
