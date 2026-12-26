//! Lo que una lista necesita saber del `ComboBox` del que cuelga.

use crate::owner::Drawn;

/// Quien dibuja los elementos.
pub fn drawn(combo: u64) -> Drawn {
    Drawn {
        kind: crate::owner::COMBO,
        parent: combo,
        id: 0,
        window: combo,
    }
}

pub fn told(_combo: u64, _changed: bool) {}

pub fn item_height(_combo: u64) -> i32 {
    1
}

pub fn list_message(_: u64, list: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    crate::controls::common(list, message, wparam, lparam)
}
