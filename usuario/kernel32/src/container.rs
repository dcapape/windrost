//! Confined programs (`AppContainer`), which only reach what says that they can: their folder, those
//! of the system and what their capabilities allow. The kernel is the one that confines them; here
//! are their profiles, of `userenv`, and what the credentials say of them.

use crate::file::{CreateDirectoryW, DeleteFileW, RemoveDirectoryW};
use crate::native::NtTokenControl;
use crate::registry::{RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW};
use crate::security::ConvertSidToStringSidW;
use crate::service::{Parts, Reader};
use crate::text::{pointer, wide};
use crate::{Bool, FALSE, GetLastError, TRUE, check, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use comun::access::Confined;
use comun::nt::Status;
use comun::nt::token::{self as operation, Confinement};
use core::ptr;
use sha2::{Digest, Sha256};

const S_OK: u32 = 0;
const E_INVALIDARG: u32 = 0x8007_0057;
const CURRENT_USER: u64 = 0x8000_0001;
const PLACE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings\";
const MONIKER: &str = "Moniker";

/// `HRESULT_FROM_WIN32`.
fn as_result(code: u32) -> u32 {
    match code {
        0 => S_OK,
        code => 0x8007_0000 | code & 0xFFFF,
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// --- What the credentials say ---

/// `SECURITY_CAPABILITIES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Capabilities {
    package: u64,
    list: u64,
    count: u32,
    _reserved: u32,
}

/// What a token is confined to, to be read with `Confined`. Empty if it is not.
pub fn data_of(token: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let mut size = data.len() as u32;
        let (to, length) = (data.as_mut_ptr() as u64, &raw mut size as u64);
        // SAFETY: there is as much room as it is told.
        match unsafe { NtTokenControl(operation::CONFINED, token, to, length) } {
            Status::BUFFER_TOO_SMALL if size as usize > data.len() => {
                data.resize(size as usize, 0);
            }
            status if check(status) == FALSE => return None,
            _ => {
                data.truncate(size as usize);
                return Some(data);
            }
        }
    }
}

/// Only in windrost, for `ws2_32.dll`: asks the DNS servers through `services.exe`, if this program
/// is confined. It returns an error of Winsock, or -1 if it is not and can ask by itself.
///
/// # Safety
///
/// What there is and what fits have to be stated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosAskNames(
    question: *const u8,
    length: usize,
    target: *mut u8,
    room: usize,
    size: *mut usize,
) -> i32 {
    const NOT_CONFINED: i32 = -1;
    const NO_RECOVERY: i32 = 11003;
    /// Ten seconds, if the service is being opened.
    const TRIES: u32 = 2000;
    const NOT_ALLOWED: i32 = 10013;
    if data_of(operation::OF_PROCESS).is_none_or(|data| data.is_empty()) {
        return NOT_CONFINED;
    }
    // SAFETY: the caller guarantees it.
    let question = unsafe { core::slice::from_raw_parts(question, length) };
    let request = Parts::default().put(question);
    let answer = match crate::service::ask_soon(comun::keeper::NAMES, TRIES, request) {
        Ok(answer) => answer,
        Err(error::ACCESS_DENIED) => return NOT_ALLOWED,
        Err(_) => return NO_RECOVERY,
    };
    let mut answer = Reader(&answer);
    let (Ok(error), Ok(data)) = (answer.number(), answer.take()) else {
        return NO_RECOVERY;
    };
    if data.len() > room {
        return NO_RECOVERY;
    }
    // SAFETY: it fits.
    unsafe {
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        *size = data.len();
    }
    error as i32
}

/// The credentials of a program that is going to be confined, made out of `token` or, if it is
/// zero, of those of this process.
pub unsafe fn confine(token: u64, wanted: &Capabilities, is_less: bool) -> Option<u64> {
    let token = if token == 0 {
        operation::OF_PROCESS
    } else {
        token
    };
    let request = Confinement {
        package: wanted.package,
        capabilities: wanted.list,
        capability_count: wanted.count,
        is_less: is_less.into(),
        handles: 0,
        handle_count: 0,
        access: 0,
    };
    let mut new = 0_u64;
    let (request, target) = (&raw const request as u64, &raw mut new as u64);
    // SAFETY: the caller guarantees what the lists point to.
    let status = unsafe { NtTokenControl(operation::CONFINE, token, request, target) };
    (check(status) != FALSE).then_some(new)
}

const IS_CONTAINER: u32 = 29;
const CAPABILITIES: u32 = 30;
const PACKAGE: u32 = 31;
const NUMBER: u32 = 32;
const IS_LESS: u32 = 46;

/// What `GetTokenInformation` answers to the classes about this. `at` is where it will end up.
pub fn information(token: u64, class: u32, at: u64) -> Option<Option<Vec<u8>>> {
    if !matches!(class, IS_CONTAINER..=NUMBER | IS_LESS) {
        return None;
    }
    let Some(data) = data_of(token) else {
        return Some(None);
    };
    let what = Confined(&data);
    Some(Some(match class {
        IS_CONTAINER => u32::from(!data.is_empty()).to_le_bytes().to_vec(),
        IS_LESS => u32::from(what.is_less()).to_le_bytes().to_vec(),
        NUMBER => what.number().to_le_bytes().to_vec(),
        PACKAGE if data.is_empty() => 0_u64.to_le_bytes().to_vec(),
        PACKAGE => [&(at + 8).to_le_bytes(), what.package()].concat(),
        CAPABILITIES => {
            // How many, a pointer and some options for each one, and the identifiers behind.
            let count = what.capabilities().count() as u64;
            let mut list = count.to_le_bytes().to_vec();
            let mut next = at + 8 + 16 * count;
            for (who, options) in what.capabilities() {
                list.extend(next.to_le_bytes());
                list.extend(u64::from(options).to_le_bytes());
                next += who.len() as u64;
            }
            what.capabilities().for_each(|(who, _)| list.extend(who));
            list
        }
        _ => return None,
    }))
}

/// Whoever is not confined can do everything that a capability lets.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenCapability(
    token: u64,
    capability: *const u8,
    has_it: *mut Bool,
) -> Bool {
    if capability.is_null() || has_it.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let token = if token == 0 { operation::IN_USE } else { token };
    let Some(data) = data_of(token) else {
        return FALSE;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let who = crate::security::bytes(capability);
        *has_it = (data.is_empty() || Confined(&data).can(who)) as Bool;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenMembershipEx(
    token: u64,
    sid: *const u8,
    flags: u32,
    member: *mut Bool,
) -> Bool {
    /// `CTMF_INCLUDE_APPCONTAINER`: what is of its package or its capabilities also counts.
    const WITH_CONTAINER: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        if crate::security::CheckTokenMembership(token, sid, member) == FALSE {
            return FALSE;
        }
        if flags & WITH_CONTAINER != 0 && *member == FALSE {
            let token = if token == 0 { operation::IN_USE } else { token };
            let Some(data) = data_of(token) else {
                return FALSE;
            };
            let is_it = !data.is_empty() && Confined(&data).is(crate::security::bytes(sid));
            *member = is_it as Bool;
        }
    }
    TRUE
}

/// The first rule of a list that is about a package or a capability.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAppContainerAce(
    list: *const u8,
    start: u32,
    target: *mut *const u8,
    index: *mut u32,
) -> Bool {
    const NOT_FOUND: u32 = 1168;
    const AUTHORITY: [u8; 6] = [0, 0, 0, 0, 0, 15];
    if list.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees that it is a list, with all of its rules.
    unsafe {
        let count = u32::from(list.add(4).cast::<u16>().read_unaligned());
        let mut rule = list.add(comun::access::LIST);
        for at in 0..count {
            let is_simple = matches!(*rule, comun::access::ALLOW | comun::access::DENY);
            let authority = rule.add(comun::access::RULE + 2).cast::<[u8; 6]>();
            if at >= start && is_simple && authority.read() == AUTHORITY {
                *target = rule;
                if !index.is_null() {
                    *index = at;
                }
                return TRUE;
            }
            rule = rule.add(rule.add(2).cast::<u16>().read_unaligned().into());
        }
    }
    fail(NOT_FOUND)
}

// --- Profiles ---

/// `S-1-15-2-…`, which comes out of the name.
fn package_of(name: &[u16]) -> Vec<u8> {
    let mut summary = Sha256::new();
    for unit in String::from_utf16_lossy(name).to_lowercase().encode_utf16() {
        summary.update(unit.to_le_bytes());
    }
    let mut sid = alloc::vec![1, 8, 0, 0, 0, 0, 0, 15, 2, 0, 0, 0];
    sid.extend_from_slice(&summary.finalize()[..28]);
    sid
}

fn is_name(name: &[u16]) -> bool {
    const LONGEST: usize = 64;
    let is_plain = |&unit: &u16| {
        u8::try_from(unit).is_ok_and(|unit| unit.is_ascii_alphanumeric() || b"-_. ".contains(&unit))
    };
    !name.is_empty() && name.len() <= LONGEST && name.iter().all(is_plain)
        // They would be other folders.
        && name.iter().any(|&unit| unit != b'.' as u16)
}

unsafe fn given(name: *const u16) -> Option<Vec<u16>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees that it ends in a null.
    let name = unsafe { wide(name) }.to_vec();
    is_name(&name).then_some(name)
}

/// A copy that `FreeSid` releases.
unsafe fn give(sid: &[u8], target: *mut *mut u8) -> u32 {
    let block = crate::memory::LocalAlloc(0, sid.len());
    if block.is_null() {
        return as_result(GetLastError());
    }
    // SAFETY: there is room, and the caller guarantees the target.
    unsafe {
        block.copy_from_nonoverlapping(sid.as_ptr(), sid.len());
        *target = block;
    }
    S_OK
}

fn text_of(sid: &[u8]) -> String {
    let mut text = ptr::null_mut();
    // SAFETY: the identifier is whole, and the text is of whoever asks for it.
    unsafe {
        if ConvertSidToStringSidW(sid.as_ptr(), &mut text) == FALSE {
            return String::new();
        }
        let copy = String::from_utf16_lossy(wide(text));
        crate::memory::LocalFree(text.cast());
        copy
    }
}

fn packages_folder() -> Vec<u16> {
    let folder = units(r"C:\Users\usuario\AppData\Local\Packages");
    folder[..folder.len() - 1].to_vec()
}

/// The folder of a profile, and the one inside where the program writes. In small letters, as in Windows.
fn folders_of(name: &[u16]) -> [Vec<u16>; 2] {
    let bar = [b'\\' as u16];
    let name = String::from_utf16_lossy(name).to_lowercase();
    let name: Vec<u16> = name.encode_utf16().collect();
    let own = [&packages_folder()[..], &bar, &name].concat();
    let inside = [&own[..], &bar, &[b'A' as u16, b'C' as u16]].concat();
    [own, inside]
}

/// The folder of the program with that package, if it has a profile.
pub fn folder_of(package: &[u8]) -> Option<Vec<u16>> {
    const ONLY_TEXT: u32 = 2;
    let place = units(&(String::from(PLACE) + &text_of(package)));
    let mut name = [0_u16; 65];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: there is as much room as it is told.
    let status = unsafe {
        RegGetValueW(
            CURRENT_USER,
            place.as_ptr(),
            units(MONIKER).as_ptr(),
            ONLY_TEXT,
            ptr::null_mut(),
            name.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = name.iter().position(|&unit| unit == 0)?;
    (status == 0 && is_name(&name[..end])).then(|| folders_of(&name[..end])[1].clone())
}

/// Makes a folder. That it was already there is not a mistake.
fn make(path: &[u16]) -> Result<(), u32> {
    const ALREADY_EXISTS: u32 = 183;
    // SAFETY: the path ends in a null.
    match unsafe { CreateDirectoryW(pointer(&[path, &[0]].concat()), ptr::null()) } {
        FALSE if GetLastError() != ALREADY_EXISTS => Err(GetLastError()),
        _ => Ok(()),
    }
}

/// Deletes a folder with everything there is inside. Links are deleted, not followed.
fn remove(path: &[u16]) -> Result<(), u32> {
    const FOLDER: u32 = 0x10;
    const LINK: u32 = 0x400;
    let whole = [path, &[0]].concat();
    let all = [path, &units(r"\*")].concat();
    // SAFETY: the paths end in a null, and there is room for the answer.
    unsafe {
        let mut data: crate::search::FindData<u16> = core::mem::zeroed();
        let search = crate::search::FindFirstFileW(all.as_ptr(), &mut data);
        if search == crate::INVALID_HANDLE {
            return match GetLastError() {
                error::FILE_NOT_FOUND | error::PATH_NOT_FOUND => Ok(()),
                code => Err(code),
            };
        }
        let mut result = Ok(());
        loop {
            let (attributes, name) = data.what();
            if name != [b'.' as u16] && name != [b'.' as u16; 2] {
                let inner = [path, &[b'\\' as u16], name].concat();
                let ended = [&inner[..], &[0]].concat();
                result = match attributes & (FOLDER | LINK) {
                    FOLDER => remove(&inner),
                    kind => match kind & FOLDER {
                        0 => DeleteFileW(ended.as_ptr()),
                        _ => RemoveDirectoryW(ended.as_ptr()),
                    }
                    .ne(&FALSE)
                    .then_some(())
                    .ok_or_else(|| GetLastError()),
                };
            }
            if result.is_err() || crate::search::FindNextFileW(search, &mut data) == FALSE {
                break;
            }
        }
        crate::search::FindClose(search);
        result?;
        match RemoveDirectoryW(whole.as_ptr()) {
            FALSE => Err(GetLastError()),
            _ => Ok(()),
        }
    }
}

/// Lets a package use its folder, and a program of low integrity write in it.
fn let_in(folder: &[u16], package: &[u8]) -> Result<(), u32> {
    /// The list, without what the folder above gives, and the level.
    const PARTS: u32 = 4 | 0x10 | 0x8000_0000;
    let user = crate::security::USER_TEXT;
    let package = text_of(package);
    let rules = alloc::format!(
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{user})(A;OICI;FA;;;{package})\
         S:(ML;OICI;NW;;;LW)"
    );
    let mut descriptor = ptr::null_mut();
    // SAFETY: the texts end in a null, and the descriptor is of whoever asks for it.
    unsafe {
        let convert = crate::descriptor::ConvertStringSecurityDescriptorToSecurityDescriptorW;
        if convert(units(&rules).as_ptr(), 1, &mut descriptor, ptr::null_mut()) == FALSE {
            return Err(GetLastError());
        }
        let path = [folder, &[0]].concat();
        let done = crate::permissions::SetFileSecurityW(path.as_ptr(), PARTS, descriptor);
        let code = GetLastError();
        crate::memory::LocalFree(descriptor);
        match done {
            FALSE => Err(code),
            _ => Ok(()),
        }
    }
}

fn write_down(package: &[u8], name: &[u16], shown: &[u16], about: &[u16]) -> Result<(), u32> {
    const EVERYTHING: u32 = 0xF_003F;
    const TEXT: u32 = 1;
    let place = units(&(String::from(PLACE) + &text_of(package)));
    let mut key = 0;
    // SAFETY: the texts end in a null, and the key is closed.
    unsafe {
        let status = RegCreateKeyExW(
            CURRENT_USER,
            place.as_ptr(),
            0,
            ptr::null(),
            0,
            EVERYTHING,
            0,
            &mut key,
            ptr::null_mut(),
        );
        if status != 0 {
            return Err(status);
        }
        let values = [
            (MONIKER, name),
            ("DisplayName", shown),
            ("Description", about),
        ];
        let mut statuses = values.iter().map(|(which, text)| {
            let text = [text, &[0][..]].concat();
            let size = size_of_val(&text[..]) as u32;
            RegSetValueExW(
                key,
                units(which).as_ptr(),
                0,
                TEXT,
                text.as_ptr().cast(),
                size,
            )
        });
        let wrong = statuses.find(|&status| status != 0);
        RegCloseKey(key);
        wrong.map_or(Ok(()), Err)
    }
}

/// The capabilities are not kept: they are said again when each program is opened.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAppContainerProfile(
    name: *const u16,
    shown: *const u16,
    about: *const u16,
    _capabilities: u64,
    _count: u32,
    target: *mut *mut u8,
) -> u32 {
    const ALREADY_EXISTS: u32 = 183;
    // SAFETY: the caller guarantees that they end in a null.
    let texts = unsafe {
        let text = |text: *const u16| (!text.is_null()).then(|| wide(text).to_vec());
        (given(name), text(shown), text(about))
    };
    let (Some(name), Some(shown), Some(about)) = texts else {
        return E_INVALIDARG;
    };
    if target.is_null() || shown.is_empty() || about.is_empty() {
        return E_INVALIDARG;
    }
    let package = package_of(&name);
    if folder_of(&package).is_some() {
        return as_result(ALREADY_EXISTS);
    }
    let [own, inside] = folders_of(&name);
    let made = make(&packages_folder())
        .and_then(|()| make(&own))
        .and_then(|()| let_in(&own, &package))
        .and_then(|()| make(&inside))
        .and_then(|()| make(&[&inside[..], &units(r"\Temp")[..5]].concat()))
        .and_then(|()| write_down(&package, &name, &shown, &about));
    match made {
        Ok(()) => unsafe { give(&package, target) },
        Err(code) => as_result(code),
    }
}

/// If it was not there, there is nothing to do.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteAppContainerProfile(name: *const u16) -> u32 {
    // SAFETY: the caller guarantees it.
    let Some(name) = (unsafe { given(name) }) else {
        return E_INVALIDARG;
    };
    let package = package_of(&name);
    if folder_of(&package).is_none() {
        return S_OK;
    }
    if let Err(code) = remove(&folders_of(&name)[0]) {
        return as_result(code);
    }
    let place = units(&(String::from(PLACE) + &text_of(&package)));
    // SAFETY: the text ends in a null.
    as_result(unsafe { RegDeleteTreeW(CURRENT_USER, place.as_ptr()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeriveAppContainerSidFromAppContainerName(
    name: *const u16,
    target: *mut *mut u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    match unsafe { given(name) } {
        Some(name) if !target.is_null() => unsafe { give(&package_of(&name), target) },
        _ => E_INVALIDARG,
    }
}

/// The path is released with `CoTaskMemFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAppContainerFolderPath(
    sid: *const u16,
    target: *mut *mut u16,
) -> u32 {
    if sid.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let mut package = ptr::null_mut();
    // SAFETY: the caller guarantees that it ends in a null, and the copy is of whoever asks for it.
    unsafe {
        *target = ptr::null_mut();
        if crate::descriptor::ConvertStringSidToSidW(sid, &mut package) == FALSE {
            return as_result(GetLastError());
        }
        let folder = folder_of(crate::security::bytes(package));
        crate::memory::LocalFree(package);
        let Some(mut folder) = folder else {
            return as_result(error::FILE_NOT_FOUND);
        };
        folder.push(0);
        let heap = comun::user::process_heap();
        let block: *mut u16 = crate::memory::HeapAlloc(heap, 0, size_of_val(&folder[..])).cast();
        if block.is_null() {
            return as_result(error::NOT_ENOUGH_MEMORY);
        }
        block.copy_from_nonoverlapping(folder.as_ptr(), folder.len());
        *target = block;
    }
    S_OK
}
