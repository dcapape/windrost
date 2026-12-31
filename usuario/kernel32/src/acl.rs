//! Permission lists (`ACL`) and security descriptors: making and reading them. windrost does not apply
//! them to anything, but programs prepare them and look at the result.
//!
//! The formats are in "[MS-DTYP]", from Microsoft's documentation.

use crate::security::{GetLengthSid, IsValidSid};
use crate::{Bool, FALSE, GetLastError, TRUE, error, fail};
use core::{ptr, slice};

const NO_SPACE: u32 = 1344;
const REVISION_MISMATCH: u32 = 1306;
const INVALID_ACL: u32 = 1336;
const INVALID_SID: u32 = 1337;
const INVALID_DESCRIPTOR: u32 = 1338;

// --- Listas ---

/// `ACL`. The rules follow, and there may be spare room.
#[repr(C)]
struct List {
    revision: u8,
    zero: u8,
    size: u16,
    count: u16,
    zero_too: u16,
}

const HEADER: usize = size_of::<List>();
/// The size of a rule without its identifier: type, options, size and permissions.
const RULE: usize = 8;

/// The size of a whole list.
pub unsafe fn list_size(list: *const u8) -> usize {
    unsafe { (&raw const (*list.cast::<List>()).size).read_unaligned() as usize }
}

/// Where each rule starts and where another could be placed. `None` if the list is malformed.
unsafe fn walk(list: *const List, mut each: impl FnMut(usize, usize)) -> Option<usize> {
    if list.is_null() {
        return None;
    }
    unsafe {
        let (size, count) = ((*list).size as usize, (*list).count as usize);
        if !(2..=4).contains(&(*list).revision) || size < HEADER {
            return None;
        }
        let mut at = HEADER;
        for index in 0..count {
            if at + 4 > size {
                return None;
            }
            let length = list.cast::<u8>().add(at + 2).cast::<u16>().read_unaligned() as usize;
            if length < 4 || !length.is_multiple_of(4) || at + length > size {
                return None;
            }
            each(index, at);
            at += length;
        }
        Some(at)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeAcl(list: *mut u8, size: u32, revision: u32) -> Bool {
    if (size as usize) < HEADER {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    if !(2..=4).contains(&revision) || size > u16::MAX as u32 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        list.cast::<List>().write(List {
            revision: revision as u8,
            zero: 0,
            size: size as u16 & !3,
            count: 0,
            zero_too: 0,
        });
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidAcl(list: *const u8) -> Bool {
    match unsafe { walk(list.cast(), |_, _| {}) } {
        Some(_) => TRUE,
        None => fail(INVALID_ACL),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAce(list: *const u8, index: u32, target: *mut *const u8) -> Bool {
    let mut found = None;
    let is_it = |at: usize, place| {
        if at == index as usize {
            found = Some(place);
        }
    };
    unsafe {
        let valid = !target.is_null() && walk(list.cast(), is_it).is_some();
        match found.filter(|_| valid) {
            Some(place) => {
                *target = list.add(place);
                TRUE
            }
            None => fail(error::INVALID_PARAMETER),
        }
    }
}

/// Where another rule could be placed, or null if there is no room left.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFreeAce(list: *const u8, target: *mut *const u8) -> Bool {
    unsafe {
        *target = ptr::null();
        let Some(end) = walk(list.cast(), |_, _| {}) else {
            return fail(INVALID_ACL);
        };
        if end < (*list.cast::<List>()).size as usize {
            *target = list.add(end);
        }
    }
    TRUE
}

/// Inserts some consecutive rules before the one with that number, or at the end.
unsafe fn insert(list: *mut u8, revision: u32, before: u32, rules: &[u8], count: u16) -> Bool {
    unsafe {
        let header = list.cast::<List>();
        let mut start = None;
        let Some(end) = walk(header, |index, at| {
            if index as u32 == before {
                start = Some(at);
            }
        }) else {
            return fail(INVALID_ACL);
        };
        if !(2..=4).contains(&revision) {
            return fail(REVISION_MISMATCH);
        }
        if end + rules.len() > (*header).size as usize {
            return fail(NO_SPACE);
        }
        let start = start.unwrap_or(end);
        let place = list.add(start);
        place.add(rules.len()).copy_from(place, end - start);
        place.copy_from_nonoverlapping(rules.as_ptr(), rules.len());
        (*header).count += count;
        (*header).revision = (*header).revision.max(revision as u8);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAce(
    list: *mut u8,
    revision: u32,
    before: u32,
    rules: *const u8,
    size: u32,
) -> Bool {
    if rules.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: guaranteed by the caller. It is copied because they may be from the same list.
    let rules = unsafe { slice::from_raw_parts(rules, size as usize) }.to_vec();
    let (mut at, mut count) = (0, 0);
    while at < rules.len() {
        let length = rules.get(at + 2..at + 4).map_or(0, |length| {
            u16::from_le_bytes([length[0], length[1]]) as usize
        });
        if length < 4 || at + length > rules.len() {
            return fail(error::INVALID_PARAMETER);
        }
        (at, count) = (at + length, count + 1);
    }
    unsafe {
        let status = insert(list, revision, before, &rules, count);
        // Here Windows gives a different error than when it places the rule itself.
        if status == FALSE && GetLastError() == NO_SPACE {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteAce(list: *mut u8, index: u32) -> Bool {
    let mut found = None;
    unsafe {
        let is_it = |at: usize, place| {
            if at == index as usize {
                found = Some(place);
            }
        };
        let end = walk(list.cast(), is_it);
        let (Some(end), Some(start)) = (end, found) else {
            return fail(error::INVALID_PARAMETER);
        };
        let place = list.add(start);
        let length = place.add(2).cast::<u16>().read_unaligned() as usize;
        place.copy_from(place.add(length), end - start - length);
        (*list.cast::<List>()).count -= 1;
    }
    TRUE
}

const ALLOWED: u8 = 0;
const DENIED: u8 = 1;
const AUDIT: u8 = 2;
const LABEL: u8 = 0x11;

/// Adds a rule with a single identifier.
unsafe fn add(
    list: *mut u8,
    revision: u32,
    kind: u8,
    flags: u32,
    rights: u32,
    sid: *const u8,
) -> Bool {
    unsafe {
        if IsValidSid(sid) == FALSE {
            return fail(INVALID_SID);
        }
        let sid = slice::from_raw_parts(sid, GetLengthSid(sid) as usize);
        let mut rule = alloc::vec![kind, flags as u8];
        rule.extend(((RULE + sid.len()) as u16).to_le_bytes());
        rule.extend(rights.to_le_bytes());
        rule.extend(sid);
        insert(list, revision, u32::MAX, &rule, 1)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessAllowedAce(
    list: *mut u8,
    revision: u32,
    rights: u32,
    sid: *const u8,
) -> Bool {
    unsafe { add(list, revision, ALLOWED, 0, rights, sid) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessAllowedAceEx(
    list: *mut u8,
    revision: u32,
    flags: u32,
    rights: u32,
    sid: *const u8,
) -> Bool {
    unsafe { add(list, revision, ALLOWED, flags, rights, sid) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessDeniedAce(
    list: *mut u8,
    revision: u32,
    rights: u32,
    sid: *const u8,
) -> Bool {
    unsafe { add(list, revision, DENIED, 0, rights, sid) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAccessDeniedAceEx(
    list: *mut u8,
    revision: u32,
    flags: u32,
    rights: u32,
    sid: *const u8,
) -> Bool {
    unsafe { add(list, revision, DENIED, flags, rights, sid) }
}

/// What has to be logged: the accesses that succeed, those that fail or both.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAuditAccessAceEx(
    list: *mut u8,
    revision: u32,
    flags: u32,
    rights: u32,
    sid: *const u8,
    success: Bool,
    failure: Bool,
) -> Bool {
    let flags = flags | ((success != 0) as u32) << 6 | ((failure != 0) as u32) << 7;
    unsafe { add(list, revision, AUDIT, flags, rights, sid) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddAuditAccessAce(
    list: *mut u8,
    revision: u32,
    rights: u32,
    sid: *const u8,
    success: Bool,
    failure: Bool,
) -> Bool {
    unsafe { AddAuditAccessAceEx(list, revision, 0, rights, sid, success, failure) }
}

/// The integrity label.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddMandatoryAce(
    list: *mut u8,
    revision: u32,
    flags: u32,
    policy: u32,
    sid: *const u8,
) -> Bool {
    unsafe { add(list, revision, LABEL, flags, policy, sid) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAclInformation(
    list: *const u8,
    target: *mut u32,
    size: u32,
    class: u32,
) -> Bool {
    const REVISION: u32 = 1;
    const SIZES: u32 = 2;
    unsafe {
        let Some(end) = walk(list.cast(), |_, _| {}) else {
            return fail(error::INVALID_PARAMETER);
        };
        let header = &*list.cast::<List>();
        let sizes = [
            header.count as u32,
            end as u32,
            header.size as u32 - end as u32,
        ];
        let revision = [header.revision as u32];
        let data = match class {
            REVISION => &revision[..],
            SIZES => &sizes[..],
            _ => return fail(error::INVALID_PARAMETER),
        };
        if (size as usize) < size_of_val(data) {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

// --- Descriptores ---

const OWNER_DEFAULTED: u16 = 1;
const GROUP_DEFAULTED: u16 = 2;
const LIST_PRESENT: u16 = 4;
const LIST_DEFAULTED: u16 = 8;
const AUDIT_PRESENT: u16 = 0x10;
const AUDIT_DEFAULTED: u16 = 0x20;
pub const SELF_RELATIVE: u16 = 0x8000;

/// The parts of a descriptor, in the order in which they are.
#[derive(Clone, Copy)]
pub enum Part {
    Owner,
    Group,
    Audit,
    List,
}

pub unsafe fn control(descriptor: *const u8) -> *mut u16 {
    descriptor.wrapping_add(2).cast_mut().cast()
}

/// A part, or null if it is not there. Some hold pointers, and others, in a single block,
/// positions.
pub unsafe fn part(descriptor: *const u8, part: Part) -> *const u8 {
    unsafe {
        if control(descriptor).read_unaligned() & SELF_RELATIVE == 0 {
            let places = descriptor.add(8).cast::<*const u8>();
            return places.add(part as usize).read_unaligned();
        }
        let places = descriptor.add(4).cast::<u32>();
        match places.add(part as usize).read_unaligned() {
            0 => ptr::null(),
            at => descriptor.add(at as usize),
        }
    }
}

pub unsafe fn is_descriptor(descriptor: *const u8) -> bool {
    !descriptor.is_null() && unsafe { *descriptor } == 1
}

unsafe fn put<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write_unaligned(value) };
    }
}

unsafe fn get_sid(
    descriptor: *const u8,
    which: Part,
    flag: u16,
    sid: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    unsafe {
        if !is_descriptor(descriptor) || sid.is_null() {
            return fail(INVALID_DESCRIPTOR);
        }
        *sid = part(descriptor, which);
        put(by_default, (*control(descriptor) & flag != 0) as Bool);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorOwner(
    descriptor: *const u8,
    sid: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    unsafe { get_sid(descriptor, Part::Owner, OWNER_DEFAULTED, sid, by_default) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorGroup(
    descriptor: *const u8,
    sid: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    unsafe { get_sid(descriptor, Part::Group, GROUP_DEFAULTED, sid, by_default) }
}

/// If it is not present, `list` is not touched.
unsafe fn get_list(
    descriptor: *const u8,
    which: Part,
    flags: [u16; 2],
    present: *mut Bool,
    list: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    unsafe {
        if !is_descriptor(descriptor) || present.is_null() {
            return fail(INVALID_DESCRIPTOR);
        }
        let control = *control(descriptor);
        *present = (control & flags[0] != 0) as Bool;
        put(by_default, (control & flags[1] != 0) as Bool);
        if *present != 0 {
            put(list, part(descriptor, which));
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorDacl(
    descriptor: *const u8,
    present: *mut Bool,
    list: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    let flags = [LIST_PRESENT, LIST_DEFAULTED];
    unsafe { get_list(descriptor, Part::List, flags, present, list, by_default) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorSacl(
    descriptor: *const u8,
    present: *mut Bool,
    list: *mut *const u8,
    by_default: *mut Bool,
) -> Bool {
    let flags = [AUDIT_PRESENT, AUDIT_DEFAULTED];
    unsafe { get_list(descriptor, Part::Audit, flags, present, list, by_default) }
}

/// Sets a part. Only in those that hold pointers.
unsafe fn set(descriptor: *mut u8, part: Part, value: *const u8, clear: u16, set: u16) -> Bool {
    unsafe {
        if !is_descriptor(descriptor) || *control(descriptor) & SELF_RELATIVE != 0 {
            return fail(INVALID_DESCRIPTOR);
        }
        let places = descriptor.add(8).cast::<*const u8>();
        places.add(part as usize).write_unaligned(value);
        let control = control(descriptor);
        *control = *control & !clear | set;
    }
    TRUE
}

/// The option, if requested.
fn flag(wanted: Bool, flag: u16) -> u16 {
    if wanted != 0 { flag } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorOwner(
    descriptor: *mut u8,
    sid: *const u8,
    by_default: Bool,
) -> Bool {
    let new = flag(by_default, OWNER_DEFAULTED);
    unsafe { set(descriptor, Part::Owner, sid, OWNER_DEFAULTED, new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorGroup(
    descriptor: *mut u8,
    sid: *const u8,
    by_default: Bool,
) -> Bool {
    let new = flag(by_default, GROUP_DEFAULTED);
    unsafe { set(descriptor, Part::Group, sid, GROUP_DEFAULTED, new) }
}

unsafe fn set_list(
    descriptor: *mut u8,
    which: Part,
    flags: [u16; 2],
    present: Bool,
    list: *const u8,
    by_default: Bool,
) -> Bool {
    let (list, new) = match present {
        0 => (ptr::null(), 0),
        _ => (list, flags[0] | flag(by_default, flags[1])),
    };
    unsafe { set(descriptor, which, list, flags[0] | flags[1], new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorDacl(
    descriptor: *mut u8,
    present: Bool,
    list: *const u8,
    by_default: Bool,
) -> Bool {
    let flags = [LIST_PRESENT, LIST_DEFAULTED];
    unsafe { set_list(descriptor, Part::List, flags, present, list, by_default) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorSacl(
    descriptor: *mut u8,
    present: Bool,
    list: *const u8,
    by_default: Bool,
) -> Bool {
    let flags = [AUDIT_PRESENT, AUDIT_DEFAULTED];
    unsafe { set_list(descriptor, Part::Audit, flags, present, list, by_default) }
}

/// Only the inheritance options can be changed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorControl(
    descriptor: *mut u8,
    which: u16,
    values: u16,
) -> Bool {
    const INHERITANCE: u16 = 0x3F00;
    if which & !INHERITANCE != 0 || values & !which != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        if !is_descriptor(descriptor) {
            return fail(INVALID_DESCRIPTOR);
        }
        let control = control(descriptor);
        *control = *control & !which | values;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidSecurityDescriptor(descriptor: *const u8) -> Bool {
    unsafe {
        if !is_descriptor(descriptor) {
            return fail(INVALID_DESCRIPTOR);
        }
        let control = *control(descriptor);
        let sids = [Part::Owner, Part::Group].map(|which| part(descriptor, which));
        let sids = sids
            .iter()
            .all(|sid| sid.is_null() || IsValidSid(*sid) != 0);
        let list = |which, present| {
            let list = part(descriptor, which);
            control & present == 0 || list.is_null() || IsValidAcl(list) != 0
        };
        match sids && list(Part::List, LIST_PRESENT) && list(Part::Audit, AUDIT_PRESENT) {
            true => TRUE,
            false => fail(INVALID_DESCRIPTOR),
        }
    }
}

/// Its size with its parts. With pointers, the beginning is larger.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorLength(descriptor: *const u8) -> u32 {
    unsafe {
        let start = match *control(descriptor) & SELF_RELATIVE {
            0 => 40,
            _ => 20,
        };
        let sid = |which| match part(descriptor, which) {
            sid if sid.is_null() => 0,
            sid => GetLengthSid(sid),
        };
        let list = |which| match part(descriptor, which) {
            list if list.is_null() => 0,
            list => list_size(list) as u32,
        };
        start + sid(Part::Owner) + sid(Part::Group) + list(Part::Audit) + list(Part::List)
    }
}
