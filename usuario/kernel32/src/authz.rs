//! `authz`: what an account, or whoever a token is of, could do with something, without being it. It
//! goes by the list of the object, like `AccessCheck`.

use crate::entries::Whole;
use crate::security::{self, GetLengthSid, IsValidSid, who_of};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::access::{self, Confined, Rules};
use core::slice;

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

/// Who is asked about.
pub enum Who {
    Account(Vec<u8>),
    /// Whose a token is, and what it is confined to.
    Program(security::Who, Vec<u8>),
}

impl Who {
    /// Everything that they can do with something.
    fn rights(&self, whole: &Whole) -> Result<u32, u32> {
        const INVALID_ACL: u32 = 1336;
        let Some(list) = &whole.parts[3] else {
            // A list that lets everybody in was not made for the confined ones.
            return Ok(match self {
                Self::Program(_, confined) if !confined.is_empty() => 0,
                _ => access::ALL,
            });
        };
        let rules = Rules(access::rules_of(list).ok_or(INVALID_ACL)?);
        let owner = whole.parts[0].as_deref().unwrap_or_default();
        let map = access::map_generic;
        Ok(match self {
            Self::Account(who) => access::granted_to(rules, owner, who, map),
            Self::Program(by, confined) => {
                let all = access::granted(rules.clone(), owner, by.identity(), map);
                match confined.is_empty() {
                    true => all,
                    false => all & Confined(confined).granted(rules, map),
                }
            }
        })
    }
}

/// Gives an object, which one of the functions of `release!` frees.
unsafe fn give<T>(target: *mut u64, object: T) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = Box::into_raw(Box::new(object)) as u64 };
    TRUE
}

/// It keeps nothing: the functions of the program that it could have are not called.
pub struct Manager {
    _something: u64,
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
    unsafe { give(manager, Manager { _something: 0 }) }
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
    const INVALID_SID: u32 = 1337;
    if user == 0 || manager == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let user = user as *const u8;
    // SAFETY: the caller guarantees that it is one.
    unsafe {
        if IsValidSid(user) == FALSE {
            return fail(INVALID_SID);
        }
        let who = slice::from_raw_parts(user, GetLengthSid(user) as usize);
        give(context, Who::Account(who.to_vec()))
    }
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
    let Some(by) = who_of(token) else {
        return FALSE;
    };
    let Some(confined) = crate::container::data_of(token) else {
        return FALSE;
    };
    unsafe { give(context, Who::Program(by, confined)) }
}

macro_rules! release {
    ($($name:ident: $kind:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(object: *mut $kind) -> Bool {
            if object.is_null() {
                return fail(error::INVALID_PARAMETER);
            }
            // SAFETY: it is one that `give` has made, and the caller does not use it again.
            drop(unsafe { Box::from_raw(object) });
            TRUE
        }
    )* };
}

release! {
    AuthzFreeContext: Who;
    AuthzFreeResourceManager: Manager;
    AuthzFreeHandle: u32;
}

/// Answers a request with everything that can be done.
unsafe fn answer(request: *const Request, all: u32, reply: *mut Reply) -> Bool {
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    // SAFETY: the caller guarantees both and what they point to.
    unsafe {
        let (Some(request), Some(reply)) = (request.as_ref(), reply.as_ref()) else {
            return fail(error::INVALID_PARAMETER);
        };
        if reply.count == 0 || reply.granted.is_null() || reply.errors.is_null() {
            return fail(error::INVALID_PARAMETER);
        }
        let wants_all = request.wanted & MAXIMUM_ALLOWED != 0;
        let wanted = access::map_generic(request.wanted & !MAXIMUM_ALLOWED);
        let is_allowed = wanted & !all == 0 && (!wants_all || all != 0);
        let (granted, code) = match is_allowed {
            false => (0, error::ACCESS_DENIED),
            true if wants_all => (all, 0),
            true => (wanted, 0),
        };
        for at in 0..reply.count as usize {
            *reply.granted.add(at) = granted;
            *reply.errors.add(at) = code;
            if !reply.audit.is_null() {
                // `AUTHZ_GENERATE_NO_AUDIT`.
                *reply.audit.add(at) = 0;
            }
        }
    }
    TRUE
}

/// The rules for a part of an object are not known: all of them get what the whole one does.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzAccessCheck(
    _flags: u32,
    context: *const Who,
    request: *const Request,
    _audit: u64,
    descriptor: *const u8,
    more: *const *const u8,
    more_count: u32,
    reply: *mut Reply,
    results: *mut u64,
) -> Bool {
    const INVALID_DESCRIPTOR: u32 = 1338;
    if descriptor.is_null() || more.is_null() && more_count != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees all of them.
    unsafe {
        let Some(who) = context.as_ref() else {
            return fail(error::INVALID_PARAMETER);
        };
        let more = (0..more_count as usize).map(|at| *more.add(at));
        // What is asked for has to be allowed by all of them.
        let mut all = u32::MAX;
        for descriptor in [descriptor].into_iter().chain(more) {
            let Some(whole) = Whole::read(descriptor) else {
                return fail(INVALID_DESCRIPTOR);
            };
            match who.rights(&whole) {
                Ok(rights) => all &= rights,
                Err(code) => return fail(code),
            }
        }
        if answer(request, all, reply) == FALSE {
            return FALSE;
        }
        // To ask again with less work.
        if results.is_null() {
            TRUE
        } else {
            give(results, all)
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuthzCachedAccessCheck(
    _flags: u32,
    results: *const u32,
    request: *const Request,
    _audit: u64,
    reply: *mut Reply,
) -> Bool {
    // SAFETY: the caller guarantees it.
    let Some(all) = (unsafe { results.as_ref() }) else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { answer(request, *all, reply) }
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
