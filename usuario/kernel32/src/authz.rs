//! `authz`: what a user could do with something, without being that user. As in `AccessCheck`,
//! windrost does not enforce permissions: anyone can do whatever they ask for.

use crate::memory::{LocalAlloc, LocalFree};
use crate::{Bool, FALSE, TRUE, error, fail};

/// `AUTHZ_ACCESS_REQUEST`.
#[repr(C)]
pub struct Request {
    wanted: u32,
    own: u64,
    types: u64,
    type_count: u32,
    arguments: u64,
}

/// `AUTHZ_ACCESS_REPLY`: as many results as types were asked about.
#[repr(C)]
pub struct Reply {
    count: u32,
    granted: *mut u32,
    audit: *mut u32,
    errors: *mut u32,
}

/// An object that can be released; nothing in it is used.
unsafe fn give(target: *mut u64) -> Bool {
    const ZEROED: u32 = 0x40;
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let made = LocalAlloc(ZEROED, 16) as u64;
    // SAFETY: the caller guarantees it.
    unsafe { *target = made };
    if made == 0 {
        fail(error::NOT_ENOUGH_MEMORY)
    } else {
        TRUE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzInitializeResourceManager(
    _flags: u32,
    _check: u64,
    _groups: u64,
    _free: u64,
    _name: *const u16,
    manager: *mut u64,
) -> Bool {
    unsafe { give(manager) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzInitializeContextFromSid(
    _flags: u32,
    user: u64,
    manager: u64,
    _expiration: *const i64,
    _identifier: u64,
    _arguments: u64,
    context: *mut u64,
) -> Bool {
    if user == 0 || manager == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { give(context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzInitializeContextFromToken(
    _flags: u32,
    token: u64,
    manager: u64,
    _expiration: *const i64,
    _identifier: u64,
    _arguments: u64,
    context: *mut u64,
) -> Bool {
    if token == 0 || manager == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { give(context) }
}

macro_rules! release {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(object: *mut u8) -> Bool {
            if object.is_null() {
                return fail(error::INVALID_PARAMETER);
            }
            // SAFETY: it is one that `give` has made.
            unsafe { LocalFree(object) };
            TRUE
        }
    )* };
}

release! { AuthzFreeContext AuthzFreeResourceManager AuthzFreeHandle }

unsafe fn grant(request: *const Request, reply: *mut Reply) -> Bool {
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
    // SAFETY: the caller guarantees both and what they point to.
    unsafe {
        let (Some(request), Some(reply)) = (request.as_ref(), reply.as_ref()) else {
            return fail(error::INVALID_PARAMETER);
        };
        if reply.count == 0 || reply.granted.is_null() || reply.errors.is_null() {
            return fail(error::INVALID_PARAMETER);
        }
        let granted = match request.wanted & MAXIMUM_ALLOWED {
            0 => request.wanted,
            _ => request.wanted & !MAXIMUM_ALLOWED | FILE_ALL_ACCESS,
        };
        for at in 0..reply.count as usize {
            *reply.granted.add(at) = granted;
            *reply.errors.add(at) = 0;
            if !reply.audit.is_null() {
                // `AUTHZ_GENERATE_NO_AUDIT`.
                *reply.audit.add(at) = 0;
            }
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzAccessCheck(
    _flags: u32,
    context: u64,
    request: *const Request,
    _audit: u64,
    descriptor: u64,
    _more: u64,
    _more_count: u32,
    reply: *mut Reply,
    results: *mut u64,
) -> Bool {
    if context == 0 || descriptor == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        if grant(request, reply) == FALSE {
            return FALSE;
        }
        // To ask again with less work.
        if results.is_null() {
            TRUE
        } else {
            give(results)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzCachedAccessCheck(
    _flags: u32,
    results: u64,
    request: *const Request,
    _audit: u64,
    reply: *mut Reply,
) -> Bool {
    if results == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { grant(request, reply) }
}

/// The groups and privileges of the user, which are not stored.
#[unsafe(no_mangle)]
pub extern "system" fn AuthzGetInformationFromContext(
    _context: u64,
    _class: u32,
    _size: u32,
    _needed: *mut u32,
    _target: *mut u8,
) -> Bool {
    fail(error::NOT_SUPPORTED)
}
