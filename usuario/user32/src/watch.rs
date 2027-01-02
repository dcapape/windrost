//! The notifications a program requests about the computer. Those of what is plugged in arrive. Those of
//! the power are registered and none arrives, because windrost does not suspend. There is no pointer
//! other than the mouse either.

use crate::native::{GetLastError, set_error};
use crate::{Bool, FALSE, TRUE, watch_devices};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        handle: u64,
        order: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        returned: *mut u32,
        overlapped: u64,
    ) -> Bool;
}

/// What is given instead of a handle: there is nothing to close.
const NOTHING: u64 = 1;

const INVALID_PARAMETER: u32 = 87;

/// Whoever asks to be told about a folder that it has open does not prevent its drive from being ejected,
/// as in Windows, where it would close it on being told.
fn step_aside(handle: u64, does: bool) {
    let (input, mut returned, none) = ([does as u8], 0, core::ptr::null_mut());
    let order = comun::nt::volume::STEP_ASIDE;
    // What is not a file or a folder refuses, and it does not matter. The program does not see that error.
    // SAFETY: the input has that size.
    unsafe {
        let error = GetLastError();
        DeviceIoControl(handle, order, input.as_ptr(), 1, none, 0, &mut returned, 0);
        set_error(error);
    }
}

/// Whoever asks about a kind of device is told when one comes or goes (`watch_devices.rs`). A service,
/// which gives its handle instead of a window, is not.
pub unsafe fn register(window: u64, what: *const u32, flags: u32, is_wide: bool) -> u64 {
    /// `DBT_DEVTYP_HANDLE`, and where the type and the handle are.
    const OF_A_HANDLE: u32 = 6;
    const TYPE: usize = 1;
    const HANDLE: usize = 4;
    const IS_A_SERVICE: u32 = 1;
    if what.is_null() {
        set_error(INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller guarantees what it asks for.
    unsafe {
        match *what.add(TYPE) {
            OF_A_HANDLE => {
                let handle = what.add(HANDLE).cast::<u64>().read_unaligned();
                step_aside(handle, true);
                handle
            }
            watch_devices::OF_AN_INTERFACE if flags & IS_A_SERVICE == 0 => {
                watch_devices::register(window, what, flags, is_wide)
            }
            _ => NOTHING,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterDeviceNotificationW(
    window: u64,
    what: *const u32,
    flags: u32,
) -> u64 {
    unsafe { register(window, what, flags, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterDeviceNotification(notification: u64) -> Bool {
    /// From here on they are those of `cfgmgr32`, and not handles.
    const WATCHED: u64 = 1 << 48;
    match notification {
        NOTHING => {}
        WATCHED.. => watch_devices::unregister(notification),
        _ => step_aside(notification, false),
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterPowerSettingNotification(
    _window: u64,
    _setting: u64,
    _flags: u32,
) -> u64 {
    NOTHING
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterPowerSettingNotification(_notification: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterSuspendResumeNotification(_window: u64, _flags: u32) -> u64 {
    NOTHING
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterSuspendResumeNotification(_notification: u64) -> Bool {
    TRUE
}

/// Fingers and the pen. The mouse arrives with its usual messages, which carry no number.
#[unsafe(no_mangle)]
pub extern "system" fn GetPointerInfo(_pointer: u32, _target: u64) -> Bool {
    set_error(INVALID_PARAMETER);
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerType(_pointer: u32, _target: *mut u32) -> Bool {
    set_error(INVALID_PARAMETER);
    FALSE
}
