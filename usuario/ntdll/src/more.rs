//! Small functions that other DLLs of Windows use from this one and that programs also call.

use crate::bridge::{as_status, status_of};
use crate::path::{from_pointer, units};
use crate::rtl::RtlSetLastWin32Error;
use crate::strings::upper;
use crate::sync::CriticalSection;
use crate::syscalls::{
    NtContinue, NtControlPhysicalPages, NtMapViewOfSection, NtQueueApcThread, NtUnmapViewOfSection,
};
use crate::teb;
use alloc::boxed::Box;
use comun::nt::memory::physical;
use comun::nt::{
    ClientId, CompletionPacket, Context, IoStatus, ObjectAttributes, Status, Teb, UnicodeString,
};
use core::ptr;

const THIS_PROCESS: u64 = u64::MAX;
const THIS_THREAD: u64 = u64::MAX - 1;

// --- Memory ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMoveMemory(target: *mut u8, source: *const u8, size: usize) {
    unsafe { target.copy_from(source, size) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyMemory(target: *mut u8, source: *const u8, size: usize) {
    unsafe { target.copy_from(source, size) };
}

/// Without going through the cache is only faster, not different.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyMemoryNonTemporal(
    target: *mut u8,
    source: *const u8,
    size: usize,
) {
    unsafe { target.copy_from(source, size) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlZeroMemory(target: *mut u8, size: usize) {
    unsafe { target.write_bytes(0, size) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFillMemoryUlong(target: *mut u32, size: usize, value: u32) {
    for at in 0..size / 4 {
        unsafe { target.add(at).write_unaligned(value) };
    }
}

// --- Texts ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEraseUnicodeString(target: *mut UnicodeString) {
    unsafe {
        let target = &mut *target;
        if !target.buffer.is_null() {
            let units = target.maximum_length as usize / 2;
            target.buffer.write_bytes(0, units);
            target.length = 0;
        }
    }
}

/// In the given base, with letters in uppercase. The null is only written if it fits.
unsafe fn digits(mut value: u64, base: u32, room: i32, target: *mut u8) -> Status {
    let base = match base {
        0 => 10,
        2 | 8 | 10 | 16 => base as u64,
        _ => return Status::INVALID_PARAMETER,
    };
    let mut text = [0; 64];
    let mut at = text.len();
    loop {
        at -= 1;
        text[at] = b"0123456789ABCDEF"[(value % base) as usize];
        value /= base;
        if value == 0 {
            break;
        }
    }
    let text = &text[at..];
    if target.is_null() {
        return Status::ACCESS_VIOLATION;
    }
    // A negative size asks for zeros in front.
    let width = room.unsigned_abs() as usize;
    if text.len() > width {
        return Status::BUFFER_OVERFLOW;
    }
    unsafe {
        let zeros = if room < 0 { width - text.len() } else { 0 };
        target.write_bytes(b'0', zeros);
        let start = target.add(zeros);
        start.copy_from_nonoverlapping(text.as_ptr(), text.len());
        if zeros + text.len() < width {
            *start.add(text.len()) = 0;
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIntegerToChar(
    value: u32,
    base: u32,
    room: i32,
    target: *mut u8,
) -> Status {
    unsafe { digits(value as u64, base, room, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLargeIntegerToChar(
    value: *const u64,
    base: u32,
    room: i32,
    target: *mut u8,
) -> Status {
    unsafe { digits(*value, base, room, target) }
}

/// Where some of those characters are, or some that is not. The place given is after it or, if
/// searching from the end, before it: in both cases, how many bytes are left in front.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindCharInUnicodeString(
    flags: u32,
    text: *const UnicodeString,
    wanted: *const UnicodeString,
    target: *mut u16,
) -> Status {
    const FROM_END: u32 = 1;
    const OTHERS: u32 = 2;
    const IGNORE_CASE: u32 = 4;
    if flags & !(FROM_END | OTHERS | IGNORE_CASE) != 0 {
        return Status::INVALID_PARAMETER;
    }
    let (text, wanted) = unsafe { (units(&*text), units(&*wanted)) };
    let fold = |unit| match flags & IGNORE_CASE {
        0 => unit,
        _ => upper(unit),
    };
    let is_one =
        |&unit: &u16| wanted.iter().any(|&one| fold(one) == fold(unit)) == (flags & OTHERS == 0);
    let found = match flags & FROM_END {
        0 => text.iter().position(is_one).map(|at| at + 1),
        _ => text.iter().rposition(is_one),
    };
    unsafe { *target = found.unwrap_or(0) as u16 * 2 };
    match found {
        Some(_) => Status::SUCCESS,
        None => Status(0xC000_0225), // STATUS_NOT_FOUND
    }
}

unsafe fn is_same_name(a: *const UnicodeString, b: *const UnicodeString) -> u8 {
    let (a, b) = unsafe { (units(&*a), units(&*b)) };
    let mut pairs = a.iter().zip(b);
    (a.len() == b.len() && pairs.all(|(&a, &b)| upper(a) == upper(b))) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualComputerName(
    a: *const UnicodeString,
    b: *const UnicodeString,
) -> u8 {
    unsafe { is_same_name(a, b) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualDomainName(
    a: *const UnicodeString,
    b: *const UnicodeString,
) -> u8 {
    unsafe { is_same_name(a, b) }
}

// --- Files ---

/// `RTL_PATH_TYPE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDetermineDosPathNameType_U(path: *const u16) -> u32 {
    let path = unsafe { from_pointer(path) };
    let is_separator = |at: usize| matches!(path.get(at), Some(0x2F | 0x5C));
    let is = |at: usize, unit: u8| path.get(at) == Some(&(unit as u16));
    match path {
        [] => 0,
        _ if is_separator(0) && is_separator(1) => {
            let is_device = is(2, b'.') || is(2, b'?');
            match (is_device, path.len()) {
                (true, 3) => 7,                    // \\. y \\?
                (true, _) if is_separator(3) => 6, // \\.\nombre
                _ => 1,                            // \\máquina
            }
        }
        _ if is_separator(0) => 4,
        _ if is(1, b':') && is_separator(2) => 2,
        _ if is(1, b':') => 3,
        _ => 5,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDoesFileExists_U(path: *const u16) -> u8 {
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    let convert = crate::path::RtlDosPathNameToNtPathName_U_WithStatus;
    unsafe {
        if !convert(path, &mut name, ptr::null_mut(), 0).is_success() {
            return 0;
        }
        let mut attributes: ObjectAttributes = core::mem::zeroed();
        attributes.length = size_of::<ObjectAttributes>() as u32;
        attributes.object_name = &name;
        attributes.attributes = crate::loader::CASE_INSENSITIVE;
        let mut found = core::mem::zeroed();
        let status = crate::misc::NtQueryAttributesFile(&attributes, &mut found);
        crate::rtl::RtlFreeUnicodeString(&mut name);
        // One that somebody has open without sharing it also exists.
        (status.is_success()
            || status == Status::ACCESS_DENIED
            || status == Status::SHARING_VIOLATION) as u8
    }
}

/// Lengths in bytes, unlike in `SearchPathW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosSearchPath_U(
    folders: *const u16,
    name: *const u16,
    extension: *const u16,
    size: u32,
    target: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let search = kernel32!(
        "SearchPathW"
            as fn(*const u16, *const u16, *const u16, u32, *mut u16, *mut *mut u16) -> u32
    );
    let mut length = 0;
    as_status(|| {
        length = unsafe { search(folders, name, extension, size / 2, target, file_part) };
        length as i32
    });
    length * 2
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDosPathNameToRelativeNtPathName_U(
    path: *const u16,
    result: *mut UnicodeString,
    file_part: *mut *mut u16,
    relative: *mut crate::path::RelativeName,
) -> u8 {
    let convert = crate::path::RtlDosPathNameToRelativeNtPathName_U_WithStatus;
    unsafe { convert(path, result, file_part, relative).is_success() as u8 }
}

/// How long a path can be, counting what goes before the drive.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetLongestNtPathLength() -> u32 {
    269
}

// --- This program and this thread ---

#[unsafe(no_mangle)]
pub extern "system" fn RtlIsCurrentProcess(process: u64) -> u8 {
    let id = kernel32!("GetProcessId" as fn(u64) -> u32);
    // SAFETY: a handle that is not valid gives zero.
    (process == THIS_PROCESS || unsafe { id(process) as u64 == (*teb()).process_id }) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlIsCurrentThread(thread: u64) -> u8 {
    let id = kernel32!("GetThreadId" as fn(u64) -> u32);
    // SAFETY: a handle that is not valid gives zero.
    (thread == THIS_THREAD || unsafe { id(thread) as u64 == (*teb()).thread_id }) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetNtGlobalFlags() -> u32 {
    const FLAGS: usize = 0xBC;
    // SAFETY: the kernel reserves the whole block.
    unsafe { *crate::peb().cast::<u8>().add(FLAGS).cast::<u32>() }
}

/// `TEB_ACTIVE_FRAME`, which the program has in its stack.
#[repr(C)]
pub struct Frame {
    flags: u32,
    previous: *mut Frame,
}

fn frames() -> *mut *mut Frame {
    const ACTIVE_FRAME: usize = 0x17C0;
    const { assert!(ACTIVE_FRAME < Teb::FLS_SLOTS) };
    teb().wrapping_byte_add(ACTIVE_FRAME).cast()
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetFrame() -> *mut Frame {
    // SAFETY: the environment block is always valid.
    unsafe { *frames() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPushFrame(frame: *mut Frame) {
    unsafe { (*frame).previous = core::mem::replace(&mut *frames(), frame) };
}

/// Along with those that were placed after it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPopFrame(frame: *mut Frame) {
    unsafe {
        let mut one = RtlGetFrame();
        while !one.is_null() && one != frame {
            one = (*one).previous;
        }
        if !one.is_null() {
            *frames() = (*one).previous;
        }
    }
}

/// The bits of `SetThreadErrorMode`, four places higher.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetThreadErrorMode() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { (kernel32!("GetThreadErrorMode" as fn() -> u32)() & 7) << 4 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlSetThreadErrorMode(mode: u32, old: *mut u32) -> Status {
    if mode & !0x70 != 0 {
        return Status(0xC000_000D);
    }
    let set = kernel32!("SetThreadErrorMode" as fn(u32, *mut u32) -> i32);
    let mut before = 0;
    let status = as_status(|| unsafe { set(mode >> 4, &mut before) });
    if status.is_success() && !old.is_null() {
        unsafe { *old = (before & 7) << 4 };
    }
    status
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlRestoreLastWin32Error(error: u32) {
    RtlSetLastWin32Error(error);
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetLastWin32ErrorAndNtStatusFromNtStatus(status: Status) {
    RtlSetLastWin32Error(crate::rtl::RtlNtStatusToDosError(status));
}

// --- Critical sections ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitializeCriticalSectionEx(
    section: *mut CriticalSection,
    spins: u32,
    _flags: u32,
) -> Status {
    unsafe { crate::sync::RtlInitializeCriticalSectionAndSpinCount(section, spins) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsCriticalSectionLocked(section: *const CriticalSection) -> i32 {
    unsafe { ((*section).owner_id() != 0) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsCriticalSectionLockedByThread(
    section: *const CriticalSection,
) -> i32 {
    unsafe { ((*section).owner_id() == (*teb()).thread_id) as i32 }
}

// --- Processor ---

/// Always up to date: x64 processors see the changes in the code.
#[unsafe(no_mangle)]
pub extern "system" fn NtFlushInstructionCache(
    _process: u64,
    _address: u64,
    _size: usize,
) -> Status {
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryPerformanceCounter(target: *mut i64) -> i32 {
    unsafe { kernel32!("QueryPerformanceCounter" as fn(*mut i64) -> i32)(target) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetSystemTimePrecise() -> i64 {
    let mut time = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { kernel32!("GetSystemTimePreciseAsFileTime" as fn(*mut i64) -> ())(&mut time) };
    time
}

/// Here `powrprof.dll` is in `kernel32`, which knows all of it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtPowerInformation(
    level: u32,
    input: u64,
    input_size: u32,
    target: u64,
    size: u32,
) -> Status {
    let ask = kernel32!("CallNtPowerInformation" as fn(u32, u64, u32, u64, u32) -> u32);
    Status(unsafe { ask(level, input, input_size, target, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetThreadExecutionState(new: u32, old: *mut u32) -> Status {
    let before = unsafe { kernel32!("SetThreadExecutionState" as fn(u32) -> u32)(new) };
    if before == 0 {
        return Status::INVALID_PARAMETER;
    }
    unsafe { *old = before };
    Status::SUCCESS
}

// --- The pages that the program hands out itself ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAllocateUserPhysicalPages(
    process: u64,
    count: *mut u64,
    numbers: *mut u64,
) -> Status {
    unsafe { NtControlPhysicalPages(physical::ALLOCATE, process, count as u64, numbers, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtFreeUserPhysicalPages(
    process: u64,
    count: *mut u64,
    numbers: *mut u64,
) -> Status {
    unsafe { NtControlPhysicalPages(physical::FREE, process, count as u64, numbers, 0) }
}

/// Without numbers, it takes away those that there are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMapUserPhysicalPages(
    address: u64,
    count: u64,
    numbers: *mut u64,
) -> Status {
    unsafe { NtControlPhysicalPages(physical::MAP, u64::MAX, count, numbers, address) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMapUserPhysicalPagesScatter(
    addresses: *const u64,
    count: u64,
    numbers: *mut u64,
) -> Status {
    let place = addresses as u64;
    unsafe { NtControlPhysicalPages(physical::SCATTER, u64::MAX, count, numbers, place) }
}

// --- Permissions ---

#[unsafe(no_mangle)]
pub extern "system" fn RtlAreAllAccessesGranted(granted: u32, wanted: u32) -> u8 {
    (granted & wanted == wanted) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlAreAnyAccessesGranted(granted: u32, wanted: u32) -> u8 {
    (granted & wanted != 0) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualLuid(a: *const u64, b: *const u64) -> u8 {
    unsafe { (a.read_unaligned() == b.read_unaligned()) as u8 }
}

/// `LUID_AND_ATTRIBUTES`: three numbers of 32 bits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyLuidAndAttributesArray(
    count: u32,
    source: *const [u32; 3],
    target: *mut [u32; 3],
) {
    unsafe { target.copy_from(source, count as usize) };
}

/// The two answers come in a byte, and `kernel32` wants them in 32 bits.
macro_rules! audits {
    ($($name:ident = $old:literal($($arg:ident: $kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind,)* success: u8, failure: u8) -> Status {
            let add = kernel32!($old as fn($($kind,)* i32, i32) -> i32);
            as_status(|| unsafe { add($($arg,)* (success != 0) as i32, (failure != 0) as i32) })
        }
    )* };
}

audits! {
    RtlAddAuditAccessAce = "AddAuditAccessAce"(list: u64, revision: u32, rights: u32, sid: u64);
    RtlAddAuditAccessAceEx = "AddAuditAccessAceEx"(list: u64, revision: u32, flags: u32,
        rights: u32, sid: u64);
    RtlAddAuditAccessObjectAce = "AddAuditAccessObjectAce"(list: u64, revision: u32, flags: u32,
        rights: u32, object: u64, inherited: u64, sid: u64);
}

/// The key of the user in the registry.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlOpenCurrentUser(access: u32, key: *mut u64) -> Status {
    unsafe {
        let mut path = core::mem::zeroed();
        let status = crate::bridge::RtlFormatCurrentUserKeyPath(&mut path);
        if !status.is_success() {
            return status;
        }
        let mut attributes: ObjectAttributes = core::mem::zeroed();
        attributes.length = size_of::<ObjectAttributes>() as u32;
        attributes.object_name = &path;
        attributes.attributes = crate::loader::CASE_INSENSITIVE;
        let status = crate::bridge::NtOpenKeyEx(key, access, &attributes, 0);
        crate::rtl::RtlFreeUnicodeString(&mut path);
        status
    }
}

/// A copy, which is freed like any other block.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopySecurityDescriptor(source: u64, target: *mut u64) -> Status {
    let make = kernel32!("MakeSelfRelativeSD" as fn(u64, *mut u8, *mut u32) -> i32);
    let length = kernel32!("GetSecurityDescriptorLength" as fn(u64) -> u32);
    unsafe {
        const SELF_RELATIVE: u16 = 0x8000;
        let is_apart = *(source as *const u16).add(1) & SELF_RELATIVE == 0;
        let mut size = length(source);
        if is_apart {
            // It says how much is needed.
            size = 0;
            as_status(|| make(source, ptr::null_mut(), &mut size));
        }
        if size == 0 {
            return Status(0xC000_0079); // STATUS_INVALID_SECURITY_DESCR
        }
        let block = crate::heap::RtlAllocateHeap(0, 0, size as usize);
        if block.is_null() {
            return Status::NO_MEMORY;
        }
        if is_apart {
            let status = as_status(|| make(source, block, &mut size));
            if !status.is_success() {
                crate::heap::RtlFreeHeap(0, 0, block);
                return status;
            }
        } else {
            block.copy_from_nonoverlapping(source as *const u8, size as usize);
        }
        *target = block as u64;
    }
    Status::SUCCESS
}

same! {
    RtlGetActiveActivationContext = "GetCurrentActCtx"(target: u64);
    RtlQueryInformationActivationContext = "QueryActCtxW"(flags: u32, handle: u64, part: u64,
        class: u32, target: u64, size: usize, written: u64);
    RtlQueryActivationContextApplicationSettings = "QueryActCtxSettingsW"(flags: u32, handle: u64,
        space: u64, name: u64, target: u64, size: usize, written: u64);
    RtlNewSecurityObjectEx = "CreatePrivateObjectSecurityEx"(parent: u64, creator: u64,
        target: u64, kind: u64, is_folder: u8, flags: u32, token: u64, mapping: u64);
    RtlNewSecurityObjectWithMultipleInheritance =
        "CreatePrivateObjectSecurityWithMultipleInheritance"(parent: u64, creator: u64,
        target: u64, kinds: u64, count: u32, is_folder: u8, flags: u32, token: u64, mapping: u64);
    RtlAddAccessAllowedObjectAce = "AddAccessAllowedObjectAce"(list: u64, revision: u32,
        flags: u32, rights: u32, object: u64, inherited: u64, sid: u64);
    RtlAddAccessDeniedObjectAce = "AddAccessDeniedObjectAce"(list: u64, revision: u32,
        flags: u32, rights: u32, object: u64, inherited: u64, sid: u64);
    RtlQueryInformationAcl = "GetAclInformation"(list: u64, target: u64, size: u32, class: u32);
    RtlSetInformationAcl = "SetAclInformation"(list: u64, source: u64, size: u32, class: u32);
    RtlMakeSelfRelativeSD = "MakeSelfRelativeSD"(source: u64, target: u64, size: u64);
    RtlImpersonateSelf = "ImpersonateSelf"(level: u32);
    RtlNewSecurityObject = "CreatePrivateObjectSecurity"(parent: u64, creator: u64, target: u64,
        is_folder: u8, token: u64, mapping: u64);
    RtlDeleteSecurityObject = "DestroyPrivateObjectSecurity"(descriptor: u64);
    RtlQuerySecurityObject = "GetPrivateObjectSecurity"(descriptor: u64, wanted: u32,
        target: u64, size: u32, needed: u64);
    RtlSetSecurityObject = "SetPrivateObjectSecurity"(wanted: u32, changes: u64,
        descriptor: u64, mapping: u64, token: u64);
    RtlQueryPerformanceFrequency = "QueryPerformanceFrequency"(target: u64);
    RtlSystemTimeToLocalTime = "FileTimeToLocalFileTime"(time: u64, target: u64);
    RtlSetTimeZoneInformation = "SetTimeZoneInformation"(zone: u64);
    RtlGetProcessPreferredUILanguages = "GetProcessPreferredUILanguages"(flags: u32, count: u64,
        target: u64, size: u64);
    RtlSetProcessPreferredUILanguages = "SetProcessPreferredUILanguages"(flags: u32,
        languages: u64, count: u64);
    RtlGetThreadPreferredUILanguages = "GetThreadPreferredUILanguages"(flags: u32, count: u64,
        target: u64, size: u64);
    RtlSetThreadPreferredUILanguages = "SetThreadPreferredUILanguages"(flags: u32,
        languages: u64, count: u64);
    RtlCopyContext = "CopyContext"(target: u64, flags: u32, source: u64);
}

renamed! {
    RtlAddRefActivationContext = "AddRefActCtx"(handle: u64) -> ();
    RtlReleaseActivationContext = "ReleaseActCtx"(handle: u64) -> ();
    RtlInterlockedPushListSList = "InterlockedPushListSListEx"(list: u64, first: u64, last: u64,
        count: u32) -> u64;
    RtlIsTextUnicode = "IsTextUnicode"(data: u64, size: i32, tests: u64) -> i32;
    RtlQueryUnbiasedInterruptTime = "QueryUnbiasedInterruptTime"(target: u64) -> i32;
    RtlIsProcessorFeaturePresent = "IsProcessorFeaturePresent"(feature: u32) -> i32;
    RtlGetCurrentProcessorNumberEx = "GetCurrentProcessorNumberEx"(target: u64) -> ();
    NtGetCurrentProcessorNumber = "GetCurrentProcessorNumber"() -> u32;
    NtFlushProcessWriteBuffers = "FlushProcessWriteBuffers"() -> ();
    NtGetTickCount = "GetTickCount"() -> u32;
    RtlEncodePointer = "EncodePointer"(pointer: u64) -> u64;
    RtlDecodePointer = "DecodePointer"(pointer: u64) -> u64;
    RtlEncodeSystemPointer = "EncodeSystemPointer"(pointer: u64) -> u64;
    RtlDecodeSystemPointer = "DecodeSystemPointer"(pointer: u64) -> u64;
    RtlIsValidLocaleName = "IsValidLocaleName"(name: u64, flags: u32) -> i32;
    EtwEventProviderEnabled = "EventProviderEnabled"(handle: u64, level: u8, words: u64) -> u8;
    EtwEventWriteEx = "EventWriteEx"(handle: u64, event: u64, filter: u64, flags: u64,
        activity: u64, related: u64, count: u64, data: u64) -> u32;
    EtwEventWriteString = "EventWriteString"(handle: u64, level: u8, words: u64, text: u64)
        -> u32;
    EtwEventActivityIdControl = "EventActivityIdControl"(what: u32, id: u64) -> u32;
    EtwGetTraceEnableFlags = "GetTraceEnableFlags"(handle: u64) -> u32;
    EtwGetTraceEnableLevel = "GetTraceEnableLevel"(handle: u64) -> u8;
    EtwGetTraceLoggerHandle = "GetTraceLoggerHandle"(header: u64) -> u64;
    EtwLogTraceEvent = "TraceEvent"(session: u64, event: u64) -> u32;
    EtwCreateTraceInstanceId = "CreateTraceInstanceId"(class: u64, target: u64) -> u32;
    EtwTraceEventInstance = "TraceEventInstance"(session: u64, event: u64, own: u64,
        parent: u64) -> u32;
    EtwUnregisterTraceGuids = "UnregisterTraceGuids"(handle: u64) -> u32;
    EtwRegisterTraceGuidsW = "RegisterTraceGuidsW"(request: u64, context: u64, provider: u64,
        count: u32, classes: u64, image: u64, resource: u64, handle: u64) -> u32;
    EtwRegisterTraceGuidsA = "RegisterTraceGuidsA"(request: u64, context: u64, provider: u64,
        count: u32, classes: u64, image: u64, resource: u64, handle: u64) -> u32;
}

// --- Languages and zones ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetSystemPreferredUILanguages(
    flags: u32,
    _reserved: u64,
    count: u64,
    target: u64,
    size: u64,
) -> Status {
    let get = kernel32!("GetSystemPreferredUILanguages" as fn(u32, u64, u64, u64) -> i32);
    as_status(|| unsafe { get(flags, count, target, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetUserPreferredUILanguages(
    flags: u32,
    _reserved: u64,
    count: u64,
    target: u64,
    size: u64,
) -> Status {
    let get = kernel32!("GetUserPreferredUILanguages" as fn(u32, u64, u64, u64) -> i32);
    as_status(|| unsafe { get(flags, count, target, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLocaleNameToLcid(
    name: *const u16,
    number: *mut u32,
    flags: u32,
) -> Status {
    if name.is_null() || number.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let find = kernel32!("LocaleNameToLCID" as fn(*const u16, u32) -> u32);
    let mut found = 0;
    let status = as_status(|| {
        // `RTL_LOCALE_ALLOW_NEUTRAL_NAMES` is `LOCALE_ALLOW_NEUTRAL_NAMES` there.
        let flags = if flags & 2 != 0 { 0x0800_0000 } else { 0 };
        found = unsafe { find(name, flags) };
        found as i32
    });
    if status.is_success() {
        unsafe { *number = found };
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLcidToLocaleName(
    number: u32,
    target: *mut UnicodeString,
    flags: u32,
    is_new: u8,
) -> Status {
    if target.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let find = kernel32!("LCIDToLocaleName" as fn(u32, *mut u16, i32, u32) -> i32);
    let mut name = [0_u16; 85];
    let mut length = 0;
    let status = as_status(|| {
        let flags = if flags & 2 != 0 { 0x0800_0000 } else { 0 };
        length = unsafe { find(number, name.as_mut_ptr(), name.len() as i32, flags) };
        length
    });
    if !status.is_success() {
        return status;
    }
    let name = crate::path::unicode(&name[..length as usize]);
    unsafe { crate::strings::copy(target, &name, is_new) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryDefaultLocale(of_user: u8, number: *mut u32) -> Status {
    unsafe {
        *number = match of_user {
            0 => kernel32!("GetSystemDefaultLCID" as fn() -> u32)(),
            _ => kernel32!("GetUserDefaultLCID" as fn() -> u32)(),
        };
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryDefaultUILanguage(language: *mut u16) -> Status {
    unsafe { *language = kernel32!("GetUserDefaultUILanguage" as fn() -> u16)() };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInstallUILanguage(language: *mut u16) -> Status {
    unsafe { *language = kernel32!("GetSystemDefaultUILanguage" as fn() -> u16)() };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryTimeZoneInformation(target: u64) -> Status {
    let get = kernel32!("GetTimeZoneInformation" as fn(u64) -> u32);
    as_status(|| unsafe { (get(target) != u32::MAX) as i32 })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryDynamicTimeZoneInformation(target: u64) -> Status {
    let get = kernel32!("GetDynamicTimeZoneInformation" as fn(u64) -> u32);
    as_status(|| unsafe { (get(target) != u32::MAX) as i32 })
}

// --- Calls to the kernel that are another one with something else ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtPulseEvent(event: u64, before: *mut u32) -> Status {
    let pulse = kernel32!("PulseEvent" as fn(u64) -> i32);
    let status = as_status(|| unsafe { pulse(event) });
    if status.is_success() && !before.is_null() {
        unsafe { *before = 0 };
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRemoveIoCompletion(
    port: u64,
    key: *mut u64,
    context: *mut u64,
    io: *mut IoStatus,
    timeout: *const i64,
) -> Status {
    unsafe {
        let mut packet: CompletionPacket = core::mem::zeroed();
        let mut taken = 0;
        let take = crate::syscalls::NtRemoveIoCompletionEx;
        let status = take(port, &mut packet, 1, &mut taken, timeout, 0);
        if status == Status::SUCCESS {
            *key = packet.key;
            *context = packet.context;
            // `IO_STATUS_BLOCK` has the same two numbers.
            *io.cast::<[u64; 2]>() = [packet.status, packet.information];
        }
        status
    }
}

/// `ObjectHandleFlagInformation`: whether it is inherited and whether it can be closed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetInformationObject(
    handle: u64,
    class: u32,
    data: *const [u8; 2],
    size: u32,
) -> Status {
    const HANDLE_FLAGS: u32 = 4;
    match (class, size) {
        (HANDLE_FLAGS, 2) => {}
        (HANDLE_FLAGS, _) => return Status::INFO_LENGTH_MISMATCH,
        _ => return Status::INVALID_INFO_CLASS,
    }
    let [inherit, protect] = unsafe { *data };
    let flags = (inherit != 0) as u32 | ((protect != 0) as u32) << 1;
    let set = kernel32!("SetHandleInformation" as fn(u64, u32, u32) -> i32);
    as_status(|| unsafe { set(handle, 3, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtUnmapViewOfSectionEx(
    process: u64,
    base: u64,
    _flags: u32,
) -> Status {
    unsafe { NtUnmapViewOfSection(process, base) }
}

/// Without any of the additional parameters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMapViewOfSectionEx(
    section: u64,
    process: u64,
    base: *mut u64,
    offset: *mut i64,
    size: *mut u64,
    kind: u32,
    protection: u32,
    _parameters: u64,
    count: u32,
) -> Status {
    const DO_NOT_INHERIT: u32 = 2;
    if count != 0 {
        return Status::NOT_SUPPORTED;
    }
    let map = NtMapViewOfSection;
    unsafe {
        map(
            section,
            process,
            base,
            0,
            0,
            offset,
            size,
            DO_NOT_INHERIT,
            kind,
            protection,
        )
    }
}

/// `KCONTINUE_ARGUMENT` or, if it is not an address, whether to attend to what is pending.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtContinueEx(
    context: *const Context,
    argument: *const u32,
) -> Status {
    const TEST_ALERT: u32 = 1;
    let alertable = match argument.addr() {
        small @ 0..=0xFF => small as u8,
        // The kind goes first, and then the options.
        _ => (unsafe { *argument.add(1) } & TEST_ALERT != 0) as u8,
    };
    unsafe { NtContinue(context, alertable) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueueApcThreadEx(
    thread: u64,
    reserve: u64,
    routine: u64,
    a: u64,
    b: u64,
    c: u64,
) -> Status {
    match reserve {
        0 => unsafe { NtQueueApcThread(thread, routine, a, b, c) },
        SPECIAL => unsafe { crate::syscalls::queue_special_apc(thread, routine, a, b, c) },
        reserve => match crate::namespace::check_type(reserve, "UserApcReserve") {
            Status::SUCCESS => unsafe { NtQueueApcThread(thread, routine, a, b, c) },
            error => error,
        },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueueApcThreadEx2(
    thread: u64,
    reserve: u64,
    flags: u32,
    routine: u64,
    a: u64,
    b: u64,
    c: u64,
) -> Status {
    const WITH_CONTEXT: u32 = 0x1_0000;
    const KNOWN: u32 = SPECIAL as u32 | WITH_CONTEXT;
    if flags & !KNOWN != 0 {
        return Status::INVALID_PARAMETER;
    }
    let is_special = flags & SPECIAL as u32 != 0;
    // Both things are asked for in the same place by the other function.
    if is_special && reserve != 0 {
        return Status::INVALID_PARAMETER;
    }
    let how = if is_special { SPECIAL } else { reserve };
    if flags & WITH_CONTEXT == 0 {
        return unsafe { NtQueueApcThreadEx(thread, how, routine, a, b, c) };
    }
    let owner = kernel32!("GetProcessIdOfThread" as fn(u64) -> u32);
    let own = kernel32!("GetCurrentProcessId" as fn() -> u32);
    // What is prepared here is only seen by the threads of this process.
    if unsafe { owner(thread) != own() } {
        return Status::NOT_SUPPORTED;
    }
    let start = match is_special {
        true => call_interrupted as *const () as u64,
        false => call_waiting as *const () as u64,
    };
    let call = Box::into_raw(Box::new(WithContext {
        routine,
        data: CallbackData {
            parameter: a,
            context: ptr::null(),
            rest: [b, c],
        },
    }));
    let status = unsafe { NtQueueApcThreadEx(thread, how, start, call as u64, 0, 0) };
    if !status.is_success() {
        // SAFETY: nobody is going to call it.
        drop(unsafe { Box::from_raw(call) });
    }
    status
}

/// `QUEUE_USER_APC_FLAGS_SPECIAL_USER_APC`
const SPECIAL: u64 = 1;

/// `APC_CALLBACK_DATA`
#[repr(C)]
struct CallbackData {
    parameter: u64,
    context: *const Context,
    rest: [u64; 2],
}

struct WithContext {
    routine: u64,
    data: CallbackData,
}

/// `KiUserApcDispatcher` gives the context as the fourth argument.
unsafe extern "system" fn call_interrupted(
    call: *mut WithContext,
    _: u64,
    _: u64,
    context: *const Context,
) {
    // SAFETY: it was made for this call, and the program chose the function.
    unsafe {
        let WithContext { routine, mut data } = *Box::from_raw(call);
        data.context = context;
        let routine: extern "system" fn(*const CallbackData) = core::mem::transmute(routine);
        routine(&data);
    }
}

/// In a wait, what is interrupted is this same place.
unsafe extern "system" fn call_waiting(call: *mut WithContext) {
    unsafe {
        let mut context: Context = core::mem::zeroed();
        context.flags = Context::FULL;
        crate::exception::RtlCaptureContext(&mut context);
        call_interrupted(call, 0, 0, &context);
    }
}

/// The sizes are those of the stack.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUserThread(
    process: u64,
    _descriptor: u64,
    is_suspended: u8,
    _zero_bits: u32,
    reserve: usize,
    _commit: usize,
    start: u64,
    argument: u64,
    thread: *mut u64,
    who: *mut ClientId,
) -> Status {
    const SUSPENDED: u32 = 4;
    const RESERVE: u32 = 0x1_0000;
    let create =
        kernel32!("CreateRemoteThread" as fn(u64, u64, usize, u64, u64, u32, *mut u32) -> u64);
    let owner = kernel32!("GetProcessId" as fn(u64) -> u32);
    let flags = RESERVE | if is_suspended != 0 { SUSPENDED } else { 0 };
    let (mut new, mut id) = (0, 0);
    let status = as_status(|| {
        new = unsafe { create(process, 0, reserve, start, argument, flags, &mut id) };
        (new != 0) as i32
    });
    if !status.is_success() {
        return status;
    }
    unsafe {
        if !who.is_null() {
            (*who).process = owner(process) as u64;
            (*who).thread = id as u64;
        }
        match thread.is_null() {
            true => _ = crate::syscalls::NtClose(new),
            false => *thread = new,
        }
    }
    Status::SUCCESS
}

// --- 32-bit programs, which there are none of ---

#[unsafe(no_mangle)]
pub extern "system" fn RtlWow64GetCurrentMachine() -> u16 {
    0x8664
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWow64GetProcessMachines(
    process: u64,
    current: *mut u16,
    native: *mut u16,
) -> Status {
    let get = kernel32!("IsWow64Process2" as fn(u64, *mut u16, *mut u16) -> i32);
    as_status(|| unsafe { get(process, current, native) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWow64IsWowGuestMachineSupported(
    machine: u16,
    target: *mut u8,
) -> Status {
    let get = kernel32!("IsWow64GuestMachineSupported" as fn(u16, *mut i32) -> u32);
    let mut is_supported = 0;
    let result = unsafe { get(machine, &mut is_supported) };
    if result != 0 {
        return status_of(result & 0xFFFF);
    }
    unsafe { *target = (is_supported != 0) as u8 };
    Status::SUCCESS
}

// --- Manifests, which `kernel32` keeps ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateActivationContext(target: *mut u64, request: u64) -> Status {
    let create = kernel32!("CreateActCtxW" as fn(u64) -> u64);
    let mut new = u64::MAX;
    let status = as_status(|| {
        new = unsafe { create(request) };
        (new != u64::MAX) as i32
    });
    unsafe { *target = new };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlActivateActivationContext(
    _flags: u32,
    handle: u64,
    cookie: *mut u64,
) -> Status {
    let activate = kernel32!("ActivateActCtx" as fn(u64, *mut u64) -> i32);
    as_status(|| unsafe { activate(handle, cookie) })
}

/// Only that of this thread can be changed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlActivateActivationContextEx(
    flags: u32,
    block: u64,
    handle: u64,
    cookie: *mut u64,
) -> Status {
    match block == teb() as u64 {
        true => unsafe { RtlActivateActivationContext(flags, handle, cookie) },
        false => Status::NOT_SUPPORTED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeactivateActivationContext(flags: u32, cookie: u64) {
    let deactivate = kernel32!("DeactivateActCtx" as fn(u32, u64) -> i32);
    as_status(|| unsafe { deactivate(flags, cookie) });
}

// --- Atoms that all programs share ---

/// A name whose length is given, in bytes, or a number in the pointer itself.
unsafe fn with_name(
    name: *const u16,
    length: u32,
    target: *mut u16,
    act: impl FnOnce(*const u16) -> u16,
) -> Status {
    let text;
    let pointer = if name.addr() < 0xC000 {
        name
    } else {
        let name = unsafe { core::slice::from_raw_parts(name, length as usize / 2) };
        text = [name, &[0]].concat();
        text.as_ptr()
    };
    let mut atom = 0;
    let status = as_status(|| {
        atom = act(pointer);
        atom as i32
    });
    if status.is_success() && !target.is_null() {
        unsafe { *target = atom };
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAddAtom(name: *const u16, length: u32, target: *mut u16) -> Status {
    let add = kernel32!("GlobalAddAtomW" as fn(*const u16) -> u16);
    unsafe { with_name(name, length, target, |name| add(name)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtFindAtom(
    name: *const u16,
    length: u32,
    target: *mut u16,
) -> Status {
    let find = kernel32!("GlobalFindAtomW" as fn(*const u16) -> u16);
    unsafe { with_name(name, length, target, |name| find(name)) }
}

/// Only the error tells whether it existed.
#[unsafe(no_mangle)]
pub extern "system" fn NtDeleteAtom(atom: u16) -> Status {
    let delete = kernel32!("GlobalDeleteAtom" as fn(u16) -> u16);
    let before = crate::rtl::RtlGetLastWin32Error();
    RtlSetLastWin32Error(0);
    // SAFETY: it has no requirements.
    unsafe { delete(atom) };
    let error = crate::rtl::RtlGetLastWin32Error();
    RtlSetLastWin32Error(before);
    status_of(error)
}

// --- Others ---

/// The next character of an ANSI text, which moves forward.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAnsiCharToUnicodeChar(text: *mut *const u8) -> u16 {
    let convert =
        kernel32!("MultiByteToWideChar" as fn(u32, u32, *const u8, i32, *mut u16, i32) -> i32);
    let is_lead = kernel32!("IsDBCSLeadByte" as fn(u8) -> i32);
    unsafe {
        let start = *text;
        let length = if is_lead(*start) != 0 { 2 } else { 1 };
        *text = start.add(length);
        let mut unit = b' ' as u16;
        convert(0, 0, start, length as i32, &mut unit, 1);
        unit
    }
}

/// The type of the entry is always the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddMandatoryAce(
    list: u64,
    revision: u32,
    flags: u32,
    policy: u32,
    kind: u32,
    sid: u64,
) -> Status {
    const LABEL: u32 = 0x11;
    if kind != LABEL {
        return Status::INVALID_PARAMETER;
    }
    let add = kernel32!("AddMandatoryAce" as fn(u64, u32, u32, u32, u64) -> i32);
    as_status(|| unsafe { add(list, revision, flags, policy, sid) })
}

/// The function table of the image that contains an address, and its length in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupFunctionTable(
    pc: u64,
    base: *mut u64,
    size: *mut u32,
) -> *const comun::nt::RuntimeFunction {
    match crate::loader::function_table(pc) {
        Some((start, table, count)) => {
            unsafe {
                *base = start;
                *size = (count * size_of::<comun::nt::RuntimeFunction>()) as u32;
            }
            table
        }
        None => ptr::null(),
    }
}

/// Several at once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAlertMultipleThreadByThreadId(
    threads: *const u64,
    count: u32,
    _reserved: u64,
    _reserved_too: u64,
) -> Status {
    let mut result = Status::SUCCESS;
    for at in 0..count as usize {
        let status = unsafe { crate::locks::NtAlertThreadByThreadId(*threads.add(at)) };
        if !status.is_success() {
            result = status;
        }
    }
    result
}
