//! HID over I2C: how a touchpad is started and how what it says is read.

use crate::acpi::Place;
use crate::fingers::Fingers;
use crate::report::{Description, Mouse, Movement};
use crate::touch::Touch;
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
const SET_REPORT: u8 = 3;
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
    mouse: Option<Mouse>,
    /// What it does in its finger mode, if it has gone into it.
    touch: Option<(Touch, Fingers)>,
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
        let reports = Description::read(&reports);
        let mouse = Mouse::find_in(&reports);
        let longest = usize::from(number(10));
        let fits = |size: usize| (2 + size..=MOST).contains(&longest);
        // As a mouse it only sees one finger. If it does not go into the other mode, it stays like that.
        let touch = Touch::find(&reports).filter(|touch| fits(touch.size()));
        let touch = touch.filter(|touch| {
            let mut orders = touch.orders.iter();
            orders.all(|(id, data)| {
                let order = set_feature(number(16), number(18), *id, data);
                bus.exchange(address, &order, &mut []).is_ok()
            })
        });
        let touch = touch.map(|touch| {
            let fingers = Fingers::new(touch.area(), !touch.has_right_button());
            (touch, fingers)
        });
        match &mouse {
            None if touch.is_none() => return Err(Error::NotAMouse),
            Some(mouse) if !fits(mouse.size()) => return Err(Error::Strange),
            _ => {}
        }
        Ok(Self {
            address,
            vendor: number(20),
            product: number(22),
            has_signal,
            mouse,
            touch,
            report: vec![0; longest],
        })
    }

    /// Whether it tells about each finger.
    pub fn has_fingers(&self) -> bool {
        self.touch.is_some()
    }

    /// Something that it said before may mean something only now: the time is in milliseconds.
    pub fn wait(&mut self, now: u64) -> Option<Movement> {
        self.touch.as_mut()?.1.wait(now)
    }

    /// What it has to say, if there is anything, which may mean several things or none.
    pub fn read(&mut self, bus: &mut impl Bus, now: u64) -> Result<Option<Vec<Movement>>, Error> {
        bus.exchange(self.address, &[], &mut self.report)?;
        let length = usize::from(pair(&self.report, 0));
        match length {
            0 => Ok(None),
            2.. if length <= self.report.len() => Ok(Some(self.understand(length, now))),
            _ => Err(Error::Strange),
        }
    }

    fn understand(&mut self, length: usize, now: u64) -> Vec<Movement> {
        let report = &self.report[2..length];
        match &mut self.touch {
            Some((touch, fingers)) if touch.is_its(report) => match touch.read(report) {
                Some(frame) => fingers.follow(frame.fingers, frame.buttons, now),
                None => Vec::new(),
            },
            _ => {
                let mouse = self.mouse.as_ref();
                mouse
                    .and_then(|mouse| mouse.read(report))
                    .into_iter()
                    .collect()
            }
        }
    }
}

/// What has to be written to change one of the things that it is told to be.
fn set_feature(command: u16, data: u16, id: Option<u8>, value: &[u8]) -> Vec<u8> {
    const FEATURE: u8 = 3 << 4;
    /// From here on, the number of the report does not fit and goes behind.
    const LARGE: u8 = 15;
    let number = id.unwrap_or(0);
    let mut order = command.to_le_bytes().to_vec();
    order.extend([FEATURE | number.min(LARGE), SET_REPORT]);
    if number >= LARGE {
        order.push(number);
    }
    order.extend(data.to_le_bytes());
    let length = 2 + usize::from(id.is_some()) + value.len();
    order.extend((length as u16).to_le_bytes());
    order.extend(id);
    order.extend(value);
    order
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
