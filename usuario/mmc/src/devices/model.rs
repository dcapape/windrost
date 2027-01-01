//! What the window asks of the devices. All of it is in `ordenes`: here, what depends on where it is.

use crate::paint::is_windrost;
pub use ordenes::devices::*;

/// Whether its driver is one that has been installed. Those of windrost are part of the kernel.
pub fn has_installed(device: &Device) -> bool {
    !is_windrost() || !Sheet::open(&device.id).text(&key::DRIVER_FILE).is_empty()
}

/// Whether it can be given a driver.
pub fn can_update(device: &Device) -> bool {
    const NO_DRIVER: u32 = 28;
    device.problem == NO_DRIVER || has_installed(device)
}
