//! The names of the user, the sessions and the data for logging on.

use crate::{status, units};
use alloc::string::String;
use alloc::vec::Vec;
use core::{ptr, slice};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetComputerNameW(target: *mut u16, size: *mut u32) -> i32;
    fn LocalAlloc(flags: u32, size: usize) -> *mut u8;
    fn LocalFree(block: *mut u8) -> *mut u8;
    fn SetLastError(error: u32);
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetUserNameW(target: *mut u16, size: *mut u32) -> i32;
}

const NONE_MAPPED: u32 = 1332;
const MORE_DATA: u32 = 234;

unsafe fn ask(get: unsafe extern "system" fn(*mut u16, *mut u32) -> i32) -> String {
    let mut text = [0u16; 257];
    let mut size = text.len() as u32;
    // SAFETY: the available room is stated.
    unsafe {
        get(text.as_mut_ptr(), &mut size);
        String::from_utf16_lossy(units(text.as_ptr()))
    }
}

/// `EQUIPO\usuario`. The other forms belong to a domain, which there is not.
fn name(form: i32) -> Option<String> {
    const OLD_STYLE: i32 = 2;
    if form != OLD_STYLE {
        return None;
    }
    // SAFETY: both write as far as they are told.
    let (computer, user) = unsafe { (ask(GetComputerNameW), ask(GetUserNameW)) };
    Some(alloc::format!("{computer}\\{user}"))
}

fn fail(error: u32) -> u8 {
    // SAFETY: it only changes the thread's error.
    unsafe { SetLastError(error) };
    0
}

/// The size goes in counting the null and comes out without counting it, unless it did not fit.
unsafe fn give<T: Copy + Default>(text: &[T], target: *mut T, size: *mut u32) -> u8 {
    unsafe {
        if target.is_null() || *size as usize <= text.len() {
            *size = text.len() as u32 + 1;
            return fail(MORE_DATA);
        }
        target.copy_from(text.as_ptr(), text.len());
        *target.add(text.len()) = T::default();
        *size = text.len() as u32;
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameExW(form: i32, target: *mut u16, size: *mut u32) -> u8 {
    match name(form) {
        Some(name) => unsafe { give(&name.encode_utf16().collect::<Vec<_>>(), target, size) },
        None => fail(NONE_MAPPED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameExA(form: i32, target: *mut u8, size: *mut u32) -> u8 {
    match name(form) {
        Some(name) => unsafe { give(name.as_bytes(), target, size) },
        None => fail(NONE_MAPPED),
    }
}

/// The machine, which is not in any domain either.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerObjectNameW(
    _form: i32,
    _target: *mut u16,
    _size: *mut u32,
) -> u8 {
    const NOT_IN_DOMAIN: u32 = 1355;
    fail(NOT_IN_DOMAIN)
}

#[unsafe(no_mangle)]
pub extern "system" fn TranslateNameW(
    _name: u64,
    _from: i32,
    _to: i32,
    _target: u64,
    _size: u64,
) -> u8 {
    fail(NONE_MAPPED)
}

#[unsafe(no_mangle)]
pub extern "system" fn TranslateNameA(name: u64, from: i32, to: i32, target: u64, size: u64) -> u8 {
    TranslateNameW(name, from, to, target, size)
}

/// The machine does not belong to any domain.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetComputerObjectNameA(
    form: i32,
    _target: *mut u8,
    size: *mut u32,
) -> u8 {
    // SAFETY: the caller guarantees it. The destination is not touched.
    unsafe { GetComputerObjectNameW(form, core::ptr::null_mut(), size) }
}

/// Changes to the security policies: they do not change.
#[unsafe(no_mangle)]
pub extern "system" fn LsaRegisterPolicyChangeNotification(_kind: u32, _event: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaUnregisterPolicyChangeNotification(_kind: u32, _event: u64) -> u32 {
    0
}

// --- The local security authority ---

const NO_SUCH_PACKAGE: u32 = 0xC000_00FE;

/// It can be talked to, but it has no packages.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaConnectUntrusted(target: *mut u64) -> u32 {
    unsafe { *target = 1 };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaRegisterLogonProcess(
    _name: u64,
    target: *mut u64,
    mode: *mut u32,
) -> u32 {
    unsafe {
        *target = 1;
        if !mode.is_null() {
            *mode = 0;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaDeregisterLogonProcess(_handle: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaLookupAuthenticationPackage(
    _handle: u64,
    _name: u64,
    _target: u64,
) -> u32 {
    NO_SUCH_PACKAGE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaCallAuthenticationPackage(
    _handle: u64,
    _package: u32,
    _request: u64,
    _size: u32,
    answer: *mut u64,
    answer_size: *mut u32,
    status: *mut u32,
) -> u32 {
    unsafe {
        if !answer.is_null() {
            *answer = 0;
        }
        if !answer_size.is_null() {
            *answer_size = 0;
        }
        if !status.is_null() {
            *status = NO_SUCH_PACKAGE;
        }
    }
    NO_SUCH_PACKAGE
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaLogonUser() -> u32 {
    NO_SUCH_PACKAGE
}

// --- User, domain and password together ---

/// What is behind `PSEC_WINNT_AUTH_IDENTITY_OPAQUE`: the three texts, one after another and each
/// with its null.
#[repr(C)]
struct Identity {
    version: u32,
    size: u32,
    /// In characters, without the null.
    lengths: [u32; 3],
    /// Bit by bit, which ones have been given.
    given: u32,
}

const VERSION: u32 = 0x201;
const HEADER: usize = size_of::<Identity>();

unsafe fn identity<'a>(identity: *const u8) -> Option<&'a Identity> {
    let identity = unsafe { identity.cast::<Identity>().as_ref() };
    identity.filter(|identity| identity.version == VERSION)
}

/// A text that the program frees with `SspiLocalFree`.
unsafe fn copy(data: *const u8, size: usize) -> *mut u8 {
    unsafe {
        let block = LocalAlloc(0, size);
        if !block.is_null() {
            block.copy_from(data, size);
        }
        block
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiEncodeStringsAsAuthIdentity(
    user: *const u16,
    domain: *const u16,
    password: *const u16,
    target: *mut *mut u8,
) -> u32 {
    if target.is_null() {
        return status::INVALID_TOKEN;
    }
    unsafe {
        let given = [user, domain, password];
        let texts = given.map(|text| units(text));
        let count: usize = texts.iter().map(|text| text.len() + 1).sum();
        let size = HEADER + count * 2;
        let block = LocalAlloc(0x40, size);
        if block.is_null() {
            return status::INSUFFICIENT_MEMORY;
        }
        let mark = |at: usize| (!given[at].is_null() as u32) << at;
        block.cast::<Identity>().write(Identity {
            version: VERSION,
            size: size as u32,
            lengths: texts.map(|text| text.len() as u32),
            given: mark(0) | mark(1) | mark(2),
        });
        let mut at = block.add(HEADER).cast::<u16>();
        for text in texts {
            at.copy_from(text.as_ptr(), text.len());
            at = at.add(text.len() + 1);
        }
        *target = block;
    }
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiEncodeAuthIdentityAsStrings(
    data: *const u8,
    user: *mut *mut u16,
    domain: *mut *mut u16,
    password: *mut *mut u16,
) -> u32 {
    unsafe {
        let Some(own) = identity(data) else {
            return status::INVALID_TOKEN;
        };
        let mut at = data.add(HEADER);
        for (index, target) in [user, domain, password].into_iter().enumerate() {
            let size = (own.lengths[index] as usize + 1) * 2;
            if !target.is_null() {
                *target = match own.given >> index & 1 {
                    0 => ptr::null_mut(),
                    _ => copy(at, size).cast(),
                };
            }
            at = at.add(size);
        }
    }
    status::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiZeroAuthIdentity(data: *mut u8) {
    unsafe {
        if let Some(own) = identity(data) {
            let size = own.size as usize - HEADER;
            for at in 0..size {
                // So that the compiler does not skip it.
                data.add(HEADER + at).write_volatile(0);
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiFreeAuthIdentity(data: *mut u8) {
    unsafe { LocalFree(data) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiLocalFree(data: *mut u8) {
    unsafe { LocalFree(data) };
}

unsafe fn bytes<'a>(data: *const u8) -> Option<&'a [u8]> {
    unsafe { identity(data).map(|own| slice::from_raw_parts(data, own.size as usize)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiCopyAuthIdentity(data: *const u8, target: *mut *mut u8) -> u32 {
    unsafe {
        let Some(data) = bytes(data) else {
            return status::INVALID_TOKEN;
        };
        *target = copy(data.as_ptr(), data.len());
    }
    status::OK
}

/// What it is stored with is the same as what is used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiMarshalAuthIdentity(
    data: *const u8,
    size: *mut u32,
    target: *mut *mut u8,
) -> u32 {
    unsafe {
        let Some(own) = identity(data) else {
            return status::INVALID_TOKEN;
        };
        *size = own.size;
        SspiCopyAuthIdentity(data, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiUnmarshalAuthIdentity(
    size: u32,
    data: *const u8,
    target: *mut *mut u8,
) -> u32 {
    unsafe {
        let valid = size as usize >= HEADER
            && identity(data).is_some_and(|own| {
                let count: u64 = own.lengths.iter().map(|&length| length as u64 + 1).sum();
                own.size == size && HEADER as u64 + count * 2 == size as u64
            });
        match valid {
            true => SspiCopyAuthIdentity(data, target),
            false => status::INVALID_TOKEN,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiCompareAuthIdentities(
    a: *const u8,
    b: *const u8,
    same_user: *mut u8,
    same: *mut u8,
) -> u32 {
    unsafe {
        let user = |data: *const u8| {
            let own = identity(data)?;
            let length = own.lengths[0] as usize + own.lengths[1] as usize + 1;
            Some(slice::from_raw_parts(data.add(HEADER), length * 2))
        };
        if !same_user.is_null() {
            *same_user = (user(a) == user(b)) as u8;
        }
        if !same.is_null() {
            *same = (bytes(a) == bytes(b)) as u8;
        }
    }
    status::OK
}

/// To store it in the credential store, the domain can be that of the server.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SspiPrepareForCredWrite(
    data: *const u8,
    target_name: *const u16,
    kind: *mut u32,
    name: *mut *mut u16,
    user: *mut *mut u16,
    blob: *mut *mut u8,
    size: *mut u32,
) -> u32 {
    const GENERIC: u32 = 1;
    unsafe {
        let Some(own) = identity(data) else {
            return status::INVALID_TOKEN;
        };
        let status = SspiEncodeAuthIdentityAsStrings(data, user, ptr::null_mut(), blob.cast());
        if status == status::OK {
            *kind = GENERIC;
            *size = own.lengths[2] * 2;
            let text = units(target_name);
            *name = copy(target_name.cast(), (text.len() + 1) * 2).cast();
        }
        status
    }
}
