//! The I2C controller, which is the same in many processors: DesignWare. Without interrupts, since each
//! exchange lasts a millisecond at most.

use crate::Error;
use crate::hid::Bus;

/// The registers of the controller, and time.
pub trait Chip {
    fn read(&mut self, register: u32) -> u32;
    fn write(&mut self, register: u32, value: u32);
    /// Waits for something to happen, up to a time in milliseconds. Returns whether it has.
    fn wait(&mut self, ms: u64, is_done: impl FnMut(&mut Self) -> bool) -> bool;
}

const CONTROL: u32 = 0x00;
const TARGET: u32 = 0x04;
const DATA: u32 = 0x10;
const HIGH_COUNT: u32 = 0x1C;
const LOW_COUNT: u32 = 0x20;
const INTERRUPT_MASK: u32 = 0x30;
const HAPPENED: u32 = 0x34;
const RECEIVE_LEVEL: u32 = 0x38;
const TRANSMIT_LEVEL: u32 = 0x3C;
const CLEAR: u32 = 0x40;
const ENABLE: u32 = 0x6C;
const STATUS: u32 = 0x70;
const TO_SEND: u32 = 0x74;
const RECEIVED: u32 = 0x78;
const DATA_HOLD: u32 = 0x7C;
const IS_ENABLED: u32 = 0x9C;
const PARAMETERS: u32 = 0xF4;
const KIND: u32 = 0xFC;

/// How many bytes its registers take up.
pub const SIZE: u64 = 0x100;

const DESIGNWARE: u32 = 0x4457_0140;

/// It is the one that starts, at up to 400 kHz, and it can turn from writing to reading.
const MASTER: u32 = 1 | 1 << 6;
const FAST: u32 = 2 << 1;
const RESTART_ENABLED: u32 = 1 << 5;

const READ: u32 = 1 << 8;
const STOP: u32 = 1 << 9;
const RESTART: u32 = 1 << 10;

const ABORTED: u32 = 1 << 6;
const STOPPED: u32 = 1 << 9;
const ACTIVE: u32 = 1;

/// How many cycles of its clock the line is up and down for in each bit, a little longer than the bus
/// asks for, and how long what is sent is held. With a slower clock, the bus is only slower.
#[derive(Clone, Copy)]
pub struct Pace {
    high: u32,
    low: u32,
    hold: u32,
}

impl Pace {
    /// 150 MHz.
    pub const AMD: Self = Self {
        high: 135,
        low: 240,
        hold: 45,
    };
    /// 216 MHz the fastest ones, and 120 the slowest.
    pub const INTEL: Self = Self {
        high: 200,
        low: 350,
        hold: 65,
    };
}

/// How long it is waited for each byte. A device may take a while.
const PATIENCE: u64 = 50;

pub struct Controller<C> {
    chip: C,
    /// How many orders and how many bytes fit in it.
    orders: usize,
    bytes: usize,
}

impl<C: Chip> Controller<C> {
    pub fn is_there(chip: &mut C) -> bool {
        chip.read(KIND) == DESIGNWARE
    }

    pub fn new(mut chip: C, pace: Pace) -> Result<Self, Error> {
        if !Self::is_there(&mut chip) {
            return Err(Error::NotTheController(chip.read(KIND)));
        }
        let parameters = chip.read(PARAMETERS);
        // The old ones do not say it.
        let depth = |shift: u32| match parameters >> shift & 0xFF {
            0 => 8,
            most => most as usize + 1,
        };
        let mut controller = Self {
            orders: depth(16),
            bytes: depth(8),
            chip,
        };
        controller.enable(false)?;
        let chip = &mut controller.chip;
        chip.write(INTERRUPT_MASK, 0);
        chip.write(CONTROL, MASTER | FAST | RESTART_ENABLED);
        chip.write(HIGH_COUNT, pace.high);
        chip.write(LOW_COUNT, pace.low);
        // Only to the ones that the firmware has left without it, which then have one cycle at most.
        if chip.read(DATA_HOLD) & 0xFFFF <= 1 {
            chip.write(DATA_HOLD, pace.hold);
        }
        chip.write(RECEIVE_LEVEL, 0);
        chip.write(TRANSMIT_LEVEL, 0);
        Ok(controller)
    }

    fn enable(&mut self, enabled: bool) -> Result<(), Error> {
        self.chip.write(ENABLE, enabled.into());
        let is_done = |chip: &mut C| (chip.read(IS_ENABLED) & 1 != 0) == enabled;
        match self.chip.wait(PATIENCE, is_done) {
            true => Ok(()),
            false => Err(Error::Busy),
        }
    }

    fn talk(&mut self, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        let total = sent.len() + received.len();
        let (mut ordered, mut read) = (0, 0);
        while ordered < total || read < received.len() {
            // What has been asked for and has not come yet also has to fit.
            let may_order = ordered < total
                && (ordered < sent.len() || ordered - sent.len() - read < self.bytes);
            let orders = self.orders as u32;
            let has_failed = |chip: &mut C| chip.read(HAPPENED) & ABORTED != 0;
            let is_ready = |chip: &mut C| {
                has_failed(chip)
                    || chip.read(RECEIVED) != 0
                    || may_order && chip.read(TO_SEND) < orders
            };
            if !self.chip.wait(PATIENCE, is_ready) {
                return Err(Error::TimedOut);
            }
            if has_failed(&mut self.chip) {
                return Err(Error::NoAnswer);
            }
            if self.chip.read(RECEIVED) != 0 {
                let byte = self.chip.read(DATA) as u8;
                *received.get_mut(read).ok_or(Error::Strange)? = byte;
                read += 1;
            } else {
                let mut order = match sent.get(ordered) {
                    Some(&byte) => byte.into(),
                    None if ordered == sent.len() && ordered != 0 => READ | RESTART,
                    None => READ,
                };
                ordered += 1;
                if ordered == total {
                    order |= STOP;
                }
                self.chip.write(DATA, order);
            }
        }
        let is_over = |chip: &mut C| chip.read(HAPPENED) & (STOPPED | ABORTED) != 0;
        if !self.chip.wait(PATIENCE, is_over) {
            return Err(Error::TimedOut);
        }
        match self.chip.read(HAPPENED) & ABORTED {
            0 => Ok(()),
            _ => Err(Error::NoAnswer),
        }
    }
}

impl<C: Chip> Bus for Controller<C> {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        if sent.is_empty() && received.is_empty() {
            return Ok(());
        }
        let is_idle = |chip: &mut C| chip.read(STATUS) & ACTIVE == 0;
        if !self.chip.wait(PATIENCE, is_idle) {
            return Err(Error::Busy);
        }
        self.enable(false)?;
        self.chip.write(TARGET, address.into());
        self.chip.read(CLEAR);
        self.enable(true)?;
        let result = self.talk(sent, received);
        // Whatever was left halfway is thrown away.
        self.enable(false).and(result)
    }

    fn pause(&mut self, ms: u64) {
        self.chip.wait(ms, |_| false);
    }
}
