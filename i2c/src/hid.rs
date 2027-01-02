//! HID over I2C: how one of those devices is found and started, and the reports that go back and forth.
//! What they mean is up to whoever uses it.

use crate::acpi::Place;
use crate::{Error, pair};
use alloc::vec;
use alloc::vec::Vec;

pub trait Bus {
    /// Writes to a device and then reads from it, without letting go of the bus in between.
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error>;
    fn pause(&mut self, ms: u64);
}

const DESCRIPTION: usize = 30;
const VERSION: u16 = 0x0100;

const RESET: u8 = 1;
const GET_REPORT: u8 = 2;
const SET_REPORT: u8 = 3;
const SET_POWER: u8 = 8;
const POWER_ON: u8 = 0;

/// What it has to say about how its reports are is never this long.
pub const MOST: usize = 4096;

/// The kinds of reports, as they are asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Input = 1,
    Output = 2,
    Feature = 3,
}

pub struct Link {
    pub address: u8,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// Whether the pin tells when it has something to say. If not, it has to be asked now and then.
    pub has_signal: bool,
    /// The registers of the orders and of what goes with them.
    command: u16,
    data: u16,
    /// As long as the longest one, with its length in front.
    report: Vec<u8>,
}

impl Link {
    /// Looks for it in the places where it may be and starts it. `signal` tells whether its pin is
    /// active, if it is known which one it is. Gives also how its reports are.
    pub fn start(
        bus: &mut impl Bus,
        place: &Place,
        mut signal: Option<impl FnMut() -> bool>,
    ) -> Result<(Self, Vec<u8>), Error> {
        let (address, description) = find(bus, place)?;
        let number = |at| pair(&description, at);
        let command = number(16).to_le_bytes();
        let order = |bus: &mut _, what, which| {
            Bus::exchange(
                bus,
                address,
                &[command[0], command[1], which, what],
                &mut [],
            )
        };
        order(bus, SET_POWER, POWER_ON)?;
        bus.pause(100);
        order(bus, RESET, 0)?;
        let has_signal = wait_for_reset(bus, address, signal.as_mut())?;

        let mut reports = vec![0; usize::from(number(4))];
        let longest = usize::from(number(10));
        if !(1..=MOST).contains(&reports.len()) {
            return Err(Error::Strange);
        }
        bus.exchange(address, &number(6).to_le_bytes(), &mut reports)?;
        let link = Self {
            address,
            vendor: number(20),
            product: number(22),
            version: number(24),
            has_signal,
            command: number(16),
            data: number(18),
            report: vec![0; longest],
        };
        Ok((link, reports))
    }

    /// Whether a report of that size fits in what it says that is the longest one.
    pub fn fits(&self, size: usize) -> bool {
        (2 + size..=MOST).contains(&self.report.len())
    }

    /// What it has to say, if there is anything: its number goes first, if they have one.
    pub fn read(&mut self, bus: &mut impl Bus) -> Result<Option<&[u8]>, Error> {
        if !self.fits(0) {
            return Err(Error::Strange);
        }
        bus.exchange(self.address, &[], &mut self.report)?;
        let length = usize::from(pair(&self.report, 0));
        match length {
            0 => Ok(None),
            2.. if length <= self.report.len() => Ok(Some(&self.report[2..length])),
            _ => Err(Error::Strange),
        }
    }

    /// Writes one. `id` is its number, if they have one, and it is not in `value`.
    pub fn set(
        &self,
        bus: &mut impl Bus,
        kind: Kind,
        id: Option<u8>,
        value: &[u8],
    ) -> Result<(), Error> {
        let mut order = self.order(SET_REPORT, kind, id);
        let length = 2 + usize::from(id.is_some()) + value.len();
        order.extend((length as u16).to_le_bytes());
        order.extend(id);
        order.extend(value);
        bus.exchange(self.address, &order, &mut [])
    }

    /// Asks for one of at most that size, which comes with its number if they have one.
    pub fn get(
        &self,
        bus: &mut impl Bus,
        kind: Kind,
        id: Option<u8>,
        size: usize,
    ) -> Result<Vec<u8>, Error> {
        let order = self.order(GET_REPORT, kind, id);
        let mut answer = vec![0; 2 + size.min(MOST)];
        bus.exchange(self.address, &order, &mut answer)?;
        let length = usize::from(pair(&answer, 0));
        if !(2..=answer.len()).contains(&length) {
            return Err(Error::Strange);
        }
        answer.truncate(length);
        answer.drain(..2);
        Ok(answer)
    }

    fn order(&self, what: u8, kind: Kind, id: Option<u8>) -> Vec<u8> {
        /// From here on, the number of the report does not fit and goes behind.
        const LARGE: u8 = 15;
        let number = id.unwrap_or(0);
        let mut order = self.command.to_le_bytes().to_vec();
        order.extend([(kind as u8) << 4 | number.min(LARGE), what]);
        if number >= LARGE {
            order.push(number);
        }
        order.extend(self.data.to_le_bytes());
        order
    }
}

/// Its address, and its description.
fn find(bus: &mut impl Bus, place: &Place) -> Result<(u8, [u8; DESCRIPTION]), Error> {
    /// The first time it may be asleep, and that wakes it up.
    const TIMES: usize = 3;
    let mut error = Error::NoAnswer;
    for _ in 0..TIMES {
        for (which, &address) in place.addresses.iter().enumerate() {
            // The tables give both in the same order, so the first one is nearly always the good one.
            let registers = place.descriptions.iter().cycle().skip(which);
            for register in registers.take(place.descriptions.len()) {
                let mut all = [0; DESCRIPTION];
                match bus.exchange(address, &register.to_le_bytes(), &mut all) {
                    Ok(()) if pair(&all, 0) == DESCRIPTION as u16 && pair(&all, 2) == VERSION => {
                        return Ok((address, all));
                    }
                    Ok(()) => error = Error::Strange,
                    // It will not be there with another register either.
                    Err(Error::NoAnswer) => break,
                    Err(other) => return Err(other),
                }
            }
        }
        bus.pause(20);
    }
    Err(error)
}

/// When it has finished it gives two zeros. Returns whether the pin has told so, and has then gone back
/// to its place: it is the way to know that it is that one.
fn wait_for_reset(
    bus: &mut impl Bus,
    address: u8,
    mut signal: Option<&mut impl FnMut() -> bool>,
) -> Result<bool, Error> {
    const STEP: u64 = 10;
    /// The specification gives it five seconds, and none takes even one.
    const TURNS: usize = 100;
    let mut is_active = || signal.as_mut().is_some_and(|signal| signal());
    /// The pin may have been active from before, and then it is asked too soon.
    const ATTEMPTS: usize = 5;
    let mut result = Err(Error::Strange);
    for _ in 0..ATTEMPTS {
        let mut has_told = false;
        for _ in 0..TURNS {
            bus.pause(STEP);
            has_told = is_active();
            if has_told {
                break;
            }
        }
        // Without the pin it has had more than enough time.
        let mut answer = [0xFF; 2];
        match bus.exchange(address, &[], &mut answer) {
            Ok(()) if answer == [0; 2] => {
                bus.pause(STEP);
                return Ok(has_told && !is_active());
            }
            Ok(()) => {}
            Err(error) => result = Err(error),
        }
        bus.pause(STEP * 10);
    }
    result
}
