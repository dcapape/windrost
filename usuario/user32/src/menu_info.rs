//! Lo que un programa dice de un menú entero, y no de uno de sus elementos.

use crate::menu::IsMenu;
use crate::native::{error, set_error};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use comun::user::Lock;

/// `MENUINFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MenuInfo {
    size: u32,
    mask: u32,
    style: u32,
    height: u32,
    background: u64,
    help: u32,
    data: u64,
}

/// Qué campos valen.
mod field {
    pub const HEIGHT: u32 = 0x1;
    pub const BACKGROUND: u32 = 0x2;
    pub const HELP: u32 = 0x4;
    pub const DATA: u32 = 0x8;
    pub const STYLE: u32 = 0x10;
    /// También en los menús que cuelgan de él.
    pub const TO_SUBMENUS: u32 = 0x8000_0000;
}

impl MenuInfo {
    /// Para dar o pedir solo el número de la ayuda.
    pub fn with_help(help: u32) -> Self {
        Self {
            mask: field::HELP,
            help,
            ..EMPTY
        }
    }

    pub fn help(&self) -> u32 {
        self.help
    }
}

const EMPTY: MenuInfo = MenuInfo {
    size: size_of::<MenuInfo>() as u32,
    mask: 0,
    style: 0,
    height: 0,
    background: 0,
    help: 0,
    data: 0,
};

/// Solo están los menús de los que se ha dicho algo.
static KNOWN: Lock<BTreeMap<u64, MenuInfo>> = Lock::new(BTreeMap::new());

fn copy(from: &MenuInfo, to: &mut MenuInfo, mask: u32) {
    if mask & field::HEIGHT != 0 {
        to.height = from.height;
    }
    if mask & field::BACKGROUND != 0 {
        to.background = from.background;
    }
    if mask & field::HELP != 0 {
        to.help = from.help;
    }
    if mask & field::DATA != 0 {
        to.data = from.data;
    }
    if mask & field::STYLE != 0 {
        to.style = from.style;
    }
}

/// El pincel del fondo, que es del programa.
pub fn background(menu: u64) -> Option<u64> {
    let known = KNOWN.lock();
    known
        .get(&menu)
        .map(|info| info.background)
        .filter(|&b| b != 0)
}

/// El menú ya no existe, y su número puede volver a usarse.
pub fn forget(menu: u64) {
    KNOWN.lock().remove(&menu);
}

fn is_valid(menu: u64, info: *const MenuInfo) -> bool {
    // SAFETY: lo garantiza quien llama.
    let has_size = !info.is_null() && unsafe { (*info).size } == EMPTY.size;
    let error = match () {
        () if !has_size => error::INVALID_PARAMETER,
        () if IsMenu(menu) == FALSE => error::INVALID_MENU,
        () => return true,
    };
    set_error(error);
    false
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuInfo(menu: u64, info: *const MenuInfo) -> Bool {
    if !is_valid(menu, info) {
        return FALSE;
    }
    // SAFETY: se acaba de comprobar.
    let info = unsafe { &*info };
    copy(info, KNOWN.lock().entry(menu).or_insert(EMPTY), info.mask);
    if info.mask & field::TO_SUBMENUS != 0 {
        for submenu in crate::menu::submenus(menu) {
            unsafe { SetMenuInfo(submenu, info) };
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuInfo(menu: u64, info: *mut MenuInfo) -> Bool {
    if !is_valid(menu, info) {
        return FALSE;
    }
    let known = KNOWN.lock().get(&menu).copied().unwrap_or(EMPTY);
    // SAFETY: se acaba de comprobar.
    let info = unsafe { &mut *info };
    copy(&known, info, info.mask);
    TRUE
}
