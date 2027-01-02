//! The I2C controllers of the AMD and Intel processors, which the devices inside a laptop hang from.
//! Several devices may be in the same one: it is started once, and each exchange is whole.

use crate::arch::pci::Device as Pci;
use crate::device::{self, Registers};
use crate::sync::Mutex;
use crate::{inventory, println, scheduler};
use ::i2c::Error;
use ::i2c::acpi::{Seat, Signal};
use ::i2c::controller::{self, Chip, Controller, Pace};
use ::i2c::hid::Bus;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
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

/// A controller, for one of the devices that it has.
pub struct Shared(Arc<Mutex<Controller<Mapped>>>);

impl Bus for Shared {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        self.0.lock().exchange(address, sent, received)
    }

    fn pause(&mut self, ms: u64) {
        scheduler::sleep_ms(ms);
    }
}

pub fn open(seat: Seat) -> Result<Shared, Error> {
    type One = (Seat, Arc<Mutex<Controller<Mapped>>>);
    static OPEN: Mutex<Vec<One>> = Mutex::new(Vec::new());
    // Nobody else starts one meanwhile, which may be the same.
    let mut open = OPEN.lock();
    if let Some((_, one)) = open.iter().find(|(own, _)| *own == seat) {
        return Ok(Shared(one.clone()));
    }
    let new = match seat {
        Seat::Memory(place) => start(place)?,
        Seat::Pci(device, function) => start_pci(device, function)?,
    };
    let new = Arc::new(Mutex::new(new));
    open.push((seat, new.clone()));
    Ok(Shared(new))
}

/// Whether the pin with which a device says that it has something to say is active. Without memory for
/// it, it is as if it did not have it.
pub fn watch(signal: Option<Signal>) -> Option<impl FnMut() -> bool> {
    /// How the pin is, in the register of each one.
    const IS_HIGH: u32 = 1 << 16;
    let signal = signal?;
    let register = Registers::map_at(signal.register, 4).ok()?;
    Some(move || (register.read::<u32>(0) & IS_HIGH == 0) == signal.is_active_low)
}

/// The one whose registers are at that physical address, in the AMD processors.
fn start(place: u64) -> Result<Controller<Mapped>, Error> {
    // Without memory for it there is no controller either.
    let registers = Registers::map_at(place, controller::SIZE).map_err(|_| Error::Busy)?;
    let mut chip = Mapped(registers);
    if !Controller::is_there(&mut chip) {
        turn_on(place)?;
    }
    Controller::new(chip, Pace::AMD)
}

/// Those of Intel are PCI devices of the first bus, which the firmware may have left asleep.
fn start_pci(device: u8, function: u8) -> Result<Controller<Mapped>, Error> {
    const INTEL: u16 = 0x8086;
    /// Serial bus, of the kind that has no number of its own.
    const CLASS: u16 = 0x0C80;
    /// Its own registers, apart from those of the controller, and what has to be there for both parts
    /// to work.
    const SIZE: u64 = 0x208;
    const RESETS: u64 = 0x204;
    const IS_RUNNING: u32 = 0b111;
    let number = u32::from(device) << 3 | u32::from(function);
    let is_it = |one: &Pci| one.id().0 == INTEL && one.class().0 == CLASS;
    let missing = Error::NotTheController(0);
    let pci = Pci::at(number).filter(is_it).ok_or(missing)?;
    pci.wake();
    pci.silence();
    pci.enable();
    let registers = Registers::map(pci, 0, 0, SIZE.max(controller::SIZE));
    let registers = registers.map_err(|_| Error::Busy)?.ok_or(missing)?;
    registers.write(RESETS, 0_u32);
    registers.write(RESETS, IS_RUNNING);
    let started = Controller::new(Mapped(registers), Pace::INTEL);
    match started {
        Ok(_) => inventory::attach(pci, "i2c"),
        Err(_) => inventory::fail(pci, "i2c"),
    }
    started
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
