//! What the window asks of the devices. All of it is in `ordenes`: here, what depends on where it is.

use crate::paint::is_windrost;
pub use ordenes::devices::*;
use ordenes::registry::{Path, READ, units, until_null};

/// Whether its driver is one that has been installed. Those of windrost are part of the kernel.
pub fn has_installed(device: &Device) -> bool {
    !is_windrost() || !Sheet::open(&device.id).text(&key::DRIVER_FILE).is_empty()
}

/// Whether it can go back to the driver that it had before. Windows does not say it until it is asked to.
pub fn has_previous(device: &Device) -> bool {
    const CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class";
    const STORE: &str = r"C:\Windows\System32\DriverStore\FileRepository";
    let key = Sheet::open(&device.id).text(&key::DRIVER_KEY);
    if !is_windrost() {
        return !key.is_empty();
    }
    let key = Path::parse(&format!(r"{CLASS}\{key}")).and_then(|key| key.open(READ).ok());
    let folder = key.and_then(|key| key.value("PreviousDriver").ok());
    let folder = folder.map(|value| until_null(&units(&value.data)));
    folder.is_some_and(|one| !one.is_empty() && std::path::Path::new(STORE).join(one).is_dir())
}

/// Whether it can be given a driver.
pub fn can_update(device: &Device) -> bool {
    const NO_DRIVER: u32 = 28;
    device.problem == NO_DRIVER || has_installed(device)
}
