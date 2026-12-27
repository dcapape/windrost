//! Pasar de rutas a cosas del explorador y al revés. La ruta vacía es el equipo.

use crate::dialog::{ended, read};
use crate::native::*;
use crate::object::method;
use alloc::vec::Vec;

/// `IShellItem`, como lo esperan las funciones.
pub const ITEM: [u8; 16] = [
    0x1E, 0x6D, 0x82, 0x43, 0x18, 0xE7, 0xEE, 0x42, 0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE,
];

/// La lista de identificadores de una ruta, exista o no.
fn list_of(path: &[u16]) -> *mut u8 {
    let path = ended(path);
    // SAFETY: el texto acaba en nulo.
    unsafe {
        if path.len() > 1 {
            return SHSimpleIDListFromPath(path.as_ptr());
        }
        let mut list = core::ptr::null_mut();
        SHParseDisplayName(path.as_ptr(), 0, &mut list, 0, core::ptr::null_mut());
        list
    }
}

/// Cero si no se puede nombrar así.
pub fn item(path: &[u16]) -> u64 {
    let list = list_of(path);
    let mut item = 0;
    // SAFETY: la lista es de aquí; nula, la función lo dice.
    unsafe {
        SHCreateItemFromIDList(list, ITEM.as_ptr(), &mut item);
        CoTaskMemFree(list);
    }
    item
}

pub fn array(paths: &[Vec<u16>]) -> u64 {
    let lists: Vec<*mut u8> = paths.iter().map(|path| list_of(path)).collect();
    let mut array = 0;
    // SAFETY: las listas son de aquí.
    unsafe {
        if !lists.iter().any(|list| list.is_null()) {
            SHCreateShellItemArrayFromIDLists(lists.len() as u32, lists.as_ptr(), &mut array);
        }
        lists.into_iter().for_each(|list| CoTaskMemFree(list));
    }
    array
}

/// La ruta de una cosa que da el programa.
pub unsafe fn path(item: u64) -> Option<Vec<u16>> {
    type Name = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;
    const PATH: u32 = 0x8005_8000;
    /// Se puede usar como carpeta aunque no esté en el disco, como el equipo.
    const COMPUTER: i32 = 0x8007_0057_u32 as i32;
    let mut text = core::ptr::null_mut();
    unsafe {
        match method::<Name>(item, 5)(item, PATH, &mut text) {
            0 => {}
            COMPUTER => return Some(Vec::new()),
            _ => return None,
        }
        let path = read(text as u64, false);
        CoTaskMemFree(text.cast());
        Some(path)
    }
}
