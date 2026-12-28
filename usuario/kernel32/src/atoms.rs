//! Atoms: numbers that represent a text. The global ones in Windows belong to all programs; here
//! each one has its own, and they are only valid inside it.

use crate::text::{copy_text, wide};
use crate::{SetLastError, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

const FIRST: usize = 0xC000;
const LAST: usize = 0xFFFF;
const LONGEST: usize = 255;

struct Atom {
    name: Vec<u16>,
    /// How many times it has been requested, minus the times it has been deleted. With zero, the
    /// slot is free.
    uses: u32,
}

static ATOMS: Lock<Vec<Atom>> = Lock::new(Vec::new());

fn lower(name: &[u16]) -> String {
    let text = String::from_utf16_lossy(name);
    text.chars().flat_map(char::to_lowercase).collect()
}

/// What is given instead of a text: the number itself, or `#` and the number.
unsafe fn number(name: *const u16) -> Option<u16> {
    if name.addr() <= LAST {
        return Some(name.addr() as u16);
    }
    let digits = unsafe { wide(name) }.strip_prefix(&[b'#' as u16])?;
    let text = String::from_utf16(digits).ok()?;
    text.parse().ok().filter(|&n| (n as usize) < FIRST)
}

fn position(atoms: &[Atom], name: &[u16]) -> Option<usize> {
    let name = lower(name);
    atoms
        .iter()
        .position(|atom| atom.uses > 0 && lower(&atom.name) == name)
}

/// `None` if it cannot be the name of one, with the error already recorded.
unsafe fn valid_name<'a>(name: *const u16) -> Option<&'a [u16]> {
    let name = unsafe { wide(name) };
    let error = match name.len() {
        0 => error::INVALID_NAME,
        1..=LONGEST => return Some(name),
        _ => error::INVALID_PARAMETER,
    };
    SetLastError(error);
    None
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalAddAtomW(name: *const u16) -> u16 {
    if let Some(number) = unsafe { number(name) } {
        return number;
    }
    let Some(name) = (unsafe { valid_name(name) }) else {
        return 0;
    };
    let mut atoms = ATOMS.lock();
    if let Some(at) = position(&atoms, name) {
        atoms[at].uses += 1;
        return (FIRST + at) as u16;
    }
    let new = Atom {
        name: name.to_vec(),
        uses: 1,
    };
    let at = match atoms.iter().position(|atom| atom.uses == 0) {
        Some(free) => {
            atoms[free] = new;
            free
        }
        None if FIRST + atoms.len() > LAST => return fail(error::NOT_ENOUGH_MEMORY) as u16,
        None => {
            atoms.push(new);
            atoms.len() - 1
        }
    };
    (FIRST + at) as u16
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalFindAtomW(name: *const u16) -> u16 {
    if let Some(number) = unsafe { number(name) } {
        return number;
    }
    let Some(name) = (unsafe { valid_name(name) }) else {
        return 0;
    };
    match position(&ATOMS.lock(), name) {
        Some(at) => (FIRST + at) as u16,
        None => fail(error::FILE_NOT_FOUND) as u16,
    }
}

/// Always gives zero: if it does not exist, only the error tells.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalDeleteAtom(atom: u16) -> u16 {
    let Some(at) = (atom as usize).checked_sub(FIRST) else {
        return 0;
    };
    match ATOMS.lock().get_mut(at).filter(|atom| atom.uses > 0) {
        Some(atom) => {
            atom.uses -= 1;
            0
        }
        None => fail(error::INVALID_HANDLE) as u16,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalGetAtomNameW(atom: u16, target: *mut u16, size: i32) -> u32 {
    if size <= 0 || target.is_null() {
        return fail(error::INVALID_PARAMETER) as u32;
    }
    let mut name = match (atom as usize).checked_sub(FIRST) {
        None if atom == 0 => return fail(error::INVALID_HANDLE) as u32,
        None => alloc::format!("#{atom}").encode_utf16().collect(),
        Some(at) => match ATOMS.lock().get(at).filter(|atom| atom.uses > 0) {
            Some(atom) => atom.name.clone(),
            None => return fail(error::INVALID_HANDLE) as u32,
        },
    };
    name.truncate(size as usize - 1);
    // SAFETY: once cut it fits, and the caller guarantees the space.
    unsafe { copy_text(&name, target, size as u32) }
}
