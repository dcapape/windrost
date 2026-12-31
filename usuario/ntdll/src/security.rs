//! Permissions: what `bridge.rs` does not have because it is not a matter of changing the name of a
//! function of `kernel32`.

use crate::bridge::as_status;
use crate::path::units;
use crate::strings::{BUFFER_TOO_SMALL, upper};
use comun::nt::{Status, UnicodeString};
use core::slice;
use sha1::{Digest, Sha1};

const INVALID_SID: Status = Status(0xC000_0078);
const SELF_RELATIVE: u16 = 0x8000;

same! {
    RtlAddAce = "AddAce"(list: u64, revision: u32, before: u32, rules: u64, size: u32);
    RtlAllocateAndInitializeSid = "AllocateAndInitializeSid"(authority: u64, count: u8, n0: u32,
        n1: u32, n2: u32, n3: u32, n4: u32, n5: u32, n6: u32, n7: u32, target: u64);
    RtlSelfRelativeToAbsoluteSD = "MakeAbsoluteSD"(descriptor: u64, target: u64, size: u64,
        list: u64, list_size: u64, audit: u64, audit_size: u64, owner: u64, owner_size: u64,
        group: u64, group_size: u64);
    NtAdjustGroupsToken = "AdjustTokenGroups"(token: u64, reset: u8, new: u64, size: u32,
        old: u64, needed: u64);
    NtImpersonateAnonymousToken = "ImpersonateAnonymousToken"(thread: u64);
}

renamed! {
    RtlFreeSid = "FreeSid"(sid: u64) -> u64;
    RtlMapGenericMask = "MapGenericMask"(access: u64, mapping: u64) -> ();
    EtwEventEnabled = "EventEnabled"(handle: u64, event: u64) -> u8;
}

/// A count and, after it, what it counts: `TOKEN_GROUPS` and `TOKEN_PRIVILEGES`.
unsafe fn list(start: *const u32, first: u64) -> (u32, u64) {
    match unsafe { start.as_ref() } {
        Some(count) => (*count, start as u64 + first),
        None => (0, 0),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtFilterToken(
    token: u64,
    flags: u32,
    disabled: *const u32,
    deleted: *const u32,
    restricted: *const u32,
    target: u64,
) -> Status {
    const GROUPS: u64 = 8;
    const PRIVILEGES: u64 = 4;
    let filter = kernel32!(
        "CreateRestrictedToken" as fn(u64, u32, u32, u64, u32, u64, u32, u64, u64) -> i32
    );
    as_status(|| unsafe {
        let (disabled, deleted) = (list(disabled, GROUPS), list(deleted, PRIVILEGES));
        let restricted = list(restricted, GROUPS);
        filter(
            token,
            flags,
            disabled.0,
            disabled.1,
            deleted.0,
            deleted.1,
            restricted.0,
            restricted.1,
            target,
        )
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyLuid(target: *mut u64, source: *const u64) {
    unsafe { target.write_unaligned(source.read_unaligned()) };
}

// --- Identifiers ---

const MOST_NUMBERS: u8 = 15;

/// It has room for the numbers.
unsafe fn write_sid(sid: *mut u8, authority: [u8; 6], numbers: impl ExactSizeIterator<Item = u32>) {
    unsafe {
        sid.cast::<[u8; 2]>().write([1, numbers.len() as u8]);
        sid.add(2).cast::<[u8; 6]>().write(authority);
        for (at, number) in numbers.enumerate() {
            sid.add(8 + at * 4).cast::<u32>().write_unaligned(number);
        }
    }
}

/// Like `RtlAllocateAndInitializeSid`, with the numbers in a list. It is freed with `RtlFreeSid`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAllocateAndInitializeSidEx(
    authority: *const [u8; 6],
    count: u8,
    numbers: *const u32,
    target: *mut *mut u8,
) -> Status {
    if count > MOST_NUMBERS {
        return INVALID_SID;
    }
    let allocate = kernel32!("LocalAlloc" as fn(u32, usize) -> *mut u8);
    unsafe {
        let sid = allocate(0, 8 + count as usize * 4);
        if sid.is_null() {
            return Status::NO_MEMORY;
        }
        let numbers = (0..count as usize).map(|at| numbers.add(at).read_unaligned());
        write_sid(sid, *authority, numbers);
        *target = sid;
    }
    Status::SUCCESS
}

/// The account of a service or of something similar: the summary of its name in uppercase.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateVirtualAccountSid(
    name: *const UnicodeString,
    base: u32,
    sid: *mut u8,
    size: *mut u32,
) -> Status {
    const NT_AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 5];
    const NEEDED: u32 = 8 + 6 * 4;
    unsafe {
        let (Some(name), Some(size)) = (name.as_ref(), size.as_mut()) else {
            return Status::INVALID_PARAMETER;
        };
        if core::mem::replace(size, NEEDED) < NEEDED || sid.is_null() {
            return BUFFER_TOO_SMALL;
        }
        let mut summary = Sha1::new();
        for &unit in units(name) {
            summary.update(upper(unit).to_le_bytes());
        }
        let summary = summary.finalize();
        let (parts, _) = summary.as_chunks::<4>();
        let mut numbers = [base; 6];
        for (number, part) in numbers[1..].iter_mut().zip(parts) {
            *number = u32::from_le_bytes(*part);
        }
        write_sid(sid, NT_AUTHORITY, numbers.into_iter());
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateServiceSid(
    name: *const UnicodeString,
    sid: *mut u8,
    size: *mut u32,
) -> Status {
    const SERVICES: u32 = 80;
    unsafe { RtlCreateVirtualAccountSid(name, SERVICES, sid, size) }
}

// --- Descriptors ---

/// The one that starts there, if it is well formed.
fn sid_at(data: &[u8], at: usize) -> Option<&[u8]> {
    let data = data.get(at..)?;
    match *data {
        [1, count, ..] if count <= MOST_NUMBERS => data.get(..8 + count as usize * 4),
        _ => None,
    }
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    let found = data.get(at..at + 2)?.first_chunk()?;
    Some(u16::from_le_bytes(*found) as usize)
}

/// Whether the rules of a list are inside it, and it is inside the data.
fn is_list(data: &[u8], at: usize) -> bool {
    let check = || {
        let data = data.get(at..)?;
        let list = data.get(..word(data, 2)?)?;
        let mut next = 8;
        for _ in 0..word(list, 4)? {
            let size = word(list, next + 2)?;
            if size < 4 {
                return None;
            }
            next += size;
        }
        (matches!(list[0], 2..=4) && next <= list.len()).then_some(())
    };
    check().is_some()
}

/// Whether it is well formed, takes up no more than that and has what is asked for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlValidRelativeSecurityDescriptor(
    descriptor: *const u8,
    size: u32,
    wanted: u32,
) -> u8 {
    const HEADER: usize = 20;
    /// For each list, the bit with which it is asked for, that of being there and where its place is.
    const LISTS: [(u32, usize, usize); 2] = [(4, 0x4, 16), (8, 0x10, 12)];
    const HOLDERS: [(u32, usize); 2] = [(1, 4), (2, 8)];
    if descriptor.is_null() || (size as usize) < HEADER {
        return 0;
    }
    let data = unsafe { slice::from_raw_parts(descriptor, size as usize) };
    let control = word(data, 2).unwrap_or(0);
    let place = |at: usize| {
        word(data, at)
            .zip(word(data, at + 2))
            .map_or(0, |(a, b)| b << 16 | a)
    };
    let holders = HOLDERS.iter().all(|&(bit, at)| match place(at) {
        0 => wanted & bit == 0,
        start => start >= HEADER && sid_at(data, start).is_some(),
    });
    let lists = LISTS.iter().all(|&(bit, present, at)| match place(at) {
        _ if control & present == 0 => wanted & bit == 0,
        // Without a list, everything is allowed.
        0 => true,
        start => start >= HEADER && is_list(data, start),
    });
    let is_relative = data[0] == 1 && control & SELF_RELATIVE as usize != 0;
    (is_relative && holders && lists) as u8
}

/// Where the identifier of a rule is, depending on its type.
unsafe fn sid_of_rule(rule: *mut u8) -> Option<*mut u8> {
    unsafe {
        match *rule {
            // Those of a type of object have one or two GUIDs before.
            5..=8 | 11 | 12 | 15 | 16 => {
                let has = rule.add(8).cast::<u32>().read_unaligned();
                Some(rule.add(12 + (has & 3).count_ones() as usize * 16))
            }
            0..=3 | 9 | 10 | 13 | 14 | 17..=20 => Some(rule.add(8)),
            _ => None,
        }
    }
}

/// Changes one identifier for another where it is, so it has to be of the same size.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReplaceSidInSd(
    descriptor: *mut u8,
    old: *const u8,
    new: *const u8,
    changes: *mut u32,
) -> Status {
    unsafe {
        let size = |sid: *const u8| 8 + *sid.add(1) as usize * 4;
        if *old.add(1) > MOST_NUMBERS || *new.add(1) > MOST_NUMBERS {
            return INVALID_SID;
        }
        if size(old) != size(new) {
            return Status::INVALID_PARAMETER;
        }
        let (old, new) = (
            slice::from_raw_parts(old, size(old)),
            slice::from_raw_parts(new, size(new)),
        );
        let mut count = 0;
        let mut change = |sid: *mut u8| {
            if *sid.add(1) == old[1] && slice::from_raw_parts(sid, old.len()) == old {
                sid.copy_from(new.as_ptr(), new.len());
                count += 1;
            }
        };
        let control = descriptor.add(2).cast::<u16>().read_unaligned();
        // In one piece, the places are distances; if not, addresses.
        let part = |index: usize| match control & SELF_RELATIVE {
            0 => descriptor
                .add(8 + index * 8)
                .cast::<*mut u8>()
                .read_unaligned(),
            _ => match descriptor.add(4 + index * 4).cast::<u32>().read_unaligned() {
                0 => core::ptr::null_mut(),
                distance => descriptor.add(distance as usize),
            },
        };
        const HOLDERS: [usize; 2] = [0, 1];
        const LISTS: [(usize, u16); 2] = [(2, 0x10), (3, 0x4)];
        HOLDERS
            .map(part)
            .into_iter()
            .filter(|sid| !sid.is_null())
            .for_each(&mut change);
        for (index, present) in LISTS {
            let list = part(index);
            if control & present == 0 || list.is_null() {
                continue;
            }
            let mut rule = list.add(8);
            for _ in 0..list.add(4).cast::<u16>().read_unaligned() {
                if let Some(sid) = sid_of_rule(rule) {
                    change(sid);
                }
                rule = rule.add(rule.add(2).cast::<u16>().read_unaligned() as usize);
            }
        }
        *changes = count;
    }
    Status::SUCCESS
}
