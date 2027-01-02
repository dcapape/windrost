//! The security authority (`Lsa*`): the local policy, the rights of each account, the secrets that
//! programs leave, and the names and identifiers of accounts, several at a time. `lsass.exe` keeps
//! what has to be kept, and says who can change it.

use crate::accounts::ask;
use crate::audit_policy::{AuditSetSystemPolicy, Information, settings};
use crate::memory::{LocalAlloc, LocalFree};
use crate::security::{LookupAccountNameW, LookupAccountSidW};
use crate::system::COMPUTER;
use crate::text::pointer;
use crate::{FALSE, GetLastError, error};
use accounts::{Parts, Reader, operation, sid_of};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{Status, UnicodeString};
use core::{ptr, slice};

type Result<T = ()> = core::result::Result<T, Status>;

const ACCESS_DENIED: Status = Status::ACCESS_DENIED;
const NO_SUCH_PRIVILEGE: Status = Status(0xC000_0060);
const NONE_MAPPED: Status = Status(0xC000_0073);
const SOME_NOT_MAPPED: Status = Status(0x107);
const NO_MORE_ENTRIES: Status = Status(0x8000_001A);

/// What `lsass.exe` answers, as the functions of here say it.
fn status(code: u32) -> Status {
    match code {
        error::ACCESS_DENIED => ACCESS_DENIED,
        error::FILE_NOT_FOUND | 1387 => Status::OBJECT_NAME_NOT_FOUND,
        1313 => NO_SUCH_PRIVILEGE,
        1337 => Status::INVALID_SID,
        error::INVALID_PARAMETER => Status::INVALID_PARAMETER,
        _ => Status::UNSUCCESSFUL,
    }
}

fn request(what: u64, parts: Parts) -> Result<Vec<u8>> {
    ask(what, parts).map_err(status)
}

fn code(result: Result) -> Status {
    result.err().unwrap_or(Status::SUCCESS)
}

// --- What is given back ---

/// A block with pointers to other parts of itself, which is freed with `LsaFreeMemory`.
#[derive(Default)]
struct Block {
    data: Vec<u8>,
    /// Where each pointer is, and where it leads.
    pointers: Vec<(usize, usize)>,
}

impl Block {
    /// Room for that many numbers of eight bytes, at the start.
    fn new(numbers: usize) -> Self {
        Self {
            data: alloc::vec![0; numbers * 8],
            pointers: Vec::new(),
        }
    }

    fn set(&mut self, at: usize, bytes: &[u8]) {
        self.data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    /// Leaves something at the end, and a pointer to it there.
    fn point(&mut self, at: usize, bytes: &[u8]) {
        self.data.resize(self.data.len().next_multiple_of(8), 0);
        self.pointers.push((at, self.data.len()));
        self.data.extend(bytes);
    }

    /// An `LSA_UNICODE_STRING`.
    fn text(&mut self, at: usize, text: &str) {
        let units = text.encode_utf16().chain([0]);
        let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
        let size = bytes.len() as u16;
        self.set(at, &(size - 2).to_le_bytes());
        self.set(at + 2, &size.to_le_bytes());
        self.point(at + 8, &bytes);
    }

    unsafe fn give<T>(self, target: *mut *mut T) -> Result {
        if target.is_null() {
            return Err(Status::INVALID_PARAMETER);
        }
        let block = LocalAlloc(0, self.data.len().max(1));
        if block.is_null() {
            return Err(Status::NO_MEMORY);
        }
        // SAFETY: the block is that large, and every pointer and where it leads are inside.
        unsafe {
            block.copy_from_nonoverlapping(self.data.as_ptr(), self.data.len());
            for (at, to) in self.pointers {
                let place = block.add(at).cast::<u64>();
                place.write_unaligned(block.add(to) as u64);
            }
            *target = block.cast();
        }
        Ok(())
    }
}

unsafe fn text_of(text: *const UnicodeString) -> Result<String> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = text.as_ref().ok_or(Status::INVALID_PARAMETER)?;
        if text.buffer.is_null() {
            return Ok(String::new());
        }
        let units = slice::from_raw_parts(text.buffer, text.length as usize / 2);
        Ok(String::from_utf16_lossy(units))
    }
}

unsafe fn sid_at<'a>(sid: *const u8) -> Result<&'a [u8]> {
    const MOST: u8 = 15;
    if sid.is_null() {
        return Err(Status::INVALID_SID);
    }
    // SAFETY: the caller guarantees that it is one, which says how long it is.
    unsafe {
        let count = *sid.add(1);
        match (*sid, count) {
            (1, ..=MOST) => Ok(slice::from_raw_parts(sid, 8 + 4 * count as usize)),
            _ => Err(Status::INVALID_SID),
        }
    }
}

// --- The handle ---

const MARK: u64 = u64::from_le_bytes(*b"mi-oslsa");

/// What is behind a policy handle.
struct Open {
    mark: u64,
    access: u32,
}

const VIEW: u32 = 1;
const CREATE_ACCOUNT: u32 = 0x10;
const CREATE_SECRET: u32 = 0x20;
const SET_AUDIT: u32 = 0x100;
const LOOK_UP: u32 = 0x800;
const MAXIMUM: u32 = 0x200_0000;

/// What the generic rights mean.
fn expand(access: u32) -> u32 {
    const ALL: u32 = 0xF_0FFF;
    const GENERIC: [(u32, u32); 4] = [
        (0x8000_0000, 0x2_0006),
        (0x4000_0000, 0x2_07F8),
        (0x2000_0000, 0x2_0801),
        (0x1000_0000, ALL),
    ];
    let given = GENERIC.iter().filter(|(one, _)| access & one != 0);
    given.fold(access, |all, (_, means)| all | means)
}

unsafe fn check(policy: *const Open, needed: u32) -> Result {
    // SAFETY: the caller guarantees that it is one of `LsaOpenPolicy`, or null.
    let open = unsafe { policy.as_ref() }.filter(|open| open.mark == MARK);
    let open = open.ok_or(Status::INVALID_HANDLE)?;
    match open.access & (needed | MAXIMUM) != 0 {
        true => Ok(()),
        false => Err(ACCESS_DENIED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaOpenPolicy(
    system: *const UnicodeString,
    _attributes: u64,
    access: u32,
    target: *mut *mut Open,
) -> Status {
    const SERVER_UNAVAILABLE: Status = Status(0xC002_0017);
    /// Those that only look.
    const ANYONE: u32 = VIEW | LOOK_UP | 0x2_0004 | 0x10_0000 | MAXIMUM;
    if target.is_null() {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        if !system.is_null() {
            let name: Vec<u16> = text_of(system).unwrap_or_default().encode_utf16().collect();
            if !name.is_empty() && !crate::services::is_this(&name) {
                return SERVER_UNAVAILABLE;
            }
        }
        let access = expand(access);
        let is_high = crate::security::level() >= comun::nt::integrity::HIGH;
        if access & !ANYONE != 0 && !is_high {
            return ACCESS_DENIED;
        }
        *target = Box::into_raw(Box::new(Open { mark: MARK, access }));
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaClose(policy: *mut Open) -> Status {
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Err(status) = check(policy, u32::MAX) {
            return status;
        }
        (*policy).mark = 0;
        drop(Box::from_raw(policy));
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaFreeMemory(block: *mut u8) -> Status {
    unsafe { LocalFree(block) };
    Status::SUCCESS
}

// --- The policy itself ---

/// The identifier of this computer: that of its accounts without the last number.
fn own_sid() -> Vec<u8> {
    let sid = sid_of(0);
    let mut own = sid[..sid.len() - 4].to_vec();
    own[1] -= 1;
    own
}

const GROUP: &str = "WORKGROUP";

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaQueryInformationPolicy(
    policy: *const Open,
    class: u32,
    target: *mut *mut u8,
) -> Status {
    const AUDIT_LOG: u32 = 1;
    const AUDIT_EVENTS: u32 = 2;
    const PRIMARY_DOMAIN: u32 = 3;
    const PRINT_ACCOUNT: u32 = 4;
    const ACCOUNT_DOMAIN: u32 = 5;
    const SERVER_ROLE: u32 = 6;
    const REPLICA: u32 = 7;
    const DNS_DOMAIN: u32 = 12;
    const DNS_DOMAIN_ANY: u32 = 13;
    const LOCAL_ACCOUNT_DOMAIN: u32 = 14;
    let query = move || -> Result {
        let needed = if class == AUDIT_EVENTS { 2 } else { VIEW };
        unsafe { check(policy, needed)? };
        let block = match class {
            AUDIT_LOG => Block::new(6),
            AUDIT_EVENTS => {
                // Whether it is on, the list and how many.
                let all = settings().map_err(status)?;
                let mut block = Block::new(3);
                let is_on = all.iter().any(|bits| *bits != 0) as u8;
                block.set(0, &[is_on]);
                let bytes: Vec<u8> = all.iter().flat_map(|one| one.to_le_bytes()).collect();
                block.point(8, &bytes);
                block.set(16, &(all.len() as u32).to_le_bytes());
                block
            }
            // It is in no domain: only the name of its group.
            PRIMARY_DOMAIN => {
                let mut block = Block::new(3);
                block.text(0, GROUP);
                block
            }
            ACCOUNT_DOMAIN | LOCAL_ACCOUNT_DOMAIN => {
                let mut block = Block::new(3);
                block.text(0, COMPUTER);
                block.point(16, &own_sid());
                block
            }
            SERVER_ROLE => {
                const PRIMARY: u32 = 3;
                let mut block = Block::new(1);
                block.set(0, &PRIMARY.to_le_bytes());
                block
            }
            PRINT_ACCOUNT => Block::new(2),
            REPLICA => Block::new(4),
            // Three names, a GUID and an identifier.
            DNS_DOMAIN | DNS_DOMAIN_ANY => {
                let mut block = Block::new(9);
                block.text(0, GROUP);
                block
            }
            _ => return Err(Status::INVALID_PARAMETER),
        };
        unsafe { block.give(target) }
    };
    if !target.is_null() {
        unsafe { *target = ptr::null_mut() };
    }
    code(query())
}

/// `POLICY_AUDIT_EVENTS_INFO`
#[repr(C)]
pub struct AuditEvents {
    is_on: u8,
    options: *const u32,
    count: u32,
}

/// Only what is noted in the log: the name and the domain of the computer are not changed here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaSetInformationPolicy(
    policy: *const Open,
    class: u32,
    given: *const AuditEvents,
) -> Status {
    const AUDIT_EVENTS: u32 = 2;
    let set = || -> Result {
        // SAFETY: the caller guarantees it.
        let options = unsafe {
            check(policy, SET_AUDIT)?;
            if class != AUDIT_EVENTS {
                return Err(Status::NOT_SUPPORTED);
            }
            let given = given.as_ref().ok_or(Status::INVALID_PARAMETER)?;
            match given.count {
                0 => &[][..],
                count => slice::from_raw_parts(given.options, count as usize),
            }
        };
        let all: Vec<Information> = crate::audit_policy::whole(options).collect();
        // SAFETY: there are as many as it is told.
        let done =
            all.is_empty() || unsafe { AuditSetSystemPolicy(all.as_ptr(), all.len() as u32) } != 0;
        match done {
            true => Ok(()),
            false => Err(status(GetLastError())),
        }
    };
    code(set())
}

// --- The rights of each account ---

fn sid_part(sid: &[u8]) -> Parts {
    Parts::default().put(sid)
}

unsafe fn names(rights: *const UnicodeString, count: u32, parts: Parts) -> Result<Parts> {
    if rights.is_null() && count != 0 {
        return Err(Status::INVALID_PARAMETER);
    }
    (0..count as usize).try_fold(parts.number(count), |parts, at| {
        // SAFETY: the caller guarantees that there are as many.
        Ok(parts.text(&unsafe { text_of(rights.add(at)) }?))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateAccountRights(
    policy: *const Open,
    sid: *const u8,
    target: *mut *mut UnicodeString,
    count: *mut u32,
) -> Status {
    let list = || -> Result {
        // SAFETY: the caller guarantees it.
        unsafe {
            check(policy, LOOK_UP)?;
            let answer = request(operation::RIGHTS, sid_part(sid_at(sid)?))?;
            let mut reader = Reader(&answer);
            let size = reader.small().map_err(status)?;
            let mut block = Block::new(size as usize * 2);
            for at in 0..size as usize {
                block.text(at * 16, &reader.text().map_err(status)?);
            }
            block.give(target)?;
            *count = size;
        }
        Ok(())
    };
    code(list())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateAccountsWithUserRight(
    policy: *const Open,
    right: *const UnicodeString,
    target: *mut *mut u64,
    count: *mut u32,
) -> Status {
    let list = || -> Result {
        // SAFETY: the caller guarantees it.
        unsafe {
            check(policy, LOOK_UP | VIEW)?;
            let name = match right.is_null() {
                true => String::new(),
                false => text_of(right)?,
            };
            let answer = request(operation::WITH_RIGHT, Parts::default().text(&name))?;
            let all = Reader(&answer).take().map_err(status)?;
            let all: Vec<&[u8]> = access::Sids(all).collect();
            if all.is_empty() {
                return Err(NO_MORE_ENTRIES);
            }
            let mut block = Block::new(all.len());
            for (at, sid) in all.iter().enumerate() {
                block.point(at * 8, sid);
            }
            block.give(target)?;
            *count = all.len() as u32;
        }
        Ok(())
    };
    code(list())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaAddAccountRights(
    policy: *const Open,
    sid: *const u8,
    rights: *const UnicodeString,
    count: u32,
) -> Status {
    // SAFETY: the caller guarantees it.
    let add = || unsafe {
        check(policy, CREATE_ACCOUNT | LOOK_UP)?;
        let parts = names(rights, count, sid_part(sid_at(sid)?))?;
        request(operation::ADD_RIGHTS, parts).map(drop)
    };
    code(add())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaRemoveAccountRights(
    policy: *const Open,
    sid: *const u8,
    is_all: u8,
    rights: *const UnicodeString,
    count: u32,
) -> Status {
    // SAFETY: the caller guarantees it.
    let remove = || unsafe {
        check(policy, LOOK_UP)?;
        let count = if is_all != 0 { 0 } else { count };
        let parts = names(rights, count, sid_part(sid_at(sid)?).number(is_all))?;
        request(operation::REMOVE_RIGHTS, parts).map(drop)
    };
    code(remove())
}

// --- Secrets ---

/// Without data, it is forgotten.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaStorePrivateData(
    policy: *const Open,
    name: *const UnicodeString,
    data: *const UnicodeString,
) -> Status {
    // SAFETY: the caller guarantees it.
    let store = || unsafe {
        check(policy, CREATE_SECRET)?;
        let parts = Parts::default().text(&text_of(name)?);
        let parts = match data.as_ref() {
            None => parts.number(0_u32).put(&[]),
            Some(data) if data.length == 0 => parts.number(1_u32).put(&[]),
            Some(data) => {
                let bytes = slice::from_raw_parts(data.buffer.cast::<u8>(), data.length as usize);
                parts.number(1_u32).put(bytes)
            }
        };
        request(operation::SET_SECRET, parts).map(drop)
    };
    code(store())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaRetrievePrivateData(
    policy: *const Open,
    name: *const UnicodeString,
    target: *mut *mut UnicodeString,
) -> Status {
    const GET_PRIVATE: u32 = 4;
    // SAFETY: the caller guarantees it.
    let find = move || unsafe {
        check(policy, GET_PRIVATE)?;
        let answer = request(operation::SECRET, Parts::default().text(&text_of(name)?))?;
        let data = Reader(&answer).take().map_err(status)?;
        // More does not fit in what it is given in.
        let size = u16::try_from(data.len()).map_err(|_| Status::UNSUCCESSFUL)?;
        let mut block = Block::new(2);
        block.set(0, &size.to_le_bytes());
        block.set(2, &size.to_le_bytes());
        block.point(8, data);
        block.give(target)
    };
    if !target.is_null() {
        unsafe { *target = ptr::null_mut() };
    }
    code(find())
}

// --- Names and identifiers ---

const UNKNOWN: u32 = 8;
const IS_DOMAIN: u32 = 3;

/// An account that has been looked for.
struct Found {
    kind: u32,
    sid: Vec<u8>,
    name: String,
    /// Which of the domains, or -1.
    domain: i32,
}

/// The domains that come up, each one only once.
#[derive(Default)]
struct Domains(Vec<(String, Vec<u8>)>);

impl Domains {
    /// `sid` is that of the account, which is the one of its domain and a number.
    fn place(&mut self, name: &str, sid: &[u8], kind: u32) -> i32 {
        let of_domain = match sid {
            [1, count, ..] if *count > 1 && kind != IS_DOMAIN => {
                let mut own = sid[..sid.len() - 4].to_vec();
                own[1] = count - 1;
                own
            }
            _ => sid.to_vec(),
        };
        let is_it = |one: &(String, Vec<u8>)| one.0.eq_ignore_ascii_case(name);
        let at = self.0.iter().position(is_it).unwrap_or_else(|| {
            self.0.push((name.into(), of_domain));
            self.0.len() - 1
        });
        at as i32
    }

    /// `LSA_REFERENCED_DOMAIN_LIST`: how many, and the list.
    unsafe fn give(self, target: *mut *mut u8) -> Result {
        let mut block = Block::new(2);
        block.set(0, &(self.0.len() as u32).to_le_bytes());
        let list = block.data.len();
        block.point(8, &alloc::vec![0; self.0.len() * 24]);
        for (at, (name, sid)) in self.0.iter().enumerate() {
            block.text(list + at * 24, name);
            block.point(list + at * 24 + 16, sid);
        }
        // SAFETY: the caller guarantees it.
        unsafe { block.give(target) }
    }
}

fn by_name(name: &str, domains: &mut Domains) -> Option<Found> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let (mut sid, mut domain) = ([0_u8; 68], [0_u16; 256]);
    let (mut size, mut domain_size, mut kind) = (sid.len() as u32, domain.len() as u32, 0);
    // SAFETY: each size is that of its block.
    let done = unsafe {
        LookupAccountNameW(
            ptr::null(),
            pointer(&wide),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    if done == FALSE {
        return None;
    }
    let sid = access::sid(&sid)?.to_vec();
    let domain = String::from_utf16_lossy(&domain[..domain_size as usize]);
    Some(Found {
        kind,
        name: name.rsplit('\\').next()?.into(),
        domain: domains.place(&domain, &sid, kind),
        sid,
    })
}

fn by_sid(sid: &[u8], domains: &mut Domains) -> Option<Found> {
    let (mut name, mut domain) = ([0_u16; 256], [0_u16; 256]);
    let (mut size, mut domain_size, mut kind) = (name.len() as u32, domain.len() as u32, 0);
    // SAFETY: each size is that of its block.
    let done = unsafe {
        LookupAccountSidW(
            ptr::null(),
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    if done == FALSE {
        return None;
    }
    let domain = String::from_utf16_lossy(&domain[..domain_size as usize]);
    Some(Found {
        kind,
        name: String::from_utf16_lossy(&name[..size as usize]),
        domain: domains.place(&domain, sid, kind),
        sid: sid.to_vec(),
    })
}

/// What a look up ends with: how many of them have been found decides it.
fn mapped(all: &[Option<Found>]) -> Result<Status> {
    let count = all.iter().flatten().count();
    match count {
        0 if !all.is_empty() => Err(NONE_MAPPED),
        _ if count == all.len() => Ok(Status::SUCCESS),
        _ => Ok(SOME_NOT_MAPPED),
    }
}

unsafe fn look_up(
    policy: *const Open,
    count: u32,
    domains: *mut *mut u8,
    target: *mut *mut u8,
    width: usize,
    find: impl Fn(usize, &mut Domains) -> Result<Option<Found>>,
    write: impl Fn(&mut Block, usize, &Option<Found>),
) -> Result<Status> {
    const MOST: u32 = 0x1000;
    // SAFETY: the caller guarantees it.
    unsafe {
        check(policy, LOOK_UP)?;
        if count > MOST || domains.is_null() || target.is_null() {
            return Err(Status::INVALID_PARAMETER);
        }
        (*domains, *target) = (ptr::null_mut(), ptr::null_mut());
        let mut known = Domains::default();
        let all = (0..count as usize).map(|at| find(at, &mut known));
        let all = all.collect::<Result<Vec<_>>>()?;
        let result = mapped(&all);
        let mut block = Block::new((width * all.len()).div_ceil(8));
        for (at, one) in all.iter().enumerate() {
            write(&mut block, at * width, one);
        }
        // Even when none has been found, they are there.
        known.give(domains)?;
        block.give(target)?;
        result
    }
}

fn either(result: Result<Status>) -> Status {
    result.unwrap_or_else(|status| status)
}

fn domain_of(one: &Option<Found>) -> [u8; 4] {
    one.as_ref().map_or(-1, |one| one.domain).to_le_bytes()
}

fn kind_of(one: &Option<Found>) -> [u8; 4] {
    one.as_ref().map_or(UNKNOWN, |one| one.kind).to_le_bytes()
}

/// The identifiers of several names: `LSA_TRANSLATED_SID2`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupNames2(
    policy: *const Open,
    _flags: u32,
    count: u32,
    names: *const UnicodeString,
    domains: *mut *mut u8,
    target: *mut *mut u8,
) -> Status {
    // SAFETY: the caller guarantees it.
    either(unsafe {
        look_up(
            policy,
            count,
            domains,
            target,
            32,
            |at, known| Ok(by_name(&text_of(names.add(at))?, known)),
            |block, at, one| {
                block.set(at, &kind_of(one));
                if let Some(one) = one {
                    block.point(at + 8, &one.sid);
                }
                block.set(at + 16, &domain_of(one));
            },
        )
    })
}

/// The one before that one, which only gives the last number: `LSA_TRANSLATED_SID`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupNames(
    policy: *const Open,
    count: u32,
    names: *const UnicodeString,
    domains: *mut *mut u8,
    target: *mut *mut u8,
) -> Status {
    // SAFETY: the caller guarantees it.
    either(unsafe {
        look_up(
            policy,
            count,
            domains,
            target,
            12,
            |at, known| Ok(by_name(&text_of(names.add(at))?, known)),
            |block, at, one| {
                block.set(at, &kind_of(one));
                if let Some(one) = one {
                    block.set(at + 4, &one.sid[one.sid.len() - 4..]);
                }
                block.set(at + 8, &domain_of(one));
            },
        )
    })
}

/// The names of several identifiers: `LSA_TRANSLATED_NAME`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupSids(
    policy: *const Open,
    count: u32,
    sids: *const *const u8,
    domains: *mut *mut u8,
    target: *mut *mut u8,
) -> Status {
    // SAFETY: the caller guarantees it.
    either(unsafe {
        look_up(
            policy,
            count,
            domains,
            target,
            32,
            |at, known| Ok(by_sid(sid_at(*sids.add(at))?, known)),
            |block, at, one| {
                block.set(at, &kind_of(one));
                // Without a name, its identifier is given in its place, as Windows does.
                match one {
                    Some(one) => block.text(at + 8, &one.name),
                    None => block.text(at + 8, ""),
                }
                block.set(at + 24, &domain_of(one));
            },
        )
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupSids2(
    policy: *const Open,
    _options: u32,
    count: u32,
    sids: *const *const u8,
    domains: *mut *mut u8,
    target: *mut *mut u8,
) -> Status {
    unsafe { LsaLookupSids(policy, count, sids, domains, target) }
}

// --- The same policy, with the names of `api-ms-win-security-lsalookup` ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupOpenLocalPolicy(
    attributes: u64,
    access: u32,
    target: *mut *mut Open,
) -> Status {
    unsafe { LsaOpenPolicy(ptr::null(), attributes, access, target) }
}

/// `POLICY_LOOKUP_DOMAIN_INFO`: the same numbers as the whole one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupGetDomainInfo(
    policy: *const Open,
    class: u32,
    target: *mut *mut u8,
) -> Status {
    const KNOWN: [u32; 3] = [5, 12, 14];
    match KNOWN.contains(&class) {
        true => unsafe { LsaQueryInformationPolicy(policy, class, target) },
        false => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupClose(policy: *mut Open) -> Status {
    unsafe { LsaClose(policy) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupFreeMemory(block: *mut u8) -> Status {
    unsafe { LsaFreeMemory(block) }
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaNtStatusToWinError(status: Status) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { crate::native::RtlNtStatusToDosError(status) }
}
