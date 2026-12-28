//! Type libraries: files that describe interfaces, classes, structures and constants so that a
//! program can use objects it did not know when it was compiled.
//!
//! - `model`: what one says, in memory.
//! - `file` and `write`: reading and writing the file.
//! - `load`: finding them and recording them in the registry.
//! - `library`, `information`, `compiler` and `record`: the objects used to query them.
//! - `describe`: the structures those objects give.
//! - `invoke` and `standard`: calling the functions of an object from what the library says.
//! - `create`: making a new one.
//! - `basic`: the OLE one, which almost all of them use.

mod basic;
mod compiler;
mod create;
mod describe;
mod file;
mod information;
mod invoke;
mod library;
mod load;
mod model;
mod record;
mod standard;
mod write;

pub use create::{CreateTypeLib, CreateTypeLib2, write_file};
pub use library::ClearCustData;
pub use load::*;
pub use record::*;
pub use standard::{CreateDispTypeInfo, CreateStdDispatch};

/// Numbers of OLE interfaces: they only differ in the first one.
const DISPATCH: u128 = crate::object::interface(0x2_0400);

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
/// `TYPE_E_ELEMENTNOTFOUND`, `TYPE_E_CANTLOADLIBRARY` and others.
const NOT_FOUND: i32 = 0x8002_802B_u32 as i32;
const CANNOT_LOAD: i32 = 0x8002_9C4A_u32 as i32;
const NOT_REGISTERED: i32 = 0x8002_801D_u32 as i32;
const REGISTRY_ACCESS: i32 = 0x8002_801C_u32 as i32;
const WRONG_KIND: i32 = 0x8002_802A_u32 as i32;
const NOT_A_MODULE: i32 = 0x8002_88BD_u32 as i32;
const SAME_NAME: i32 = 0x8002_802D_u32 as i32;
const NO_FUNCTION: i32 = 0x8002_802F_u32 as i32;
const NO_NAME: i32 = 0x8002_0006_u32 as i32;
const NO_MEMBER: i32 = 0x8002_0003_u32 as i32;

type Result<T> = core::result::Result<T, i32>;

/// The description of one of the OLE interfaces, for the objects here that have it.
pub unsafe fn basic_type(id: u128, target: *mut u64) -> i32 {
    type Find = unsafe extern "system" fn(u64, *const model::Id, *mut u64) -> i32;
    // The first three numbers are reversed in memory.
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    // SAFETY: the caller guarantees it.
    unsafe {
        let library = basic::get();
        let done = crate::object::method::<Find>(library, 6)(library, &bytes, target);
        crate::object::release(library);
        done
    }
}

/// The numbers of some names of one of those interfaces.
pub unsafe fn basic_names(id: u128, names: *const *const u16, count: u32, target: *mut i32) -> i32 {
    let mut found = 0;
    // SAFETY: the caller guarantees it.
    unsafe {
        let done = basic_type(id, &mut found);
        if done < 0 {
            return done;
        }
        let done = crate::call::DispGetIDsOfNames(found, names, count, target);
        crate::object::release(found);
        done
    }
}

/// What a COM function returns.
fn status(result: Result<()>) -> i32 {
    match result {
        Ok(()) => crate::S_OK,
        Err(error) => error,
    }
}

fn status_to_result(status: i32) -> Result<()> {
    match status {
        0.. => Ok(()),
        error => Err(error),
    }
}

/// Leaves a result where it is asked for, if it is.
unsafe fn give<T>(target: *mut T, value: T) {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { target.write(value) };
    }
}

/// A COM string. If there is none, null, which is different from an empty one.
fn bstr(text: Option<&[u16]>) -> Result<*mut u16> {
    text.map_or(Ok(core::ptr::null_mut()), crate::new_text)
}

/// Leaves a text, if it is asked for.
unsafe fn give_text(target: *mut *mut u16, text: Option<&[u16]>) -> Result<()> {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = bstr(text)? };
    }
    Ok(())
}
