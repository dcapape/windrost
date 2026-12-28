//! `ITypeComp`: looking up a name as a compiler would.

use super::describe::release_block;
use super::information::Information;
use super::library::{Place, model};
use super::model::*;
use super::{Result, SAME_NAME, status};
use crate::object::{Object, Table, add_reference, interface, query, release};
use crate::{E_INVALIDARG, S_OK};

const COMPILER: u128 = interface(0x2_0403);

/// `DESCKIND`.
const NOTHING: u32 = 0;
const FUNCTION: u32 = 1;
const VARIABLE: u32 = 2;

struct Compiler {
    /// A type or a library.
    object: u64,
    is_type: bool,
}

impl Drop for Compiler {
    fn drop(&mut self) {
        // SAFETY: it is the reference taken when creating it.
        unsafe { release(self.object) };
    }
}

static TABLE: Table<5> = Table([
    query_interface as *const (),
    Object::<Compiler>::add_reference as *const (),
    Object::<Compiler>::release as *const (),
    bind as *const (),
    bind_type as *const (),
]);

unsafe fn create(object: u64, is_type: bool) -> u64 {
    unsafe { add_reference(object) };
    Object::create(&TABLE, Compiler { object, is_type })
}

pub unsafe fn of_type(object: u64) -> u64 {
    unsafe { create(object, true) }
}

pub unsafe fn of_library(object: u64) -> u64 {
    unsafe { create(object, false) }
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[COMPILER]) }
}

/// Looks in a type for a function that can be used that way, or a variable. Gives what it is and
/// its structure.
unsafe fn search(own: &Information, name: &[u16], how: u16) -> Result<Option<(u32, u64)>> {
    let is_it = |own: &Option<Text>| own.as_ref().is_some_and(|own| is_same(own, name));
    unsafe {
        let one = own.place.get()?;
        if let Some(index) = one.variables.iter().position(|one| is_it(&one.name)) {
            return Ok(Some((VARIABLE, own.describe_variable(&one, index)?)));
        }
        let fits = |one: &Function| is_it(&one.name) && (how == 0 || one.how & how as u32 != 0);
        if let Ok(found) = own.member(fits) {
            return Ok(Some((FUNCTION, own.describe(&found)?)));
        }
        // It is there, but for something else.
        match own.member(|one| is_it(&one.name)) {
            Ok(_) => Err(crate::TYPE_MISMATCH),
            Err(_) => Ok(None),
        }
    }
}

unsafe extern "system" fn bind(
    this: u64,
    name: *const u16,
    _hash: u32,
    how: u16,
    information: *mut u64,
    which: *mut u32,
    bound: *mut u64,
) -> i32 {
    if name.is_null() || information.is_null() || which.is_null() || bound.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        *information = 0;
        *which = NOTHING;
        *bound = 0;
        let name = crate::text(name);
        let own = &Object::<Compiler>::at(this).data;
        if own.is_type {
            let found = search(Information::at(own.object), name, how)?;
            if let Some((kind, block)) = found {
                add_reference(own.object);
                *information = own.object;
                *which = kind;
                *bound = block;
            }
            return Ok(());
        }
        // From a library, what is valid without saying what it belongs to: constants and modules.
        for (index, one) in model(own.object).types.iter().enumerate() {
            if !matches!(one.which, which::ENUM | which::MODULE) {
                continue;
            }
            let place = Place {
                owner: own.object,
                index,
            };
            let object = Information::create(place, false);
            match search(Information::at(object), name, how) {
                Ok(Some((_, block))) if *information != 0 => {
                    // In two places: it is not known which one.
                    release_block(block);
                    release(object);
                    release_block(*bound);
                    release(*information);
                    *information = 0;
                    *which = NOTHING;
                    *bound = 0;
                    return Err(AMBIGUOUS);
                }
                Ok(Some((kind, block))) => {
                    *information = object;
                    *which = kind;
                    *bound = block;
                }
                _ => release(object),
            }
        }
        Ok(())
    };
    status(run())
}

/// `TYPE_E_AMBIGUOUSNAME`: the one next to that of a repeated name.
const AMBIGUOUS: i32 = SAME_NAME - 1;

unsafe extern "system" fn bind_type(
    this: u64,
    name: *const u16,
    _hash: u32,
    information: *mut u64,
    compiler: *mut u64,
) -> i32 {
    if name.is_null() || information.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *information = 0;
        super::give(compiler, 0);
        let own = &Object::<Compiler>::at(this).data;
        if own.is_type {
            return S_OK;
        }
        let name = crate::text(name);
        let library = model(own.object);
        if let Some(index) = library
            .types
            .iter()
            .position(|one| is_same(&one.name, name))
        {
            let place = Place {
                owner: own.object,
                index,
            };
            *information = Information::create(place, false);
        }
    }
    S_OK
}
