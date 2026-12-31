//! The notifications a program requests about the computer: that it is suspended, that the power
//! changes or that something is plugged in. windrost does none of that, so they are registered and
//! none arrives. There is no pointer other than the mouse either.

use crate::native::set_error;
use crate::{Bool, FALSE, TRUE};

/// What is given instead of a handle: there is nothing to close.
const NOTHING: u64 = 1;

const INVALID_PARAMETER: u32 = 87;

#[unsafe(no_mangle)]
pub extern "system" fn RegisterDeviceNotificationW(_window: u64, _what: u64, _flags: u32) -> u64 {
    NOTHING
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterDeviceNotification(_notification: u64) -> Bool {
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
