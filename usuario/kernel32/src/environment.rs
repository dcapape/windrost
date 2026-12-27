//! Variables de entorno: una lista de `NOMBRE=valor` acabada en un texto vacío.

use crate::native::parameters;
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, SetLastError, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering};

const EQUALS: u16 = b'=' as u16;

static LOCK: Lock<()> = Lock::new(());

/// Longitud de una lista, con el nulo final.
unsafe fn block_length(block: *const u16) -> usize {
    let mut length = 0;
    loop {
        let variable = unsafe { wide(block.add(length)) };
        length += variable.len() + 1;
        if variable.is_empty() {
            return length;
        }
    }
}

/// Copia de la lista entera, con el nulo final.
pub fn block() -> Vec<u16> {
    let _guard = LOCK.lock();
    // SAFETY: el núcleo pone la lista, y solo se cambia con el cerrojo.
    unsafe {
        let start = (*parameters()).environment.cast_const();
        core::slice::from_raw_parts(start, block_length(start)).to_vec()
    }
}

/// Copia de la lista que da un programa.
pub unsafe fn copy(start: *const u16) -> Vec<u16> {
    unsafe { core::slice::from_raw_parts(start, block_length(start)).to_vec() }
}

fn upper(c: u16) -> u16 {
    match c {
        c @ 0x61..=0x7A => c - 0x20,
        c => c,
    }
}

fn has_name(variable: &[u16], name: &[u16]) -> bool {
    // Algunas empiezan por «=», como las carpetas de cada unidad.
    let equals = variable.iter().skip(1).position(|&c| c == EQUALS);
    equals.is_some_and(|at| {
        let found = &variable[..at + 1];
        found.len() == name.len() && found.iter().zip(name).all(|(&a, &b)| upper(a) == upper(b))
    })
}

fn variables(block: &[u16]) -> impl Iterator<Item = &[u16]> {
    block.split(|&c| c == 0).take_while(|v| !v.is_empty())
}

pub fn find(name: &[u16]) -> Option<Vec<u16>> {
    let block = block();
    let mut variables = variables(&block);
    let value = variables
        .find(|variable| has_name(variable, name))
        .map(|variable| variable[name.len() + 1..].to_vec());
    if value.is_none() {
        fail(error::ENVVAR_NOT_FOUND);
    }
    value
}

/// Los valores vacíos dan cero, así que hay que poder distinguirlos de un error.
fn found<T: Copy + Default>(value: &[T], buffer: *mut T, size: u32) -> u32 {
    SetLastError(0);
    // SAFETY: lo garantiza quien llama a la función exportada.
    unsafe { copy_text(value, buffer, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableW(
    name: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    find(unsafe { wide(name) }).map_or(0, |value| found(&value, buffer, size))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnvironmentVariableA(
    name: *const u8,
    buffer: *mut u8,
    size: u32,
) -> u32 {
    let name = unsafe { to_wide(name) };
    find(unsafe { wide(pointer(&name)) }).map_or(0, |value| {
        found(String::from_utf16_lossy(&value).as_bytes(), buffer, size)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> Bool {
    /// Si la lista actual es de aquí o la puso el núcleo.
    static OWNED: AtomicBool = AtomicBool::new(false);
    let name = unsafe { wide(name) };
    if name.is_empty() || name[1..].contains(&EQUALS) {
        return fail(error::INVALID_PARAMETER);
    }
    let old = block();
    let mut list: Vec<&[u16]> = variables(&old).filter(|v| !has_name(v, name)).collect();
    let existed = list.len() < variables(&old).count();
    let variable;
    if !value.is_null() {
        variable = [name, &[EQUALS], unsafe { wide(value) }].concat();
        list.push(&variable);
        // Windows las mantiene ordenadas.
        let key = |v: &[u16]| -> Vec<u16> {
            let end = v.iter().skip(1).position(|&c| c == EQUALS);
            v[..end.map_or(v.len(), |i| i + 1)]
                .iter()
                .map(|&c| upper(c))
                .collect()
        };
        list.sort_by_key(|v| key(v));
    } else if !existed {
        // Quitar una que no está no es un fallo.
        return TRUE;
    }
    let mut new: Vec<u16> = Vec::new();
    for variable in list {
        new.extend(variable);
        new.push(0);
    }
    new.push(0);

    let new = new.leak().as_mut_ptr();
    let _guard = LOCK.lock();
    // SAFETY: nadie más usa la lista mientras se tiene el cerrojo.
    unsafe {
        let old = core::mem::replace(&mut (*parameters()).environment, new);
        if OWNED.swap(true, Ordering::Relaxed) {
            crate::memory::HeapFree(comun::user::process_heap(), 0, old.cast());
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnvironmentVariableA(name: *const u8, value: *const u8) -> Bool {
    let (name, value) = unsafe { (to_wide(name), to_wide(value)) };
    unsafe { SetEnvironmentVariableW(pointer(&name), pointer(&value)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsW() -> *mut u16 {
    block().leak().as_mut_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeEnvironmentStringsW(block: *mut u16) -> Bool {
    unsafe { crate::memory::HeapFree(comun::user::process_heap(), 0, block.cast()) }
}

/// Las variables con que empezaría un programa de ese usuario: como solo hay uno, las de este.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnvironmentBlock(
    target: *mut *mut u16,
    _token: u64,
    _inherit: Bool,
) -> Bool {
    unsafe { *target = GetEnvironmentStringsW() };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DestroyEnvironmentBlock(block: *mut u16) -> Bool {
    unsafe { FreeEnvironmentStringsW(block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStrings() -> *mut u8 {
    let text = String::from_utf16_lossy(&block());
    text.into_bytes().leak().as_mut_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsA() -> *mut u8 {
    GetEnvironmentStrings()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeEnvironmentStringsA(block: *mut u8) -> Bool {
    unsafe { crate::memory::HeapFree(comun::user::process_heap(), 0, block) }
}

/// Sustituye `%NOMBRE%` por su valor. Cuenta el nulo final en el resultado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsW(
    source: *const u16,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    const PERCENT: u16 = b'%' as u16;
    let mut rest = unsafe { wide(source) };
    let mut result = Vec::new();
    while let Some(start) = rest.iter().position(|&c| c == PERCENT) {
        result.extend(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.iter().position(|&c| c == PERCENT);
        match end.and_then(|end| Some((end, find(&after[..end])?))) {
            Some((end, value)) => {
                result.extend(value);
                rest = &after[end + 1..];
            }
            None => {
                result.push(PERCENT);
                rest = after;
            }
        }
    }
    result.extend(rest);
    unsafe { copy_text(&result, buffer, size) };
    result.len() as u32 + 1
}
