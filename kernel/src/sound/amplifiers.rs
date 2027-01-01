//! The amplifiers that some laptops have between the card and their loudspeakers. They are only on
//! while there is sound: they get warm, and without it there may be a hiss.

use crate::memory::OutOfMemory;
use crate::{i2c, power, println, scheduler};
use ::i2c::Error;
use ::i2c::acpi;
use ::i2c::amplifier::{Amplifier, Fault};
use ::i2c::panel::Bus;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// It does very little, and it should not be late for the beginning of the sound.
const PRIORITY: u8 = 20;

static IS_PLAYING: AtomicBool = AtomicBool::new(false);

fn key() -> usize {
    IS_PLAYING.as_ptr() as usize
}

/// What the card does.
pub fn set_playing(is_playing: bool) {
    IS_PLAYING.store(is_playing, Relaxed);
    scheduler::wake(key());
}

/// Looks for them and, if there are any, handles them from a thread of its own. Only the first time.
pub fn init() -> Result<(), OutOfMemory> {
    static HAS_LOOKED: AtomicBool = AtomicBool::new(false);
    if HAS_LOOKED.swap(true, Relaxed) {
        return Ok(());
    }
    let tables: Vec<&[u8]> = power::tables_with_code().collect();
    let Some((controller, addresses)) = acpi::amplifiers(&tables) else {
        return Ok(());
    };
    scheduler::spawn("amplificadores", PRIORITY, move || {
        let result = i2c::open(controller).and_then(|mut bus| serve(&mut bus, &addresses));
        if let Err(error) = result {
            println!("Amplificadores: {}", i2c::explain(error));
        }
    })?;
    Ok(())
}

/// Only returns if none can be used.
fn serve(bus: &mut impl Bus, addresses: &[u8]) -> Result<(), Error> {
    /// The card has to be sending something already: without it they do not turn on.
    const FIRST: u64 = 20;
    const OFTEN: u64 = 500;
    let mut error = Error::NoAnswer;
    let mut all = Vec::new();
    for &address in addresses {
        match Amplifier::start(bus, address) {
            Ok(one) => all.push(one),
            Err(other) => {
                println!("Amplificadores: {address:#x}, {}", i2c::explain(other));
                error = other;
            }
        }
    }
    println!(
        "Amplificadores: {} de {} preparados",
        all.len(),
        addresses.len()
    );
    while !all.is_empty() {
        scheduler::block_while(key(), || !IS_PLAYING.load(Relaxed));
        scheduler::sleep_ms(FIRST);
        // One that fails is left alone until the next time the computer is turned on.
        all.retain(|one| match one.turn_on(bus) {
            Ok(()) => true,
            Err(other) => {
                println!(
                    "Amplificadores: uno no se enciende, {}",
                    i2c::explain(other)
                );
                error = other;
                false
            }
        });
        while IS_PLAYING.load(Relaxed) {
            all.retain(|one| {
                let reason = match one.fault(bus) {
                    Ok(None) => return true,
                    Ok(Some(Fault::Heat)) => "se ha calentado demasiado",
                    Ok(Some(Fault::Current)) => "pasa demasiada corriente",
                    Err(_) => "ya no contesta",
                };
                println!("Amplificadores: se apaga uno, {reason}");
                _ = one.turn_off(bus);
                false
            });
            let until = scheduler::deadline(OFTEN);
            scheduler::block(scheduler::WaitFor::Key(key()), Some(until), || {
                IS_PLAYING.load(Relaxed) && scheduler::ticks() < until
            });
        }
        for one in &all {
            // If it has not heard, it turns itself off when the sound stops arriving.
            _ = one.turn_off(bus);
        }
    }
    Err(error)
}
