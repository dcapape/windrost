//! Converting from paths to explorer items and back. The empty path is the computer.

use crate::dialog::{ended, read};
use crate::native::*;
use crate::object::method;
use alloc::vec::Vec;

/// `IShellItem`, as the functions expect it.
pub const ITEM: [u8; 16] = [
    0x1E, 0x6D, 0x82, 0x43, 0x18, 0xE7, 0xEE, 0x42, 0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE,
];

/// The identifier list of a path, whether it exists or not.
fn list_of(path: &[u16]) -> *mut u8 {
    let path = ended(path);
    // SAFETY: the text ends in a null.
    unsafe {
        if path.len() > 1 {
            return SHSimpleIDListFromPath(path.as_ptr());
        }
        let mut list = core::ptr::null_mut();
        SHParseDisplayName(path.as_ptr(), 0, &mut list, 0, core::ptr::null_mut());
        list
    }
}

/// Zero if it cannot be named that way.
pub fn item(path: &[u16]) -> u64 {
    let list = list_of(path);
    let mut item = 0;
    // SAFETY: the list is ours; if null, the function says so.
    unsafe {
        SHCreateItemFromIDList(list, ITEM.as_ptr(), &mut item);
        CoTaskMemFree(list);
    }
    item
}

pub fn array(paths: &[Vec<u16>]) -> u64 {
    let lists: Vec<*mut u8> = paths.iter().map(|path| list_of(path)).collect();
    let mut array = 0;
    // SAFETY: the lists are ours.
    unsafe {
        if !lists.iter().any(|list| list.is_null()) {
            SHCreateShellItemArrayFromIDLists(lists.len() as u32, lists.as_ptr(), &mut array);
        }
        lists.into_iter().for_each(|list| CoTaskMemFree(list));
    }
    array
}

/// The path of an item given by the program.
pub unsafe fn path(item: u64) -> Option<Vec<u16>> {
    type Name = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;
    const PATH: u32 = 0x8005_8000;
    /// It can be used as a folder even if it is not on the disk, like the computer.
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
