//! Atoms: numbers that represent a text. The global ones belong to all programs, so they are in
//! shared memory, which lasts as long as some program that uses them is open.

use crate::mapping::{CreateFileMappingW, MapViewOfFile};
use crate::sync::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use crate::text::{copy_text, wide};
use crate::{GetLastError, INVALID_HANDLE, SetLastError, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::keeper;
use comun::user::Lock;

const FIRST: usize = 0xC000;
const LAST: usize = 0xFFFF;
const LONGEST: usize = 255;
/// How many fit. In Windows, up to 16384, but nobody uses so many.
const ROOM: usize = 2048;

/// It starts out with zeros.
#[repr(C)]
struct Atom {
    /// How many times it has been requested, minus the times it has been deleted. With zero, the
    /// slot is free.
    uses: u32,
    length: u16,
    name: [u16; LONGEST],
}

impl Atom {
    fn name(&self) -> &[u16] {
        &self.name[..(self.length as usize).min(LONGEST)]
    }
}

/// The mutex and the memory, which are requested the first time and never closed.
static SHARED: Lock<Option<(u64, usize)>> = Lock::new(None);

fn shared() -> Option<(u64, usize)> {
    const READ_WRITE: u32 = 4;
    const VIEW: u32 = 6;
    let mut shared = SHARED.lock();
    if shared.is_none() {
        let name = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
        let (mutex, memory) = (name(keeper::ATOMS_MUTEX), name(keeper::ATOMS));
        let size = (ROOM * size_of::<Atom>()) as u32;
        // SAFETY: the names end in a null.
        let (mutex, address) = unsafe {
            let mutex = CreateMutexW(core::ptr::null(), 0, mutex.as_ptr());
            let none = core::ptr::null();
            let memory =
                CreateFileMappingW(INVALID_HANDLE, none, READ_WRITE, 0, size, memory.as_ptr());
            (mutex, MapViewOfFile(memory, VIEW, 0, 0, 0))
        };
        if mutex != 0 && address != 0 {
            *shared = Some((mutex, address as usize));
        }
    }
    *shared
}

/// Uses the table while no other program does. The error of the thread stays as it was, unless
/// there is no memory for the table.
fn with_atoms<T>(use_them: impl FnOnce(&mut [Atom]) -> T) -> Option<T> {
    const FOREVER: u32 = u32::MAX;
    let before = GetLastError();
    let Some((mutex, address)) = shared() else {
        SetLastError(error::NOT_ENOUGH_MEMORY);
        return None;
    };
    WaitForSingleObject(mutex, FOREVER);
    // SAFETY: the memory has that size, any contents are valid, and nobody else uses it during
    // this turn.
    let atoms = unsafe { core::slice::from_raw_parts_mut(address as *mut Atom, ROOM) };
    let result = use_them(atoms);
    ReleaseMutex(mutex);
    SetLastError(before);
    Some(result)
}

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
        .position(|atom| atom.uses > 0 && lower(atom.name()) == name)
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
    let added = with_atoms(|atoms| {
        if let Some(at) = position(atoms, name) {
            atoms[at].uses += 1;
            return Some(at);
        }
        let free = atoms.iter().position(|atom| atom.uses == 0)?;
        let atom = &mut atoms[free];
        atom.name[..name.len()].copy_from_slice(name);
        (atom.length, atom.uses) = (name.len() as u16, 1);
        Some(free)
    });
    match added {
        Some(Some(at)) => (FIRST + at) as u16,
        _ => fail(error::NOT_ENOUGH_MEMORY) as u16,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalFindAtomW(name: *const u16) -> u16 {
    if let Some(number) = unsafe { number(name) } {
        return number;
    }
    let Some(name) = (unsafe { valid_name(name) }) else {
        return 0;
    };
    match with_atoms(|atoms| position(atoms, name)) {
        Some(Some(at)) => (FIRST + at) as u16,
        Some(None) => fail(error::FILE_NOT_FOUND) as u16,
        None => 0,
    }
}

/// Specific to windrost, for `NtQueryInformationAtom`: how many times it has been added, or zero.
#[unsafe(no_mangle)]
pub extern "system" fn MiOsGlobalAtomUses(atom: u16) -> u32 {
    let Some(at) = (atom as usize).checked_sub(FIRST) else {
        return (atom != 0) as u32;
    };
    let uses = with_atoms(|atoms| atoms.get(at).map_or(0, |atom| atom.uses));
    uses.unwrap_or(0)
}

/// Always gives zero: if it does not exist, only the error tells.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalDeleteAtom(atom: u16) -> u16 {
    let Some(at) = (atom as usize).checked_sub(FIRST) else {
        return 0;
    };
    let deleted = with_atoms(|atoms| {
        let atom = atoms.get_mut(at).filter(|atom| atom.uses > 0);
        atom.map(|atom| atom.uses -= 1)
    });
    match deleted {
        Some(None) => fail(error::INVALID_HANDLE) as u16,
        _ => 0,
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
        Some(at) => match with_atoms(|atoms| {
            let atom = atoms.get(at).filter(|atom| atom.uses > 0);
            atom.map(|atom| atom.name().to_vec())
        }) {
            Some(Some(name)) => name,
            _ => return fail(error::INVALID_HANDLE) as u32,
        },
    };
    name.truncate(size as usize - 1);
    // SAFETY: once cut it fits, and the caller guarantees the space.
    unsafe { copy_text(&name, target, size as u32) }
}
