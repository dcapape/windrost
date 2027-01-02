//! The local security authority, as whoever signs others in sees it (`Lsa*`): its packages, signing
//! in with one of them, and who is signed in. `lsass.exe` does it, and here it is only asked.

use crate::schannel::Handle;
use crate::{LocalAlloc, LocalFree, sign_in, status, units};
use accounts::{Logon, Parts, Reader, error, operation, sid_of};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::integrity;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn GetComputerNameW(target: *mut u16, size: *mut u32) -> i32;
    fn GetCurrentProcess() -> u64;
    /// Ours. The answer is released with `LocalFree`.
    fn MiosAskAccounts(
        request: *const u8,
        size: usize,
        target: *mut *mut u8,
        given: *mut usize,
    ) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn DuplicateToken(token: u64, level: u32, target: *mut u64) -> i32;
    fn GetTokenInformation(
        token: u64,
        class: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ImpersonateLoggedOnUser(token: u64) -> i32;
    fn OpenProcessToken(process: u64, access: u32, target: *mut u64) -> i32;
    fn RevertToSelf() -> i32;
}

/// Those of `NTSTATUS` that these functions give.
mod nt {
    pub const OK: u32 = 0;
    pub const INVALID_PARAMETER: u32 = 0xC000_000D;
    pub const NO_MEMORY: u32 = 0xC000_0017;
    pub const ACCESS_DENIED: u32 = 0xC000_0022;
    pub const NO_LOGON_SERVERS: u32 = 0xC000_005E;
    pub const NO_SUCH_LOGON: u32 = 0xC000_005F;
    pub const PRIVILEGE_NOT_HELD: u32 = 0xC000_0061;
    pub const LOGON_FAILURE: u32 = 0xC000_006D;
    pub const NOT_SUPPORTED: u32 = 0xC000_00BB;
    pub const NO_SUCH_PACKAGE: u32 = 0xC000_00FE;
    pub const INTERNAL_ERROR: u32 = 0xC000_00E5;
}

fn nt_status(code: u32) -> u32 {
    match code {
        0 => nt::OK,
        error::ACCESS_DENIED => nt::ACCESS_DENIED,
        error::INVALID_PARAMETER => nt::INVALID_PARAMETER,
        error::LOGON_FAILURE => nt::LOGON_FAILURE,
        error::RESTRICTION => 0xC000_006E,
        error::PASSWORD_EXPIRED => 0xC000_0071,
        error::DISABLED => 0xC000_0072,
        error::KIND_NOT_GRANTED => 0xC000_015B,
        error::MUST_CHANGE => 0xC000_0224,
        error::LOCKED => 0xC000_0234,
        _ => nt::INTERNAL_ERROR,
    }
}

fn ask(what: u64, parts: Parts) -> Result<Vec<u8>, u32> {
    let request = [Parts::default().number(what).0, parts.0].concat();
    let (mut answer, mut size) = (ptr::null_mut(), 0);
    // SAFETY: the sizes are those of the blocks, and the answer is released.
    unsafe {
        match MiosAskAccounts(request.as_ptr(), request.len(), &mut answer, &mut size) {
            0 => {
                let copy = core::slice::from_raw_parts(answer, size).to_vec();
                LocalFree(answer);
                Ok(copy)
            }
            code => Err(code),
        }
    }
}

fn computer() -> String {
    let mut name = [0_u16; 64];
    let mut size = name.len() as u32;
    // SAFETY: the available room is stated.
    unsafe { GetComputerNameW(name.as_mut_ptr(), &mut size) };
    String::from_utf16_lossy(&name[..size as usize])
}

/// Of the program: its level and the number of its session.
fn own() -> (u32, u64) {
    const QUERY: u32 = 8;
    let mut token = 0;
    // SAFETY: the pointer is valid during the call, and what is opened is closed.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), QUERY, &mut token) == 0 {
            return (0, 0);
        }
        let result = (level_of(token), logon_of(token));
        CloseHandle(token);
        result
    }
}

unsafe fn information<const SIZE: usize>(token: u64, class: u32) -> [u64; SIZE] {
    let (mut data, mut needed) = ([0_u64; SIZE], 0);
    // SAFETY: the size is that of the block.
    unsafe {
        let size = size_of_val(&data) as u32;
        GetTokenInformation(token, class, data.as_mut_ptr().cast(), size, &mut needed);
    }
    data
}

unsafe fn level_of(token: u64) -> u32 {
    const LEVEL: u32 = 25;
    // SAFETY: it starts with a pointer to an identifier with one number, which is inside.
    unsafe {
        let data = information::<8>(token, LEVEL);
        let sid = data[0] as *const u8;
        match sid.is_null() {
            true => 0,
            false => sid.add(8).cast::<u32>().read_unaligned(),
        }
    }
}

unsafe fn logon_of(token: u64) -> u64 {
    const STATISTICS: u32 = 10;
    // SAFETY: the same.
    unsafe { information::<7>(token, STATISTICS)[1] }
}

// --- What is given back ---

/// A block with texts and identifiers after it, which its pointers lead to.
struct Block {
    data: Vec<u8>,
    pointers: Vec<(usize, usize)>,
}

impl Block {
    fn new(size: usize) -> Self {
        Self {
            data: alloc::vec![0; size],
            pointers: Vec::new(),
        }
    }

    fn set(&mut self, at: usize, bytes: &[u8]) {
        self.data[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn number(&mut self, at: usize, number: u64) {
        self.set(at, &number.to_le_bytes());
    }

    fn small(&mut self, at: usize, number: u32) {
        self.set(at, &number.to_le_bytes());
    }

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

    /// Something that never happens, as times are said.
    fn never(&mut self, at: usize) {
        self.number(at, i64::MAX as u64);
    }

    unsafe fn give(self, target: *mut u64, size: *mut u32) -> u32 {
        // SAFETY: the block is that large, and every place is inside.
        unsafe {
            let block = LocalAlloc(0, self.data.len());
            if block.is_null() {
                return nt::NO_MEMORY;
            }
            block.copy_from_nonoverlapping(self.data.as_ptr(), self.data.len());
            for (at, to) in self.pointers {
                let place = block.add(at).cast::<u64>();
                place.write_unaligned(block.add(to) as u64);
            }
            *target = block as u64;
            if !size.is_null() {
                *size = self.data.len() as u32;
            }
        }
        nt::OK
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaFreeReturnBuffer(buffer: *mut u8) -> u32 {
    // SAFETY: the caller guarantees that it is one of ours.
    unsafe { LocalFree(buffer) };
    nt::OK
}

// --- The connection and the packages ---

/// There is nothing to keep of each one: `lsass.exe` looks at who asks each time.
const CONNECTED: u64 = 1;

const MSV: u32 = 0;
const KERBEROS: u32 = 2;
const NEGOTIATE: u32 = 9;
const PACKAGES: [(&str, u32); 4] = [
    ("MICROSOFT_AUTHENTICATION_PACKAGE_V1_0", MSV),
    ("NTLM", MSV),
    ("Kerberos", KERBEROS),
    ("Negotiate", NEGOTIATE),
];

/// `LSA_STRING`, with single-byte characters.
#[repr(C)]
pub struct Narrow {
    length: u16,
    most: u16,
    text: *const u8,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaConnectUntrusted(target: *mut u64) -> u32 {
    if target.is_null() {
        return nt::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = CONNECTED };
    nt::OK
}

/// Only for the system, which is who can say where somebody signs in from.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaRegisterLogonProcess(
    _name: *const Narrow,
    target: *mut u64,
    mode: *mut u32,
) -> u32 {
    if own().0 < integrity::SYSTEM {
        return nt::PRIVILEGE_NOT_HELD;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !mode.is_null() {
            *mode = 0;
        }
        LsaConnectUntrusted(target)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaDeregisterLogonProcess(_handle: u64) -> u32 {
    nt::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLookupAuthenticationPackage(
    _handle: u64,
    name: *const Narrow,
    target: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(name) = name.as_ref().filter(|name| !name.text.is_null()) else {
            return nt::INVALID_PARAMETER;
        };
        let name = core::slice::from_raw_parts(name.text, name.length.into());
        let is_it = |own: &&(&str, u32)| own.0.as_bytes().eq_ignore_ascii_case(name);
        match PACKAGES.iter().find(is_it) {
            Some((_, number)) => {
                *target = *number;
                nt::OK
            }
            None => nt::NO_SUCH_PACKAGE,
        }
    }
}

/// Of Kerberos, only its tickets, and there are none: they belong to a domain, and each program that
/// uses one keeps its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaCallAuthenticationPackage(
    _handle: u64,
    package: u32,
    request: *const u32,
    size: u32,
    answer: *mut u64,
    answer_size: *mut u32,
    status: *mut u32,
) -> u32 {
    const TICKETS: [u32; 3] = [1, 14, 20];
    const FORGET_TICKETS: u32 = 6;
    const GET_TICKET: [u32; 2] = [4, 8];
    // SAFETY: the caller guarantees it.
    unsafe {
        if !answer.is_null() {
            *answer = 0;
        }
        if !answer_size.is_null() {
            *answer_size = 0;
        }
        if request.is_null() || size < 4 {
            return nt::INVALID_PARAMETER;
        }
        let what = request.read_unaligned();
        let result = match package {
            KERBEROS if TICKETS.contains(&what) && !answer.is_null() => {
                // Which one it is, and how many.
                let mut block = Block::new(8);
                block.small(0, what);
                block.give(answer, answer_size)
            }
            KERBEROS if what == FORGET_TICKETS => nt::OK,
            KERBEROS if GET_TICKET.contains(&what) => nt::NO_LOGON_SERVERS,
            MSV | KERBEROS | NEGOTIATE => nt::NOT_SUPPORTED,
            _ => return nt::NO_SUCH_PACKAGE,
        };
        if !status.is_null() {
            *status = result;
        }
        nt::OK
    }
}

// --- Signing in ---

/// What a program gives to sign somebody in, with everything inside.
struct Given<'a> {
    data: &'a [u8],
    start: u64,
}

impl<'a> Given<'a> {
    fn small(&self, at: usize) -> Option<u32> {
        let bytes = self.data.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    }

    /// Those of a text, whose pointer is an address or a place in the block.
    fn bytes(&self, at: usize) -> Option<&'a [u8]> {
        let size = (self.small(at)? & 0xFFFF) as usize;
        let place = u64::from_le_bytes(self.data.get(at + 8..at + 16)?.try_into().ok()?);
        if size == 0 {
            return Some(&[]);
        }
        let from = place.checked_sub(self.start).unwrap_or(place);
        let from = usize::try_from(from).ok()?;
        self.data.get(from..from.checked_add(size)?)
    }

    fn text(&self, at: usize) -> Option<String> {
        let units = self.bytes(at)?.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|pair| u16::from_le_bytes(*pair)).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// What is known once somebody has signed in.
struct Signed {
    token: u64,
    profile: Block,
}

fn is_this(domain: &str) -> bool {
    matches!(domain, "" | ".") || domain.eq_ignore_ascii_case(&computer())
}

/// `MSV1_0_INTERACTIVE_LOGON`, which is the same one as that of Kerberos.
fn with_password(given: &Given, kind: u32) -> Result<Signed, u32> {
    const PROFILE: u32 = 2;
    let texts = (given.text(8), given.text(24), given.text(40));
    let (Some(domain), Some(name), Some(password)) = texts else {
        return Err(nt::INVALID_PARAMETER);
    };
    if !is_this(&domain) {
        return Err(nt::NO_LOGON_SERVERS);
    }
    let request = Parts::default().text(&name).text(&password).number(kind);
    let answer = ask(operation::SIGN_IN, request).map_err(nt_status)?;
    let mut answer = Reader(&answer);
    let token = answer.number().map_err(nt_status)?;
    let mut profile = Block::new(160);
    profile.small(0, PROFILE);
    [16, 24, 48].map(|at| profile.never(at));
    (56..136).step_by(16).for_each(|at| profile.text(at, ""));
    profile.text(136, &computer());
    Ok(Signed { token, profile })
}

/// `MSV1_0_LM20_LOGON`: with the answer to a challenge.
fn with_answer(given: &Given) -> Result<Signed, u32> {
    const PROFILE: u32 = 3;
    let parts = (
        given.text(8),
        given.text(24),
        given.data.get(56..64),
        given.bytes(64),
    );
    let (Some(domain), Some(name), Some(challenge), Some(answer)) = parts else {
        return Err(nt::INVALID_PARAMETER);
    };
    let request = Parts::default().text(&name).text(&domain).put(challenge);
    let request = request.put(answer).text("NTLM");
    let answer = ask(operation::NETWORK_SIGN_IN, request).map_err(nt_status)?;
    let mut answer = Reader(&answer);
    let token = answer.number().map_err(nt_status)?;
    let key = answer.take().map_err(nt_status)?;
    let mut profile = Block::new(104);
    profile.small(0, PROFILE);
    [8, 16].map(|at| profile.never(at));
    profile.set(28, key);
    profile.text(48, &computer());
    profile.set(64, &key[..8]);
    profile.text(72, &computer());
    profile.text(88, "");
    Ok(Signed { token, profile })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaLogonUser(
    _handle: u64,
    _origin: *const Narrow,
    kind: u32,
    package: u32,
    data: *const u8,
    size: u32,
    more_groups: *const u32,
    _source: *const u8,
    profile: *mut u64,
    profile_size: *mut u32,
    logon: *mut u64,
    token: *mut u64,
    quotas: *mut [u64; 6],
    more_status: *mut u32,
) -> u32 {
    const WITH_PASSWORD: [u32; 2] = [2, 7];
    const WITH_ANSWER: [u32; 2] = [3, 4];
    const ONLY_NAME: u32 = 12;
    if data.is_null() || token.is_null() || profile.is_null() {
        return nt::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        (*token, *profile) = (0, 0);
        if more_groups.as_ref().is_some_and(|count| *count != 0) {
            return nt::NOT_SUPPORTED;
        }
        let given = Given {
            data: core::slice::from_raw_parts(data, size as usize),
            start: data as u64,
        };
        let signed = match (package, given.small(0)) {
            (_, None) => Err(nt::INVALID_PARAMETER),
            (KERBEROS, _) => Err(nt::NO_LOGON_SERVERS),
            (MSV | NEGOTIATE, Some(what)) if WITH_PASSWORD.contains(&what) => {
                with_password(&given, kind)
            }
            (MSV, Some(what)) if WITH_ANSWER.contains(&what) => with_answer(&given),
            // Without proving who it is.
            (MSV | NEGOTIATE, Some(ONLY_NAME)) => Err(nt::NOT_SUPPORTED),
            (MSV | NEGOTIATE, _) => Err(nt::INVALID_PARAMETER),
            _ => Err(nt::NO_SUCH_PACKAGE),
        };
        let result = match signed {
            Ok(signed) => match signed.profile.give(profile, profile_size) {
                nt::OK => {
                    *token = signed.token;
                    if !logon.is_null() {
                        logon.write_unaligned(logon_of(signed.token));
                    }
                    if !quotas.is_null() {
                        quotas.write_unaligned([0; 6]);
                    }
                    nt::OK
                }
                failed => {
                    CloseHandle(signed.token);
                    failed
                }
            },
            Err(failed) => failed,
        };
        if !more_status.is_null() {
            *more_status = result;
        }
        result
    }
}

// --- Who is signed in ---

/// The session of the system, which nobody signs in to.
const OF_SYSTEM: u64 = 0x3E7;

fn signed_in() -> Result<Vec<Logon>, u32> {
    let answer = ask(operation::LOGONS, Parts::default())?;
    let mut answer = Reader(&answer);
    (0..answer.number()?)
        .map(|_| Logon::take(&mut answer))
        .collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaEnumerateLogonSessions(count: *mut u32, list: *mut u64) -> u32 {
    if count.is_null() || list.is_null() {
        return nt::INVALID_PARAMETER;
    }
    let all = match signed_in() {
        Ok(all) => all,
        Err(code) => return nt_status(code),
    };
    let numbers = all.iter().map(|one| one.number).chain([OF_SYSTEM]);
    let data: Vec<u8> = numbers.flat_map(u64::to_le_bytes).collect();
    let mut block = Block::new(data.len());
    block.set(0, &data);
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = data.len() as u32 / 8;
        block.give(list, ptr::null_mut())
    }
}

/// `SECURITY_LOGON_SESSION_DATA`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaGetLogonSessionData(session: *const u64, target: *mut u64) -> u32 {
    const SIZE: usize = 272;
    if session.is_null() || target.is_null() {
        return nt::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    let number = unsafe {
        *target = 0;
        session.read_unaligned()
    };
    let found = match number {
        OF_SYSTEM if own().0 < integrity::HIGH => return nt::ACCESS_DENIED,
        OF_SYSTEM => Some(Logon {
            number,
            user: alloc::format!("{}$", computer()),
            // S-1-5-18
            sid: alloc::vec![1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0],
            package: "NTLM".into(),
            ..Logon::default()
        }),
        _ => match signed_in() {
            Ok(all) => all.into_iter().find(|one| one.number == number),
            Err(code) => return nt_status(code),
        },
    };
    let Some(one) = found else {
        return nt::NO_SUCH_LOGON;
    };
    let computer = computer();
    let domain = if number == OF_SYSTEM {
        "WORKGROUP"
    } else {
        &computer
    };
    let mut block = Block::new(SIZE);
    block.small(0, SIZE as u32);
    block.set(4, &one.number.to_le_bytes());
    block.text(16, &one.user);
    block.text(32, domain);
    block.text(48, &one.package);
    block.small(64, one.kind);
    block.small(68, one.session);
    block.point(72, &one.sid);
    block.number(80, one.when);
    block.text(
        88,
        if one.sid.starts_with(&sid_of(0)[..24]) {
            &computer
        } else {
            ""
        },
    );
    [104, 120, 168, 184, 200, 216].map(|at| block.text(at, ""));
    block.number(144, one.when);
    [232, 240, 264].map(|at| block.never(at));
    // SAFETY: the caller guarantees it.
    unsafe { block.give(target, ptr::null_mut()) }
}

// --- Acting as whoever has been let in ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImpersonateSecurityContext(handle: *const Handle) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(context) = sign_in::context(handle) else {
            return status::UNSUPPORTED;
        };
        match sign_in::token(context) {
            Ok(token) if ImpersonateLoggedOnUser(token) != 0 => status::OK,
            Ok(_) => status::INTERNAL_ERROR,
            Err(failed) => failed,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RevertSecurityContext(_handle: *const Handle) -> u32 {
    // SAFETY: it has no requirements.
    match unsafe { RevertToSelf() } {
        0 => status::INTERNAL_ERROR,
        _ => status::OK,
    }
}

/// A copy for the program, which closes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QuerySecurityContextToken(
    handle: *const Handle,
    target: *mut u64,
) -> u32 {
    const IMPERSONATION: u32 = 2;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(context) = sign_in::context(handle).filter(|_| !target.is_null()) else {
            return status::INVALID_HANDLE;
        };
        match sign_in::token(context) {
            Ok(token) if DuplicateToken(token, IMPERSONATION, target) != 0 => status::OK,
            Ok(_) => status::INTERNAL_ERROR,
            Err(failed) => failed,
        }
    }
}

/// The password of an account of this computer, for who knows the one that it has.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeAccountPasswordW(
    _package: *const u16,
    domain: *const u16,
    name: *const u16,
    old: *const u16,
    new: *const u16,
    _is_other: u8,
    _reserved: u32,
    _output: *mut u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    let [domain, name, old, new] =
        unsafe { [domain, name, old, new].map(|one| String::from_utf16_lossy(units(one))) };
    if !is_this(&domain) {
        return status::NO_AUTHORITY;
    }
    let request = Parts::default().text(&name).text(&old).text(&new);
    match ask(operation::CHANGE_PASSWORD, request) {
        Ok(_) => status::OK,
        Err(error::WRONG_PASSWORD | error::NO_SUCH_USER) => status::LOGON_DENIED,
        Err(code) => nt_status(code),
    }
}
