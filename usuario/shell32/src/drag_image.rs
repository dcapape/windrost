//! La imagen de lo que se arrastra. mi-os solo cambia el puntero, así que no hay ninguna: las
//! ventanas por las que pasa pueden avisar, y a quien la quiere poner se le dice que no.
//!
//! El objeto no guarda nada, así que hay uno que dura siempre.

use crate::class::{done, give, keep};
use crate::object::{Table, UNKNOWN, guid};
use crate::{E_INVALIDARG, E_NOTIMPL};

/// `IDropTargetHelper`: para las ventanas en las que se puede soltar.
const TARGET: u128 = 0x4657278B_411B_11D2_839A_00C04FD918D0;
/// `IDragSourceHelper` y su segunda versión: para quien arrastra.
const SOURCE: u128 = 0xDE5BF786_477A_11D2_839D_00C04FD918D0;
const SOURCE_2: u128 = 0x83E07D0D_0C5F_4163_BF1A_60B274051E40;

static TARGET_TABLE: Table<8> = Table([
    helper_query as *const (),
    keep as *const (),
    keep as *const (),
    done as *const (), // DragEnter
    done as *const (), // DragLeave
    done as *const (), // DragOver
    done as *const (), // Drop
    done as *const (), // Show
]);

static SOURCE_TABLE: Table<6> = Table([
    helper_query as *const (),
    keep as *const (),
    keep as *const (),
    refuse as *const (), // InitializeFromBitmap
    refuse as *const (), // InitializeFromWindow
    done as *const (),   // SetFlags
]);

/// Las dos caras del mismo objeto.
static AS_TARGET: &Table<8> = &TARGET_TABLE;
static AS_SOURCE: &Table<6> = &SOURCE_TABLE;

/// Si aceptara la imagen, tendría que quedarse con ella y borrarla.
extern "system" fn refuse(_: u64) -> i32 {
    E_NOTIMPL
}

pub unsafe extern "system" fn helper_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let found = match guid(id) {
            UNKNOWN | TARGET => Some(&raw const AS_TARGET as u64),
            SOURCE | SOURCE_2 => Some(&raw const AS_SOURCE as u64),
            _ => None,
        };
        give(found, target)
    }
}
