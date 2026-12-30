//! The I2C controllers of the AMD processors, which the devices inside a laptop hang from. Each one is
//! for whoever opens it first: they do not share them.

use crate::device::{self, Registers};
use crate::println;
use crate::sync::Mutex;
use ::i2c::Error;
use ::i2c::controller::{self, Chip, Controller};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub struct Mapped(Registers);

impl Chip for Mapped {
    fn read(&mut self, register: u32) -> u32 {
        self.0.read(register.into())
    }

    fn write(&mut self, register: u32, value: u32) {
        self.0.write(register.into(), value);
    }

    fn wait(&mut self, ms: u64, mut is_done: impl FnMut(&mut Self) -> bool) -> bool {
        device::wait(ms, || is_done(self))
    }
}

/// The one whose registers are at that physical address.
pub fn open(controller: u64) -> Result<Controller<Mapped>, Error> {
    static TAKEN: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    {
        let mut taken = TAKEN.lock();
        if taken.contains(&controller) {
            return Err(Error::Busy);
        }
        taken.push(controller);
    }
    // Without memory for it there is no controller either.
    let registers = Registers::map_at(controller, controller::SIZE).map_err(|_| Error::Busy)?;
    let mut chip = Mapped(registers);
    if !Controller::is_there(&mut chip) {
        turn_on(controller)?;
    }
    Controller::new(chip)
}

/// The firmware may leave the controller turned off. It is turned on as its own code does, which is
/// the same in all these processors.
fn turn_on(controller: u64) -> Result<(), Error> {
    /// The controllers, one after another, and which one the first one is among those that can be
    /// turned off, with two bytes for each one.
    const FIRST: u64 = 0xFEDC_2000;
    const EACH: u64 = 0x1000;
    const COUNT: u64 = 4;
    const SWITCHES: u64 = 0xFED8_1E40;
    const FIRST_SWITCH: u64 = 5;
    const MODE: u8 = 0b11;
    const IS_ON: u8 = 1 << 3;
    const READY: u8 = 0b111;
    let which = controller.wrapping_sub(FIRST) / EACH;
    if which >= COUNT || !controller.is_multiple_of(EACH) {
        return Ok(());
    }
    let place = SWITCHES + (FIRST_SWITCH + which) * 2;
    let switch = Registers::map_at(place, 2).map_err(|_| Error::Busy)?;
    println!("I2C: el controlador {which} estaba apagado");
    switch.write(0, switch.read::<u8>(0) & !MODE);
    switch.write(0, switch.read::<u8>(0) | IS_ON);
    match device::wait(100, || switch.read::<u8>(1) & READY == READY) {
        true => Ok(()),
        false => Err(Error::TimedOut),
    }
}

pub fn explain(error: Error) -> String {
    match error {
        Error::NotTheController(kind) => format!("su controlador no contesta ({kind:#x})"),
        Error::Busy => "su controlador está ocupado".into(),
        Error::NoAnswer => "no contesta nadie en sus direcciones".into(),
        Error::TimedOut => "tarda demasiado en contestar".into(),
        Error::Strange => "contesta algo que no se entiende".into(),
        Error::NotAMouse => "no tiene modo de ratón".into(),
        Error::NotTheAmplifier(found) => format!("no es el amplificador esperado ({found:02x?})"),
    }
}
