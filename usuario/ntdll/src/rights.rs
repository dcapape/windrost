//! The privileges of the credentials, the permissions of new objects and other functions about who
//! may do what.

use crate::bridge::{as_status, terminated};
use crate::path::units;
use crate::strings::upper;
use crate::syscalls::{NtClose, NtTokenControl};
use alloc::vec;
use alloc::vec::Vec;
use comun::access::{self, LABEL_PART};
use comun::nt::{Status, UnicodeString, integrity, token as operation};
use comun::privilege;
use core::ptr;
use sha2::{Digest, Sha256};

const NOT_ALL_ASSIGNED: Status = Status(0x106);

/// The privileges that the credentials have, and those that are on.
fn held(token: u64) -> Result<[u64; 2], Status> {
    let mut bits = [0; 2];
    let at = &raw mut bits as u64;
    // SAFETY: the kernel checks the handle.
    match unsafe { NtTokenControl(operation::PRIVILEGES, token, at, 0) } {
        Status::SUCCESS => Ok(bits),
        status => Err(status),
    }
}

/// Turns some on, others off, and takes away others for good.
fn change(token: u64, changes: [u64; 3]) -> Status {
    let at = &raw const changes as u64;
    // SAFETY: as before.
    unsafe { NtTokenControl(operation::ADJUST_PRIVILEGES, token, at, 0) }
}

fn bit(number: u32) -> u64 {
    if number < 64 { 1 << number } else { 0 }
}

/// Whether this thread has a privilege on.
pub fn need(number: u32) -> Result<(), Status> {
    let [_, enabled] = held(operation::IN_USE)?;
    match enabled & bit(number) {
        0 => Err(Status::PRIVILEGE_NOT_HELD),
        _ => Ok(()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAdjustPrivilegesToken(
    token: u64,
    disable: u8,
    new: *const u8,
    size: u32,
    old: *mut u8,
    needed: *mut u32,
) -> Status {
    let adjust = kernel32!(
        "AdjustTokenPrivileges" as fn(u64, i32, *const u8, u32, *mut u8, *mut u32) -> i32
    );
    const MISSING: u32 = 1300;
    let mut missing = false;
    let status = as_status(|| unsafe {
        let done = adjust(token, disable as i32, new, size, old, needed);
        missing = crate::rtl::RtlGetLastWin32Error() == MISSING;
        done
    });
    match status {
        Status::SUCCESS if missing => NOT_ALL_ASSIGNED,
        status => status,
    }
}

/// `was` tells whether it was already on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAdjustPrivilege(
    number: u32,
    enable: u8,
    of_thread: u8,
    was: *mut u8,
) -> Status {
    let token = match of_thread {
        0 => operation::OF_PROCESS,
        _ => operation::OF_THREAD,
    };
    let [present, enabled] = match held(token) {
        Ok(held) => held,
        Err(status) => return status,
    };
    let bit = bit(number);
    if present & bit == 0 {
        return Status::PRIVILEGE_NOT_HELD;
    }
    if !was.is_null() {
        unsafe { *was = (enabled & bit != 0) as u8 };
    }
    match enable {
        0 => change(token, [0, bit, 0]),
        _ => change(token, [bit, 0, 0]),
    }
}

/// What `RtlAcquirePrivilege` has done, to undo it.
pub struct Acquired {
    token: u64,
    turned_on: u64,
    /// The thread has taken a copy of the credentials of its process only for this.
    borrowed: bool,
}

/// Turns on some privileges for this thread or, with the second option, for the whole program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAcquirePrivilege(
    wanted: *const u32,
    count: u32,
    flags: u32,
    state: *mut u64,
) -> Status {
    const OF_PROCESS: u32 = 2;
    const IMPERSONATION: u32 = 2;
    if wanted.is_null() || count == 0 || state.is_null() || flags & !3 != 0 {
        return Status::INVALID_PARAMETER;
    }
    let wanted = unsafe { core::slice::from_raw_parts(wanted, count as usize) };
    let bits = wanted.iter().fold(0, |all, &number| all | bit(number));
    let mut token = operation::OF_PROCESS;
    let mut borrowed = false;
    if flags & OF_PROCESS == 0 {
        token = operation::OF_THREAD;
        if held(token).is_err() {
            let take = kernel32!("ImpersonateSelf" as fn(u32) -> i32);
            let status = as_status(|| unsafe { take(IMPERSONATION) });
            if status != Status::SUCCESS {
                return status;
            }
            borrowed = true;
        }
    }
    let status = match held(token) {
        Ok([present, _]) if bits & !present != 0 => Status::PRIVILEGE_NOT_HELD,
        Ok([_, enabled]) => match change(token, [bits, 0, 0]) {
            Status::SUCCESS => {
                let turned_on = bits & !enabled;
                let acquired = Acquired {
                    token,
                    turned_on,
                    borrowed,
                };
                unsafe {
                    *state = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(acquired)) as u64
                };
                return Status::SUCCESS;
            }
            status => status,
        },
        Err(status) => status,
    };
    if borrowed {
        stop_borrowing();
    }
    status
}

fn stop_borrowing() {
    // SAFETY: it is this same thread.
    unsafe { NtTokenControl(operation::SET_THREAD, comun::nt::CURRENT_THREAD, 0, 0) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlReleasePrivilege(state: *mut Acquired) {
    if state.is_null() {
        return;
    }
    // SAFETY: it comes from the function above.
    let state = unsafe { alloc::boxed::Box::from_raw(state) };
    match state.borrowed {
        true => stop_borrowing(),
        false => _ = change(state.token, [0, state.turned_on, 0]),
    }
}

/// The result is a `BOOLEAN`, and not a `BOOL`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtPrivilegeCheck(
    token: u64,
    wanted: *mut u32,
    result: *mut u8,
) -> Status {
    let mut found = 0;
    let check = kernel32!("PrivilegeCheck" as fn(u64, *mut u32, *mut i32) -> i32);
    let status = as_status(|| unsafe { check(token, wanted, &mut found) });
    if status == Status::SUCCESS {
        unsafe { *result = (found != 0) as u8 };
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDuplicateToken(
    token: u64,
    access: u32,
    _attributes: u64,
    only_enabled: u8,
    kind: u32,
    target: *mut u64,
) -> Status {
    if !matches!(kind, 1 | 2) {
        return Status::INVALID_PARAMETER;
    }
    let mut copy = 0_u64;
    let at = &raw mut copy as u64;
    let status = unsafe { NtTokenControl(operation::DUPLICATE, token, access as u64, at) };
    if status != Status::SUCCESS {
        return status;
    }
    if only_enabled != 0 {
        let gone = held(token).and_then(|[_, enabled]| match change(copy, [0, 0, !enabled]) {
            Status::SUCCESS => Ok(()),
            status => Err(status),
        });
        if let Err(status) = gone {
            unsafe { NtClose(copy) };
            return status;
        }
    }
    unsafe { *target = copy };
    Status::SUCCESS
}

/// The credentials of a confined program, out of others. The handles stay open while they exist.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateLowBoxToken(
    target: *mut u64,
    token: u64,
    access: u32,
    _attributes: u64,
    package: *const u8,
    capability_count: u32,
    capabilities: *const u64,
    handle_count: u32,
    handles: *const u64,
) -> Status {
    let wanted = operation::Confinement {
        package: package as u64,
        capabilities: capabilities as u64,
        capability_count,
        is_less: 0,
        handles: handles as u64,
        handle_count,
        access,
    };
    let wanted = &raw const wanted as u64;
    unsafe { NtTokenControl(operation::CONFINE, token, wanted, target as u64) }
}

/// New credentials, for whoever has the privilege: the system. They can only be those of the user,
/// with the level that the groups say or, if they do not, the usual one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateToken(
    target: *mut u64,
    access: u32,
    _attributes: u64,
    kind: u32,
    _session: u64,
    _expiration: u64,
    user: *const *const u8,
    groups: *const u32,
    privileges: *const u32,
    _owner: u64,
    _group: u64,
    _list: u64,
    _source: u64,
) -> Status {
    const NO_SUCH_USER: Status = Status(0xC000_0064);
    if let Err(status) = need(privilege::CREATE_TOKEN) {
        return status;
    }
    if user.is_null() || groups.is_null() || privileges.is_null() || !matches!(kind, 1 | 2) {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        if sid(*user) != access::USER {
            return NO_SUCH_USER;
        }
        // Each group is a pointer and its options.
        let first = groups.cast::<u8>().add(8);
        let mut levels = (0..*groups as usize).filter_map(|at| {
            let group = first.add(at * 16).cast::<*const u8>().read_unaligned();
            access::level_of(sid(group))
        });
        let level = levels.next().unwrap_or(integrity::MEDIUM);
        let entries = privileges.add(1).cast::<u8>();
        let (mut present, mut enabled) = (0, 0);
        for at in 0..*privileges as usize {
            let entry = entries.add(at * 12);
            let bit = bit(entry.cast::<u32>().read_unaligned());
            present |= bit;
            if entry.add(8).cast::<u32>().read_unaligned() & privilege::ENABLED != 0 {
                enabled |= bit;
            }
        }
        let (mut copy, mut full) = (0_u64, 0_u64);
        let at = &raw mut copy as u64;
        let own = operation::IN_USE;
        // This one allows everything, whatever has been asked for the other.
        let mut status = NtTokenControl(operation::DUPLICATE, own, 0, &raw mut full as u64);
        if status == Status::SUCCESS {
            status = NtTokenControl(operation::SET_LEVEL, full, level as u64, 0);
        }
        if status == Status::SUCCESS {
            status = change(full, [enabled, !enabled, !present]);
        }
        if status == Status::SUCCESS {
            status = NtTokenControl(operation::DUPLICATE, full, access as u64, at);
        }
        if full != 0 {
            NtClose(full);
        }
        if status == Status::SUCCESS {
            *target = copy;
        }
        status
    }
}

/// The credentials have none, which is an answer like any other: the version and how many.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySecurityAttributesToken(
    token: u64,
    _names: u64,
    _count: u32,
    target: *mut [u64; 2],
    size: u32,
    needed: *mut u32,
) -> Status {
    const SIZE: u32 = 16;
    const VERSION: u64 = 1;
    if let Err(status) = held(token) {
        return status;
    }
    unsafe {
        if !needed.is_null() {
            *needed = SIZE;
        }
        if size < SIZE || target.is_null() {
            return Status::BUFFER_TOO_SMALL;
        }
        target.write_unaligned([VERSION, 0]);
    }
    Status::SUCCESS
}

// --- Identifiers ---

/// The identifier that starts there.
///
/// # Safety
/// It has to be valid.
unsafe fn sid<'a>(start: *const u8) -> &'a [u8] {
    match start.is_null() {
        true => &[],
        false => unsafe { core::slice::from_raw_parts(start, 8 + *start.add(1) as usize * 4) },
    }
}

/// Those of a capability of the applications: the summary of its name in uppercase.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeriveCapabilitySidsFromName(
    name: *const UnicodeString,
    group: *mut u8,
    capability: *mut u8,
) -> Status {
    const OF_GROUP: [u8; 12] = [1, 9, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0];
    const OF_CAPABILITY: [u8; 16] = [1, 10, 0, 0, 0, 0, 0, 15, 3, 0, 0, 0, 0, 4, 0, 0];
    let Some(name) = (unsafe { name.as_ref() }) else {
        return Status::INVALID_PARAMETER;
    };
    let mut summary = Sha256::new();
    for &unit in units(name) {
        summary.update(upper(unit).to_le_bytes());
    }
    let summary: [u8; 32] = summary.finalize().into();
    for (target, start) in [(group, &OF_GROUP[..]), (capability, &OF_CAPABILITY)] {
        let whole = [start, &summary].concat();
        unsafe { target.copy_from_nonoverlapping(whole.as_ptr(), whole.len()) };
    }
    Status::SUCCESS
}

// --- The permissions of objects ---

/// Whether something of a lower level than the usual one can change that object, or the one with
/// that descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsUntrustedObject(
    handle: u64,
    descriptor: *const u8,
    result: *mut u8,
) -> Status {
    let mut room = vec![0_u8; 1024];
    let mut source = descriptor;
    if descriptor.is_null() {
        let mut needed = 0_u32;
        let query = crate::bridge::NtQuerySecurityObject;
        let status = unsafe {
            query(
                handle,
                LABEL_PART,
                room.as_mut_ptr() as u64,
                1024,
                &raw mut needed as u64,
            )
        };
        if status != Status::SUCCESS {
            return status;
        }
        source = room.as_ptr();
    }
    let (mut present, mut list, mut default) = (0, ptr::null::<u8>(), 0);
    let read = kernel32!(
        "GetSecurityDescriptorSacl" as fn(*const u8, *mut i32, *mut *const u8, *mut i32) -> i32
    );
    let status = as_status(|| unsafe { read(source, &mut present, &mut list, &mut default) });
    if status != Status::SUCCESS {
        return status;
    }
    // Without a label it has the usual level.
    let mut level = integrity::MEDIUM;
    if present != 0 && !list.is_null() {
        unsafe {
            let count = list.add(4).cast::<u16>().read_unaligned();
            let mut rule = list.add(8);
            for _ in 0..count {
                if *rule == access::LABEL {
                    level = access::level_of(sid(rule.add(8))).unwrap_or(level);
                }
                rule = rule.add(rule.add(2).cast::<u16>().read_unaligned() as usize);
            }
        }
    }
    unsafe { *result = (level < integrity::MEDIUM) as u8 };
    Status::SUCCESS
}

/// What is asked for, less what a privilege already gives: seeing the audit rules, with
/// `SeSecurityPrivilege`. It is written down in a `PRIVILEGE_SET`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNewSecurityGrantedAccess(
    wanted: u32,
    used: *mut u32,
    size: *mut u32,
    token: u64,
    mapping: *const [u32; 4],
    left: *mut u32,
) -> Status {
    const AUDIT_RULES: u32 = 0x0100_0000;
    const HEADER: u32 = 8;
    const WITH_ONE: u32 = HEADER + 12;
    const USED_FOR_ACCESS: u32 = 0x8000_0000;
    let mut wanted = wanted;
    unsafe {
        if !mapping.is_null() {
            let map = kernel32!("MapGenericMask" as fn(*mut u32, *const [u32; 4]) -> ());
            map(&mut wanted, mapping);
        }
        let asks = wanted & AUDIT_RULES != 0;
        let needed = if asks { WITH_ONE } else { HEADER };
        if core::mem::replace(&mut *size, needed) < needed {
            return Status::BUFFER_TOO_SMALL;
        }
        used.cast::<[u32; 2]>().write_unaligned([asks as u32, 0]);
        if asks {
            let token = if token == 0 { operation::IN_USE } else { token };
            match held(token) {
                Ok([_, enabled]) if enabled & bit(privilege::SECURITY) != 0 => {}
                Ok(_) => return Status::PRIVILEGE_NOT_HELD,
                Err(status) => return status,
            }
            let entry = [privilege::SECURITY, 0, USED_FOR_ACCESS];
            used.add(2).cast::<[u32; 3]>().write_unaligned(entry);
        }
        *left = wanted & !AUDIT_RULES;
    }
    Status::SUCCESS
}

/// Like `RtlNewSecurityObject`, but if nothing it depends on has changed since the last time, what
/// there was is still good.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNewInstanceSecurityObject(
    parent_changed: u8,
    creator_changed: u8,
    old_token: *const u64,
    new_token: *mut u64,
    parent: u64,
    creator: u64,
    target: *mut u64,
    is_folder: u8,
    token: u64,
    mapping: u64,
) -> Status {
    // The credentials do not say when they changed: their privileges and level do.
    let token = if token == 0 { operation::IN_USE } else { token };
    let mut level = 0_u32;
    let at = &raw mut level as u64;
    let status = unsafe { NtTokenControl(operation::GET_LEVEL, token, at, 0) };
    let state = match held(token) {
        Ok([present, enabled]) if status == Status::SUCCESS => {
            present.rotate_left(17) ^ enabled ^ (level as u64) << 40
        }
        Ok(_) => return status,
        Err(status) => return status,
    };
    unsafe {
        *new_token = state;
        let is_same = !old_token.is_null() && *old_token == state;
        if parent_changed == 0 && creator_changed == 0 && is_same {
            *target = 0;
            return Status::SUCCESS;
        }
        let new = crate::more::RtlNewSecurityObject;
        new(parent, creator, target as u64, is_folder, token, mapping)
    }
}

/// `RTL_ACE_DATA`: a rule, with a pointer to the pointer to its identifier.
#[repr(C)]
pub struct Rule {
    kind: u8,
    inherit: u8,
    flags: u8,
    rights: u32,
    who: *const *const u8,
}

/// The rules one after the other, with the header of a list.
unsafe fn list_of(rules: &[Rule]) -> Option<Vec<u8>> {
    const REVISION: u8 = 2;
    let mut data = vec![
        REVISION,
        0,
        0,
        0,
        rules.len() as u8,
        (rules.len() >> 8) as u8,
        0,
        0,
    ];
    for rule in rules {
        let who = unsafe { sid(*rule.who.as_ref()?) };
        if who.is_empty() || rule.kind > 2 {
            return None;
        }
        let size = 8 + who.len() as u16;
        data.extend([rule.kind, rule.inherit | rule.flags]);
        data.extend(size.to_le_bytes());
        data.extend(rule.rights.to_le_bytes());
        data.extend(who);
    }
    let size = u16::try_from(data.len()).ok()?;
    data[2..4].copy_from_slice(&size.to_le_bytes());
    Some(data)
}

/// A descriptor in a single block, with those rules. It is freed with `RtlFreeHeap`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateAndSetSD(
    rules: *const Rule,
    count: u32,
    owner: *const u8,
    group: *const u8,
    target: *mut *mut u8,
) -> Status {
    const RELATIVE: u16 = 0x8000;
    const HAS_RULES: u16 = 4;
    const HAS_AUDIT: u16 = 0x10;
    const AUDIT: u8 = 2;
    if rules.is_null() && count != 0 || target.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let rules = match count {
        0 => &[][..],
        _ => unsafe { core::slice::from_raw_parts(rules, count as usize) },
    };
    let pick = |audit: bool| -> Vec<Rule> {
        let these = rules.iter().filter(|rule| (rule.kind == AUDIT) == audit);
        these.map(|rule| Rule { ..*rule }).collect()
    };
    let (audit, access) = (pick(true), pick(false));
    let lists = unsafe { (list_of(&audit), list_of(&access)) };
    let (Some(audit_list), Some(access_list)) = lists else {
        return Status::INVALID_PARAMETER;
    };
    let mut control = RELATIVE | HAS_RULES;
    let audit_list = match audit.is_empty() {
        true => Vec::new(),
        false => {
            control |= HAS_AUDIT;
            audit_list
        }
    };
    let parts = unsafe { [sid(owner), sid(group), &audit_list, &access_list] };
    let mut data = vec![1, 0];
    data.extend(control.to_le_bytes());
    data.resize(20, 0);
    for (at, part) in parts.into_iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let start = data.len() as u32;
        data[4 + at * 4..][..4].copy_from_slice(&start.to_le_bytes());
        data.extend(part);
    }
    let block = crate::heap::allocate(data.len());
    if block.is_null() {
        return Status::NO_MEMORY;
    }
    unsafe {
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        *target = block;
    }
    Status::SUCCESS
}

/// And one for an object of a program: the generic rights are changed for those of its type.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUserSecurityObject(
    rules: *const Rule,
    count: u32,
    owner: *const u8,
    group: *const u8,
    is_folder: u8,
    mapping: *const [u32; 4],
    target: *mut u64,
) -> Status {
    let mut creator = ptr::null_mut();
    if rules.is_null() && count != 0 {
        return Status::INVALID_PARAMETER;
    }
    let map = kernel32!("MapGenericMask" as fn(*mut u32, *const [u32; 4]) -> ());
    let rules = (0..count as usize).map(|at| unsafe {
        let mut rule = Rule { ..*rules.add(at) };
        if !mapping.is_null() {
            map(&mut rule.rights, mapping);
        }
        rule
    });
    let rules: Vec<Rule> = rules.collect();
    let status = unsafe { RtlCreateAndSetSD(rules.as_ptr(), count, owner, group, &mut creator) };
    if status != Status::SUCCESS {
        return status;
    }
    let new = crate::more::RtlNewSecurityObject;
    unsafe {
        let status = new(
            0,
            creator as u64,
            target as u64,
            is_folder,
            0,
            mapping as u64,
        );
        crate::heap::free(creator);
        status
    }
}

/// A list of names as a person writes it, with commas or semicolons, to the one that the network
/// functions take: separated by a single space, with quotes around those that have one inside.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertUiListToApiList(
    source: *const UnicodeString,
    target: *mut UnicodeString,
    space_separates: u8,
) -> Status {
    const QUOTE: u16 = b'"' as u16;
    const SPACE: u16 = b' ' as u16;
    let Some(source) = (unsafe { source.as_ref() }) else {
        return Status::INVALID_PARAMETER;
    };
    let is_blank = |unit: u16| matches!(unit, 0x20 | 0x09);
    let (mut names, mut name, mut quoted) = (Vec::new(), Vec::new(), false);
    for &unit in units(source).iter().chain(&[b',' as u16]) {
        let separates = matches!(unit, 0x2C | 0x3B) || space_separates != 0 && is_blank(unit);
        match unit {
            QUOTE => quoted = !quoted,
            _ if separates && !quoted => {
                let text: &[u16] = &name;
                let start = text.iter().position(|&unit| !is_blank(unit));
                let end = text.iter().rposition(|&unit| !is_blank(unit));
                if let (Some(start), Some(end)) = (start, end) {
                    names.push(text[start..=end].to_vec());
                }
                name.clear();
            }
            _ => name.push(unit),
        }
    }
    if quoted {
        return Status::INVALID_PARAMETER;
    }
    let mut whole = Vec::new();
    for name in names {
        if !whole.is_empty() {
            whole.push(SPACE);
        }
        match name.contains(&SPACE) {
            true => {
                whole.push(QUOTE);
                whole.extend(name);
                whole.push(QUOTE);
            }
            false => whole.extend(name),
        }
    }
    unsafe { crate::strings::give(target, &whole, 1) }
}

// --- Lists of ranges ---

/// `RTL_RANGE_LIST`. In a program they can only be empty: the functions that add ranges to them
/// are only for drivers.
#[repr(C)]
pub struct Ranges {
    head: [u64; 2],
    flags: u32,
    count: u32,
    stamp: u32,
}

const RANGE_NOT_FOUND: Status = Status(0xC000_028C);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteRange(
    list: *mut Ranges,
    start: u64,
    end: u64,
    _owner: u64,
) -> Status {
    match list.is_null() || end < start {
        true => Status::INVALID_PARAMETER,
        false => RANGE_NOT_FOUND,
    }
}

/// None was of that owner, which is not a mistake.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeleteOwnersRanges(list: *mut Ranges, _owner: u64) -> Status {
    match unsafe { list.as_mut() } {
        Some(list) => {
            list.stamp = list.stamp.wrapping_add(1);
            Status::SUCCESS
        }
        None => Status::INVALID_PARAMETER,
    }
}

/// The highest free place, as it is searched for from the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindRange(
    list: *const Ranges,
    least: u64,
    most: u64,
    length: u32,
    alignment: u32,
    _flags: u32,
    _available: u8,
    _context: u64,
    _callback: u64,
    target: *mut u64,
) -> Status {
    const UNSUCCESSFUL: Status = Status(0xC000_0001);
    if list.is_null() || target.is_null() || length == 0 || alignment == 0 {
        return Status::INVALID_PARAMETER;
    }
    let last = most.checked_sub(length as u64 - 1);
    let place = last.map(|last| last - last % alignment as u64);
    match place.filter(|&place| place >= least) {
        Some(place) => {
            unsafe { *target = place };
            Status::SUCCESS
        }
        None => UNSUCCESSFUL,
    }
}

// --- The security log ---

/// Those of `advapi32`, with other texts, the status in place of whether it was allowed, and a
/// `BOOLEAN` for the last one.
macro_rules! audits {
    ($($name:ident = $old:literal($($argument:ident: $kind:tt),*);)*) => { $(
        #[unsafe(no_mangle)]
        #[allow(unused_mut, reason = "only what is given back changes")]
        pub unsafe extern "system" fn $name($($argument: audits!(@kind $kind)),*) -> Status {
            // SAFETY: the caller guarantees the pointers, and the texts last until the end.
            unsafe {
                $(let mut $argument = audits!(@read $kind $argument);)*
                let status = as_status(|| {
                    kernel32!($old as fn($(audits!(@type $kind)),*) -> i32)(
                        $(audits!(@give $kind $argument)),*
                    )
                });
                if status == Status::SUCCESS {
                    $(audits!(@write $kind $argument);)*
                }
                status
            }
        }
    )* };
    (@kind text) => { *const UnicodeString };
    (@kind number) => { u32 };
    (@kind word) => { u64 };
    (@kind truth) => { u8 };
    (@kind yes) => { *mut u8 };
    (@kind status) => { *mut Status };
    (@type text) => { *const u16 };
    (@type number) => { u32 };
    (@type word) => { u64 };
    (@type truth) => { i32 };
    (@type yes) => { *mut i32 };
    (@type status) => { *mut i32 };
    (@read text $value:ident) => { terminated($value) };
    (@read yes $value:ident) => { ($value, 0) };
    (@read status $value:ident) => { ($value, 0) };
    (@read truth $value:ident) => { ($value != 0) as i32 };
    (@read $kind:tt $value:ident) => { $value };
    (@give text $value:ident) => { $value.as_ptr() };
    (@give yes $value:ident) => { &mut $value.1 };
    (@give status $value:ident) => { &mut $value.1 };
    (@give $kind:tt $value:ident) => { $value };
    (@write yes $value:ident) => {
        if !$value.0.is_null() {
            *$value.0 = ($value.1 != 0) as u8;
        }
    };
    (@write status $value:ident) => {
        *$value.0 = if $value.1 != 0 { Status::SUCCESS } else { Status::ACCESS_DENIED };
    };
    (@write $kind:tt $value:ident) => {};
}

audits! {
    NtAccessCheckAndAuditAlarm = "AccessCheckAndAuditAlarmW"(subsystem: text, handle: word,
        kind: text, name: text, descriptor: word, wanted: number, mapping: word, creation: truth,
        granted: word, status: status, closes: yes);
    NtAccessCheckByTypeAndAuditAlarm = "AccessCheckByTypeAndAuditAlarmW"(subsystem: text,
        handle: word, kind: text, name: text, descriptor: word, own: word, wanted: number,
        what: number, flags: number, types: word, count: number, mapping: word, creation: truth,
        granted: word, status: status, closes: yes);
    NtOpenObjectAuditAlarm = "ObjectOpenAuditAlarmW"(subsystem: text, handle: word, kind: text,
        name: text, descriptor: word, client: word, wanted: number, granted: number,
        privileges: word, creation: truth, is_granted: truth, closes: yes);
    NtCloseObjectAuditAlarm = "ObjectCloseAuditAlarmW"(subsystem: text, handle: word,
        closes: truth);
    NtDeleteObjectAuditAlarm = "ObjectDeleteAuditAlarmW"(subsystem: text, handle: word,
        closes: truth);
    NtPrivilegeObjectAuditAlarm = "ObjectPrivilegeAuditAlarmW"(subsystem: text, handle: word,
        client: word, wanted: number, privileges: word, is_granted: truth);
    NtPrivilegedServiceAuditAlarm = "PrivilegedServiceAuditAlarmW"(subsystem: text,
        service: text, client: word, privileges: word, is_granted: truth);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAccessCheckByTypeResultListAndAuditAlarmByHandle(
    subsystem: *const UnicodeString,
    handle: u64,
    client: u64,
    kind: *const UnicodeString,
    name: *const UnicodeString,
    descriptor: u64,
    own: u64,
    wanted: u32,
    what: u32,
    flags: u32,
    types: u64,
    count: u32,
    mapping: u64,
    creation: u8,
    granted: *mut u32,
    status: *mut u32,
    closes: *mut u8,
) -> Status {
    let check = kernel32!(
        "AccessCheckByTypeResultListAndAuditAlarmByHandleW"
            as fn(
                *const u16,
                u64,
                u64,
                *const u16,
                *const u16,
                u64,
                u64,
                u32,
                u32,
                u32,
                u64,
                u32,
                u64,
                i32,
                *mut u32,
                *mut u32,
                *mut i32,
            ) -> i32
    );
    let mut later = 0;
    // SAFETY: the caller guarantees the pointers, and that there are `count` answers.
    unsafe {
        let texts = [subsystem, kind, name].map(|text| terminated(text));
        let result = as_status(|| {
            check(
                texts[0].as_ptr(),
                handle,
                client,
                texts[1].as_ptr(),
                texts[2].as_ptr(),
                descriptor,
                own,
                wanted,
                what,
                flags,
                types,
                count,
                mapping,
                creation as i32,
                granted,
                status,
                &mut later,
            )
        });
        if result == Status::SUCCESS {
            for at in 0..count as usize {
                let code = status.add(at);
                *code = crate::bridge::status_of(*code).0;
            }
            if !closes.is_null() {
                *closes = (later != 0) as u8;
            }
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAccessCheckByTypeResultListAndAuditAlarm(
    subsystem: *const UnicodeString,
    handle: u64,
    kind: *const UnicodeString,
    name: *const UnicodeString,
    descriptor: u64,
    own: u64,
    wanted: u32,
    what: u32,
    flags: u32,
    types: u64,
    count: u32,
    mapping: u64,
    creation: u8,
    granted: *mut u32,
    status: *mut u32,
    closes: *mut u8,
) -> Status {
    // SAFETY: the same requirements. The one of the thread itself is zero.
    unsafe {
        NtAccessCheckByTypeResultListAndAuditAlarmByHandle(
            subsystem, handle, 0, kind, name, descriptor, own, wanted, what, flags, types, count,
            mapping, creation, granted, status, closes,
        )
    }
}
