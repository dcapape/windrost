//! Users and credentials of `advapi32`. The programs of an administrator only act as one if they are
//! started that way: that is what the integrity levels are for,
//! which the kernel enforces (see `security.rs` there). The permissions of files are in
//! `permissions.rs`.

use crate::memory::{LocalAlloc, LocalFree};
use crate::native::NtTokenControl;
use crate::process::{ProcessInformation, StartupInfo, create_with};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, TRUE, check, error, fail};
use alloc::vec::Vec;
use comun::access::{
    self, ADMINISTRATORS, AUTHENTICATED, CREATOR_GROUP, CREATOR_OWNER, EVERYONE, INTERACTIVE,
    Identity, OWNER_RIGHTS, USERS,
};
use comun::nt::{CURRENT_THREAD, integrity, rights, token as operation};
use core::{ptr, slice};

// --- Identificadores (`SID`) ---

/// Version, how many numbers, the authority and the numbers, of four bytes.
const HEADER: usize = 8;
const MAX_NUMBERS: u8 = 15;

/// The user that windrost comes with.
pub use comun::access::USER;

pub unsafe fn bytes<'a>(sid: *const u8) -> &'a [u8] {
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

/// The kinds of accounts, in `SID_NAME_USE`.
pub const IS_USER: u32 = 1;
pub const IS_ALIAS: u32 = 4;
const IS_WELL_KNOWN: u32 = 5;
const IS_LABEL: u32 = 10;

const LOCAL_SERVICE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 19, 0, 0, 0];
const NETWORK_SERVICE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 20, 0, 0, 0];

/// An account with a name: its domain, its identifier, its kind and its place in
/// `WELL_KNOWN_SID_TYPE`.
type Account = (&'static str, &'static str, &'static [u8], u32, u32);

/// Those of the computer itself are in `accounts.rs`.
const ACCOUNTS: [Account; 15] = [
    ("Everyone", "", EVERYONE, IS_WELL_KNOWN, 1),
    ("CREATOR OWNER", "", CREATOR_OWNER, IS_WELL_KNOWN, 3),
    ("CREATOR GROUP", "", CREATOR_GROUP, IS_WELL_KNOWN, 4),
    ("OWNER RIGHTS", "", OWNER_RIGHTS, IS_WELL_KNOWN, 71),
    (
        "INTERACTIVE",
        "NT AUTHORITY",
        INTERACTIVE,
        IS_WELL_KNOWN,
        11,
    ),
    (
        "Authenticated Users",
        "NT AUTHORITY",
        AUTHENTICATED,
        IS_WELL_KNOWN,
        17,
    ),
    ("SYSTEM", "NT AUTHORITY", access::SYSTEM, IS_WELL_KNOWN, 22),
    (
        "LOCAL SERVICE",
        "NT AUTHORITY",
        LOCAL_SERVICE,
        IS_WELL_KNOWN,
        23,
    ),
    (
        "NETWORK SERVICE",
        "NT AUTHORITY",
        NETWORK_SERVICE,
        IS_WELL_KNOWN,
        24,
    ),
    ("Administrators", "BUILTIN", ADMINISTRATORS, IS_ALIAS, 26),
    ("Users", "BUILTIN", USERS, IS_ALIAS, 27),
    (
        "ALL APPLICATION PACKAGES",
        "APPLICATION PACKAGE AUTHORITY",
        access::PACKAGES,
        IS_WELL_KNOWN,
        84,
    ),
    // These have no place in the list.
    (
        "TrustedInstaller",
        "NT SERVICE",
        access::INSTALLER,
        IS_WELL_KNOWN,
        u32::MAX,
    ),
    (
        "ALL RESTRICTED APPLICATION PACKAGES",
        "APPLICATION PACKAGE AUTHORITY",
        access::RESTRICTED_PACKAGES,
        IS_WELL_KNOWN,
        u32::MAX,
    ),
    (
        "LocalSystem",
        "NT AUTHORITY",
        access::SYSTEM,
        IS_WELL_KNOWN,
        u32::MAX,
    ),
];

/// The integrity levels, which are identifiers too.
const LEVELS: [(&str, u32, u32); 6] = [
    ("Untrusted Mandatory Level", 0, 65),
    ("Low Mandatory Level", integrity::LOW, 66),
    ("Medium Mandatory Level", integrity::MEDIUM, 67),
    ("Medium Plus Mandatory Level", integrity::UI_ACCESS, 79),
    ("High Mandatory Level", integrity::HIGH, 68),
    ("System Mandatory Level", integrity::SYSTEM, 69),
];
const LABELS: &str = "Mandatory Label";

/// Those of `WELL_KNOWN_SID_TYPE` that make sense here.
fn well_known(kind: u32) -> Option<Vec<u8>> {
    let account = ACCOUNTS.iter().find(|a| a.4 == kind && kind != u32::MAX);
    let level = || LEVELS.iter().find(|level| level.2 == kind);
    account
        .map(|account| account.2.to_vec())
        .or_else(|| level().map(|level| label(level.1).to_vec()))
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
    unsafe { give(&sid, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWellKnownSid(sid: *const u8, kind: u32) -> Bool {
    (well_known(kind).as_deref() == Some(unsafe { bytes(sid) })) as Bool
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
    let sid = unsafe { bytes(sid) };
    let account = ACCOUNTS.iter().find(|account| account.2 == sid);
    let level = || LEVELS.iter().find(|level| label(level.1) == sid);
    let found = account.map(|&(name, group, _, kind, _)| (name.into(), group, kind));
    let found = found.or_else(|| level().map(|level| (level.0.into(), LABELS, IS_LABEL)));
    let found = found.or_else(|| crate::accounts::name_of(sid));
    let Some((found, group, number)) = found else {
        return fail(NONE_MAPPED);
    };
    let mut fits = true;
    let found: alloc::string::String = found;
    for (text, target, size) in [(&found[..], name, name_size), (group, domain, domain_size)] {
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
    // An account of another computer is not the one of this one that has the same name.
    let is_own = name.rsplit_once('\\').is_none_or(|(domain, _)| {
        crate::services::is_this(&domain.encode_utf16().collect::<Vec<_>>())
    });
    let name = name.rsplit('\\').next().unwrap_or_default();
    let own = || crate::accounts::sid_by_name(name).filter(|_| is_own);
    let account = ACCOUNTS.iter().find(|a| a.0.eq_ignore_ascii_case(name));
    let level = LEVELS.iter().find(|l| l.0.eq_ignore_ascii_case(name));
    let (group, id, number) = match (account, level) {
        (Some(account), _) => (account.1, account.2.to_vec(), account.3),
        (_, Some(level)) => (LABELS, label(level.1).to_vec(), IS_LABEL),
        _ => match own() {
            Some((sid, domain, kind)) => (domain, sid, kind),
            None => return fail(NONE_MAPPED),
        },
    };
    let group: Vec<u16> = group.encode_utf16().collect();
    unsafe {
        let room = if domain.is_null() { 0 } else { *domain_size };
        *domain_size = copy_text(&group, domain, room);
        let fits = *domain_size < room;
        if give(&id, sid, size) == 0 || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *kind = number;
    }
    TRUE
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

/// Those with which that program would act as an administrator. Only the system can use them, and
/// whoever is not one has none.
pub fn elevated(process: u64) -> Result<crate::file::Handle, u32> {
    const QUERY_AND_COPY: u32 = 8 | 2;
    let mut token = 0;
    // SAFETY: the pointer is valid during the call.
    if unsafe { OpenProcessToken(process, QUERY_AND_COPY, &mut token) } == FALSE {
        return Err(crate::GetLastError());
    }
    elevated_of(&crate::file::Handle(token))
}

/// The same, with the credentials of someone who has just signed in.
pub fn elevated_of(token: &crate::file::Handle) -> Result<crate::file::Handle, u32> {
    let mut linked = 0;
    let how = match level_of(token.0) {
        Some(integrity::HIGH..) => operation::DUPLICATE,
        _ => operation::LINKED,
    };
    match control(how, token.0, 0, &raw mut linked as u64) {
        FALSE => Err(crate::GetLastError()),
        _ => Ok(crate::file::Handle(linked)),
    }
}

/// Makes some credentials worth less. There is no way back up.
pub fn lower(token: &crate::file::Handle, level: u32) -> Result<(), u32> {
    match control(operation::SET_LEVEL, token.0, level as u64, 0) {
        FALSE => Err(crate::GetLastError()),
        _ => Ok(()),
    }
}

/// The integrity level of some credentials.
pub fn level_of(token: u64) -> Option<u32> {
    let mut level = 0;
    let at = &raw mut level as u64;
    (control(operation::GET_LEVEL, token, at, 0) != FALSE).then_some(level)
}

/// That of another program.
pub fn level_of_process(process: u64) -> Result<u32, u32> {
    who_of_process(process).map(|who| who.level)
}

/// Whose some credentials are, as `Identity` wants it.
#[derive(Clone)]
pub struct Who {
    pub level: u32,
    pub user: Vec<u8>,
    pub groups: Vec<u8>,
}

impl Who {
    pub fn identity(&self) -> Identity<'_> {
        Identity {
            level: self.level,
            user: &self.user,
            groups: &self.groups,
        }
    }

    /// The owner of what it creates.
    pub fn owner(&self) -> &[u8] {
        match self.level >= integrity::HIGH {
            true => ADMINISTRATORS,
            false => &self.user,
        }
    }
}

/// The one this thread acts for. If the kernel does not say it, nobody: no rule is for it.
pub fn who() -> Who {
    who_of(operation::IN_USE).unwrap_or(Who {
        level: 0,
        user: Vec::new(),
        groups: Vec::new(),
    })
}

/// An identifier as it is written.
pub fn text_of(sid: &[u8]) -> alloc::string::String {
    let mut text = ptr::null_mut();
    // SAFETY: the identifier is whole, and the text is of whoever asks for it.
    unsafe {
        if ConvertSidToStringSidW(sid.as_ptr(), &mut text) == FALSE {
            return alloc::string::String::new();
        }
        let copy = alloc::string::String::from_utf16_lossy(crate::text::wide(text));
        crate::memory::LocalFree(text.cast());
        copy
    }
}

/// What an operation that gives data gives.
fn data_of(what: u32, token: u64) -> Option<Vec<u8>> {
    const USUAL: usize = 256;
    let mut data = alloc::vec![0; USUAL];
    loop {
        let mut size = data.len() as u32;
        let (at, size_at) = (data.as_mut_ptr() as u64, &raw mut size as u64);
        let is_done = control(what, token, at, size_at) != FALSE;
        let has_room = size as usize <= data.len();
        data.resize(size as usize, 0);
        match is_done {
            true => return Some(data),
            false if has_room => return None,
            false => {}
        }
    }
}

/// Whoever those credentials are of.
pub fn who_of(token: u64) -> Option<Who> {
    /// The number of its session goes before.
    const START: usize = 8;
    let level = level_of(token)?;
    let data = data_of(operation::IDENTITY, token)?;
    let whole = data.get(START..)?;
    let user = access::sid(whole)?;
    Some(Who {
        level,
        user: user.to_vec(),
        groups: whole[user.len()..].to_vec(),
    })
}

/// Whoever has signed in. Nothing if nobody has.
pub fn session_user() -> Vec<u8> {
    data_of(operation::SESSION, 0).unwrap_or_default()
}

/// Specific to windrost: the identifier of whoever has signed in. Returns its size, or zero if nobody
/// has or it does not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSessionUser(target: *mut u8, size: u32) -> u32 {
    let user = session_user();
    if user.len() > size as usize {
        return 0;
    }
    // SAFETY: the caller guarantees that there is that much.
    unsafe { core::ptr::copy_nonoverlapping(user.as_ptr(), target, user.len()) };
    user.len() as u32
}

/// Specific to windrost: whether someone has to sign in and has not yet, or has left.
#[unsafe(no_mangle)]
pub extern "system" fn MiosIsNobodyIn() -> Bool {
    data_of(operation::SESSION, 0).is_none() as Bool
}

/// Specific to windrost: the identifier of whoever a program is of, and then those of its groups.
/// Returns their size, or zero if it is not known or they do not fit.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosIdentityOf(process: u64, target: *mut u8, size: u32) -> u32 {
    let Ok(who) = who_of_process(process) else {
        return 0;
    };
    let data = [who.user, who.groups].concat();
    if data.len() > size as usize {
        return 0;
    }
    // SAFETY: the caller guarantees that there is that much.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len()) };
    data.len() as u32
}

/// Specific to windrost: credentials of whoever has signed in with that level, or with the one that
/// they can have. Only for the programs of the system.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSessionToken(level: u32) -> u64 {
    let mut token = 0;
    control(
        operation::SESSION_TOKEN,
        level as u64,
        0,
        &raw mut token as u64,
    );
    token
}

/// Specific to windrost, for `winlogon.exe`: says whose the desktop is from now on, or that it is
/// nobody's with zero.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetSession(token: u64) -> Bool {
    control(operation::SET_SESSION, token, 0, 0)
}

/// That of another program.
pub fn who_of_process(process: u64) -> Result<Who, u32> {
    const QUERY: u32 = 8;
    let mut token = 0;
    // SAFETY: the pointer is valid during the call.
    if unsafe { OpenProcessToken(process, QUERY, &mut token) } == FALSE {
        return Err(crate::GetLastError());
    }
    let token = crate::file::Handle(token);
    who_of(token.0).ok_or(error::ACCESS_DENIED)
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
    let Some(who) = who_of(token) else {
        return FALSE;
    };
    let sid = unsafe { bytes(sid) };
    // That of the administrators is one of its groups, but only for being denied things.
    let is_member = who.identity().is(sid, access::ALLOW);
    unsafe { *member = is_member as Bool };
    TRUE
}

/// `TOKEN_GROUPS`: how many, a pointer and some options for each one, and the identifiers behind.
/// `at` is where it will end up.
fn groups(at: u64, who: &Who) -> Vec<u8> {
    /// Mandatory, enabled by default and in use.
    const ENABLED: u64 = 7;
    const ONLY_FOR_DENYING: u64 = 0x10;
    // In the order of Windows: everyone, its own, and how it has come in.
    let groups: Vec<&[u8]> = [EVERYONE]
        .into_iter()
        .chain(access::Sids(&who.groups))
        .chain([INTERACTIVE, AUTHENTICATED])
        .collect();
    let mut data = (groups.len() as u64).to_le_bytes().to_vec();
    let mut next = at + 8 + 16 * groups.len() as u64;
    for group in &groups {
        data.extend(next.to_le_bytes());
        let is_limited = *group == ADMINISTRATORS && who.level < integrity::HIGH;
        let how = if is_limited {
            ONLY_FOR_DENYING
        } else {
            ENABLED
        };
        data.extend(how.to_le_bytes());
        next += group.len() as u64;
    }
    data.extend(groups.concat());
    data
}

use comun::access::level_sid as label;

/// `TOKEN_ELEVATION_TYPE`: an administrator has some credentials with all the rights and others, which
/// are those that programs have unless they ask, without them. The other users only have one.
fn elevation_type(who: &Who) -> u32 {
    const DEFAULT: u32 = 1;
    const FULL: u32 = 2;
    const LIMITED: u32 = 3;
    match who.level {
        _ if !who.identity().is_administrator() => DEFAULT,
        integrity::SYSTEM.. => DEFAULT,
        integrity::HIGH.. => FULL,
        _ => LIMITED,
    }
}

/// `TOKEN_STATISTICS`. The numbers of the credentials themselves and of their last change are not known
/// here, and are zero; that of their session is right.
fn statistics(token: u64, who: &Who) -> Option<Vec<u8>> {
    const PRIMARY: u32 = 1;
    /// Everyone and how it has come in, which are not among those of the account.
    const USUAL: u32 = 3;
    let identity = data_of(operation::IDENTITY, token)?;
    let session: [u8; 8] = *identity.first_chunk()?;
    let groups = access::Sids(&who.groups).count() as u32 + USUAL;
    let privileges = crate::privileges::information(token, who.level)?;
    let privileges = u32::from_le_bytes(*privileges.first_chunk()?);
    let mut data = alloc::vec![0; 8];
    data.extend(session);
    // It does not expire.
    data.extend(i64::MAX.to_le_bytes());
    // Its kind, how it is acted with, two sizes that are not used, and how many it has.
    for number in [PRIMARY, 0, 0, 0, groups, privileges] {
        data.extend(number.to_le_bytes());
    }
    data.extend([0; 8]);
    Some(data)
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
    const TOKEN_PRIVILEGES: u32 = 3;
    const TOKEN_OWNER: u32 = 4;
    const TOKEN_PRIMARY_GROUP: u32 = 5;
    const TOKEN_STATISTICS: u32 = 10;
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    const TOKEN_LINKED_TOKEN: u32 = 19;
    const TOKEN_ELEVATION: u32 = 20;
    /// `SE_GROUP_INTEGRITY` and `SE_GROUP_INTEGRITY_ENABLED`.
    const IS_LEVEL: u64 = 0x60;
    let Some(who) = who_of(token) else {
        return FALSE;
    };
    let level = who.level;
    if let Some(data) = crate::container::information(token, class, target as u64) {
        let Some(data) = data else {
            return FALSE;
        };
        let mut room = size;
        let answer = unsafe { give(&data, target, &mut room) };
        if !needed.is_null() {
            unsafe { *needed = room };
        }
        return answer;
    }
    // In the first three, a pointer to the identifier, which goes behind.
    let start = match class {
        TOKEN_USER | TOKEN_INTEGRITY_LEVEL => 16,
        TOKEN_OWNER | TOKEN_PRIMARY_GROUP => 8,
        TOKEN_GROUPS | TOKEN_PRIVILEGES | TOKEN_ELEVATION_TYPE | TOKEN_ELEVATION
        | TOKEN_LINKED_TOKEN | TOKEN_STATISTICS => 0,
        _ => return fail(error::NOT_SUPPORTED),
    };
    let data = if class == TOKEN_GROUPS {
        groups(target as u64, &who)
    } else if class == TOKEN_STATISTICS {
        match statistics(token, &who) {
            Some(data) => data,
            None => return FALSE,
        }
    } else if class == TOKEN_PRIVILEGES {
        match crate::privileges::information(token, level) {
            Some(data) => data,
            None => return FALSE,
        }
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
        elevation_type(&who).to_le_bytes().to_vec()
    } else {
        let mut data = alloc::vec![0; start];
        data[..8].copy_from_slice(&(target.wrapping_add(start) as u64).to_le_bytes());
        if class == TOKEN_INTEGRITY_LEVEL {
            data[8..].copy_from_slice(&IS_LEVEL.to_le_bytes());
            data.extend(label(level));
        } else {
            data.extend_from_slice(&who.user);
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

/// Only the integrity level can be changed, and only to a lower one. The default permissions are
/// accepted if they say what already happens, see `is_usual`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTokenInformation(
    token: u64,
    class: u32,
    data: *const u64,
    size: u32,
) -> Bool {
    const TOKEN_DEFAULT_DACL: u32 = 6;
    if class == TOKEN_DEFAULT_DACL {
        if data.is_null() || size < 8 {
            return fail(error::INVALID_PARAMETER);
        }
        if level_of(token).is_none() {
            return FALSE;
        }
        let user = who_of(token).map(|who| who.user).unwrap_or_default();
        return match unsafe { is_usual(data.read_unaligned() as *const u8, &user) } {
            true => TRUE,
            false => fail(error::NOT_SUPPORTED),
        };
    }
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

/// Whether a list lets the user do everything and forbids nothing to anybody, as with the objects
/// that are not files, which have no permissions here: their names and the integrity level are what
/// keeps them apart. Accepting a stricter one would be promising what nobody enforces.
unsafe fn is_usual(list: *const u8, user: &[u8]) -> bool {
    if list.is_null() {
        return false;
    }
    let list = unsafe { slice::from_raw_parts(list, crate::acl::list_size(list)) };
    let Some(rules) = access::rules_of(list).map(access::Rules) else {
        return false;
    };
    let is_all =
        |rule: &access::Rule| access::map_generic(rule.rights) & access::ALL == access::ALL;
    rules.clone().all(|rule| rule.kind != access::DENY) && { rules }.any(|rule| {
        rule.kind == access::ALLOW
            && rule.flags & access::ONLY_INHERITED == 0
            && rule.who == user
            && is_all(&rule)
    })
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

/// Whoever is at the other end of the pipe is always the same user.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateNamedPipeClient(_pipe: u64) -> Bool {
    TRUE
}

// --- Preparing descriptors ---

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

/// Credentials with which less can be done: without privileges, or those of a user who is not an
/// administrator, which is a level. The kernel enforces both. Saying yes to the rest would be treating
/// as confined someone who is not.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRestrictedToken(
    token: u64,
    flags: u32,
    disable_count: u32,
    _disable: u64,
    delete_count: u32,
    delete: *const u8,
    restrict_count: u32,
    _restrict: u64,
    target: *mut u64,
) -> Bool {
    /// `DISABLE_MAX_PRIVILEGE`: only the one that everybody has is left.
    const NO_PRIVILEGES: u32 = 1;
    const KEPT: u64 = 1 << comun::privilege::CHANGE_NOTIFY;
    const LIMITED_USER: u32 = 4;
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { *target = 0 };
    if flags & !(NO_PRIVILEGES | LIMITED_USER) != 0 || disable_count != 0 || restrict_count != 0 {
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
    if flags & LIMITED_USER != 0 && control(operation::SET_LEVEL, copy, level as u64, 0) == FALSE {
        crate::file::CloseHandle(copy);
        return FALSE;
    }
    let mut gone = if flags & NO_PRIVILEGES != 0 { !KEPT } else { 0 };
    if !delete.is_null() {
        for (luid, _) in unsafe { crate::privileges::entries(delete, delete_count) } {
            gone |= crate::privileges::bit(luid);
        }
    }
    if crate::privileges::change(copy, [0, 0, gone]) == FALSE {
        crate::file::CloseHandle(copy);
        return FALSE;
    }
    unsafe { *target = copy };
    TRUE
}

/// With other credentials: of the same user, which may be able to do less, or of another one.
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
