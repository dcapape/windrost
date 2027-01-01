//! Tables of a program: atoms, which are numbered names, and handles.

use crate::path::from_pointer as wide;
use crate::strings::upper;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Status;

const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
const WAS_LOCKED: Status = Status(0x4000_0019);
/// The first number of those with a name. Those below are their own name.
const FIRST: u16 = 0xC000;
const MOST: usize = 0x4000;
const LONGEST: usize = 255;

struct Atom {
    name: Vec<u16>,
    uses: u32,
    /// It is only deleted with the whole table.
    is_pinned: bool,
}

pub struct Table {
    atoms: crate::sync::Lock<Vec<Option<Atom>>>,
}

enum Name<'a> {
    Number(u16),
    Text(&'a [u16]),
}

/// A number, in the pointer itself or as `#123`, or a text.
unsafe fn name_of<'a>(name: *const u16) -> Result<Name<'a>, Status> {
    if name.addr() < FIRST as usize {
        return match name.addr() as u16 {
            0 => Err(Status::INVALID_PARAMETER),
            number => Ok(Name::Number(number)),
        };
    }
    let text = unsafe { wide(name) };
    if let Some(digits) = text.strip_prefix(&[b'#' as u16])
        && !digits.is_empty()
    {
        let number = digits.iter().try_fold(0_u32, |total, &unit| {
            let digit = char::from_u32(unit as u32)?.to_digit(10)?;
            Some((total * 10 + digit).min(FIRST as u32))
        });
        match number {
            Some(0) => return Err(Status::INVALID_PARAMETER),
            Some(number) if number < FIRST as u32 => return Ok(Name::Number(number as u16)),
            _ => {}
        }
    }
    match text.len() {
        0 => Err(Status::OBJECT_NAME_INVALID),
        1..=LONGEST => Ok(Name::Text(text)),
        _ => Err(Status::INVALID_PARAMETER),
    }
}

fn position(atoms: &[Option<Atom>], name: &[u16]) -> Option<usize> {
    let is_same = |atom: &Atom| {
        let pairs = || atom.name.iter().zip(name);
        atom.name.len() == name.len() && pairs().all(|(&a, &b)| upper(a) == upper(b))
    };
    atoms
        .iter()
        .position(|one| one.as_ref().is_some_and(is_same))
}

fn slot(atom: u16) -> Option<usize> {
    atom.checked_sub(FIRST).map(usize::from)
}

/// The size is only a hint of how many there will be. A table that already exists is kept.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateAtomTable(size: u32, table: *mut *mut Table) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        if !(*table).is_null() {
            return match size {
                0 => Status::SUCCESS,
                _ => Status::INVALID_PARAMETER,
            };
        }
        *table = Box::into_raw(Box::new(Table {
            atoms: crate::sync::Lock::new(Vec::new()),
        }));
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDestroyAtomTable(table: *mut Table) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    drop(unsafe { Box::from_raw(table) });
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEmptyAtomTable(table: *const Table, pinned: u8) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    for one in unsafe { &*table }.atoms.lock().iter_mut() {
        if pinned != 0 || one.as_ref().is_some_and(|atom| !atom.is_pinned) {
            *one = None;
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddAtomToAtomTable(
    table: *const Table,
    name: *const u16,
    target: *mut u16,
) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let added = match unsafe { name_of(name) } {
        Err(status) => return status,
        Ok(Name::Number(number)) => number,
        Ok(Name::Text(name)) => {
            let mut atoms = unsafe { &*table }.atoms.lock();
            let at = match position(&atoms, name) {
                Some(at) => at,
                None => match atoms.iter().position(Option::is_none) {
                    Some(free) => free,
                    None if atoms.len() == MOST => return Status::NO_MEMORY,
                    None => {
                        atoms.push(None);
                        atoms.len() - 1
                    }
                },
            };
            let atom = atoms[at].get_or_insert_with(|| Atom {
                name: name.to_vec(),
                uses: 0,
                is_pinned: false,
            });
            atom.uses += 1;
            FIRST + at as u16
        }
    };
    if !target.is_null() {
        unsafe { *target = added };
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupAtomInAtomTable(
    table: *const Table,
    name: *const u16,
    target: *mut u16,
) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let found = match unsafe { name_of(name) } {
        Err(status) => return status,
        Ok(Name::Number(number)) => number,
        Ok(Name::Text(name)) => match position(&unsafe { &*table }.atoms.lock(), name) {
            Some(at) => FIRST + at as u16,
            None => return Status::OBJECT_NAME_NOT_FOUND,
        },
    };
    if !target.is_null() {
        unsafe { *target = found };
    }
    Status::SUCCESS
}

/// Does something with an atom that has a name. Those that are only a number are always there.
unsafe fn with_atom(
    table: *const Table,
    atom: u16,
    act: impl FnOnce(&mut Option<Atom>) -> Status,
) -> Status {
    if table.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let Some(at) = slot(atom) else {
        return match atom {
            0 => Status::INVALID_HANDLE,
            _ => Status::SUCCESS,
        };
    };
    match unsafe { &*table }.atoms.lock().get_mut(at) {
        Some(one) if one.is_some() => act(one),
        _ => Status::INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteAtomFromAtomTable(table: *const Table, atom: u16) -> Status {
    let delete = |one: &mut Option<Atom>| {
        let Some(atom) = one else {
            return Status::INVALID_HANDLE;
        };
        if atom.is_pinned {
            return WAS_LOCKED;
        }
        atom.uses -= 1;
        if atom.uses == 0 {
            *one = None;
        }
        Status::SUCCESS
    };
    unsafe { with_atom(table, atom, delete) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPinAtomInAtomTable(table: *const Table, atom: u16) -> Status {
    let pin = |one: &mut Option<Atom>| {
        if let Some(atom) = one {
            atom.is_pinned = true;
        }
        Status::SUCCESS
    };
    unsafe { with_atom(table, atom, pin) }
}

/// The length of the name goes in bytes, without the final null, which is also written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryAtomInAtomTable(
    table: *const Table,
    atom: u16,
    uses: *mut u32,
    pinned: *mut u32,
    name: *mut u16,
    length: *mut u32,
) -> Status {
    let mut found = (1, 1, Vec::new());
    let status = unsafe {
        with_atom(table, atom, |one| {
            if let Some(atom) = one {
                found = (atom.uses, atom.is_pinned as u32, atom.name.clone());
            }
            Status::SUCCESS
        })
    };
    if !status.is_success() {
        return status;
    }
    if slot(atom).is_none() {
        found.2 = alloc::format!("#{atom}").encode_utf16().collect();
    }
    let (count, is_pinned, text) = found;
    unsafe {
        if !uses.is_null() {
            *uses = count;
        }
        if !pinned.is_null() {
            *pinned = is_pinned;
        }
        if length.is_null() {
            return match name.is_null() {
                true => Status::SUCCESS,
                false => Status::INVALID_PARAMETER,
            };
        }
        let needed = size_of_val(text.as_slice()) as u32;
        let room = core::mem::replace(&mut *length, needed);
        if name.is_null() {
            return Status::SUCCESS;
        }
        if room < needed + 2 {
            return BUFFER_TOO_SMALL;
        }
        name.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *name.add(text.len()) = 0;
    }
    Status::SUCCESS
}

// --- Handles ---

/// `RTL_HANDLE_TABLE`. The free ones form a list, with the address of the next one at their start.
/// The program marks those that it uses with an odd number there.
#[repr(C)]
pub struct Handles {
    most: u32,
    size: u32,
    unused: [u32; 2],
    free: *mut u64,
    start: *mut u8,
    committed_end: *mut u8,
    end: *mut u8,
}

const _: () = assert!(size_of::<Handles>() == 0x30);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeHandleTable(most: u32, size: u32, table: *mut Handles) {
    let none = core::ptr::null_mut;
    let new = Handles {
        most,
        size,
        unused: [0; 2],
        free: core::ptr::null_mut(),
        start: none(),
        committed_end: none(),
        end: none(),
    };
    unsafe { table.write(new) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDestroyHandleTable(table: *mut Handles) -> Status {
    let start = core::mem::replace(&mut unsafe { &mut *table }.start, core::ptr::null_mut());
    if !start.is_null() {
        unsafe { crate::heap::RtlFreeHeap(comun::user::process_heap(), 0, start) };
    }
    let table = unsafe { &mut *table };
    table.free = core::ptr::null_mut();
    table.committed_end = core::ptr::null_mut();
    table.end = core::ptr::null_mut();
    Status::SUCCESS
}

/// The room for all of them is taken with the first one.
unsafe fn fill(table: &mut Handles) -> Option<()> {
    const ZEROED: u32 = 8;
    let (most, size) = (table.most as usize, table.size as usize);
    if most == 0 || size < size_of::<u64>() || !size.is_multiple_of(size_of::<u64>()) {
        return None;
    }
    let bytes = most.checked_mul(size)?;
    let heap = comun::user::process_heap();
    let start = unsafe { crate::heap::RtlAllocateHeap(heap, ZEROED, bytes) };
    if start.is_null() {
        return None;
    }
    for at in 0..most - 1 {
        unsafe { *start.add(at * size).cast::<u64>() = start.add((at + 1) * size) as u64 };
    }
    table.start = start;
    table.end = unsafe { start.add(bytes) };
    table.committed_end = table.end;
    table.free = start.cast();
    Some(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAllocateHandle(table: *mut Handles, index: *mut u32) -> *mut u64 {
    let table = unsafe { &mut *table };
    if table.start.is_null() && unsafe { fill(table) }.is_none() {
        return core::ptr::null_mut();
    }
    let new = table.free;
    if new.is_null() {
        return new;
    }
    unsafe {
        table.free = core::mem::replace(&mut *new, 0) as *mut u64;
        if !index.is_null() {
            *index = ((new as usize - table.start as usize) / table.size as usize) as u32;
        }
    }
    new
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeHandle(table: *mut Handles, handle: *mut u64) -> u8 {
    if unsafe { RtlIsValidHandle(table, handle) } == 0 {
        return 0;
    }
    let table = unsafe { &mut *table };
    unsafe {
        handle.cast::<u8>().write_bytes(0, table.size as usize);
        *handle = table.free as u64;
    }
    table.free = handle;
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsValidHandle(table: *const Handles, handle: *const u64) -> u8 {
    let table = unsafe { &*table };
    let range = table.start as usize..table.end as usize;
    let is_one = range.contains(&handle.addr())
        && (handle.addr() - range.start).is_multiple_of(table.size as usize);
    (is_one && unsafe { *handle } & 1 != 0) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsValidIndexHandle(
    table: *const Handles,
    index: u32,
    target: *mut *const u64,
) -> u8 {
    let known = unsafe { &*table };
    if known.start.is_null() || index >= known.most {
        return 0;
    }
    let handle = unsafe { known.start.add(index as usize * known.size as usize) }.cast::<u64>();
    let is_valid = unsafe { RtlIsValidHandle(table, handle) };
    if is_valid != 0 {
        unsafe { *target = handle };
    }
    is_valid
}
