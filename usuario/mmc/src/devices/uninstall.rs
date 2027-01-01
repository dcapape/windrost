//! Leaving a device without its driver, and removing it from the computer if it is asked for.

use super::model::{Device, Sheet, key};
use super::window::{Outcome, tell_restart, why};
use crate::form::*;
use crate::native::*;
use ordenes::{drivers, either};
use std::cell::Cell;

const REMOVES: u16 = 100;

pub fn ask(owner: Window, device: &Device) -> Outcome {
    const WARNING: u32 = 0x80;
    let driver = Sheet::open(&device.id).text(&key::DRIVER_FILE);
    // Those that come with Windows are not removed.
    let is_removable = driver.to_lowercase().starts_with("oem");
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let mut items = vec![
        item(STATIC, WARNING, 101, &device.name, [10, 10, 220, 18]),
        label(
            either!(
                "Advertencia: vas a desinstalar este dispositivo del sistema.",
                "Warning: You are about to uninstall this device from your system."
            ),
            [10, 34, 220, 18],
        ),
        accept(either!("Desinstalar", "Uninstall"), [117, 80, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [176, 80, 54, 15]),
    ];
    if is_removable {
        items.push(check(
            either!(
                "&Intentar quitar el controlador de este dispositivo",
                "&Attempt to remove the driver for this device"
            ),
            REMOVES,
            [10, 58, 220, 11],
        ));
    }
    let chosen = Cell::new(None);
    let mut act = |dialog: Window, id: u16| {
        (id == OK).then(|| {
            chosen.set(Some(is_removable && is_checked(dialog, REMOVES)));
            1
        })
    };
    let title = either!("Desinstalar el dispositivo", "Uninstall Device");
    open(owner, title, [240, 103], &items, &|_| {}, &mut act);
    let Some(removes) = chosen.get() else {
        return Outcome::Nothing;
    };
    let name = &device.name;
    match drivers::uninstall(owner.0, &device.id) {
        Ok(needs_restart) => tell_restart(owner, needs_restart),
        Err(code) => {
            owner.error(&format!("{name}\r\n\r\n{}", why(code)));
            return Outcome::Nothing;
        }
    }
    if removes && let Err(code) = drivers::remove(&driver, false) {
        owner.error(&format!("{name}\r\n\r\n{}", why(code)));
    }
    Outcome::Done
}
