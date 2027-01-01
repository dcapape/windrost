//! The touchpad of the laptops, if it is connected through the I2C of an AMD processor. Those that
//! tell where each finger is are used like that (see `i2c/src/fingers.rs`), and the others, as what they
//! say they are until they are told otherwise: a mouse.

pub mod tests;

use crate::device::Registers;
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::{i2c, input, pointer};
use crate::{power, println, scheduler, time};
use ::i2c::Error;
use ::i2c::acpi::{self, Missing, Place};
use ::i2c::panel::{Bus, Panel};
use alloc::vec::Vec;

/// Like the one that handles the input: it takes very little, and it has to respond.
const PRIORITY: u8 = 20;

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
            println!("Panel táctil: {}", i2c::explain(error));
        }
    })?;
    Ok(())
}

/// Only returns if it cannot be used.
fn open(place: &Place) -> Result<(), Error> {
    let mut bus = i2c::open(place.controller)?;
    // Without memory for it, it is as if it did not have it.
    let signal = place.signal.and_then(|signal| {
        let register = Registers::map_at(signal.register, 4).ok()?;
        Some((register, signal.is_active_low))
    });
    let signal = signal.map(|(register, is_active_low)| {
        /// How the pin is, in the register of each one.
        const IS_HIGH: u32 = 1 << 16;
        move || (register.read::<u32>(0) & IS_HIGH == 0) == is_active_low
    });
    serve(&mut bus, place, signal)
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
        "Panel táctil: {:04x}:{:04x}, {}, {}",
        panel.vendor,
        panel.product,
        if panel.has_signal {
            "avisa"
        } else {
            "se le pregunta"
        },
        if panel.has_fingers() {
            "con cada dedo"
        } else {
            "como un ratón"
        }
    );
    inventory::add_touchpad(panel.vendor, panel.product);
    pointer::has_touchpad();
    let mut signal = signal.filter(|_| panel.has_signal);

    let mut buttons = 0;
    let mut failures = 0;
    let mut last = time::uptime();
    loop {
        let now = time::uptime() as u64 / 10_000;
        if let Some(one) = panel.wait(now) {
            buttons = one.buttons;
            input::deliver_touch((one.x, one.y), buttons, one.wheel);
        }
        if signal.as_mut().is_some_and(|signal| !signal()) {
            scheduler::sleep_ms(1);
            continue;
        }
        match panel.read(bus, now) {
            Ok(Some(all)) => {
                failures = 0;
                last = time::uptime();
                for one in all {
                    buttons = one.buttons;
                    input::deliver_touch((one.x, one.y), buttons, one.wheel);
                }
                if signal.is_some() {
                    continue; // there may be another one
                }
            }
            Ok(None) => failures = 0,
            Err(error) => {
                failures += 1;
                if buttons != 0 {
                    buttons = 0;
                    input::deliver_touch((0, 0), 0, 0);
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
