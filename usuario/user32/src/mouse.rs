//! How the mouse and the touchpad behave.

use crate::message::post;
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use comun::mouse::{FASTEST, LONGEST_DOUBLE_CLICK, MouseOptions, OPTIONS, PAGE, SLOWEST};

pub fn options() -> MouseOptions {
    let mut numbers = MouseOptions::USUAL.numbers();
    let asked = [address(&mut numbers), 0, 0, 0];
    _ = request(operation::MOUSE_OPTIONS, 0, asked);
    MouseOptions::from_numbers(numbers)
}

fn set_options(new: MouseOptions) -> bool {
    let mut numbers: [u32; OPTIONS] = new.numbers();
    let asked = [address(&mut numbers), 0, 0, 0];
    request(operation::SET_MOUSE_OPTIONS, 0, asked).is_ok()
}

/// With zero it is the usual one.
pub fn set_double_click(time: u32) -> bool {
    let double_click = match time {
        0 => MouseOptions::USUAL.double_click,
        _ => time.min(LONGEST_DOUBLE_CLICK),
    };
    set_options(MouseOptions {
        double_click,
        ..options()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDoubleClickTime() -> u32 {
    options().double_click
}

/// Returns whether they already were.
#[unsafe(no_mangle)]
pub extern "system" fn SwapMouseButton(swap: Bool) -> Bool {
    let old = options();
    set_options(MouseOptions {
        is_swapped: (swap != FALSE).into(),
        ..old
    });
    old.is_swapped as Bool
}

/// The lines that a control moves with each notch. It does not know how long a page is: many.
pub fn lines() -> i32 {
    const MANY: i32 = 20;
    match options().lines {
        PAGE => MANY,
        lines => lines as i32,
    }
}

/// Those of `SystemParametersInfo` that are about the mouse. `None` for the others.
pub unsafe fn parameter(action: u32, value: u32, target: *mut u8, flags: u32) -> Option<Bool> {
    const GET_ACCELERATION: u32 = 0x03;
    const SET_ACCELERATION: u32 = 0x04;
    const SET_DOUBLE_CLICK: u32 = 0x20;
    const SET_SWAPPED: u32 = 0x21;
    const GET_LINES: u32 = 0x68;
    const SET_LINES: u32 = 0x69;
    const GET_CHARACTERS: u32 = 0x6C;
    const SET_CHARACTERS: u32 = 0x6D;
    const GET_SPEED: u32 = 0x70;
    const SET_SPEED: u32 = 0x71;
    /// The two distances from which it goes further, and whether it does.
    type Acceleration = [u32; 3];
    const PRECISE: Acceleration = [6, 10, 1];
    const TELL_ALL: u32 = 2;

    let old = options();
    let give = |number: u32| {
        if target.is_null() {
            set_error(error::INVALID_PARAMETER);
            return Some(FALSE);
        }
        // SAFETY: the caller gives room for a number.
        unsafe { target.cast::<u32>().write_unaligned(number) };
        Some(TRUE)
    };
    let new = match action {
        GET_LINES => return give(old.lines),
        GET_CHARACTERS => return give(old.characters),
        GET_SPEED => return give(old.speed),
        GET_ACCELERATION | SET_ACCELERATION if target.is_null() => {
            set_error(error::INVALID_PARAMETER);
            return Some(FALSE);
        }
        GET_ACCELERATION => {
            let given = match old.is_precise {
                0 => Acceleration::default(),
                _ => PRECISE,
            };
            // SAFETY: the caller gives room for three numbers.
            unsafe { target.cast::<Acceleration>().write_unaligned(given) };
            return Some(TRUE);
        }
        SET_ACCELERATION => {
            // SAFETY: the caller gives three numbers.
            let [_, _, asked] = unsafe { target.cast::<Acceleration>().read_unaligned() };
            MouseOptions {
                is_precise: (asked != 0).into(),
                ..old
            }
        }
        // It is the number itself and not where it is.
        SET_SPEED => MouseOptions {
            speed: target as usize as u32,
            ..old
        },
        SET_DOUBLE_CLICK => MouseOptions {
            double_click: match value {
                0 => MouseOptions::USUAL.double_click,
                _ => value.min(LONGEST_DOUBLE_CLICK),
            },
            ..old
        },
        SET_SWAPPED => MouseOptions {
            is_swapped: (value != 0).into(),
            ..old
        },
        SET_LINES => MouseOptions {
            lines: value,
            ..old
        },
        SET_CHARACTERS => MouseOptions {
            characters: value,
            ..old
        },
        _ => return None,
    };
    if !set_options(new) {
        return Some(FALSE);
    }
    if flags & TELL_ALL != 0 {
        for window in children(0) {
            post(window, wm::SETTING_CHANGE, action as u64, 0);
        }
    }
    Some(TRUE)
}

/// The speed of the touchpad, from 1 to 20, or zero if there is none. With another number, it is changed
/// first. Only in windrost: Windows has it in its own settings.
#[unsafe(no_mangle)]
pub extern "system" fn MiosTouchpadSpeed(new: u32) -> u32 {
    if (SLOWEST..=FASTEST).contains(&new) {
        set_options(MouseOptions {
            touchpad_speed: new,
            ..options()
        });
    }
    match options() {
        now if now.has_touchpad != 0 => now.touchpad_speed,
        _ => 0,
    }
}
