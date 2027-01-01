//! Disabling and enabling the devices that windrost drives itself, as the Device Manager asks. Those of
//! the drivers of Windows are in `driver::pnp`.
//!
//! Disabling one lets go of the device and of the memory that it used, and enabling it does the same as
//! when the computer starts: so a device that was disabled when it was turned on is not special.

use crate::inventory::{self, Group};
use crate::sync::Mutex;
use crate::usb::{self, Switch};
use crate::{driver, net, println, sound};
use comun::device::{Device, function, kind, state};
use comun::nt::Status;

/// Only one at a time.
static CHANGING: Mutex<()> = Mutex::new(());

/// By its kind, its place and its controller. Nothing happens if it is already so.
pub fn switch([kind, place, controller]: [u32; 3], is_on: bool) -> Result<(), Status> {
    let _changing = CHANGING.lock();
    let is_it = |one: &Device| (one.kind, one.place, one.controller) == (kind, place, controller);
    let device = inventory::all().into_iter().find(is_it);
    let device = device.ok_or(Status::NO_SUCH_DEVICE)?;
    if device.functions & function::DISABLEABLE == 0 {
        return Err(Status::NOT_SUPPORTED);
    }
    if is_on != (device.state == state::DISABLED) {
        return Ok(());
    }
    match kind {
        kind::USB => switch_usb(&device, is_on)?,
        _ => switch_pci(&device, is_on)?,
    }
    let word = if is_on { "habilitado" } else { "deshabilitado" };
    let (vendor, product) = (device.vendor, device.product);
    println!("Dispositivo {vendor:04x}:{product:04x}: {word}.");
    Ok(())
}

/// It is met again each time, and then it is seen whether it is disabled.
fn switch_usb(device: &Device, is_on: bool) -> Result<(), Status> {
    if !is_on {
        driver::pnp::stop_plugged(device.controller, Some(device.place))?;
    }
    inventory::set_disabled(device, !is_on);
    let result = usb::switch(Switch::Device(device.controller, device.place, is_on));
    if result.is_err() {
        inventory::set_disabled(device, is_on);
    }
    result
}

fn switch_pci(device: &Device, is_on: bool) -> Result<(), Status> {
    let place = device.place;
    let group = inventory::group(device).ok_or(Status::NOT_SUPPORTED)?;
    // Nobody starts it again meanwhile.
    let _changing = (group == Group::Network).then(|| net::CHANGING.lock());
    if is_on {
        inventory::enable(place);
    } else {
        match group {
            Group::Network => net::leave_card(place),
            Group::Sound => sound::leave_card(place),
            Group::Usb => {
                driver::pnp::stop_plugged(place, None)?;
                usb::switch(Switch::Controller(place, false))?;
            }
        }
        inventory::disable(place);
    }
    inventory::set_disabled(device, !is_on);
    // Another one may take its place. If none starts, their states say it.
    match group {
        Group::Network => net::look_for_card(),
        Group::Sound => _ = sound::init(),
        Group::Usb if is_on => usb::switch(Switch::Controller(place, true))?,
        Group::Usb => {}
    }
    Ok(())
}
