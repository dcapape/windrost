//! The hubs: what there is in each of their ports, and how it is left ready to be spoken to. A USB 3 hub
//! is two at once, one for the fastest devices and another one for the rest, and each one is plugged in
//! on its own.

use crate::{Place, Speed, Talk, Wrong};

/// The class of its interface.
pub const CLASS: u8 = 9;

/// Requests to the hub itself and to one of its ports.
const TO_HUB: u8 = 0x20;
const TO_PORT: u8 = 0x23;
const OF_HUB: u8 = 0xA0;
const OF_PORT: u8 = 0xA3;
const GET_STATUS: u8 = 0;
const CLEAR: u8 = 1;
const SET: u8 = 3;
const GET_DESCRIPTOR: u8 = 6;
const SET_DEPTH: u8 = 12;

/// What is set or cleared in a port.
const ENABLED: u8 = 1;
const RESET: u8 = 4;
const POWER: u8 = 8;
/// What has changed is cleared with its bit from here on, in the order in which it is said.
const CHANGES: u8 = 16;
/// The last ones of USB 3 are somewhere else.
const FAST_CHANGES: [(u16, u8); 3] = [(1 << 5, 29), (1 << 6, 25), (1 << 7, 26)];

/// How a port is, and the first two of what may have changed.
const IS_CONNECTED: u16 = 1 << 0;
const IS_ENABLED: u16 = 1 << 1;
const IS_RESETTING: u16 = 1 << 4;
const IS_LOW: u16 = 1 << 9;
const IS_HIGH: u16 = 1 << 10;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hub {
    speed: Speed,
    /// How many ports it has.
    pub count: u8,
    /// What the controller has to know to share the time out: how long it takes to answer when it speaks
    /// to the slow ones.
    pub think: u8,
    /// In milliseconds, what it takes for its ports to have power.
    power_wait: u64,
}

impl Hub {
    /// Asks it what it is like. It has to have its configuration already.
    pub fn read<T: Talk>(talk: &mut T, speed: Speed, place: &Place) -> Result<Self, T::Error> {
        const USUAL: u8 = 0x29;
        const FAST: u8 = 0x2A;
        const LEAST: usize = 7;
        let (kind, size) = match speed {
            Speed::Super => (FAST, 12),
            _ => (USUAL, 9),
        };
        if speed == Speed::Super {
            // Without it, it does not know which part of the route is its own.
            let depth = place.depth() as u8;
            talk.control([TO_HUB, SET_DEPTH, depth, 0, 0, 0, 0, 0], &mut [])?;
        }
        let mut about = [0; 12];
        let request = [OF_HUB, GET_DESCRIPTOR, 0, kind, 0, 0, size, 0];
        let read = talk.control(request, &mut about[..size.into()])?;
        if read < LEAST || about[1] != kind || about[2] == 0 {
            return Err(Wrong::Nonsense.into());
        }
        Ok(Self {
            speed,
            count: about[2].min(Place::LAST_PORT),
            think: match speed {
                Speed::High => about[3] >> 5 & 0b11,
                _ => 0,
            },
            power_wait: u64::from(about[5]) * 2,
        })
    }

    /// Gives power to its ports.
    pub fn start<T: Talk>(&self, talk: &mut T) -> Result<(), T::Error> {
        /// Some say less than what they need.
        const LEAST: u64 = 100;
        for port in 1..=self.count {
            self.tell(talk, SET, POWER, port)?;
        }
        talk.sleep(self.power_wait.max(LEAST));
        Ok(())
    }

    /// Whether there is something in a port, and whether that has changed since the last time.
    pub fn look<T: Talk>(&self, talk: &mut T, port: u8) -> Result<(bool, bool), T::Error> {
        let (state, changes) = self.state(talk, port)?;
        self.forget(talk, port, changes)?;
        Ok((state & IS_CONNECTED != 0, changes & IS_CONNECTED != 0))
    }

    /// It has something to say of itself, such as that it has lost its own power. It goes on saying it
    /// until it is told that it is known.
    pub fn look_at_itself<T: Talk>(&self, talk: &mut T) -> Result<(), T::Error> {
        let mut state = [0; 4];
        talk.control([OF_HUB, GET_STATUS, 0, 0, 0, 0, 4, 0], &mut state)?;
        for which in 0..2 {
            if state[2] >> which & 1 != 0 {
                talk.control([TO_HUB, CLEAR, which, 0, 0, 0, 0, 0], &mut [])?;
            }
        }
        Ok(())
    }

    /// Leaves what there is in a port ready to be spoken to, and says how fast it goes.
    pub fn reset<T: Talk>(&self, talk: &mut T, port: u8) -> Result<Speed, T::Error> {
        const PATIENCE: u64 = 800;
        const STEP: u64 = 10;
        /// What the device needs to recover.
        const RECOVERS: u64 = 10;
        self.tell(talk, SET, RESET, port)?;
        let mut waited = 0;
        loop {
            talk.sleep(STEP);
            waited += STEP;
            let (state, changes) = self.state(talk, port)?;
            if state & IS_CONNECTED == 0 {
                self.forget(talk, port, changes & !IS_CONNECTED)?;
                return Err(Wrong::Gone.into());
            }
            if state & IS_RESETTING == 0 && state & IS_ENABLED != 0 {
                // If it has been unplugged meanwhile, that is still to be seen.
                self.forget(talk, port, changes & !IS_CONNECTED)?;
                talk.sleep(RECOVERS);
                return Ok(match self.speed {
                    Speed::Super => Speed::Super,
                    // It cannot go faster than its hub.
                    Speed::High if state & IS_HIGH != 0 => Speed::High,
                    _ if state & IS_LOW != 0 => Speed::Low,
                    _ => Speed::Full,
                });
            }
            if waited >= PATIENCE {
                self.forget(talk, port, changes & !IS_CONNECTED)?;
                return Err(Wrong::Silent.into());
            }
        }
    }

    /// What there is in a port no longer listens. One that has not been given a number would answer for
    /// the next one. The fastest ones are not asked in this way, and do not have that problem.
    pub fn silence<T: Talk>(&self, talk: &mut T, port: u8) -> Result<(), T::Error> {
        match self.speed {
            Speed::Super => Ok(()),
            _ => self.tell(talk, CLEAR, ENABLED, port),
        }
    }

    /// How a port is, and what has changed.
    fn state<T: Talk>(&self, talk: &mut T, port: u8) -> Result<(u16, u16), T::Error> {
        let mut state = [0; 4];
        let request = [OF_PORT, GET_STATUS, 0, 0, port, 0, 4, 0];
        if talk.control(request, &mut state)? < state.len() {
            return Err(Wrong::Nonsense.into());
        }
        let [a, b, c, d] = state;
        Ok((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
    }

    /// Tells it that what has changed is known: otherwise, it says it again and again.
    fn forget<T: Talk>(&self, talk: &mut T, port: u8, changes: u16) -> Result<(), T::Error> {
        for bit in 0..5 {
            if changes >> bit & 1 != 0 {
                self.tell(talk, CLEAR, CHANGES + bit, port)?;
            }
        }
        for (bit, which) in FAST_CHANGES {
            if self.speed == Speed::Super && changes & bit != 0 {
                self.tell(talk, CLEAR, which, port)?;
            }
        }
        Ok(())
    }

    fn tell<T: Talk>(&self, talk: &mut T, how: u8, what: u8, port: u8) -> Result<(), T::Error> {
        talk.control([TO_PORT, how, what, 0, port, 0, 0, 0], &mut [])?;
        Ok(())
    }
}
