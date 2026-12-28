//! Atoms of the program: a number for each text, and the text for each number. Those of
//! `GlobalAddAtom` are in `atoms.rs`; here, their versions in single-byte letters.

use crate::atoms::{GlobalAddAtomW, GlobalFindAtomW, GlobalGetAtomNameW};
use crate::text::to_wide;
use crate::{SetLastError, error};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;

/// From here on the numbers belong to texts. Those before represent themselves.
const FIRST: u16 = 0xC000;
const MOST: usize = 0x4000;
const MAX_LENGTH: usize = 255;

struct Atom {
    name: Vec<u16>,
    uses: u32,
}

/// Those no longer used leave their place free for the next one.
static ATOMS: Lock<Vec<Option<Atom>>> = Lock::new(Vec::new());

enum Name {
    Number(u16),
    Text(Vec<u16>),
}

/// A text, or a number: in place of the pointer (`MAKEINTATOM`) or written as "#123".
fn name_of(text: &[u16]) -> Result<Name, u32> {
    let text = text.strip_suffix(&[0]).unwrap_or(text);
    if text.len() > MAX_LENGTH || text.is_empty() {
        return Err(error::INVALID_PARAMETER);
    }
    if let [first, digits @ ..] = text
        && *first == b'#' as u16
        && let Ok(number) = String::from_utf16_lossy(digits).parse::<u16>()
    {
        return match (1..FIRST).contains(&number) {
            true => Ok(Name::Number(number)),
            false => Err(error::INVALID_PARAMETER),
        };
    }
    Ok(Name::Text(text.to_vec()))
}

fn number_in(pointer: u64) -> Option<Result<Name, u32>> {
    let number = u16::try_from(pointer).ok()?;
    Some(match (1..FIRST).contains(&number) {
        true => Ok(Name::Number(number)),
        false => Err(error::INVALID_PARAMETER),
    })
}

unsafe fn wide_name(name: *const u16) -> Result<Name, u32> {
    if let Some(number) = number_in(name as u64) {
        return number;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        name_of(slice::from_raw_parts(name, length))
    }
}

unsafe fn narrow_name(name: *const u8) -> Result<Name, u32> {
    // SAFETY: the caller guarantees it.
    number_in(name as u64).unwrap_or_else(|| name_of(&unsafe { to_wide(name) }))
}

fn is_same(a: &[u16], b: &[u16]) -> bool {
    let lower = |text: &[u16]| String::from_utf16_lossy(text).to_lowercase();
    lower(a) == lower(b)
}

fn position(atoms: &[Option<Atom>], name: &[u16]) -> Option<usize> {
    let is_it = |atom: &Option<Atom>| atom.as_ref().is_some_and(|a| is_same(&a.name, name));
    atoms.iter().position(is_it)
}

fn finish(result: Result<u16, u32>) -> u16 {
    result.unwrap_or_else(|error| {
        SetLastError(error);
        0
    })
}

fn add(name: Result<Name, u32>) -> Result<u16, u32> {
    let name = match name? {
        Name::Number(number) => return Ok(number),
        Name::Text(name) => name,
    };
    let mut atoms = ATOMS.lock();
    if let Some(at) = position(&atoms, &name) {
        if let Some(atom) = &mut atoms[at] {
            atom.uses += 1;
        }
        return Ok(FIRST + at as u16);
    }
    let new = Some(Atom { name, uses: 1 });
    let at = match atoms.iter().position(Option::is_none) {
        Some(at) => {
            atoms[at] = new;
            at
        }
        None if atoms.len() < MOST => {
            atoms.push(new);
            atoms.len() - 1
        }
        None => return Err(error::NOT_ENOUGH_MEMORY),
    };
    Ok(FIRST + at as u16)
}

fn find(name: Result<Name, u32>) -> Result<u16, u32> {
    match name? {
        Name::Number(number) => Ok(number),
        Name::Text(name) => position(&ATOMS.lock(), &name)
            .map(|at| FIRST + at as u16)
            .ok_or(error::FILE_NOT_FOUND),
    }
}

fn name(atom: u16) -> Result<Vec<u16>, u32> {
    match atom {
        0 => Err(error::INVALID_PARAMETER),
        1..FIRST => Ok(alloc::format!("#{atom}").encode_utf16().collect()),
        _ => match ATOMS.lock().get((atom - FIRST) as usize) {
            Some(Some(atom)) => Ok(atom.name.clone()),
            _ => Err(error::INVALID_HANDLE),
        },
    }
}

/// Writes whatever fits of the text and its null. Returns how much it has written, without the
/// null.
unsafe fn copy<T: Copy + Default>(text: &[T], target: *mut T, size: i32) -> u32 {
    if size <= 0 || target.is_null() {
        SetLastError(error::MORE_DATA);
        return 0;
    }
    let count = text.len().min(size as usize - 1);
    // SAFETY: the caller guarantees it.
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        target.add(count).write(T::default());
    }
    count as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn InitAtomTable(_size: u32) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAtomW(name: *const u16) -> u16 {
    finish(add(unsafe { wide_name(name) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAtomA(name: *const u8) -> u16 {
    finish(add(unsafe { narrow_name(name) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindAtomW(name: *const u16) -> u16 {
    finish(find(unsafe { wide_name(name) }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindAtomA(name: *const u8) -> u16 {
    finish(find(unsafe { narrow_name(name) }))
}

/// Returns 0 on success, and otherwise the same atom.
#[unsafe(no_mangle)]
pub extern "system" fn DeleteAtom(atom: u16) -> u16 {
    let Some(at) = atom.checked_sub(FIRST) else {
        return 0;
    };
    let mut atoms = ATOMS.lock();
    let Some(place) = atoms.get_mut(at as usize) else {
        SetLastError(error::INVALID_HANDLE);
        return atom;
    };
    match place {
        Some(found) if found.uses > 1 => found.uses -= 1,
        Some(_) => *place = None,
        None => {
            SetLastError(error::INVALID_HANDLE);
            return atom;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAtomNameW(atom: u16, target: *mut u16, size: i32) -> u32 {
    match name(atom) {
        Ok(name) => unsafe { copy(&name, target, size) },
        Err(error) => {
            SetLastError(error);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAtomNameA(atom: u16, target: *mut u8, size: i32) -> u32 {
    match name(atom) {
        Ok(name) => unsafe { copy(String::from_utf16_lossy(&name).as_bytes(), target, size) },
        Err(error) => {
            SetLastError(error);
            0
        }
    }
}

// --- The global ones ---

/// Calls the two-byte version with the text, or with the number that goes in its place.
unsafe fn with_wide(name: *const u8, call: unsafe extern "system" fn(*const u16) -> u16) -> u16 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if u16::try_from(name as u64).is_ok() {
            return call(name.cast());
        }
        call(to_wide(name).as_ptr())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalAddAtomA(name: *const u8) -> u16 {
    unsafe { with_wide(name, GlobalAddAtomW) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalFindAtomA(name: *const u8) -> u16 {
    unsafe { with_wide(name, GlobalFindAtomW) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalGetAtomNameA(atom: u16, target: *mut u8, size: i32) -> u32 {
    let mut name = [0; MAX_LENGTH + 1];
    // SAFETY: `name` is as long as stated, and the caller guarantees the rest.
    unsafe {
        let length = GlobalGetAtomNameW(atom, name.as_mut_ptr(), name.len() as i32) as usize;
        if length == 0 {
            return 0;
        }
        let text = String::from_utf16_lossy(&name[..length]);
        copy(text.as_bytes(), target, size)
    }
}
