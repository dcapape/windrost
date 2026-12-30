//! The touchpad of the laptops, if it is connected through the I2C of an AMD processor. It is used as
//! what it says it is until it is told otherwise: a mouse.

pub mod tests;

use crate::device::{self, Registers};
use crate::input;
use crate::memory::OutOfMemory;
use crate::{power, println, scheduler, time};
use ::bluetooth::hid::Input;
use ::touchpad::Error;
use ::touchpad::acpi::{self, Missing, Place};
use ::touchpad::controller::{self, Chip, Controller};
use ::touchpad::panel::{Bus, Panel};
use alloc::vec::Vec;

/// Like the one that handles the input: it takes very little, and it has to respond.
const PRIORITY: u8 = 20;

struct Mapped(Registers);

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

/// Starts it in a thread of its own: it takes a while, and nobody has to wait for it. It says nothing
/// if the computer does not have one.
pub fn init() -> Result<(), OutOfMemory> {
    let tables: Vec<&[u8]> = power::tables_with_code().collect();
    let place = match acpi::find(&tables) {
        Ok(place) => place,
        Err(Missing::Touchpad) => return Ok(()),
        Err(Missing::Controller) => {
            println!("Panel táctil: está en un controlador que no se conoce");
            return Ok(());
        }
    };
    scheduler::spawn("panel táctil", PRIORITY, move || {
        if let Err(error) = open(&place) {
            println!("Panel táctil: {}", explain(error));
        }
    })?;
    Ok(())
}

fn explain(error: Error) -> alloc::string::String {
    use alloc::format;
    match error {
        Error::NotTheController(kind) => format!("su controlador no contesta ({kind:#x})"),
        Error::Busy => "su controlador está ocupado".into(),
        Error::NoAnswer => "no contesta nadie en sus direcciones".into(),
        Error::TimedOut => "tarda demasiado en contestar".into(),
        Error::Strange => "contesta algo que no se entiende".into(),
        Error::NotAMouse => "no tiene modo de ratón".into(),
    }
}

/// Only returns if it cannot be used.
fn open(place: &Place) -> Result<(), Error> {
    // Without memory for it there is no touchpad either.
    let map = |address, size| Registers::map_at(address, size).map_err(|_| Error::Busy);
    let mut chip = Mapped(map(place.controller, controller::SIZE)?);
    if !Controller::is_there(&mut chip) {
        turn_on(place.controller)?;
    }
    let mut bus = Controller::new(chip)?;
    let signal = match place.signal {
        Some(signal) => Some((map(signal.register, 4)?, signal.is_active_low)),
        None => None,
    };
    let signal = signal.map(|(register, is_active_low)| {
        /// How the pin is, in the register of each one.
        const IS_HIGH: u32 = 1 << 16;
        move || (register.read::<u32>(0) & IS_HIGH == 0) == is_active_low
    });
    serve(&mut bus, place, signal)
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
    println!("Panel táctil: su controlador estaba apagado");
    switch.write(0, switch.read::<u8>(0) & !MODE);
    switch.write(0, switch.read::<u8>(0) | IS_ON);
    match device::wait(100, || switch.read::<u8>(1) & READY == READY) {
        true => Ok(()),
        false => Err(Error::TimedOut),
    }
}

fn serve(
    bus: &mut impl Bus,
    place: &Place,
    mut signal: Option<impl FnMut() -> bool>,
) -> Result<(), Error> {
    /// It may not be ready yet.
    const ATTEMPTS: usize = 3;
    /// In a row. After that, it is not coming back.
    const MOST_FAILURES: usize = 100;
    /// Without a pin, how often it is asked while it moves, and while it does not.
    const OFTEN: u64 = 10;
    const SELDOM: u64 = 50;
    /// It goes on being asked often for a second.
    const RECENT: i64 = 10_000_000;

    let mut attempts = (1..=ATTEMPTS).map(|attempt| {
        if attempt > 1 {
            bus.pause(200);
        }
        Panel::start(bus, place, signal.as_mut())
    });
    let first = attempts.next().expect("hay al menos un intento");
    let mut panel = first.or_else(|error| attempts.find_map(Result::ok).ok_or(error))?;
    println!(
        "Panel táctil: {:04x}:{:04x}, {}",
        panel.vendor,
        panel.product,
        if panel.has_signal {
            "avisa"
        } else {
            "se le pregunta"
        }
    );
    let mut signal = signal.filter(|_| panel.has_signal);

    let mut buttons = 0;
    let mut failures = 0;
    let mut last = time::uptime();
    loop {
        if signal.as_mut().is_some_and(|signal| !signal()) {
            scheduler::sleep_ms(1);
            continue;
        }
        match panel.read(bus) {
            Ok(Some(one)) => {
                failures = 0;
                last = time::uptime();
                buttons = one.buttons;
                input::deliver(&[Input::Mouse(one.x, one.y, buttons, one.wheel)]);
                if signal.is_some() {
                    continue; // there may be another one
                }
            }
            Ok(None) => failures = 0,
            Err(error) => {
                failures += 1;
                if buttons != 0 {
                    buttons = 0;
                    input::deliver(&[Input::Mouse(0, 0, 0, 0)]);
                }
                if failures == MOST_FAILURES {
                    return Err(error);
                }
            }
        }
        let is_moving = signal.is_some() || time::uptime() - last < RECENT;
        scheduler::sleep_ms(if is_moving { OFTEN } else { SELDOM });
    }
}
