//! Permissions seen in other ways: as a list of who can do what (`EXPLICIT_ACCESS`), in a single
//! block or with pointers, and written as text. It is what a program uses to prepare and show
//! permissions. Those of files are applied: see `permissions.rs`.

use crate::acl::{Part, SELF_RELATIVE, control, is_descriptor, list_size, part};
use crate::descriptor;
use crate::memory::{LocalAlloc, LocalFree};
use crate::security::{Access, GetLengthSid, IsValidSid, LookupAccountNameA, LookupAccountNameW};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::vec::Vec;
use core::{ptr, slice};

const INVALID_ACL: u32 = 1336;
const INVALID_DESCRIPTOR: u32 = 1338;
/// It is in a single block and was wanted with pointers, or the other way round.
const BAD_FORMAT: u32 = 1361;

const LIST_HEADER: usize = 8;
/// The size of a rule without its identifier.
const RULE: usize = 8;
const INHERITED: u8 = 0x10;

const ALLOW: u8 = 0;
const DENY: u8 = 1;
const AUDIT: u8 = 2;

type Result<T> = core::result::Result<T, u32>;

/// The rules of a list, each with its beginning. `None` if it is malformed.
unsafe fn rules(list: *const u8) -> Option<Vec<Vec<u8>>> {
    if list.is_null() {
        return Some(Vec::new());
    }
    // SAFETY: the caller guarantees it.
    let list = unsafe { slice::from_raw_parts(list, list_size(list)) };
    let count = u16::from_le_bytes([*list.get(4)?, *list.get(5)?]);
    let mut rest = list.get(LIST_HEADER..)?;
    let mut found = Vec::new();
    for _ in 0..count {
        let size = u16::from_le_bytes([*rest.get(2)?, *rest.get(3)?]) as usize;
        let (rule, after) = rest.split_at_checked(size).filter(|_| size >= RULE)?;
        found.push(rule.to_vec());
        rest = after;
    }
    Some(found)
}

fn make_list(rules: &[Vec<u8>]) -> Result<Vec<u8>> {
    const REVISION: u16 = 2;
    let size = LIST_HEADER + rules.iter().map(Vec::len).sum::<usize>();
    let size = u16::try_from(size).map_err(|_| INVALID_ACL)?;
    let header = [REVISION, size, rules.len() as u16, 0];
    let mut list: Vec<u8> = header.iter().flat_map(|part| part.to_le_bytes()).collect();
    list.extend(rules.iter().flatten());
    Ok(list)
}

// --- Who can do what ---

const IS_SID: u32 = 0;
const IS_NAME: u32 = 1;

/// The identifier of who it refers to, which may come as a name.
unsafe fn trustee(access: &Access, narrow: bool) -> Result<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe { who(&access.trustee, narrow) }
}

/// `CURRENT_USER` is not an account: it only has a meaning here.
unsafe fn is_current_user(name: u64, narrow: bool) -> bool {
    const NAME: &str = "CURRENT_USER";
    let letter = |at: usize| match narrow {
        // SAFETY: the caller guarantees that it ends in a zero, and nothing is read after it.
        true => u16::from(unsafe { *(name as *const u8).add(at) }),
        false => unsafe { *(name as *const u16).add(at) },
    };
    let mut wanted = NAME.bytes().chain([0]).enumerate();
    wanted.all(|(at, byte)| letter(at) == u16::from(byte))
}

/// The same with its `TRUSTEE`.
pub unsafe fn who(trustee: &[u64; 4], narrow: bool) -> Result<Vec<u8>> {
    const LARGEST: usize = 68;
    // SAFETY: the caller guarantees it.
    unsafe {
        let who = trustee[3];
        if who == 0 {
            return Err(error::INVALID_PARAMETER);
        }
        match (trustee[1] >> 32) as u32 {
            IS_SID if IsValidSid(who as *const u8) != 0 => {
                let sid = who as *const u8;
                Ok(slice::from_raw_parts(sid, GetLengthSid(sid) as usize).to_vec())
            }
            IS_NAME if is_current_user(who, narrow) => Ok(crate::security::USER.to_vec()),
            IS_NAME => {
                let (mut sid, mut size) = (alloc::vec![0; LARGEST], LARGEST as u32);
                let (mut kind, mut length) = (0, 64);
                let found = if narrow {
                    let mut domain = [0; 64];
                    LookupAccountNameA(
                        ptr::null(),
                        who as *const u8,
                        sid.as_mut_ptr(),
                        &mut size,
                        domain.as_mut_ptr(),
                        &mut length,
                        &mut kind,
                    )
                } else {
                    let mut domain = [0; 64];
                    LookupAccountNameW(
                        ptr::null(),
                        who as *const u16,
                        sid.as_mut_ptr(),
                        &mut size,
                        domain.as_mut_ptr(),
                        &mut length,
                        &mut kind,
                    )
                };
                if found == FALSE {
                    return Err(crate::GetLastError());
                }
                sid.truncate(size as usize);
                Ok(sid)
            }
            _ => Err(error::INVALID_PARAMETER),
        }
    }
}

fn rule(kind: u8, flags: u8, rights: u32, who: &[u8]) -> Vec<u8> {
    let mut rule = alloc::vec![kind, flags];
    rule.extend((RULE as u16 + who.len() as u16).to_le_bytes());
    rule.extend(rights.to_le_bytes());
    rule.extend(who);
    rule
}

/// Adds to some rules what is requested for each one.
unsafe fn merge(entries: &[Access], mut rules: Vec<Vec<u8>>, narrow: bool) -> Result<Vec<Vec<u8>>> {
    const SUCCESSFUL: u8 = 0x40;
    const FAILED: u8 = 0x80;
    for entry in entries {
        // SAFETY: the caller guarantees it.
        let who = unsafe { trustee(entry, narrow) }?;
        let flags = entry.inheritance as u8 & 0xF;
        let is_own =
            |rule: &Vec<u8>| rule[0] <= DENY && rule[1] & INHERITED == 0 && rule[RULE..] == who[..];
        match entry.mode {
            0 => {}
            // Granting more: if there was already an equal one, it is extended.
            1 => {
                let same =
                    |rule: &&mut Vec<u8>| rule[0] == ALLOW && rule[1] == flags && is_own(rule);
                match rules.iter_mut().find(same) {
                    Some(old) => {
                        for (old, new) in old[4..RULE].iter_mut().zip(entry.rights.to_le_bytes()) {
                            *old |= new;
                        }
                    }
                    None => rules.push(rule(ALLOW, flags, entry.rights, &who)),
                }
            }
            // Leaving only these.
            2 => {
                rules.retain(|rule| !is_own(rule));
                rules.push(rule(ALLOW, flags, entry.rights, &who));
            }
            3 => rules.push(rule(DENY, flags, entry.rights, &who)),
            4 => rules.retain(|rule| !is_own(rule)),
            5 => rules.push(rule(AUDIT, flags | SUCCESSFUL, entry.rights, &who)),
            6 => rules.push(rule(AUDIT, flags | FAILED, entry.rights, &who)),
            _ => return Err(error::INVALID_PARAMETER),
        }
    }
    // The Windows order: own ones before inherited ones, and those that deny first.
    rules.sort_by_key(|rule| (rule[1] & INHERITED != 0, rule[0] != DENY));
    Ok(rules)
}

fn block(data: &[u8]) -> Result<u64> {
    let block = LocalAlloc(0, data.len());
    if block.is_null() {
        return Err(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: it is new and of that size.
    unsafe { block.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    Ok(block as u64)
}

unsafe fn set_entries(
    count: u32,
    entries: *const Access,
    old: *const u8,
    target: *mut u64,
    narrow: bool,
) -> u32 {
    if target.is_null() || entries.is_null() && count > 0 {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let entries = match count {
            0 => &[],
            _ => slice::from_raw_parts(entries, count as usize),
        };
        let new = rules(old).ok_or(INVALID_ACL);
        let new = new.and_then(|old| merge(entries, old, narrow));
        match new.and_then(|rules| block(&make_list(&rules)?)) {
            Ok(list) => {
                *target = list;
                0
            }
            Err(code) => code,
        }
    }
}

/// A new list from another. It is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEntriesInAclW(
    count: u32,
    entries: *const Access,
    old: *const u8,
    target: *mut u64,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { set_entries(count, entries, old, target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEntriesInAclA(
    count: u32,
    entries: *const Access,
    old: *const u8,
    target: *mut u64,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { set_entries(count, entries, old, target, true) }
}

/// The opposite. They go in a single block, with the identifiers after them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExplicitEntriesFromAclW(
    list: *const u8,
    count: *mut u32,
    target: *mut *mut Access,
) -> u32 {
    if count.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: guaranteed by the caller; the new block has room for everything.
    unsafe {
        (*count, *target) = (0, ptr::null_mut());
        let Some(mut found) = rules(list) else {
            return INVALID_ACL;
        };
        found.retain(|rule| rule[0] <= AUDIT && rule[1] & INHERITED == 0);
        if found.is_empty() {
            return 0;
        }
        let start = found.len() * size_of::<Access>();
        let sids: usize = found.iter().map(|rule| rule.len() - RULE).sum();
        let block = LocalAlloc(0, start + sids);
        if block.is_null() {
            return error::NOT_ENOUGH_MEMORY;
        }
        let mut place = block.add(start);
        for (at, rule) in found.iter().enumerate() {
            let sid = &rule[RULE..];
            place.copy_from_nonoverlapping(sid.as_ptr(), sid.len());
            let mode = match (rule[0], rule[1] & 0x40 != 0) {
                (ALLOW, _) => 1,
                (DENY, _) => 3,
                (_, true) => 5,
                (_, false) => 6,
            };
            block.cast::<Access>().add(at).write(Access {
                rights: u32::from_le_bytes([rule[4], rule[5], rule[6], rule[7]]),
                mode,
                inheritance: (rule[1] & 0xF) as u32,
                trustee: [0, (IS_SID as u64) << 32, 0, place as u64],
            });
            place = place.add(sid.len());
        }
        *count = found.len() as u32;
        *target = block.cast();
    }
    0
}

/// Conditions are not understood, not even written as text.
#[unsafe(no_mangle)]
pub extern "system" fn AddConditionalAce(
    _list: u64,
    _revision: u32,
    _flags: u32,
    _kind: u8,
    _rights: u32,
    _sid: u64,
    _condition: u64,
    _length: u64,
) -> Bool {
    fail(error::NOT_SUPPORTED)
}

// --- Descriptores enteros ---

/// Owner, group, audit and list, in the order in which Windows stores them, and the options.
#[derive(Clone, Default)]
pub struct Whole {
    pub control: u16,
    pub parts: [Option<Vec<u8>>; 4],
}

const PARTS: [Part; 4] = [Part::Owner, Part::Group, Part::Audit, Part::List];
/// What is requested of each one in `SECURITY_INFORMATION`.
const WANTED: [u32; 4] = [1, 2, 8 | 0x10, 4];
const PRESENT: [u16; 4] = [0, 0, 0x10, 4];
const START: usize = 20;
const ABSOLUTE: usize = 40;

impl Whole {
    pub unsafe fn read(descriptor: *const u8) -> Option<Self> {
        // SAFETY: the caller guarantees it.
        unsafe {
            if !is_descriptor(descriptor) {
                return None;
            }
            let copy = |which| {
                let place = part(descriptor, which);
                let size = match which {
                    _ if place.is_null() => return None,
                    Part::Owner | Part::Group => GetLengthSid(place) as usize,
                    Part::Audit | Part::List => list_size(place),
                };
                Some(slice::from_raw_parts(place, size).to_vec())
            };
            Some(Self {
                control: control(descriptor).read_unaligned() & !SELF_RELATIVE,
                parts: PARTS.map(copy),
            })
        }
    }

    /// Only what is requested.
    pub fn keep(mut self, wanted: u32) -> Self {
        for at in 0..PARTS.len() {
            if wanted & WANTED[at] == 0 {
                self.parts[at] = None;
                self.control &= !PRESENT[at];
            }
        }
        self
    }

    /// In a single block.
    pub fn bytes(&self) -> Vec<u8> {
        let (mut positions, mut body) = ([0; 4], Vec::<u8>::new());
        // The lists go first, as Windows leaves them.
        for at in [2, 3, 0, 1] {
            if let Some(part) = &self.parts[at] {
                positions[at] = (START + body.len()) as u32;
                body.extend(part);
            }
        }
        let mut data = alloc::vec![1, 0];
        data.extend((self.control | SELF_RELATIVE).to_le_bytes());
        data.extend(positions.iter().flat_map(|at| at.to_le_bytes()));
        data.extend(body);
        data
    }
}

/// Copies with the size in `size`, which comes in and goes out.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = size.replace(data.len() as u32);
        if target.is_null() || (room as usize) < data.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

/// A new descriptor from another, or from none, with some more rules. Those who receive it say who they are with a
/// `TRUSTEE`. It is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildSecurityDescriptorW(
    owner: *const [u64; 4],
    group: *const [u64; 4],
    count: u32,
    entries: *const Access,
    audit_count: u32,
    audit_entries: *const Access,
    old: *const u8,
    size: *mut u32,
    target: *mut u64,
) -> u32 {
    if size.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let build = || -> Result<Vec<u8>> {
        // SAFETY: the caller guarantees it.
        unsafe {
            let mut whole = match old.is_null() {
                true => Whole::default(),
                false => Whole::read(old).ok_or(INVALID_DESCRIPTOR)?,
            };
            for (at, name) in [owner, group].into_iter().enumerate() {
                if let Some(name) = name.as_ref() {
                    whole.parts[at] = Some(who(name, false)?);
                }
            }
            let lists = [(2, audit_count, audit_entries), (3, count, entries)];
            for (at, count, entries) in lists {
                if count == 0 || entries.is_null() {
                    continue;
                }
                let entries = slice::from_raw_parts(entries, count as usize);
                let list = whole.parts[at].as_ref();
                let before = rules(list.map_or(ptr::null(), |list| list.as_ptr()));
                let new = merge(entries, before.ok_or(INVALID_ACL)?, false)?;
                whole.parts[at] = Some(make_list(&new)?);
                whole.control |= PRESENT[at];
            }
            Ok(whole.bytes())
        }
    };
    let built = build().and_then(|data| Ok((block(&data)?, data.len() as u32)));
    // SAFETY: the caller guarantees it.
    unsafe {
        let (place, length) = *built.as_ref().unwrap_or(&(0, 0));
        (*target, *size) = (place, length);
    }
    built.err().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeSelfRelativeSD(
    descriptor: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    if size.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(whole) = Whole::read(descriptor) else {
            return fail(INVALID_DESCRIPTOR);
        };
        if control(descriptor).read_unaligned() & SELF_RELATIVE != 0 {
            return fail(BAD_FORMAT);
        }
        give(&whole.bytes(), target, size)
    }
}

/// Each part goes to a location of the caller. If any is missing, it says how much each one needs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeAbsoluteSD(
    descriptor: *const u8,
    target: *mut u8,
    size: *mut u32,
    list: *mut u8,
    list_size: *mut u32,
    audit: *mut u8,
    audit_size: *mut u32,
    owner: *mut u8,
    owner_size: *mut u32,
    group: *mut u8,
    group_size: *mut u32,
) -> Bool {
    let places = [
        (owner, owner_size),
        (group, group_size),
        (audit, audit_size),
        (list, list_size),
    ];
    if size.is_null() || places.iter().any(|(_, size)| size.is_null()) {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(whole) = Whole::read(descriptor) else {
            return fail(INVALID_DESCRIPTOR);
        };
        if control(descriptor).read_unaligned() & SELF_RELATIVE == 0 {
            return fail(BAD_FORMAT);
        }
        let mut fits = size.replace(ABSOLUTE as u32) >= ABSOLUTE as u32 && !target.is_null();
        for ((place, size), part) in places.iter().zip(&whole.parts) {
            let needed = part.as_ref().map_or(0, Vec::len) as u32;
            fits &= size.replace(needed) >= needed && (needed == 0 || !place.is_null());
        }
        if !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.write_bytes(0, ABSOLUTE);
        *target = 1;
        target.add(2).cast::<u16>().write_unaligned(whole.control);
        for (at, ((place, _), part)) in places.iter().zip(&whole.parts).enumerate() {
            if let Some(part) = part {
                place.copy_from_nonoverlapping(part.as_ptr(), part.len());
                let field = target.add(8 + at * 8).cast::<*mut u8>();
                field.write_unaligned(*place);
            }
        }
    }
    TRUE
}

// --- For the objects of each program ---

/// The one of a new object: whatever its creator says or, if not, that of its parent, and the user.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePrivateObjectSecurity(
    parent: *const u8,
    creator: *const u8,
    target: *mut u64,
    _is_folder: Bool,
    _token: u64,
    _mapping: u64,
) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut whole = Whole::read(creator).unwrap_or_default();
        if let Some(parent) = Whole::read(parent)
            && whole.control & PRESENT[3] == 0
        {
            whole.control |= parent.control & PRESENT[3];
            whole.parts[3] = parent.parts[3].clone();
        }
        for part in &mut whole.parts[..2] {
            part.get_or_insert_with(|| crate::security::USER.to_vec());
        }
        match block(&whole.bytes()) {
            Ok(new) => {
                *target = new;
                TRUE
            }
            Err(code) => fail(code),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DestroyPrivateObjectSecurity(descriptor: *mut u64) -> Bool {
    // SAFETY: guaranteed by the caller: it comes from the function above.
    unsafe { LocalFree(descriptor.replace(0) as *mut u8) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrivateObjectSecurity(
    descriptor: *const u8,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    if needed.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(whole) = Whole::read(descriptor) else {
            return fail(INVALID_DESCRIPTOR);
        };
        *needed = size;
        give(&whole.keep(wanted).bytes(), target, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPrivateObjectSecurity(
    wanted: u32,
    changes: *const u8,
    descriptor: *mut u64,
    _mapping: u64,
    _token: u64,
) -> Bool {
    if descriptor.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let old = Whole::read(*descriptor as *const u8);
        let (Some(mut whole), Some(mut changes)) = (old, Whole::read(changes)) else {
            return fail(INVALID_DESCRIPTOR);
        };
        for at in 0..PARTS.len() {
            if wanted & WANTED[at] != 0 {
                whole.parts[at] = changes.parts[at].take();
                whole.control = whole.control & !PRESENT[at] | changes.control & PRESENT[at];
            }
        }
        match block(&whole.bytes()) {
            Ok(new) => {
                LocalFree(descriptor.replace(new) as *mut u8);
                TRUE
            }
            Err(code) => fail(code),
        }
    }
}

// --- Written as text ---

unsafe fn describe(descriptor: *const u8, wanted: u32) -> Result<alloc::string::String> {
    let mut text = alloc::string::String::new();
    // SAFETY: the caller guarantees it.
    let whole = unsafe { Whole::read(descriptor) }.ok_or(INVALID_DESCRIPTOR)?;
    let whole = whole.keep(wanted);
    for (at, title) in [(0, "O:"), (1, "G:")] {
        if let Some(sid) = &whole.parts[at] {
            text += title;
            text += &descriptor::show_sid(sid);
        }
    }
    // The audit options go one bit higher.
    for (at, title, shift) in [(3, "D:", 0), (2, "S:", 1)] {
        if whole.control & PRESENT[at] == 0 {
            continue;
        }
        text += title;
        let Some(list) = &whole.parts[at] else {
            text += "NO_ACCESS_CONTROL";
            continue;
        };
        text += &descriptor::show_options(whole.control >> shift);
        // SAFETY: it is a copy of the whole list.
        for rule in unsafe { rules(list.as_ptr()) }.ok_or(INVALID_ACL)? {
            text += &descriptor::show_rule(&rule)?;
        }
    }
    Ok(text)
}

/// Copies a text into a block that is freed with `LocalFree`.
unsafe fn give_text(
    descriptor: *const u8,
    revision: u32,
    wanted: u32,
    size: *mut u32,
    unit: u32,
    encode: impl Fn(&str) -> Vec<u8>,
) -> core::result::Result<u64, u32> {
    const UNKNOWN_REVISION: u32 = 1305;
    if revision != 1 {
        return Err(UNKNOWN_REVISION);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = encode(&describe(descriptor, wanted)?);
        if !size.is_null() {
            *size = text.len() as u32 / unit;
        }
        block(&text)
    }
}

macro_rules! to_text {
    ($($name:ident: $unit:ty, $encode:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            descriptor: *const u8,
            revision: u32,
            wanted: u32,
            target: *mut u64,
            size: *mut u32,
        ) -> Bool {
            const UNIT: u32 = size_of::<$unit>() as u32;
            if target.is_null() {
                return fail(error::INVALID_PARAMETER);
            }
            // SAFETY: the caller guarantees it.
            unsafe {
                match give_text(descriptor, revision, wanted, size, UNIT, $encode) {
                    Ok(text) => {
                        *target = text;
                        TRUE
                    }
                    Err(code) => fail(code),
                }
            }
        }
    )* };
}

to_text! {
    ConvertSecurityDescriptorToStringSecurityDescriptorW: u16, |text| {
        text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    };
    ConvertSecurityDescriptorToStringSecurityDescriptorA: u8, |text| {
        text.bytes().chain([0]).collect()
    };
}
