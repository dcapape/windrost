//! The Windows Runtime classes. There are none from Windows: there are only those that each program
//! sets for itself.

use crate::hstring::units;
use crate::object::{add_reference, method, release};
use crate::{ALONE, CO_E_NOTINITIALIZED, E_INVALIDARG, Guid, REGDB_E_CLASSNOTREG, S_OK, state};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

/// Gives the factory of a class of the program.
type Factory = unsafe extern "system" fn(u64, *mut u64) -> i32;
type Query = unsafe extern "system" fn(u64, *const Guid, *mut u64) -> i32;

struct Class {
    name: Vec<u16>,
    factory: Factory,
    /// The number used to remove it.
    cookie: u64,
}

static CLASSES: Lock<Vec<Class>> = Lock::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoRegisterActivationFactories(
    names: *const u64,
    factories: *const Factory,
    count: u32,
    cookie: *mut u64,
) -> i32 {
    const ALREADY: i32 = 0x8000_001C_u32 as i32;
    if names.is_null() || factories.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let number = NEXT.fetch_add(1, Relaxed);
        let new = (0..count as usize).map(|at| Class {
            name: units(*names.add(at)).to_vec(),
            factory: *factories.add(at),
            cookie: number,
        });
        let new: Vec<Class> = new.collect();
        let mut classes = CLASSES.lock();
        if new
            .iter()
            .any(|one| classes.iter().any(|old| old.name == one.name))
        {
            return ALREADY;
        }
        classes.extend(new);
        *cookie = number;
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoRevokeActivationFactories(cookie: u64) {
    CLASSES.lock().retain(|class| class.cookie != cookie);
}

fn is_started() -> bool {
    state() != 0 || crate::apartment::is_shared()
}

unsafe fn factory(name: u64) -> Result<u64, i32> {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !is_started() {
            return Err(CO_E_NOTINITIALIZED);
        }
        let found = CLASSES
            .lock()
            .iter()
            .find(|class| class.name == units(name))
            .map(|c| c.factory);
        let found = found.ok_or(REGDB_E_CLASSNOTREG)?;
        let mut factory = 0;
        match found(name, &mut factory) {
            S_OK => Ok(factory),
            status => Err(status),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetActivationFactory(
    name: u64,
    id: *const Guid,
    target: *mut u64,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        match factory(name) {
            Ok(factory) => {
                let status = method::<Query>(factory, 0)(factory, id, target);
                release(factory);
                status
            }
            Err(status) => status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoActivateInstance(name: u64, target: *mut u64) -> i32 {
    const E_POINTER: i32 = 0x8000_4003_u32 as i32;
    /// `IActivationFactory::ActivateInstance`, after those of `IInspectable`.
    const ACTIVATE: usize = 6;
    type Activate = unsafe extern "system" fn(u64, *mut u64) -> i32;
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        match factory(name) {
            Ok(factory) => {
                let status = method::<Activate>(factory, ACTIVATE)(factory, target);
                release(factory);
                status
            }
            Err(status) => status,
        }
    }
}

// --- Groups of threads ---

/// That of the thread that has COM for itself alone, or one, which is that of those that share it.
fn apartment() -> u64 {
    match state() & ALONE {
        0 => 1,
        // SAFETY: it has no requirements. Thread numbers are multiples of four.
        _ => unsafe { GetCurrentThreadId() as u64 },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetApartmentIdentifier(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    if !is_started() {
        return CO_E_NOTINITIALIZED;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = apartment() };
    S_OK
}

/// Who wants to know that a group ends: the number used to remove it, which one and the object.
static WAITING: Lock<Vec<(u64, u64, u64)>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoRegisterForApartmentShutdown(
    callback: u64,
    apartment_id: *mut u64,
    cookie: *mut u64,
) -> i32 {
    if callback == 0 || apartment_id.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    if !is_started() {
        return CO_E_NOTINITIALIZED;
    }
    let number = NEXT.fetch_add(1, Relaxed);
    // SAFETY: the caller guarantees it.
    unsafe {
        add_reference(callback);
        WAITING.lock().push((number, apartment(), callback));
        (*apartment_id, *cookie) = (apartment(), number);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn RoUnregisterForApartmentShutdown(cookie: u64) -> i32 {
    let mut waiting = WAITING.lock();
    let Some(at) = waiting.iter().position(|one| one.0 == cookie) else {
        return E_INVALIDARG;
    };
    let (_, _, callback) = waiting.remove(at);
    // It may call the program.
    drop(waiting);
    // SAFETY: it is the reference that was stored.
    unsafe { release(callback) };
    S_OK
}

/// This thread has finished with COM. The shared group ends with the last one.
pub fn ended() {
    type Ended = unsafe extern "system" fn(u64, u64);
    let is_shared = crate::apartment::is_shared();
    // SAFETY: it has no requirements.
    let thread = unsafe { GetCurrentThreadId() } as u64;
    let mut over = Vec::new();
    WAITING.lock().retain(|one| {
        let is_over = one.1 == thread || one.1 == 1 && !is_shared;
        if is_over {
            over.push((one.1, one.2));
        }
        !is_over
    });
    for (apartment, callback) in over {
        // SAFETY: it is an object of the program, with the reference that was stored.
        unsafe {
            method::<Ended>(callback, 3)(callback, apartment);
            release(callback);
        }
    }
}

// --- The descriptions of the classes, which go in `.winmd` files and there are none ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoGetMetaDataFile(
    name: u64,
    _reader: u64,
    path: *mut u64,
    _import: *mut u64,
    _token: *mut u32,
) -> i32 {
    const TYPE_NOT_FOUND: i32 = 0x8000_000F_u32 as i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        if !path.is_null() {
            *path = 0;
        }
        match units(name).is_empty() {
            true => E_INVALIDARG,
            false => TYPE_NOT_FOUND,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoResolveNamespace(
    _name: u64,
    _folder: u64,
    _folder_count: u32,
    _folders: *const u64,
    file_count: *mut u32,
    files: *mut *mut u64,
    child_count: *mut u32,
    children: *mut *mut u64,
) -> i32 {
    const NAME_NOT_FOUND: i32 = 0x8000_000F_u32 as i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        for count in [file_count, child_count] {
            if !count.is_null() {
                *count = 0;
            }
        }
        for list in [files, children] {
            if !list.is_null() {
                *list = core::ptr::null_mut();
            }
        }
    }
    NAME_NOT_FOUND
}

fn trimmed(mut text: &[u16]) -> &[u16] {
    const SPACE: u16 = b' ' as u16;
    while let [SPACE, rest @ ..] | [rest @ .., SPACE] = text {
        text = rest;
    }
    text
}

/// Splits the name of a class with parameters, `One<Other, Third<Fourth>>`, into those of each
/// part, in order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RoParseTypeName(
    name: u64,
    count: *mut u32,
    parts: *mut *mut u64,
) -> i32 {
    const BAD_NAME: i32 = 0x8000_0010_u32 as i32;
    const OPEN: u16 = b'<' as u16;
    const CLOSE: u16 = b'>' as u16;
    const COMMA: u16 = b',' as u16;
    if count.is_null() || parts.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = units(name);
        let depth = name.iter().try_fold(0i32, |depth, &unit| match unit {
            OPEN => Some(depth + 1),
            CLOSE => (depth > 0).then_some(depth - 1),
            _ => Some(depth),
        });
        if name.is_empty() || depth != Some(0) {
            return BAD_NAME;
        }
        let pieces = name.split(|unit| [OPEN, CLOSE, COMMA].contains(unit));
        let pieces: Vec<&[u16]> = pieces
            .map(trimmed)
            .filter(|piece| !piece.is_empty())
            .collect();
        let list = crate::CoTaskMemAlloc(pieces.len() * size_of::<u64>()).cast::<u64>();
        if list.is_null() {
            return 0x8007_000E_u32 as i32; // out of memory
        }
        for (at, piece) in pieces.iter().enumerate() {
            let place = list.add(at);
            place.write(0);
            crate::hstring::WindowsCreateString(piece.as_ptr(), piece.len() as u32, place);
        }
        (*count, *parts) = (pieces.len() as u32, list);
    }
    S_OK
}
