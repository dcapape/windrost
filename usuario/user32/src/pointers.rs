//! The pointers of the whole system: their size, their colors and the pictures that take the place of
//! those of windrost. The kernel draws them, so it is the one that has them.

use crate::native::*;
use crate::{Bool, FALSE, appearance, icon};
use comun::mouse::{LOOK, PointerLook};
use comun::window::cursor;

/// Each one with its number and with its name in `HKCU\Control Panel\Cursors`. Those that look like
/// another one here are not: changing them would change the other.
const ALL: [(u32, u32, &str); 11] = [
    (32512, cursor::ARROW, "Arrow"),
    (32513, cursor::TEXT, "IBeam"),
    (32514, cursor::WAIT, "Wait"),
    (32515, cursor::CROSS, "Crosshair"),
    (32642, cursor::SIZE_NWSE, "SizeNWSE"),
    (32643, cursor::SIZE_NESW, "SizeNESW"),
    (32644, cursor::SIZE_WE, "SizeWE"),
    (32645, cursor::SIZE_NS, "SizeNS"),
    (32646, cursor::SIZE_ALL, "SizeAll"),
    (32648, cursor::NO, "No"),
    (32649, cursor::HAND, "Hand"),
];

/// How the kernel draws them.
pub fn look() -> PointerLook {
    let mut numbers = PointerLook::USUAL.numbers();
    let asked = [address(&mut numbers), 0, 0, 0];
    match request(operation::POINTER_LOOK, 0, asked) {
        Ok(_) => PointerLook::from_numbers(numbers),
        Err(_) => PointerLook::USUAL,
    }
}

/// `(size, fill, line)`: see `PointerLook`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosGetPointerLook(look: *mut [u32; LOOK]) -> Bool {
    request(operation::POINTER_LOOK, 0, [look as u64, 0, 0, 0]).is_ok() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetPointerLook(look: *const [u32; LOOK]) -> Bool {
    if look.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    let look = PointerLook::from_numbers(unsafe { *look });
    let mut numbers = look.numbers();
    let asked = [address(&mut numbers), 0, 0, 0];
    request(operation::SET_POINTER_LOOK, 0, asked).is_ok() as Bool
}

/// From now on, that pointer is the given one, which is no longer of the program.
#[unsafe(no_mangle)]
pub extern "system" fn SetSystemCursor(pointer: u64, which: u32) -> Bool {
    const NOT_SUPPORTED: u32 = 50;
    let shape = ALL.iter().find(|(number, ..)| *number == which);
    let done = match shape {
        Some(&(_, shape, _)) => icon::show_as_system_pointer(pointer, shape),
        None => {
            set_error(NOT_SUPPORTED);
            false
        }
    };
    if done {
        icon::DestroyIcon(pointer);
    }
    done as Bool
}

/// `SPI_SETCURSORS`: the ones the registry says, and those of windrost where it says nothing or the file
/// cannot be read.
pub fn load() -> bool {
    const KEY: &str = r"Control Panel\Cursors";
    if request(operation::SYSTEM_CURSOR, 0, [0; 4]).is_err() {
        return false;
    }
    for (number, _, name) in ALL {
        let path = appearance::text(KEY, name).filter(|path| !path.is_empty());
        let Some(mut path) = path else {
            continue;
        };
        path.push(0);
        // SAFETY: it ends in a null.
        let pointer = unsafe { crate::narrow_calls::LoadCursorFromFileW(path.as_ptr()) };
        if pointer != 0 && SetSystemCursor(pointer, number) == FALSE {
            icon::DestroyIcon(pointer);
        }
    }
    true
}
