//! Lo que hay en una carpeta (`IEnumIDList`), elemento a elemento.

use crate::items::{COMPUTER, Found, Place, element, give, look};
use crate::object::{Object, Table, interface, query};
use crate::paths::is_folder;
use crate::text::*;
use crate::{E_INVALIDARG, S_FALSE, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

const ENUMERATOR: u128 = interface(0x214F2);

/// Qué se pide (`SHCONTF_*`).
const FOLDERS: u32 = 0x20;
const FILES: u32 = 0x40;
const HIDDEN: u32 = 0x80;
const PROTECTED: u32 = 0x1_0000;

const IS_HIDDEN: u32 = 2;
const IS_SYSTEM: u32 = 4;
const IS_FOLDER: u32 = 0x10;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
}

struct List {
    elements: Vec<Vec<u8>>,
    at: Lock<usize>,
}

type This = Object<List>;

static TABLE: Table<7> = Table([
    list_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    next as *const (),
    skip as *const (),
    reset as *const (),
    copy as *const (),
]);

fn is_wanted(found: &Found, wanted: u32) -> bool {
    let has = |bits: u32| found.attributes & bits == bits;
    let kind = if has(IS_FOLDER) { FOLDERS } else { FILES };
    let is_secret = has(IS_HIDDEN | IS_SYSTEM) && wanted & PROTECTED == 0;
    let is_hidden = has(IS_HIDDEN) && wanted & HIDDEN == 0;
    wanted & kind != 0 && !is_secret && !is_hidden
}

fn in_folder(path: &[u16], wanted: u32) -> Result<Vec<Vec<u8>>, i32> {
    let mut elements = Vec::new();
    look(path, |found| {
        let name = found.name();
        let is_link = name.iter().all(|&c| c == DOT);
        if !is_link && is_wanted(found, wanted) {
            elements.push(element(name));
        }
    })?;
    Ok(elements)
}

fn drives() -> Vec<Vec<u8>> {
    // SAFETY: solo devuelve un número.
    let present = unsafe { GetLogicalDrives() };
    let letters = (0..26u16).filter(|at| present >> at & 1 != 0);
    letters
        .map(|at| element(&[b'A' as u16 + at, COLON, BACKSLASH]))
        .collect()
}

/// Los elementos que hay en un sitio, lo que se haya pedido.
pub fn elements(place: &Place, wanted: u32) -> Result<Vec<Vec<u8>>, i32> {
    Ok(match place {
        Place::Path(path) => in_folder(path, wanted)?,
        Place::Computer if wanted & FOLDERS != 0 => drives(),
        Place::Computer => Vec::new(),
        Place::Bin => {
            let all = crate::bin::list(None);
            let wanted = all.iter().filter(|one| {
                let kind = if is_folder(&one.path) { FOLDERS } else { FILES };
                wanted & kind != 0
            });
            wanted.map(|one| element(&one.path)).collect()
        }
        Place::Desktop => {
            let mut elements = in_folder(&crate::items::desktop(), wanted).unwrap_or_default();
            if wanted & FOLDERS != 0 {
                let own = [COMPUTER.to_vec(), crate::bin::ELEMENT.to_vec()];
                elements.splice(0..0, own);
            }
            elements
        }
    })
}

/// Lo mismo, como objeto.
pub fn of(place: &Place, wanted: u32) -> Result<u64, i32> {
    Ok(listed(elements(place, wanted)?))
}

/// Unos elementos ya sabidos, como objeto.
pub fn listed(elements: Vec<Vec<u8>>) -> u64 {
    let at = Lock::new(0);
    This::create(&TABLE, List { elements, at })
}

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ENUMERATOR]) }
}

unsafe extern "system" fn next(this: u64, count: u32, target: *mut *mut u8, done: *mut u32) -> i32 {
    if target.is_null() || done.is_null() && count != 1 {
        return E_INVALIDARG;
    }
    let list = unsafe { &This::at(this).data };
    let mut at = list.at.lock();
    let mut given = 0;
    while given < count {
        // SAFETY: caben `count`.
        let place = unsafe { target.add(given as usize) };
        let Some(element) = list.elements.get(*at) else {
            unsafe { *place = ptr::null_mut() };
            break;
        };
        let status = unsafe { give(place, element) };
        if status != S_OK {
            return status;
        }
        *at += 1;
        given += 1;
    }
    if !done.is_null() {
        unsafe { *done = given };
    }
    if given == count { S_OK } else { S_FALSE }
}

unsafe extern "system" fn skip(this: u64, count: u32) -> i32 {
    let list = unsafe { &This::at(this).data };
    let mut at = list.at.lock();
    let wanted = *at + count as usize;
    *at = wanted.min(list.elements.len());
    if *at == wanted { S_OK } else { S_FALSE }
}

unsafe extern "system" fn reset(this: u64) -> i32 {
    *unsafe { &This::at(this).data }.at.lock() = 0;
    S_OK
}

unsafe extern "system" fn copy(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let list = &This::at(this).data;
        let twin = List {
            elements: list.elements.clone(),
            at: Lock::new(*list.at.lock()),
        };
        *target = This::create(&TABLE, twin);
    }
    S_OK
}
