//! What on Windows is here and in windrost is done by `kernel32`: permissions, the registry and
//! events. It is looked up when called, and its Win32 error is changed to an `NTSTATUS`.

use crate::path::units;
use crate::rtl::{RtlGetLastWin32Error, RtlSetLastWin32Error};
use alloc::vec::Vec;
use comun::nt::{ObjectAttributes, Status, UnicodeString};
use core::ffi::CStr;
use core::ptr;

const BUFFER_TOO_SMALL: Status = Status(0xC000_0023);
const NO_MORE_ENTRIES: Status = Status(0x8000_001A);

pub fn find<T: Copy>(name: &CStr) -> T {
    const { assert!(size_of::<T>() == size_of::<u64>()) };
    let address = crate::loader::from_kernel32(name);
    // SAFETY: the macro only uses it with functions, and they are declared as they are there. If
    // one were missing, the call would go to address zero and fail immediately.
    unsafe { core::mem::transmute_copy(&address) }
}

/// A function of `kernel32`, with the given form.
macro_rules! kernel32 {
    ($name:literal as fn($($kind:ty),* $(,)?) -> $result:ty) => {{
        const NAME: &core::ffi::CStr = match core::ffi::CStr::from_bytes_with_nul(concat!($name, "\0").as_bytes()) {
            Ok(name) => name,
            Err(_) => panic!(),
        };
        $crate::bridge::find::<unsafe extern "system" fn($($kind),*) -> $result>(NAME)
    }};
}

pub fn status_of(error: u32) -> Status {
    match error {
        0 => Status::SUCCESS,
        2 | 1018 => Status::OBJECT_NAME_NOT_FOUND,
        5 => Status::ACCESS_DENIED,
        6 => Status::INVALID_HANDLE,
        8 | 14 => Status::NO_MEMORY,
        38 => Status::END_OF_FILE,
        50 => Status::NOT_SUPPORTED,
        122 => BUFFER_TOO_SMALL,
        234 => Status::BUFFER_OVERFLOW,
        259 => NO_MORE_ENTRIES,
        997 => Status(0x103), // STATUS_PENDING
        1008 => Status::NO_TOKEN,
        1314 => Status::PRIVILEGE_NOT_HELD,
        1021 => Status(0xC000_0181),  // STATUS_CHILD_MUST_BE_VOLATILE
        1336 => Status(0xC000_0077),  // STATUS_INVALID_ACL
        1337 => Status(0xC000_0078),  // STATUS_INVALID_SID
        1338 => Status(0xC000_0079),  // STATUS_INVALID_SECURITY_DESCR
        1361 => Status(0xC000_00E7),  // STATUS_BAD_DESCRIPTOR_FORMAT
        14000 => Status(0xC015_0001), // STATUS_SXS_SECTION_NOT_FOUND
        14007 => Status(0xC015_0008), // STATUS_SXS_KEY_NOT_FOUND
        1344 => Status(0xC000_0099),  // STATUS_ALLOTTED_SPACE_EXCEEDED
        _ => comun::transaction::status_of(error).unwrap_or(Status::INVALID_PARAMETER),
    }
}

/// The result of a function that returns whether it succeeded. The Win32 error is left as it was,
/// which is what callers of this DLL expect.
pub fn as_status(call: impl FnOnce() -> i32) -> Status {
    let before = RtlGetLastWin32Error();
    let done = call() != 0;
    let error = RtlGetLastWin32Error();
    RtlSetLastWin32Error(before);
    match (done, error) {
        (true, _) => Status::SUCCESS,
        (false, 0) => Status::INVALID_PARAMETER,
        (false, error) => status_of(error),
    }
}

/// Those that only change name and error.
macro_rules! same {
    ($($name:ident = $old:literal($($arg:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> Status {
            as_status(|| unsafe { kernel32!($old as fn($($kind),*) -> i32)($($arg),*) })
        }
    )* };
}

/// And those that only change name.
macro_rules! renamed {
    ($($name:ident = $old:literal($($arg:ident: $kind:ty),*) -> $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> $result {
            unsafe { kernel32!($old as fn($($kind),*) -> $result)($($arg),*) }
        }
    )* };
}

/// The fixed answers: the objects and the file system classes that do not exist.
macro_rules! answers {
    ($($status:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Status {
            $status
        }
    )*)* };
}

same! {
    RtlCopySid = "CopySid"(size: u32, target: u64, sid: u64);
    RtlInitializeSid = "InitializeSid"(sid: u64, authority: u64, count: u8);
    RtlCreateAcl = "InitializeAcl"(list: u64, size: u32, revision: u32);
    RtlAddAccessAllowedAce = "AddAccessAllowedAce"(list: u64, revision: u32, rights: u32,
        sid: u64);
    RtlAddAccessAllowedAceEx = "AddAccessAllowedAceEx"(list: u64, revision: u32, flags: u32,
        rights: u32, sid: u64);
    RtlAddAccessDeniedAce = "AddAccessDeniedAce"(list: u64, revision: u32, rights: u32,
        sid: u64);
    RtlAddAccessDeniedAceEx = "AddAccessDeniedAceEx"(list: u64, revision: u32, flags: u32,
        rights: u32, sid: u64);
    RtlGetAce = "GetAce"(list: u64, index: u32, ace: u64);
    RtlDeleteAce = "DeleteAce"(list: u64, index: u32);
    RtlCreateSecurityDescriptor = "InitializeSecurityDescriptor"(descriptor: u64,
        revision: u32);
    RtlSetDaclSecurityDescriptor = "SetSecurityDescriptorDacl"(descriptor: u64, present: u8,
        list: u64, by_default: u8);
    RtlSetSaclSecurityDescriptor = "SetSecurityDescriptorSacl"(descriptor: u64, present: u8,
        list: u64, by_default: u8);
    RtlSetOwnerSecurityDescriptor = "SetSecurityDescriptorOwner"(descriptor: u64, sid: u64,
        by_default: u8);
    RtlSetGroupSecurityDescriptor = "SetSecurityDescriptorGroup"(descriptor: u64, sid: u64,
        by_default: u8);
    RtlGetControlSecurityDescriptor = "GetSecurityDescriptorControl"(descriptor: u64,
        control: u64, revision: u64);
    RtlSetControlSecurityDescriptor = "SetSecurityDescriptorControl"(descriptor: u64,
        what: u16, control: u16);
    RtlAbsoluteToSelfRelativeSD = "MakeSelfRelativeSD"(source: u64, target: u64, size: u64);
    NtAccessCheck = "AccessCheck"(descriptor: u64, token: u64, wanted: u32, mapping: u64,
        privileges: u64, size: u64, granted: u64, result: u64);
    NtOpenProcessToken = "OpenProcessToken"(process: u64, access: u32, token: u64);
    NtOpenThreadToken = "OpenThreadToken"(thread: u64, access: u32, own: u8, token: u64);
    NtQueryInformationToken = "GetTokenInformation"(token: u64, class: u32, target: u64,
        size: u32, needed: u64);
    NtSetInformationToken = "SetTokenInformation"(token: u64, class: u32, data: u64, size: u32);
    NtAllocateLocallyUniqueId = "AllocateLocallyUniqueId"(id: u64);
}

renamed! {
    RtlEqualSid = "EqualSid"(a: u64, b: u64) -> i32;
    RtlEqualPrefixSid = "EqualPrefixSid"(a: u64, b: u64) -> i32;
    RtlLengthSid = "GetLengthSid"(sid: u64) -> u32;
    RtlLengthRequiredSid = "GetSidLengthRequired"(count: u8) -> u32;
    RtlValidSid = "IsValidSid"(sid: u64) -> i32;
    RtlValidAcl = "IsValidAcl"(list: u64) -> i32;
    RtlSubAuthoritySid = "GetSidSubAuthority"(sid: u64, index: u32) -> u64;
    RtlSubAuthorityCountSid = "GetSidSubAuthorityCount"(sid: u64) -> u64;
    RtlIdentifierAuthoritySid = "GetSidIdentifierAuthority"(sid: u64) -> u64;
    RtlLengthSecurityDescriptor = "GetSecurityDescriptorLength"(descriptor: u64) -> u32;
    RtlValidSecurityDescriptor = "IsValidSecurityDescriptor"(descriptor: u64) -> i32;
    VerSetConditionMask = "VerSetConditionMask"(mask: u64, part: u32, condition: u8) -> u64;
    RtlFirstEntrySList = "RtlFirstEntrySList"(list: u64) -> u64;
    RtlInterlockedFlushSList = "InterlockedFlushSList"(list: u64) -> u64;
    RtlInterlockedPushEntrySList = "InterlockedPushEntrySList"(list: u64, entry: u64) -> u64;
    RtlInterlockedPopEntrySList = "InterlockedPopEntrySList"(list: u64) -> u64;
    RtlInterlockedPushListSListEx = "InterlockedPushListSListEx"(list: u64, first: u64,
        last: u64, count: u32) -> u64;
    RtlQueryDepthSList = "QueryDepthSList"(list: u64) -> u16;
    RtlInitializeSListHead = "InitializeSListHead"(list: u64) -> ();
    EtwEventRegister = "EventRegister"(provider: u64, callback: u64, context: u64,
        handle: u64) -> u32;
    EtwEventUnregister = "EventUnregister"(handle: u64) -> u32;
    EtwEventSetInformation = "EventSetInformation"(handle: u64, class: u32, data: u64,
        size: u32) -> u32;
    EtwEventWriteTransfer = "EventWriteTransfer"(handle: u64, event: u64, activity: u64,
        related: u64, count: u32, data: u64) -> u32;
    EtwEventWrite = "EventWrite"(handle: u64, event: u64, count: u32, data: u64) -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetProductInfo(
    major: u32,
    minor: u32,
    pack_major: u32,
    pack_minor: u32,
    target: u64,
) -> u8 {
    let get = kernel32!("GetProductInfo" as fn(u32, u32, u32, u32, u64) -> i32);
    unsafe { (get(major, minor, pack_major, pack_minor, target) != 0) as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLocalTimeToSystemTime(local: u64, target: u64) -> Status {
    let convert = kernel32!("LocalFileTimeToFileTime" as fn(u64, u64) -> i32);
    as_status(|| unsafe { convert(local, target) })
}

/// Whether it is valid as an old-style short name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsNameLegalDOS8Dot3(
    name: *const UnicodeString,
    _oem: u64,
    spaces: *mut u8,
) -> u8 {
    let check = kernel32!("CheckNameLegalDOS8Dot3W" as fn(u64, u64, u32, u64, u64) -> i32);
    let (mut has_spaces, mut is_legal) = (0_i32, 0_i32);
    unsafe {
        let name = [units(&*name), &[0]].concat();
        let (has, legal) = (&raw mut has_spaces, &raw mut is_legal);
        check(name.as_ptr() as u64, 0, 0, has as u64, legal as u64);
        if !spaces.is_null() {
            *spaces = has_spaces as u8;
        }
    }
    is_legal as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSwitchedVVI(wanted: u64, parts: u32, conditions: u64) -> Status {
    unsafe { RtlVerifyVersionInfo(wanted, parts, conditions) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlVerifyVersionInfo(
    wanted: u64,
    parts: u32,
    conditions: u64,
) -> Status {
    const REVISION_MISMATCH: Status = Status(0xC000_0059);
    const OLD_VERSION: Status = Status::INVALID_PARAMETER;
    let verify = kernel32!("VerifyVersionInfoW" as fn(u64, u32, u64) -> i32);
    match as_status(|| unsafe { verify(wanted, parts, conditions) }) {
        // ERROR_OLD_WIN_VERSION has no other equivalent.
        OLD_VERSION => REVISION_MISMATCH,
        status => status,
    }
}

/// These give the places where each thing is as bytes, and those of `kernel32`, as `BOOL`.
macro_rules! lists {
    ($($name:ident = $old:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            descriptor: u64,
            present: *mut u8,
            list: *mut u64,
            by_default: *mut u8,
        ) -> Status {
            let (mut has, mut defaulted) = (0_i32, 0_i32);
            let status = as_status(|| unsafe {
                let get = kernel32!($old as fn(u64, *mut i32, *mut u64, *mut i32) -> i32);
                get(descriptor, &mut has, list, &mut defaulted)
            });
            if status == Status::SUCCESS {
                unsafe { (*present, *by_default) = (has as u8, defaulted as u8) };
            }
            status
        }
    )* };
}

lists! {
    RtlGetDaclSecurityDescriptor = "GetSecurityDescriptorDacl";
    RtlGetSaclSecurityDescriptor = "GetSecurityDescriptorSacl";
}

macro_rules! holders {
    ($($name:ident = $old:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            descriptor: u64,
            sid: *mut u64,
            by_default: *mut u8,
        ) -> Status {
            let mut defaulted = 0_i32;
            let status = as_status(|| unsafe {
                kernel32!($old as fn(u64, *mut u64, *mut i32) -> i32)(descriptor, sid, &mut defaulted)
            });
            if status == Status::SUCCESS {
                unsafe { *by_default = defaulted as u8 };
            }
            status
        }
    )* };
}

holders! {
    RtlGetOwnerSecurityDescriptor = "GetSecurityDescriptorOwner";
    RtlGetGroupSecurityDescriptor = "GetSecurityDescriptorGroup";
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFirstFreeAce(list: u64, ace: *mut u64) -> u8 {
    let find = kernel32!("FindFirstFreeAce" as fn(u64, *mut u64) -> i32);
    unsafe { find(list, ace) as u8 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenProcessTokenEx(
    process: u64,
    access: u32,
    _attributes: u32,
    token: u64,
) -> Status {
    unsafe { NtOpenProcessToken(process, access, token) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenThreadTokenEx(
    thread: u64,
    access: u32,
    own: u8,
    _attributes: u32,
    token: u64,
) -> Status {
    unsafe { NtOpenThreadToken(thread, access, own, token) }
}

/// Only files and registry keys have their own: those of any other object are the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySecurityObject(
    object: u64,
    wanted: u32,
    target: u64,
    size: u32,
    needed: u64,
) -> Status {
    let query = kernel32!("GetKernelObjectSecurity" as fn(u64, u32, u64, u32, u64) -> i32);
    as_status(|| unsafe { query(object, wanted, target, size, needed) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetSecurityObject(
    object: u64,
    parts: u32,
    descriptor: u64,
) -> Status {
    let set = kernel32!("SetKernelObjectSecurity" as fn(u64, u32, u64) -> i32);
    as_status(|| unsafe { set(object, parts, descriptor) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertSidToUnicodeString(
    target: *mut UnicodeString,
    sid: u64,
    is_new: u8,
) -> Status {
    let mut text = ptr::null_mut();
    let status = as_status(|| unsafe {
        kernel32!("ConvertSidToStringSidW" as fn(u64, *mut *mut u16) -> i32)(sid, &mut text)
    });
    if status != Status::SUCCESS {
        return status;
    }
    unsafe {
        let result = crate::strings::give(target, crate::path::from_pointer(text), is_new);
        kernel32!("LocalFree" as fn(*mut u16) -> u64)(text);
        result
    }
}

// --- The registry ---

/// The handles of open keys are given by `kernel32`, not the kernel, and start where those of the
/// kernel do not reach.
pub fn is_key(handle: u64) -> bool {
    (0x1000_0000..0x8000_0000).contains(&handle)
}

pub fn close_key(key: u64) -> Status {
    // SAFETY: it has no requirements.
    status_of(unsafe { kernel32!("RegCloseKey" as fn(u64) -> u32)(key) })
}

const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
const USERS: u64 = 0xFFFF_FFFF_8000_0003;

/// Changes an NT path, `\Registry\Machine\…`, to a key and what follows, with its null.
pub unsafe fn locate(attributes: *const ObjectAttributes) -> Result<(u64, Vec<u16>), Status> {
    const NAME_INVALID: Status = Status(0xC000_0033);
    const SYNTAX_BAD: Status = Status(0xC000_003B);
    let (root, name) = unsafe {
        let attributes = attributes.as_ref().ok_or(Status::INVALID_PARAMETER)?;
        let name = attributes.object_name.as_ref();
        (attributes.root_directory, name.map_or(&[][..], units))
    };
    let finish = |key, rest: &[u16]| {
        let start = rest
            .iter()
            .take_while(|&&unit| unit == b'\\' as u16)
            .count();
        Ok((key, rest[start..].iter().copied().chain([0]).collect()))
    };
    if root != 0 {
        return match name.first() {
            Some(0x5C) => Err(NAME_INVALID),
            _ => finish(root, name),
        };
    }
    let starts = |prefix: &str| {
        let same = |(&unit, c): (&u16, u8)| {
            u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&c))
        };
        let is_whole = matches!(name.get(prefix.len()), None | Some(0x5C));
        name.len() >= prefix.len() && name.iter().zip(prefix.bytes()).all(same) && is_whole
    };
    for (prefix, key) in [
        (r"\Registry\Machine", LOCAL_MACHINE),
        (r"\Registry\User", USERS),
    ] {
        if starts(prefix) {
            return finish(key, &name[prefix.len()..]);
        }
    }
    match name.first() {
        Some(0x5C) => Err(Status::OBJECT_NAME_NOT_FOUND),
        _ => Err(SYNTAX_BAD),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenKeyEx(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    _options: u32,
) -> Status {
    unsafe {
        let (root, path) = match locate(attributes) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let open = kernel32!("RegOpenKeyExW" as fn(u64, *const u16, u32, u32, *mut u64) -> u32);
        status_of(open(root, path.as_ptr(), 0, access, key))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenKey(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
) -> Status {
    unsafe { NtOpenKeyEx(key, access, attributes, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateKey(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    _index: u32,
    class: *const UnicodeString,
    options: u32,
    result: *mut u32,
) -> Status {
    // SAFETY: the same requirements.
    unsafe { create_key(key, access, attributes, class, options, result, 0) }
}

/// Creates a key, in a transaction if there is one. Those that contain it have to be there.
pub unsafe fn create_key(
    key: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    class: *const UnicodeString,
    options: u32,
    result: *mut u32,
    transaction: u64,
) -> Status {
    let create = kernel32!(
        "MiOsCreateKey"
            as fn(
                u64,
                *const u16,
                *const u16,
                u32,
                u32,
                *const u64,
                *mut u64,
                *mut u32,
                u64,
            ) -> u32
    );
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let (root, path) = match locate(attributes) {
            Ok(found) => found,
            Err(status) => return status,
        };
        let class = terminated(class);
        // `SECURITY_ATTRIBUTES`, with the descriptor for the new one.
        let security = [24, (*attributes).security_descriptor, 0];
        let (path, class, security) = (path.as_ptr(), class.as_ptr(), security.as_ptr());
        status_of(create(
            root,
            path,
            class,
            options,
            access,
            security,
            key,
            result,
            transaction,
        ))
    }
}

/// The text of a name with its null.
pub unsafe fn terminated(name: *const UnicodeString) -> Vec<u16> {
    let name = unsafe { name.as_ref() }.map_or(&[][..], units);
    name.iter().copied().chain([0]).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeleteKey(key: u64) -> Status {
    let delete = kernel32!("RegDeleteKeyW" as fn(u64, *const u16) -> u32);
    // SAFETY: the path, empty, is that of the key itself.
    status_of(unsafe { delete(key, [0].as_ptr()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDeleteValueKey(key: u64, name: *const UnicodeString) -> Status {
    let delete = kernel32!("RegDeleteValueW" as fn(u64, *const u16) -> u32);
    unsafe { status_of(delete(key, terminated(name).as_ptr())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRenameKey(key: u64, name: *const UnicodeString) -> Status {
    let rename = kernel32!("RegRenameKey" as fn(u64, *const u16, *const u16) -> u32);
    match unsafe { rename(key, ptr::null(), terminated(name).as_ptr()) } {
        1 => Status(0xC000_0002), // STATUS_NOT_IMPLEMENTED
        error => status_of(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtFlushKey(key: u64) -> Status {
    status_of(unsafe { kernel32!("RegFlushKey" as fn(u64) -> u32)(key) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetValueKey(
    key: u64,
    name: *const UnicodeString,
    _index: u32,
    kind: u32,
    data: *const u8,
    size: u32,
) -> Status {
    let set = kernel32!("RegSetValueExW" as fn(u64, *const u16, u32, u32, *const u8, u32) -> u32);
    unsafe { status_of(set(key, terminated(name).as_ptr(), 0, kind, data, size)) }
}

/// Copies the whole answer, or what fits if at least the header does.
unsafe fn answer(
    all: &[u8],
    header: usize,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    let size = size as usize;
    unsafe {
        *needed = all.len() as u32;
        if target.is_null() || size < header {
            return BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(all.as_ptr(), all.len().min(size));
    }
    if size < all.len() {
        Status::BUFFER_OVERFLOW
    } else {
        Status::SUCCESS
    }
}

/// `KEY_VALUE_…_INFORMATION`, depending on the class.
unsafe fn describe_value(
    name: &[u16],
    kind: u32,
    data: &[u8],
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const FULL: u32 = 1;
    const PARTIAL: u32 = 2;
    let name: Vec<u8> = name.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let (header, numbers, parts): (usize, Vec<u32>, [&[u8]; 2]) = match class {
        BASIC => (12, [0, kind, name.len() as u32].to_vec(), [&name, &[]]),
        FULL => {
            let start = (20 + name.len()).next_multiple_of(8) as u32;
            let numbers = [0, kind, start, data.len() as u32, name.len() as u32];
            (20, numbers.to_vec(), [&name, data])
        }
        PARTIAL => (12, [0, kind, data.len() as u32].to_vec(), [&[], data]),
        _ => return Status::INVALID_PARAMETER,
    };
    let mut all: Vec<u8> = numbers
        .iter()
        .flat_map(|number| number.to_le_bytes())
        .collect();
    all.extend_from_slice(parts[0]);
    if class == FULL {
        all.resize(all.len().next_multiple_of(8), 0);
    }
    all.extend_from_slice(parts[1]);
    unsafe { answer(&all, header, target, size, needed) }
}

/// Repeats the read until it fits: it can grow between one and the next.
fn read_all(mut read: impl FnMut(*mut u8, *mut u32) -> u32) -> Result<Vec<u8>, Status> {
    const MORE_DATA: u32 = 234;
    let mut data = alloc::vec![0; 512];
    loop {
        let mut size = data.len() as u32;
        match read(data.as_mut_ptr(), &mut size) {
            0 => {
                data.truncate(size as usize);
                return Ok(data);
            }
            MORE_DATA => data.resize((size as usize).max(data.len() * 2), 0),
            error => return Err(status_of(error)),
        }
    }
}

/// The type and the data of a value.
pub unsafe fn read_value(key: u64, name: *const UnicodeString) -> Result<(u32, Vec<u8>), Status> {
    let query = kernel32!(
        "RegQueryValueExW" as fn(u64, *const u16, u64, *mut u32, *mut u8, *mut u32) -> u32
    );
    let name = unsafe { terminated(name) };
    let mut kind = 0;
    let data =
        read_all(|data, size| unsafe { query(key, name.as_ptr(), 0, &mut kind, data, size) })?;
    Ok((kind, data))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryValueKey(
    key: u64,
    name: *const UnicodeString,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    unsafe {
        match read_value(key, name) {
            Ok((kind, data)) => {
                let name = name.as_ref().map_or(&[][..], units);
                describe_value(name, kind, &data, class, target, size, needed)
            }
            Err(status) => status,
        }
    }
}

/// The longest a name can be, with the null.
const LONGEST_NAME: usize = 16384;

/// One of the values of a key, by its position.
pub fn value_at(key: u64, index: u32) -> Result<(Vec<u16>, u32, Vec<u8>), Status> {
    let next = kernel32!(
        "RegEnumValueW"
            as fn(u64, u32, *mut u16, *mut u32, u64, *mut u32, *mut u8, *mut u32) -> u32
    );
    let mut name = alloc::vec![0; LONGEST_NAME];
    let (mut length, mut kind) = (0, 0);
    let place = name.as_mut_ptr();
    let data = read_all(|data, size| {
        length = LONGEST_NAME as u32;
        // SAFETY: the sizes are those of the blocks.
        unsafe { next(key, index, place, &mut length, 0, &mut kind, data, size) }
    })?;
    name.truncate(length as usize);
    Ok((name, kind, data))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtEnumerateValueKey(
    key: u64,
    index: u32,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    match value_at(key, index) {
        Ok((name, kind, data)) => unsafe {
            describe_value(&name, kind, &data, class, target, size, needed)
        },
        Err(status) => status,
    }
}

/// The whole name of a key: `\REGISTRY\MACHINE\…`.
pub fn key_name(key: u64) -> Result<Vec<u16>, Status> {
    let ask = kernel32!("MiOsNameOfKey" as fn(u64, *mut u16, *mut u32) -> u32);
    let mut name = alloc::vec![0; 1024];
    loop {
        let mut length = name.len() as u32;
        // SAFETY: the size is that of the block.
        match unsafe { ask(key, name.as_mut_ptr(), &mut length) } {
            0 => {
                name.truncate(length as usize);
                return Ok(name);
            }
            234 => name.resize(length as usize, 0),
            error => return Err(status_of(error)),
        }
    }
}

/// `KEY_…_INFORMATION`, depending on the class.
unsafe fn describe_key(
    key: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const NODE: u32 = 1;
    const FULL: u32 = 2;
    const NAME: u32 = 3;
    const CACHED: u32 = 4;
    const FLAGS: u32 = 5;
    const VIRTUALIZATION: u32 = 6;
    const HANDLE_TAGS: u32 = 7;
    let query = kernel32!(
        "RegQueryInfoKeyW"
            as fn(
                u64,
                *mut u16,
                *mut u32,
                u64,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut u32,
                u64,
                *mut i64,
            ) -> u32
    );
    if class > HANDLE_TAGS {
        return Status::INVALID_PARAMETER;
    }
    let whole = match key_name(key) {
        Ok(name) => name,
        Err(status) => return status,
    };
    let bytes =
        |text: &[u16]| -> Vec<u8> { text.iter().flat_map(|unit| unit.to_le_bytes()).collect() };
    let start = whole.iter().rposition(|&unit| unit == b'\\' as u16);
    let name = bytes(&whole[start.map_or(0, |at| at + 1)..]);
    let (mut n, mut written) = ([0_u32; 6], 0_i64);
    let mut text = alloc::vec![0; LONGEST_NAME];
    let mut length = text.len() as u32;
    // Those of the whole name and the marks are given to anyone who has opened it.
    if class <= CACHED && class != NAME {
        let place = text.as_mut_ptr();
        let [children, child, longest, values, value, data] = &mut n;
        // SAFETY: the pointers are valid during the call.
        let error = unsafe {
            query(
                key,
                place,
                &mut length,
                0,
                children,
                child,
                longest,
                values,
                value,
                data,
                0,
                &mut written,
            )
        };
        if error != 0 {
            return status_of(error);
        }
    }
    let own = bytes(&text[..length as usize]);
    let [children, child, longest, values, value, data] = n;
    let (child, longest, value) = (child * 2, longest * 2, value * 2);
    let length = name.len() as u32;
    // Where the class is, or that there is none.
    let class_at = |start: u32| if own.is_empty() { u32::MAX } else { start };
    let own_length = own.len() as u32;
    let (numbers, texts): (Vec<u32>, [&[u8]; 2]) = match class {
        BASIC => (alloc::vec![0, length], [&name, &[]]),
        NODE => {
            let at = class_at(24 + length);
            (alloc::vec![0, at, own_length, length], [&name, &own])
        }
        FULL => {
            let at = class_at(44);
            let numbers = [
                0, at, own_length, children, child, longest, values, value, data,
            ];
            (numbers.to_vec(), [&own, &[]])
        }
        NAME => {
            let mut all = (whole.len() as u32 * 2).to_le_bytes().to_vec();
            all.extend(bytes(&whole));
            return unsafe { answer(&all, 4, target, size, needed) };
        }
        CACHED => (
            alloc::vec![0, children, child, values, value, data, length],
            [&name, &[]],
        ),
        // None of these marks exist here.
        FLAGS => return unsafe { answer(&[0; 12], 12, target, size, needed) },
        VIRTUALIZATION | HANDLE_TAGS => {
            return unsafe { answer(&[0; 4], 4, target, size, needed) };
        }
        _ => return Status::INVALID_PARAMETER,
    };
    let mut all = written.to_le_bytes().to_vec();
    all.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
    let header = all.len();
    all.extend(texts[0]);
    all.extend(texts[1]);
    unsafe { answer(&all, header, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtEnumerateKey(
    key: u64,
    index: u32,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    const BASIC: u32 = 0;
    const MAXIMUM_ALLOWED: u32 = 0x200_0000;
    let next = kernel32!(
        "RegEnumKeyExW" as fn(u64, u32, *mut u16, *mut u32, u64, u64, u64, *mut i64) -> u32
    );
    let (mut name, mut length, mut written) = ([0; 257], 257, 0);
    let place = name.as_mut_ptr();
    let error = unsafe { next(key, index, place, &mut length, 0, 0, 0, &mut written) };
    if error != 0 {
        return status_of(error);
    }
    if class != BASIC {
        let open = kernel32!("RegOpenKeyExW" as fn(u64, *const u16, u32, u32, *mut u64) -> u32);
        let mut child = 0;
        unsafe {
            let error = open(key, name.as_ptr(), 0, MAXIMUM_ALLOWED, &mut child);
            if error != 0 {
                return status_of(error);
            }
            let status = describe_key(child, class, target, size, needed);
            close_key(child);
            return status;
        }
    }
    let mut all = written.to_le_bytes().to_vec();
    all.extend([0; 4]);
    all.extend((length * 2).to_le_bytes());
    let name = &name[..length as usize];
    all.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
    unsafe { answer(&all, 16, target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryKey(
    key: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Status {
    // SAFETY: the same requirements.
    unsafe { describe_key(key, class, target, size, needed) }
}

/// The identifier of the user of this process.
pub fn own_user() -> Result<Vec<u8>, Status> {
    user_of(u64::MAX)
}

pub fn user_of(process: u64) -> Result<Vec<u8>, Status> {
    const TOKEN_USER: u32 = 1;
    let mut token = 0_u64;
    // The address of the identifier goes at the beginning, followed by the identifier itself.
    let (mut user, mut size) = ([0_u64; 32], 0_u32);
    // SAFETY: the pointers are valid during each call, and an identifier says how long it is.
    unsafe {
        NtOpenProcessToken(process, 8, &raw mut token as u64).ok()?;
        let (to, length) = (user.as_mut_ptr() as u64, size_of_val(&user) as u32);
        let status = NtQueryInformationToken(token, TOKEN_USER, to, length, &raw mut size as u64);
        crate::syscalls::NtClose(token);
        status.ok()?;
        let sid = user[0] as *const u8;
        Ok(core::slice::from_raw_parts(sid, 8 + 4 * *sid.add(1) as usize).to_vec())
    }
}

/// `\REGISTRY\USER\S-1-5-…`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFormatCurrentUserKeyPath(target: *mut UnicodeString) -> Status {
    let user = match own_user() {
        Ok(user) => user,
        Err(status) => return status,
    };
    let mut name = crate::strings::EMPTY;
    unsafe {
        let status = RtlConvertSidToUnicodeString(&mut name, user.as_ptr() as u64, 1);
        if status != Status::SUCCESS {
            return status;
        }
        let path: Vec<u16> = r"\REGISTRY\USER\".encode_utf16().collect();
        let path = [&path, units(&name)].concat();
        crate::rtl::RtlFreeUnicodeString(&mut name);
        crate::strings::give(target, &path, 1)
    }
}
