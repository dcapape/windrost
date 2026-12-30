//! The Bluetooth adapters of MediaTek, which are not a radio until they are given their firmware.

use super::xhci::{Controller, Failure};
use crate::{firmware, println, scheduler, time};
use ::bluetooth::mediatek::{self, Bus, Chip};
use core::hint::spin_loop;

pub use ::bluetooth::mediatek::is_one;

struct Wire<'a> {
    controller: &'a mut Controller,
    slot: u8,
}

impl Bus for Wire<'_> {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Failure> {
        self.controller.control(self.slot, request, data)
    }

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }

    /// It is less than what the shortest sleep lasts, and there are thousands of them.
    fn rest(&mut self) {
        const HALF_A_MILLISECOND: i64 = 5_000;
        let start = time::uptime();
        while time::uptime() - start < HALF_A_MILLISECOND {
            spin_loop();
        }
    }
}

/// How the adapter has been left.
pub enum Outcome {
    /// It is a radio.
    Ready,
    /// It will not be one.
    Useless,
    /// It has been reset, and has to be met again.
    Restarted,
}

/// Gives it its firmware. If it does not want it, it is reset, but only when `can_retry`.
pub fn prepare(controller: &mut Controller, slot: u8, can_retry: bool) -> Outcome {
    controller.is_hurried = true;
    let outcome = load(&mut Wire { controller, slot }, can_retry);
    controller.is_hurried = false;
    outcome
}

fn load(wire: &mut Wire, can_retry: bool) -> Outcome {
    let chip = match Chip::find(wire) {
        Ok(chip) => chip,
        Err(mediatek::Failure::Model(model)) => {
            println!("Bluetooth: el modelo {model:#x} de MediaTek no se admite");
            return Outcome::Useless;
        }
        Err(error) => {
            println!("Bluetooth: el adaptador de MediaTek no dice cuál es: {error:?}");
            return Outcome::Useless;
        }
    };
    let name = chip.file();
    let Some(file) = firmware::read("mediatek", &name) else {
        println!("Bluetooth: falta el firmware {name}, o está dañado");
        return Outcome::Useless;
    };
    let start = time::uptime();
    let error = match mediatek::prepare(wire, &file) {
        Ok(is_new) => {
            let how = if is_new { "cargado" } else { "ya puesto" };
            let milliseconds = (time::uptime() - start) / 10_000;
            println!("Bluetooth: firmware {name} {how}, en {milliseconds} ms");
            return Outcome::Ready;
        }
        Err(error) => error,
    };
    println!("Bluetooth: el adaptador no acepta el firmware {name}: {error:?}");
    if can_retry && mediatek::reset(wire, chip).is_ok() {
        return Outcome::Restarted;
    }
    Outcome::Useless
}
