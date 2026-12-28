//! Los perfiles de color, con las funciones de `mscms.dll`. La pantalla no tiene ninguno: los
//! colores se muestran tal cual, y lo dicen como un Windows al que no se le ha puesto.

use crate::{Bool, FALSE, INVALID_PARAMETER, TRUE, fail};

const FILE_NOT_FOUND: u32 = 2;
const INSUFFICIENT_BUFFER: u32 = 122;

/// Donde estarían. `size` va en bytes, con el cero final.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetColorDirectoryW(
    machine: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const FOLDER: &str = "C:\\Windows\\System32\\spool\\drivers\\color\0";
    if !machine.is_null() || size.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let (room, needed) = (*size, 2 * FOLDER.len() as u32);
        *size = needed;
        if target.is_null() || room < needed {
            return fail(INSUFFICIENT_BUFFER);
        }
        for (index, unit) in FOLDER.encode_utf16().enumerate() {
            target.add(index).write_unaligned(unit);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WcsGetDefaultColorProfileSize(
    _scope: u32,
    _device: *const u16,
    _kind: u32,
    _subkind: u32,
    _id: u32,
    _size: *mut u32,
) -> Bool {
    fail(FILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WcsGetDefaultColorProfile(
    _scope: u32,
    _device: *const u16,
    _kind: u32,
    _subkind: u32,
    _id: u32,
    _size: u32,
    _name: *mut u16,
) -> Bool {
    fail(FILE_NOT_FOUND)
}

/// Si el usuario usa los suyos en lugar de los de todos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WcsGetUsePerUserProfiles(
    _device: *const u16,
    _class: u32,
    own: *mut Bool,
) -> Bool {
    if own.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *own = FALSE };
    TRUE
}
