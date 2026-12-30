//! HID over I2C: how a touchpad is started and how what it says is read.

use crate::acpi::Place;
use crate::report::{Mouse, Movement};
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
const SET_POWER: u8 = 8;
const POWER_ON: u8 = 0;

/// What it has to say about how its reports are is never this long.
const MOST: usize = 4096;

pub struct Panel {
    pub address: u8,
    pub vendor: u16,
    pub product: u16,
    /// Whether the pin tells when it has something to say. If not, it has to be asked now and then.
    pub has_signal: bool,
    mouse: Mouse,
    report: Vec<u8>,
}

impl Panel {
    /// Looks for it in the places where it may be and starts it. `signal` tells whether its pin is
    /// active, if it is known which one it is.
    pub fn start(
        bus: &mut impl Bus,
        place: &Place,
        mut signal: Option<impl FnMut() -> bool>,
    ) -> Result<Self, Error> {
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
        if !(1..=MOST).contains(&reports.len()) {
            return Err(Error::Strange);
        }
        bus.exchange(address, &number(6).to_le_bytes(), &mut reports)?;
        let mouse = Mouse::find(&reports).ok_or(Error::NotAMouse)?;
        let longest = usize::from(number(10));
        if !(2 + mouse.size()..=MOST).contains(&longest) {
            return Err(Error::Strange);
        }
        Ok(Self {
            address,
            vendor: number(20),
            product: number(22),
            has_signal,
            mouse,
            report: vec![0; longest],
        })
    }

    /// What it has to say, if there is anything.
    pub fn read(&mut self, bus: &mut impl Bus) -> Result<Option<Movement>, Error> {
        bus.exchange(self.address, &[], &mut self.report)?;
        let length = usize::from(pair(&self.report, 0));
        match length {
            0 => Ok(None),
            2.. if length <= self.report.len() => Ok(self.mouse.read(&self.report[2..length])),
            _ => Err(Error::Strange),
        }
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
