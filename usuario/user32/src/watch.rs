//! Los avisos que pide un programa sobre el equipo: que se suspende, que cambia la corriente
//! o que se enchufa algo. mi-os no hace nada de eso, así que se apuntan y no llega ninguno.
//! Tampoco hay más puntero que el ratón.

use crate::native::set_error;
use crate::{Bool, FALSE, TRUE};

/// Lo que se da en lugar de un identificador: no hay nada que cerrar.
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

/// Los dedos y el lápiz. El ratón llega con sus mensajes de siempre, que no llevan número.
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
