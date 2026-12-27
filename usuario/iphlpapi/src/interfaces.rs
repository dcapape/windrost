//! De un nombre de la tarjeta a otro: su número, su identificador, su GUID y sus textos.

use crate::{Card, NO_WAIT, TYPE_ETHERNET, cards, error, luid, set_error};
use alloc::string::String;
use alloc::vec::Vec;

pub type Guid = [u8; 16];

impl Card {
    pub fn luid(&self) -> u64 {
        luid(self.kind, self.index)
    }

    /// El mismo que se da escrito.
    pub fn guid(&self) -> Guid {
        let mut guid = [0; 16];
        guid[12..].copy_from_slice(&self.index.to_be_bytes());
        guid
    }

    /// El que le pone el sistema: la clase y el número.
    pub fn system_name(&self) -> String {
        let kind = match self.kind {
            TYPE_ETHERNET => "ethernet",
            _ => "loopback",
        };
        alloc::format!("{kind}_{}", self.index)
    }
}

fn search(is_it: impl Fn(&Card) -> bool) -> Option<Card> {
    cards(NO_WAIT).into_iter().find(is_it)
}

/// Escribe el dato de la tarjeta, o cero y un error si no hay ninguna así.
unsafe fn give<T: Copy + Default>(found: Option<T>, target: *mut T, missing: u32) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write_unaligned(found.unwrap_or_default()) };
    if found.is_some() { 0 } else { missing }
}

unsafe fn read<T: Copy>(source: *const T) -> Option<T> {
    // SAFETY: lo garantiza quien llama.
    (!source.is_null()).then(|| unsafe { source.read_unaligned() })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToIndex(id: *const u64, index: *mut u32) -> u32 {
    unsafe {
        let id = read(id);
        let found = search(|card| Some(card.luid()) == id).map(|card| card.index);
        give(found, index, error::INVALID_PARAMETER)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceIndexToLuid(index: u32, id: *mut u64) -> u32 {
    let found = search(|card| card.index == index).map(|card| card.luid());
    unsafe { give(found, id, error::FILE_NOT_FOUND) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToGuid(id: *const u64, guid: *mut Guid) -> u32 {
    unsafe {
        let id = read(id);
        let found = search(|card| Some(card.luid()) == id).map(|card| card.guid());
        give(found, guid, error::INVALID_PARAMETER)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceGuidToLuid(guid: *const Guid, id: *mut u64) -> u32 {
    unsafe {
        let guid = read(guid);
        let found = search(|card| Some(card.guid()) == guid).map(|card| card.luid());
        give(found, id, error::INVALID_PARAMETER)
    }
}

/// Con longitudes en letras y contando el nulo.
unsafe fn give_text<T: Copy + From<u8>>(text: Option<Vec<T>>, target: *mut T, size: usize) -> u32 {
    let Some(text) = text.filter(|_| !target.is_null()) else {
        return error::INVALID_PARAMETER;
    };
    if text.len() >= size {
        return error::NOT_ENOUGH_MEMORY;
    }
    // SAFETY: cabe, con el nulo.
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
        target.add(text.len()).write(T::from(0));
    }
    0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

unsafe fn wide_text(text: *const u16) -> Vec<u16> {
    // SAFETY: acaba en nulo.
    let units = (0..).map(|at| unsafe { *text.add(at) });
    units.take_while(|&unit| unit != 0).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToNameW(
    id: *const u64,
    target: *mut u16,
    size: usize,
) -> u32 {
    unsafe {
        let id = read(id);
        let found = search(|card| Some(card.luid()) == id);
        give_text(found.map(|card| wide(&card.system_name())), target, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToNameA(
    id: *const u64,
    target: *mut u8,
    size: usize,
) -> u32 {
    unsafe {
        let id = read(id);
        let found = search(|card| Some(card.luid()) == id);
        give_text(
            found.map(|card| card.system_name().into_bytes()),
            target,
            size,
        )
    }
}

/// El que ve el usuario.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceLuidToAlias(
    id: *const u64,
    target: *mut u16,
    size: usize,
) -> u32 {
    unsafe {
        let id = read(id);
        let found = search(|card| Some(card.luid()) == id);
        give_text(found.map(|card| wide(card.text)), target, size)
    }
}

const INVALID_NAME: u32 = 123;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceNameToLuidW(name: *const u16, id: *mut u64) -> u32 {
    if name.is_null() {
        return INVALID_NAME;
    }
    unsafe {
        let name = wide_text(name);
        let found = search(|card| wide(&card.system_name()) == name);
        give(found.map(|card| card.luid()), id, INVALID_NAME)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceNameToLuidA(name: *const i8, id: *mut u64) -> u32 {
    if name.is_null() {
        return INVALID_NAME;
    }
    unsafe {
        let name = core::ffi::CStr::from_ptr(name).to_bytes();
        let found = search(|card| card.system_name().as_bytes() == name);
        give(found.map(|card| card.luid()), id, INVALID_NAME)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertInterfaceAliasToLuid(name: *const u16, id: *mut u64) -> u32 {
    if name.is_null() {
        return error::INVALID_PARAMETER;
    }
    unsafe {
        let name = String::from_utf16_lossy(&wide_text(name));
        let found = search(|card| card.text.eq_ignore_ascii_case(&name));
        give(found.map(|card| card.luid()), id, error::INVALID_PARAMETER)
    }
}

/// Cero si no hay ninguna.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn if_nametoindex(name: *const i8) -> u32 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: acaba en nulo.
    let name = unsafe { core::ffi::CStr::from_ptr(name) }.to_bytes();
    // También vale el número escrito.
    let number = str::from_utf8(name).ok().and_then(|name| name.parse().ok());
    let found = search(|card| card.system_name().as_bytes() == name || Some(card.index) == number);
    found.map_or(0, |card| card.index)
}

/// En `target` caben 257 letras (`IF_NAMESIZE`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn if_indextoname(index: u32, target: *mut u8) -> *mut u8 {
    const SIZE: usize = 257;
    let found = search(|card| card.index == index);
    let name = found.map(|card| card.system_name().into_bytes());
    match unsafe { give_text(name, target, SIZE) } {
        0 => target,
        error => {
            set_error(error);
            core::ptr::null_mut()
        }
    }
}

/// El número con el que lo enseñan los programas de antes.
#[unsafe(no_mangle)]
pub extern "system" fn GetFriendlyIfIndex(index: u32) -> u32 {
    index & 0x00FF_FFFF
}

// --- Compartimentos: solo está el primero ---

const COMPARTMENT: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThreadCompartmentId() -> u32 {
    COMPARTMENT
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCurrentThreadCompartmentId(id: u32) -> u32 {
    match id {
        0 | COMPARTMENT => 0,
        _ => error::INVALID_PARAMETER,
    }
}
