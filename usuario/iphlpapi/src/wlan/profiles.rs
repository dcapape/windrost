//! What the user has chosen for each network. The service keeps it.

use super::{Result, ask, check, code, give, list_of, order, text, units};
use crate::error;
use crate::interfaces::Guid;
use alloc::string::String;
use alloc::vec::Vec;
use wifi::profile::{Profile, Secret, Security};
use wifi::service::{self, Known, Request};

fn known() -> Result<Vec<Known>> {
    let answer = ask(&Request::Profiles).map_err(|refusal| refusal.error)?;
    service::read_known(&answer).ok_or(error::SERVICE_NOT_ACTIVE)
}

/// The profile of an open network, to come into it once.
pub fn open_one(network: &[u8]) -> String {
    let name = String::from_utf8_lossy(network).into_owned();
    let profile = Profile {
        name,
        network: network.into(),
        is_hidden: false,
        is_automatic: false,
        security: Security::Open,
        secret: Secret::None,
    };
    profile.write()
}

/// `WLAN_PROFILE_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Information {
    name: [u16; 256],
    flags: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetProfileList(
    handle: u64,
    card: *const Guid,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let all = known()?;
            let all = all.iter().map(|one| Information {
                name: units(&one.name),
                flags: 0,
            });
            give(&list_of(&all.collect::<Vec<_>>()), target)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetProfile(
    handle: u64,
    card: *const Guid,
    name: *const u16,
    reserved: *const u8,
    target: *mut *mut u16,
    flags: *mut u32,
    access: *mut u32,
) -> u32 {
    const PLAIN: u32 = 4;
    /// Everything can be done with it.
    const ALL: u32 = 0x7_0023;
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let is_plain = !flags.is_null() && flags.read_unaligned() & PLAIN != 0;
            let name = text(name)?;
            let xml = ask(&Request::Profile { name, is_plain });
            let xml = xml.map_err(|refusal| refusal.error)?;
            let xml = String::from_utf8(xml).map_err(|_| error::SERVICE_NOT_ACTIVE)?;
            let units = xml.encode_utf16().chain([0]);
            let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
            give(&bytes, target)?;
            if !flags.is_null() {
                // It is for every user.
                flags.write_unaligned(0);
            }
            if !access.is_null() {
                access.write_unaligned(ALL);
            }
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanSetProfile(
    handle: u64,
    card: *const Guid,
    _flags: u32,
    xml: *const u16,
    _security: *const u16,
    overwrites: i32,
    reserved: *const u8,
    reason: *mut u32,
) -> u32 {
    if reason.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let request = Request::SetProfile {
                xml: text(xml)?,
                overwrites: overwrites != 0,
            };
            let result = ask(&request);
            reason.write_unaligned(result.as_ref().map_or_else(|refusal| refusal.reason, |_| 0));
            result.map(drop).map_err(|refusal| refusal.error)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanDeleteProfile(
    handle: u64,
    card: *const Guid,
    name: *const u16,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved)
            .and_then(|()| text(name))
            .and_then(|name| order(&Request::DeleteProfile(name)))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanRenameProfile(
    handle: u64,
    card: *const Guid,
    old: *const u16,
    new: *const u16,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let (old, new) = (text(old)?, text(new)?);
            order(&Request::RenameProfile { old, new })
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanSetProfilePosition(
    handle: u64,
    card: *const Guid,
    name: *const u16,
    position: u32,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let name = text(name)?;
            order(&Request::SetPosition { name, position })
        })
    })
}

/// All of them, in another order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanSetProfileList(
    handle: u64,
    card: *const Guid,
    count: u32,
    names: *const *const u16,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it, and says how many there are.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            if names.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            let names = (0..count as usize).map(|at| text(names.add(at).read_unaligned()));
            let names: Vec<String> = names.collect::<Result<_>>()?;
            let known = known()?;
            let is_there = |name: &String| known.iter().any(|one| one.name == *name);
            let is_repeated = |at: usize| names[..at].contains(&names[at]);
            if names.len() != known.len()
                || !names.iter().all(is_there)
                || (0..names.len()).any(is_repeated)
            {
                return Err(error::INVALID_PARAMETER);
            }
            for (position, name) in (0..).zip(names) {
                order(&Request::SetPosition { name, position })?;
            }
            Ok(())
        })
    })
}
