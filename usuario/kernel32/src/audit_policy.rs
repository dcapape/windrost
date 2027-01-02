//! What is noted in the security log, for the whole computer: the audit policy. `services.exe` has
//! it and applies it, and what each category is called is in `comun::audit`.
//!
//! Only what windrost can note can be changed. There is no policy for each user, nor a list for all the
//! files or all the keys.

use crate::memory::LocalAlloc;
use crate::privileges;
use crate::service::{self, Parts, Reader, Result};
use crate::{error, fail};
use alloc::vec::Vec;
use comun::audit::{CATEGORIES, FAILURE, Noted, Policy, SUCCESS, Subcategory, find, place};
use comun::keeper;
use comun::nt::integrity;
use comun::privilege::SECURITY;
use comun::service::operation;

const PRIVILEGE_NOT_HELD: u32 = 1314;
/// `POLICY_AUDIT_EVENT_NONE`.
const NONE: u32 = 4;

type Guid = [u8; 16];

/// `AUDIT_POLICY_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information {
    subcategory: Guid,
    setting: u32,
    category: Guid,
}

/// `BOOLEAN`, which only takes a byte.
fn answer(result: Result) -> u8 {
    match result {
        Ok(()) => 1,
        Err(code) => {
            fail(code);
            0
        }
    }
}

fn need_privilege() -> Result {
    match privileges::is_on(SECURITY) {
        true => Ok(()),
        false => Err(PRIVILEGE_NOT_HELD),
    }
}

/// As in Windows, an administrator can see it without turning it on.
fn need_to_see() -> Result {
    match crate::security::level() >= integrity::HIGH {
        true => Ok(()),
        false => need_privilege(),
    }
}

fn ask(what: u64, parts: Parts) -> Result<Vec<u8>> {
    // All the operations of the log start with a name.
    let start = Parts::default().number(what).text(&[]);
    service::ask(keeper::MANAGER, Parts([start.0, parts.0].concat()))
}

/// What is chosen for each thing.
fn chosen() -> Result<Policy> {
    let answer = ask(operation::AUDIT_POLICY, Parts::default())?;
    let mut reader = Reader(&answer);
    let mut all = Policy::default();
    for one in &mut all {
        *one = reader.number()? as u32;
    }
    Ok(all)
}

fn setting(one: &Subcategory, chosen: Policy) -> u32 {
    let bits = match one.noted {
        Noted::Never => 0,
        Noted::Always(bits) => bits,
        Noted::Chosen(name) => chosen[place(name)],
    };
    if bits == 0 { NONE } else { bits }
}

/// The same by categories, as older programs see it (`POLICY_AUDIT_EVENT_*`): what is noted of any
/// of the things of each one.
pub fn settings() -> Result<[u32; CATEGORIES.len()]> {
    need_to_see()?;
    let chosen = chosen()?;
    Ok(core::array::from_fn(|at| {
        let all = CATEGORIES[at].all.iter();
        all.fold(0, |bits, one| bits | setting(one, chosen) & !NONE)
    }))
}

/// The other way round: what has to be changed for each category to be as it says. What windrost
/// always notes, or never, is left alone.
pub fn whole(options: &[u32]) -> impl Iterator<Item = Information> {
    let given = CATEGORIES.iter().enumerate().zip(options);
    given.flat_map(|((at, category), &option)| {
        let all = category.all.iter();
        let can_change = all.filter(|one| matches!(one.noted, Noted::Chosen(_)));
        can_change.map(move |one| Information {
            subcategory: comun::audit::guid(one.number),
            setting: option,
            category: comun::audit::category_guid(at),
        })
    })
}

/// Several of something in a block that is released with `AuditFree`.
unsafe fn give<T: Copy>(all: &[T], target: *mut *mut T) -> Result {
    if target.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let block = LocalAlloc(0, size_of_val(all).max(1)).cast::<T>();
    if block.is_null() {
        return Err(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: the block is new and of that size, and the caller guarantees the other pointer.
    unsafe {
        block.copy_from_nonoverlapping(all.as_ptr(), all.len());
        *target = block;
    }
    Ok(())
}

unsafe fn guid_at<'a>(guid: *const Guid) -> Result<&'a Guid> {
    // SAFETY: the caller guarantees it.
    unsafe { guid.as_ref() }.ok_or(error::INVALID_PARAMETER)
}

fn category_at(guid: &Guid) -> Result<usize> {
    let mut all = 0..CATEGORIES.len();
    let found = all.find(|&at| comun::audit::category_guid(at) == *guid);
    found.ok_or(error::INVALID_PARAMETER)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditQuerySystemPolicy(
    asked: *const Guid,
    count: u32,
    target: *mut *mut Information,
) -> u8 {
    let read = || -> Result {
        need_to_see()?;
        if asked.is_null() || count == 0 {
            return Err(error::INVALID_PARAMETER);
        }
        // SAFETY: the caller guarantees that there are as many.
        let asked = unsafe { core::slice::from_raw_parts(asked, count as usize) };
        let chosen = chosen()?;
        let one = |guid: &Guid| {
            let (at, one) = find(guid).ok_or(error::INVALID_PARAMETER)?;
            Ok(Information {
                subcategory: *guid,
                setting: setting(one, chosen),
                category: comun::audit::category_guid(at),
            })
        };
        let all = asked.iter().map(one).collect::<Result<Vec<_>>>()?;
        // SAFETY: the caller guarantees the pointer.
        unsafe { give(&all, target) }
    };
    answer(read())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditSetSystemPolicy(given: *const Information, count: u32) -> u8 {
    let change = || -> Result {
        need_privilege()?;
        if given.is_null() || count == 0 {
            return Err(error::INVALID_PARAMETER);
        }
        let old = chosen()?;
        let mut new = old;
        for at in 0..count as usize {
            // SAFETY: the caller guarantees that there are as many.
            let given = unsafe { given.add(at).read_unaligned() };
            let (_, one) = find(&given.subcategory).ok_or(error::INVALID_PARAMETER)?;
            let bits = match given.setting {
                // It is left as it is.
                0 => continue,
                setting if setting & NONE != 0 => 0,
                setting => setting & (SUCCESS | FAILURE),
            };
            match one.noted {
                Noted::Chosen(name) => new[place(name)] = bits,
                // It would say that it notes what it does not.
                Noted::Always(own) if own == bits => {}
                Noted::Never if bits == 0 => {}
                _ => return Err(error::NOT_SUPPORTED),
            }
        }
        if new == old {
            return Ok(());
        }
        let parts = Parts::default();
        let parts = new
            .iter()
            .fold(parts, |parts, bits| parts.number((*bits).into()));
        ask(operation::SET_AUDIT_POLICY, parts).map(drop)
    };
    answer(change())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditEnumerateCategories(
    target: *mut *mut Guid,
    count: *mut u32,
) -> u8 {
    let all: Vec<Guid> = (0..CATEGORIES.len())
        .map(comun::audit::category_guid)
        .collect();
    // SAFETY: the caller guarantees the pointers.
    unsafe { enumerated(&all, target, count) }
}

unsafe fn enumerated(all: &[Guid], target: *mut *mut Guid, count: *mut u32) -> u8 {
    if count.is_null() {
        return answer(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        *count = all.len() as u32;
        answer(give(all, target))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditEnumerateSubCategories(
    category: *const Guid,
    is_every: u8,
    target: *mut *mut Guid,
    count: *mut u32,
) -> u8 {
    let which = match is_every {
        0 => match unsafe { guid_at(category) }.and_then(category_at) {
            Ok(at) => &CATEGORIES[at..=at],
            Err(code) => return answer(Err(code)),
        },
        _ => &CATEGORIES[..],
    };
    let all = which.iter().flat_map(|category| category.all);
    let all: Vec<Guid> = all.map(|one| comun::audit::guid(one.number)).collect();
    // SAFETY: the caller guarantees the pointers.
    unsafe { enumerated(&all, target, count) }
}

unsafe fn give_name(name: Result<&str>, target: *mut *mut u16) -> u8 {
    answer(name.and_then(|name| {
        let text: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the caller guarantees the pointer.
        unsafe { give(&text, target) }
    }))
}

unsafe fn give_narrow(name: Result<&str>, target: *mut *mut u8) -> u8 {
    answer(name.and_then(|name| {
        // SAFETY: the caller guarantees the pointer.
        unsafe { give(&[name.as_bytes(), &[0]].concat(), target) }
    }))
}

unsafe fn category_name(guid: *const Guid) -> Result<&'static str> {
    // SAFETY: the caller guarantees it.
    let at = category_at(unsafe { guid_at(guid) }?)?;
    Ok(CATEGORIES[at].name)
}

unsafe fn subcategory_name(guid: *const Guid) -> Result<&'static str> {
    // SAFETY: the caller guarantees it.
    let found = find(unsafe { guid_at(guid) }?);
    found
        .map(|(_, one)| one.name)
        .ok_or(error::INVALID_PARAMETER)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupCategoryNameW(
    guid: *const Guid,
    target: *mut *mut u16,
) -> u8 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { give_name(category_name(guid), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupCategoryNameA(
    guid: *const Guid,
    target: *mut *mut u8,
) -> u8 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { give_narrow(category_name(guid), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupSubCategoryNameW(
    guid: *const Guid,
    target: *mut *mut u16,
) -> u8 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { give_name(subcategory_name(guid), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupSubCategoryNameA(
    guid: *const Guid,
    target: *mut *mut u8,
) -> u8 {
    // SAFETY: the caller guarantees the pointers.
    unsafe { give_narrow(subcategory_name(guid), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupCategoryGuidFromCategoryId(
    id: u32,
    target: *mut Guid,
) -> u8 {
    if target.is_null() || id as usize >= CATEGORIES.len() {
        return answer(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees the pointer.
    unsafe { *target = comun::audit::category_guid(id as usize) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AuditLookupCategoryIdFromCategoryGuid(
    guid: *const Guid,
    target: *mut u32,
) -> u8 {
    if target.is_null() {
        return answer(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: the caller guarantees the pointers.
    answer(unsafe { guid_at(guid) }.and_then(category_at).map(|at| {
        unsafe { *target = at as u32 };
    }))
}
