//! `hid` and `winusb`: talking directly to USB devices and game controllers. `devices` tells which
//! ones there are and by what name they are opened; from there on, the kernel attends what is asked
//! here (`comun::usb`).
//!
//! - `hid` has what is asked of a device with HID.
//! - `reports` reads and writes its reports, without the device.
//! - `winusb` is for the rest of the devices.

mod hid;
mod reports;
mod winusb;

use crate::link::DeviceIoControl;
use crate::overlapped::{GetOverlappedResult, Overlapped};
use crate::sync::CreateEventW;
use crate::{Bool, GetLastError, error};
use core::ptr::{null, null_mut};

/// Asks something and waits for it, however the program has opened the device. Returns how much it
/// has answered; the error stays in its place.
unsafe fn ask(
    device: u64,
    code: u32,
    (input, input_size): (*const u8, u32),
    (output, output_size): (*mut u8, u32),
) -> Option<u32> {
    let mut size = 0;
    // SAFETY: the kernel checks the buffers, and it is waited for before the rest goes away.
    let result: Bool = unsafe {
        let event = CreateEventW(null(), 1, 0, null());
        if event == 0 {
            return None;
        }
        // With the lowest bit, a completion port of the program does not find out.
        let mut own = Overlapped::with_event(event | 1);
        let mut result = DeviceIoControl(
            device,
            code,
            input,
            input_size,
            output,
            output_size,
            null_mut(),
            &mut own,
        );
        if result != 0 || GetLastError() == error::IO_PENDING {
            result = GetOverlappedResult(device, &own, &mut size, 1);
        }
        let last = GetLastError();
        crate::file::CloseHandle(event);
        crate::SetLastError(last);
        result
    };
    (result != 0).then_some(size)
}
