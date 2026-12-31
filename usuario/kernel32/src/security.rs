//! Permissions and users of `advapi32`. The files have no permissions of their own: the disk is
//! FAT, and Windows says of the files on such a disk that they belong to everyone and that everyone
//! can do anything. There is only one user, who is an administrator.
//!
//! What there is, and the kernel enforces, are the integrity levels: a process can open another one
//! with fewer rights than its own, or lower them itself (see `security.rs` in the kernel).

use crate::file::GetFileAttributesW;
use crate::memory::{LocalAlloc, LocalFree};
use crate::native::NtTokenControl;
use crate::process::{ProcessInformation, StartupInfo, create_with};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, SetLastError, TRUE, check, error, fail};
use alloc::vec::Vec;
use comun::nt::{CURRENT_THREAD, Status, integrity, rights, token as operation};
use core::{ptr, slice};

// --- Identificadores (`SID`) ---

/// Version, how many numbers, the authority and the numbers, of four bytes.
const HEADER: usize = 8;
const MAX_NUMBERS: u8 = 15;

/// `S-1-1-0`: todos.
const EVERYONE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
/// `S-1-5-32-544`: the administrators.
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];
/// The only user.
pub const USER_TEXT: &str = "S-1-5-21-0-0-0-1000";
/// The same, as the functions want it.
pub const USER: &[u8] = &[
    1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE8, 3, 0, 0,
];

unsafe fn bytes<'a>(sid: *const u8) -> &'a [u8] {
    unsafe { slice::from_raw_parts(sid, GetLengthSid(sid) as usize) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidLengthRequired(numbers: u8) -> u32 {
    HEADER as u32 + numbers as u32 * 4
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLengthSid(sid: *const u8) -> u32 {
    GetSidLengthRequired(unsafe { *sid.add(1) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidSid(sid: *const u8) -> Bool {
    let valid = !sid.is_null() && unsafe { *sid == 1 && *sid.add(1) <= MAX_NUMBERS };
    valid as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualSid(a: *const u8, b: *const u8) -> Bool {
    unsafe { (bytes(a) == bytes(b)) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopySid(size: u32, target: *mut u8, sid: *const u8) -> Bool {
    let sid = unsafe { bytes(sid) };
    if (size as usize) < sid.len() {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { target.copy_from_nonoverlapping(sid.as_ptr(), sid.len()) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidIdentifierAuthority(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(2)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidSubAuthorityCount(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(1)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidSubAuthority(sid: *mut u8, index: u32) -> *mut u8 {
    sid.wrapping_add(HEADER + index as usize * 4)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSid(
    sid: *mut u8,
    authority: *const u8,
    numbers: u8,
) -> Bool {
    if numbers > MAX_NUMBERS {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        sid.write_bytes(0, GetSidLengthRequired(numbers) as usize);
        *sid = 1;
        *sid.add(1) = numbers;
        sid.add(2).copy_from_nonoverlapping(authority, 6);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateAndInitializeSid(
    authority: *const u8,
    count: u8,
    n0: u32,
    n1: u32,
    n2: u32,
    n3: u32,
    n4: u32,
    n5: u32,
    n6: u32,
    n7: u32,
    target: *mut *mut u8,
) -> Bool {
    let numbers = [n0, n1, n2, n3, n4, n5, n6, n7];
    let Some(numbers) = numbers.get(..count as usize) else {
        return fail(error::INVALID_PARAMETER);
    };
    let sid = LocalAlloc(0, GetSidLengthRequired(count) as usize);
    if sid.is_null() {
        return FALSE;
    }
    unsafe {
        InitializeSid(sid, authority, count);
        let start = sid.add(HEADER).cast::<u32>();
        start.copy_from_nonoverlapping(numbers.as_ptr(), numbers.len());
        *target = sid;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeSid(sid: *mut u8) -> u64 {
    unsafe { LocalFree(sid) as u64 }
}

/// Those of `WELL_KNOWN_SID_TYPE` that make sense here.
fn well_known(kind: u32) -> Option<&'static [u8]> {
    match kind {
        1 => Some(EVERYONE),
        26 => Some(ADMINISTRATORS),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWellKnownSid(
    kind: u32,
    _domain: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    let Some(sid) = well_known(kind) else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { give(sid, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWellKnownSid(sid: *const u8, kind: u32) -> Bool {
    (well_known(kind) == Some(unsafe { bytes(sid) })) as Bool
}

/// Copies some data if it fits. The size goes in and out through `size`.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Bool {
    let needed = data.len() as u32;
    unsafe {
        let room = size.replace(needed);
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidW(
    _system: *const u16,
    sid: *const u8,
    name: *mut u16,
    name_size: *mut u32,
    domain: *mut u16,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    const NONE_MAPPED: u32 = 1332;
    let (found, group, number) = match unsafe { bytes(sid) } {
        sid if sid == EVERYONE => ("Everyone", "", 5),
        sid if sid == ADMINISTRATORS => ("Administrators", "BUILTIN", 4),
        sid if sid == USER => (crate::other::USER, "MI-OS", 1),
        _ => return fail(NONE_MAPPED),
    };
    let mut fits = true;
    for (text, target, size) in [(found, name, name_size), (group, domain, domain_size)] {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let room = if target.is_null() { 0 } else { *size };
            *size = copy_text(&text, target, room);
            fits &= *size < room;
        }
    }
    if !fits {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { *kind = number };
    TRUE
}

/// The other way round: who has that name, with or without their machine in front.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameW(
    _system: *const u16,
    name: *const u16,
    sid: *mut u8,
    size: *mut u32,
    domain: *mut u16,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    const NONE_MAPPED: u32 = 1332;
    let name = alloc::string::String::from_utf16_lossy(unsafe { wide(name) });
    let name = name.rsplit('\\').next().unwrap_or_default();
    let known = [
        ("Everyone", "", EVERYONE, 5),
        ("Administrators", "BUILTIN", ADMINISTRATORS, 4),
        (crate::other::USER, "MI-OS", USER, 1),
    ];
    let found = known.into_iter().find(|k| k.0.eq_ignore_ascii_case(name));
    let Some((_, group, id, number)) = found else {
        return fail(NONE_MAPPED);
    };
    let group: Vec<u16> = group.encode_utf16().collect();
    unsafe {
        let room = if domain.is_null() { 0 } else { *domain_size };
        *domain_size = copy_text(&group, domain, room);
        let fits = *domain_size < room;
        if give(id, sid, size) == 0 || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *kind = number;
    }
    TRUE
}

// --- File permissions ---

const OWNER: u32 = 1;
const GROUP: u32 = 2;

/// `SECURITY_DESCRIPTOR`: the owner and the permission lists. The absence of a list means that
/// everything is allowed.
#[repr(C)]
struct Descriptor {
    revision: u8,
    fill: u8,
    control: u16,
    owner: *mut u8,
    group: *mut u8,
    audit: u64,
    list: u64,
    /// Not from Windows: where the owner and the group point.
    sid: [u8; 12],
}

const LIST_PRESENT: u16 = 4;

/// Returns the error code, and a block that is released with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityInfo(
    _handle: u64,
    _kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    let block: *mut Descriptor = LocalAlloc(0, size_of::<Descriptor>()).cast();
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    unsafe {
        let sid = (&raw mut (*block).sid).cast::<u8>();
        let asked = |flag| {
            if wanted & flag != 0 {
                sid
            } else {
                ptr::null_mut()
            }
        };
        block.write(Descriptor {
            revision: 1,
            fill: 0,
            control: LIST_PRESENT,
            owner: asked(OWNER),
            group: asked(GROUP),
            audit: 0,
            list: 0,
            sid: [0; 12],
        });
        sid.copy_from_nonoverlapping(EVERYONE.as_ptr(), EVERYONE.len());
        for (target, value) in [(owner, (*block).owner), (group, (*block).group)] {
            if !target.is_null() {
                *target = value;
            }
        }
        for (target, value) in [(list, 0), (audit, 0), (descriptor, block as u64)] {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    unsafe {
        if GetFileAttributesW(name) == u32::MAX {
            return crate::GetLastError();
        }
        GetSecurityInfo(0, kind, wanted, owner, group, list, audit, descriptor)
    }
}

/// `GENERIC_MAPPING`: what read, write, execute and all mean.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapGenericMask(access: *mut u32, mapping: *const [u32; 4]) {
    unsafe {
        for (index, meaning) in (*mapping).iter().enumerate() {
            let generic = 1 << (31 - index);
            if *access & generic != 0 {
                *access = *access & !generic | meaning;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessCheck(
    _descriptor: u64,
    _token: u64,
    wanted: u32,
    mapping: *const [u32; 4],
    _privileges: u64,
    _privileges_size: *mut u32,
    granted: *mut u32,
    result: *mut Bool,
) -> Bool {
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    unsafe {
        *granted = match wanted & MAXIMUM_ALLOWED {
            0 => wanted,
            _ => (*mapping)[3],
        };
        *result = TRUE;
    }
    TRUE
}

/// `TRUSTEE` identified by a `SID`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithSidW(trustee: *mut u64, sid: u64) {
    // Another one, operation, form (zero: it is a `SID`), type and who.
    unsafe { trustee.copy_from_nonoverlapping([0, 0, 0, sid].as_ptr(), 4) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEffectiveRightsFromAclW(
    _list: u64,
    _trustee: u64,
    rights: *mut u32,
) -> u32 {
    const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
    unsafe { *rights = FILE_ALL_ACCESS };
    0
}

// --- Process credentials ---

const CURRENT_PROCESS_TOKEN: u64 = operation::OF_PROCESS;

fn control(what: u32, object: u64, a: u64, b: u64) -> Bool {
    // SAFETY: the kernel checks the handles and the addresses.
    check(unsafe { NtTokenControl(what, object, a, b) })
}

/// The integrity level with which this thread acts.
pub fn level() -> u32 {
    level_of(operation::IN_USE).unwrap_or(0)
}

/// And that of a process created with those credentials, or with those of this one if it is zero.
pub fn level_with(token: u64) -> u32 {
    let own = level();
    match token {
        0 => own,
        _ => level_of(token).map_or(own, |level| match own {
            integrity::SYSTEM.. => level,
            own => own.min(level),
        }),
    }
}

/// Some credentials worth that, which is at most what this process has.
pub fn token_of(level: u32) -> Result<crate::file::Handle, u32> {
    let mut copy = 0;
    let at = &raw mut copy as u64;
    if control(operation::DUPLICATE, CURRENT_PROCESS_TOKEN, 0, at) == FALSE {
        return Err(crate::GetLastError());
    }
    let copy = crate::file::Handle(copy);
    match control(operation::SET_LEVEL, copy.0, level as u64, 0) {
        FALSE => Err(crate::GetLastError()),
        _ => Ok(copy),
    }
}

/// The integrity level of some credentials.
fn level_of(token: u64) -> Option<u32> {
    let mut level = 0;
    let at = &raw mut level as u64;
    (control(operation::GET_LEVEL, token, at, 0) != FALSE).then_some(level)
}

/// That of another program.
pub fn level_of_process(process: u64) -> Result<u32, u32> {
    const QUERY: u32 = 8;
    let mut token = 0;
    // SAFETY: the pointer is valid during the call.
    if unsafe { OpenProcessToken(process, QUERY, &mut token) } == FALSE {
        return Err(crate::GetLastError());
    }
    let token = crate::file::Handle(token);
    level_of(token.0).ok_or(error::ACCESS_DENIED)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenProcessToken(process: u64, access: u32, token: *mut u64) -> Bool {
    control(
        operation::OPEN_PROCESS,
        process,
        access as u64,
        token as u64,
    )
}

/// Fails if the thread uses those of its process, as almost all of them do.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThreadToken(
    thread: u64,
    access: u32,
    _own: Bool,
    token: *mut u64,
) -> Bool {
    control(operation::OPEN_THREAD, thread, access as u64, token as u64)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateToken(token: u64, _level: u32, copy: *mut u64) -> Bool {
    let access = rights::token::IMPERSONATE | rights::token::QUERY;
    control(operation::DUPLICATE, token, access as u64, copy as u64)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateSelf(_level: u32) -> Bool {
    let mut copy = 0;
    let at = &raw mut copy as u64;
    if control(operation::DUPLICATE, CURRENT_PROCESS_TOKEN, 0, at) == FALSE {
        return FALSE;
    }
    let done = control(operation::SET_THREAD, CURRENT_THREAD, copy, 0);
    crate::file::CloseHandle(copy);
    done
}

#[unsafe(no_mangle)]
pub extern "system" fn RevertToSelf() -> Bool {
    control(operation::SET_THREAD, CURRENT_THREAD, 0, 0)
}

/// Without credentials, it is about those of the thread.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenMembership(
    token: u64,
    sid: *const u8,
    member: *mut Bool,
) -> Bool {
    let token = if token == 0 { operation::IN_USE } else { token };
    let Some(level) = level_of(token) else {
        return FALSE;
    };
    let sid = unsafe { bytes(sid) };
    let is_member = match sid {
        // It is one of its groups, but only for being denied things.
        ADMINISTRATORS => level >= integrity::HIGH,
        sid => [EVERYONE, USER].contains(&sid),
    };
    unsafe { *member = is_member as Bool };
    TRUE
}

/// `TOKEN_GROUPS`: how many, a pointer and some options for each one, and the identifiers behind.
/// `at` is where it will end up.
fn groups(at: u64, level: u32) -> Vec<u8> {
    const GROUPS: [&[u8]; 2] = [EVERYONE, ADMINISTRATORS];
    /// Mandatory, enabled by default and in use.
    const ENABLED: u64 = 7;
    const ONLY_FOR_DENYING: u64 = 0x10;
    let mut data = (GROUPS.len() as u64).to_le_bytes().to_vec();
    let mut next = at + 8 + 16 * GROUPS.len() as u64;
    for group in GROUPS {
        data.extend(next.to_le_bytes());
        let is_limited = group == ADMINISTRATORS && level < integrity::HIGH;
        let how = if is_limited {
            ONLY_FOR_DENYING
        } else {
            ENABLED
        };
        data.extend(how.to_le_bytes());
        next += group.len() as u64;
    }
    data.extend(GROUPS.concat());
    data
}

/// `S-1-16-…`, the identifier of an integrity level.
fn label(level: u32) -> [u8; 12] {
    let mut sid = [1, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&level.to_le_bytes());
    sid
}

/// `TOKEN_ELEVATION_TYPE`: the user is an administrator, and has some credentials with all the
/// rights and others, which are those that programs have unless they ask, without them.
fn elevation_type(level: u32) -> u32 {
    const DEFAULT: u32 = 1;
    const FULL: u32 = 2;
    const LIMITED: u32 = 3;
    match level {
        integrity::SYSTEM.. => DEFAULT,
        integrity::HIGH.. => FULL,
        _ => LIMITED,
    }
}

const TOKEN_INTEGRITY_LEVEL: u32 = 25;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTokenInformation(
    token: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const TOKEN_USER: u32 = 1;
    const TOKEN_GROUPS: u32 = 2;
    const TOKEN_OWNER: u32 = 4;
    const TOKEN_PRIMARY_GROUP: u32 = 5;
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    const TOKEN_LINKED_TOKEN: u32 = 19;
    const TOKEN_ELEVATION: u32 = 20;
    /// `SE_GROUP_INTEGRITY` and `SE_GROUP_INTEGRITY_ENABLED`.
    const IS_LEVEL: u64 = 0x60;
    let Some(level) = level_of(token) else {
        return FALSE;
    };
    // In the first three, a pointer to the identifier, which goes behind.
    let start = match class {
        TOKEN_USER | TOKEN_INTEGRITY_LEVEL => 16,
        TOKEN_OWNER | TOKEN_PRIMARY_GROUP => 8,
        TOKEN_GROUPS | TOKEN_ELEVATION_TYPE | TOKEN_ELEVATION | TOKEN_LINKED_TOKEN => 0,
        _ => return fail(error::NOT_SUPPORTED),
    };
    let data = if class == TOKEN_GROUPS {
        groups(target as u64, level)
    } else if class == TOKEN_ELEVATION {
        ((level >= integrity::HIGH) as u32).to_le_bytes().to_vec()
    } else if class == TOKEN_LINKED_TOKEN {
        const NO_SUCH_LOGON_SESSION: u32 = 1312;
        const SIZE: u32 = size_of::<u64>() as u32;
        if level >= integrity::SYSTEM {
            return fail(NO_SUCH_LOGON_SESSION);
        }
        let mut linked = 0u64;
        // Without room for it, nobody would close it.
        if !target.is_null()
            && size >= SIZE
            && control(operation::LINKED, token, 0, &raw mut linked as u64) == FALSE
        {
            return FALSE;
        }
        linked.to_le_bytes().to_vec()
    } else if class == TOKEN_ELEVATION_TYPE {
        elevation_type(level).to_le_bytes().to_vec()
    } else {
        let mut data = alloc::vec![0; start];
        data[..8].copy_from_slice(&(target.wrapping_add(start) as u64).to_le_bytes());
        if class == TOKEN_INTEGRITY_LEVEL {
            data[8..].copy_from_slice(&IS_LEVEL.to_le_bytes());
            data.extend(label(level));
        } else {
            data.extend_from_slice(USER);
        }
        data
    };
    let mut room = size;
    let answer = unsafe { give(&data, target, &mut room) };
    if !needed.is_null() {
        unsafe { *needed = room };
    }
    answer
}

/// Only the integrity level can be changed, and only to a lower one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTokenInformation(
    token: u64,
    class: u32,
    data: *const u64,
    size: u32,
) -> Bool {
    if class != TOKEN_INTEGRITY_LEVEL {
        return fail(error::NOT_SUPPORTED);
    }
    if data.is_null() || size < 16 {
        return fail(error::INVALID_PARAMETER);
    }
    // A pointer to the identifier, and some options.
    let sid = unsafe { data.read_unaligned() } as *const u8;
    if sid.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let sid = unsafe { bytes(sid) };
    let level = sid.last_chunk().map_or(0, |last| u32::from_le_bytes(*last));
    if sid != label(level) {
        return fail(error::INVALID_PARAMETER);
    }
    control(operation::SET_LEVEL, token, level as u64, 0)
}

/// There are no privileges to give: it works, but reports that they are missing, as Windows does to
/// those who do not have them.
#[unsafe(no_mangle)]
pub extern "system" fn AdjustTokenPrivileges(
    _token: u64,
    _disable: Bool,
    _new: u64,
    _size: u32,
    _old: u64,
    _needed: u64,
) -> Bool {
    const NOT_ALL_ASSIGNED: u32 = 1300;
    SetLastError(NOT_ALL_ASSIGNED);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LookupPrivilegeValueW(_system: u64, _name: u64, _value: u64) -> Bool {
    const NO_SUCH_PRIVILEGE: u32 = 1313;
    fail(NO_SUCH_PRIVILEGE)
}

#[unsafe(no_mangle)]
pub extern "system" fn LookupPrivilegeValueA(system: u64, name: u64, value: u64) -> Bool {
    LookupPrivilegeValueW(system, name, value)
}

/// `S-1-5-…`, in a block that is released with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSidToStringSidW(
    sid: *const u8,
    target: *mut *mut u16,
) -> Bool {
    let sid = unsafe { bytes(sid) };
    let authority = sid[2..8].iter().fold(0u64, |all, &b| all << 8 | b as u64);
    // If it does not fit in 32 bits, it goes in hexadecimal.
    let mut text = match u32::try_from(authority) {
        Ok(authority) => alloc::format!("S-{}-{authority}", sid[0]),
        Err(_) => alloc::format!("S-{}-{authority:#X}", sid[0]).replace("0X", "0x"),
    };
    for number in sid[HEADER..].as_chunks::<4>().0 {
        text += &alloc::format!("-{}", u32::from_le_bytes(*number));
    }
    let text: Vec<u16> = text.encode_utf16().collect();
    let block: *mut u16 = LocalAlloc(0, (text.len() + 1) * 2).cast();
    if block.is_null() {
        return FALSE;
    }
    unsafe {
        copy_text(&text, block, text.len() as u32 + 1);
        *target = block;
    }
    TRUE
}

/// Here permissions cannot be saved.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityW(
    name: *const u16,
    _what: u32,
    _descriptor: u64,
) -> Bool {
    if unsafe { wide(name).is_empty() || GetFileAttributesW(name) == u32::MAX } {
        return FALSE;
    }
    fail(error::NOT_SUPPORTED)
}

/// The same, with the error code as the result.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoW(
    name: *const u16,
    _kind: u32,
    what: u32,
    _owner: u64,
    _group: u64,
    _list: u64,
    _audit: u64,
) -> u32 {
    unsafe { SetFileSecurityW(name, what, 0) };
    crate::GetLastError()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorControl(
    descriptor: *const u8,
    control: *mut u16,
    revision: *mut u32,
) -> Bool {
    let descriptor: *const Descriptor = descriptor.cast();
    unsafe {
        *control = (&raw const (*descriptor).control).read();
        *revision = (&raw const (*descriptor).revision).read() as u32;
    }
    TRUE
}

/// Whoever is at the other end of the pipe is always the same user.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateNamedPipeClient(_pipe: u64) -> Bool {
    TRUE
}

// A program can prepare permissions for what it creates, even if they are not going to be used.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSecurityDescriptor(
    descriptor: *mut u8,
    revision: u32,
) -> Bool {
    /// Without our addition.
    const SIZE: usize = 40;
    const UNKNOWN_REVISION: u32 = 1305;
    if revision != 1 {
        return fail(UNKNOWN_REVISION);
    }
    unsafe {
        descriptor.write_bytes(0, SIZE);
        *descriptor = revision as u8;
    }
    TRUE
}

/// Like `GetSecurityInfo`, in a single block given by the program: instead of pointers it has
/// positions.
pub unsafe fn describe(wanted: u32, target: *mut u8, size: u32, needed: *mut u32) -> Bool {
    const SELF_RELATIVE: u16 = 0x8000;
    const START: u32 = 20;
    let asked = |flag| if wanted & flag != 0 { START } else { 0 };
    let mut data = alloc::vec![1, 0];
    data.extend((SELF_RELATIVE | LIST_PRESENT).to_le_bytes());
    for position in [asked(OWNER), asked(GROUP), 0, 0] {
        data.extend(position.to_le_bytes());
    }
    data.extend(EVERYONE);
    unsafe {
        *needed = size;
        give(&data, target, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityW(
    name: *const u16,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        if GetFileAttributesW(name) == u32::MAX {
            return FALSE;
        }
        describe(wanted, target, size, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityA(
    name: *const u8,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        GetFileSecurityW(pointer(&name), wanted, target, size, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKernelObjectSecurity(
    _object: u64,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { describe(wanted, target, size, needed) }
}

// Those of everything else cannot be saved either.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityA(
    name: *const u8,
    what: u32,
    descriptor: u64,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        SetFileSecurityW(pointer(&name), what, descriptor)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetKernelObjectSecurity(_object: u64, _what: u32, _descriptor: u64) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetSecurityInfo(
    _object: u64,
    _kind: u32,
    _what: u32,
    _owner: u64,
    _group: u64,
    _list: u64,
    _audit: u64,
) -> u32 {
    error::NOT_SUPPORTED
}

/// It would join some permissions into a descriptor, which could not be saved either.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildSecurityDescriptorW(
    _owner: u64,
    _group: u64,
    _count: u32,
    _entries: u64,
    _audit_count: u32,
    _audit_entries: u64,
    _old: u64,
    size: *mut u32,
    target: *mut u64,
) -> u32 {
    unsafe { (*size, *target) = (0, 0) };
    error::NOT_SUPPORTED
}

/// `EXPLICIT_ACCESS_W`: which permissions, whether they are granted or taken away, what they extend
/// to and to whom, which is a `TRUSTEE`.
#[repr(C)]
pub struct Access {
    pub rights: u32,
    pub mode: u32,
    pub inheritance: u32,
    pub trustee: [u64; 4],
}

/// With the name of whoever receives them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildExplicitAccessWithNameW(
    target: *mut Access,
    name: u64,
    rights: u32,
    mode: u32,
    inheritance: u32,
) {
    /// It goes in the high half: the low one is the operation.
    const IS_NAME: u64 = 1 << 32;
    unsafe {
        *target = Access {
            rights,
            mode,
            inheritance,
            trustee: [0, IS_NAME, 0, name],
        };
    }
}

/// Copies the result in single-byte characters, with the size in `size`.
unsafe fn give_narrow(text: &[u16], target: *mut u8, size: *mut u32) -> bool {
    let text = alloc::string::String::from_utf16_lossy(text);
    unsafe {
        let room = if target.is_null() { 0 } else { *size };
        *size = copy_text(text.as_bytes(), target, room);
        *size < room
    }
}

/// The names here are all shorter.
const LONGEST: usize = 64;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidA(
    _system: *const u8,
    sid: *const u8,
    name: *mut u8,
    name_size: *mut u32,
    domain: *mut u8,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    let (mut found, mut group) = ([0; LONGEST], [0; LONGEST]);
    let (mut length, mut group_length) = (LONGEST as u32, LONGEST as u32);
    unsafe {
        let (found_at, group_at) = (found.as_mut_ptr(), group.as_mut_ptr());
        let none = ptr::null();
        if LookupAccountSidW(
            none,
            sid,
            found_at,
            &mut length,
            group_at,
            &mut group_length,
            kind,
        ) == FALSE
        {
            return FALSE;
        }
        let fits = give_narrow(&found[..length as usize], name, name_size);
        if !give_narrow(&group[..group_length as usize], domain, domain_size) || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameA(
    _system: *const u8,
    name: *const u8,
    sid: *mut u8,
    size: *mut u32,
    domain: *mut u8,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    let (mut group, mut length) = ([0; LONGEST], LONGEST as u32);
    unsafe {
        let (mut found, mut found_size) = ([0; LONGEST], LONGEST as u32);
        let name = to_wide(name);
        let (id, group_at) = (found.as_mut_ptr(), group.as_mut_ptr());
        if LookupAccountNameW(
            ptr::null(),
            pointer(&name),
            id,
            &mut found_size,
            group_at,
            &mut length,
            kind,
        ) == FALSE
        {
            return FALSE;
        }
        let fits = give_narrow(&group[..length as usize], domain, domain_size);
        if give(&found[..found_size as usize], sid, size) == FALSE || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateTokenEx(
    token: u64,
    access: u32,
    _security: u64,
    _level: u32,
    _kind: u32,
    copy: *mut u64,
) -> Bool {
    control(operation::DUPLICATE, token, access as u64, copy as u64)
}

/// For this thread if it does not say which one. Without credentials, it goes back to those of its
/// process.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadToken(thread: *const u64, token: u64) -> Bool {
    let thread = unsafe { thread.as_ref() }.copied();
    let thread = thread.unwrap_or(CURRENT_THREAD);
    control(operation::SET_THREAD, thread, token, 0)
}

/// Unlike the previous one, it also takes the credentials of a process.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateLoggedOnUser(token: u64) -> Bool {
    if token == 0 {
        return fail(error::INVALID_HANDLE);
    }
    let mut copy = 0;
    let at = &raw mut copy as u64;
    // Those of a process are not used directly, so that changing one does not change the other.
    let taken = match control(operation::DUPLICATE, token, 0, at) {
        FALSE => token,
        _ => copy,
    };
    let done = control(operation::SET_THREAD, CURRENT_THREAD, taken, 0);
    if copy != 0 {
        crate::file::CloseHandle(copy);
    }
    done
}

/// Credentials with which less can be done. Only those of a user who is not an administrator, which
/// is a level that the kernel enforces: saying yes to the rest would be treating as confined someone
/// who is not.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRestrictedToken(
    token: u64,
    flags: u32,
    disable_count: u32,
    _disable: u64,
    _delete_count: u32,
    _delete: u64,
    restrict_count: u32,
    _restrict: u64,
    target: *mut u64,
) -> Bool {
    /// `DISABLE_MAX_PRIVILEGE`: there are no privileges to take away.
    const NO_PRIVILEGES: u32 = 1;
    const LIMITED_USER: u32 = 4;
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { *target = 0 };
    if flags & !NO_PRIVILEGES != LIMITED_USER || disable_count != 0 || restrict_count != 0 {
        return fail(error::NOT_SUPPORTED);
    }
    let Some(level) = level_of(token) else {
        return FALSE;
    };
    let mut copy = 0;
    if control(operation::DUPLICATE, token, 0, &raw mut copy as u64) == FALSE {
        return FALSE;
    }
    let level = level.min(integrity::MEDIUM);
    if control(operation::SET_LEVEL, copy, level as u64, 0) == FALSE {
        crate::file::CloseHandle(copy);
        return FALSE;
    }
    unsafe { *target = copy };
    TRUE
}

/// No user has a password to log in with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogonUserW(
    _name: *const u16,
    _domain: *const u16,
    _password: *const u16,
    _kind: u32,
    _provider: u32,
    target: *mut u64,
) -> Bool {
    const LOGON_FAILURE: u32 = 1326;
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    fail(LOGON_FAILURE)
}

/// With other credentials, which are always those of the same user but may be able to do less.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessAsUserW(
    token: u64,
    program: *const u16,
    line: *const u16,
    _process_security: u64,
    _thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        create_with(
            token, program, line, inherit, flags, variables, directory, startup, result,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessWithTokenW(
    token: u64,
    _logon: u32,
    program: *const u16,
    line: *const u16,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        CreateProcessAsUserW(
            token, program, line, 0, 0, FALSE, flags, variables, directory, startup, result,
        )
    }
}

// --- The security authority (`Lsa*`), which does not exist ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaOpenPolicy(
    _system: u64,
    _attributes: u64,
    _access: u32,
    target: *mut u64,
) -> Status {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    Status::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaClose(_policy: u64) -> Status {
    Status::INVALID_HANDLE
}

/// It has not given any memory to release.
#[unsafe(no_mangle)]
pub extern "system" fn LsaFreeMemory(_block: u64) -> Status {
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaNtStatusToWinError(status: Status) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { crate::native::RtlNtStatusToDosError(status) }
}
