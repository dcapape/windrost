//! What the machine and its processors are like, the time programs spend and what Windows remembers
//! about each one.

use crate::machine::processor_speed;
use crate::native::{
    NtAllocateUserPhysicalPages, NtFreeUserPhysicalPages, NtMapUserPhysicalPages,
    NtMapUserPhysicalPagesScatter, NtQuerySystemInformation, NtSetSystemInformation,
    RtlAcquireSRWLockExclusive, RtlReleaseSRWLockExclusive,
};
use crate::processes::{GetProcessTimes, GetThreadTimes};
use crate::sync::ListHeader;
use crate::system::{GlobalMemoryStatusEx, processor_mask, processors};
use crate::thread::SetThreadAffinityMask;
use crate::time::uptime;
use crate::{Bool, FALSE, TRUE, check, error, fail};
use comun::nt::system;
use core::sync::atomic::{AtomicU32, Ordering};

// --- Processors: a single group and a single node ---

/// `GROUP_AFFINITY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: u64,
    group: u16,
    reserved: [u16; 3],
}

/// `PROCESSOR_NUMBER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessorNumber {
    group: u16,
    number: u8,
    reserved: u8,
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveProcessorGroupCount() -> u16 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMaximumProcessorGroupCount() -> u16 {
    1
}

const ALL_GROUPS: u16 = 0xFFFF;

/// They cannot be added while the machine is on: these are the ones there are.
#[unsafe(no_mangle)]
pub extern "system" fn GetMaximumProcessorCount(group: u16) -> u32 {
    match group {
        0 | ALL_GROUPS => processors(),
        _ => fail(error::INVALID_PARAMETER) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadGroupAffinity(
    thread: u64,
    new: *const GroupAffinity,
    old: *mut GroupAffinity,
) -> Bool {
    let new = unsafe { *new };
    if new.group != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let before = SetThreadAffinityMask(thread, new.mask);
    if before == 0 {
        return FALSE;
    }
    if !old.is_null() {
        unsafe {
            *old = GroupAffinity {
                mask: before,
                group: 0,
                reserved: [0; 3],
            }
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessGroupAffinity(
    _process: u64,
    count: *mut u16,
    groups: *mut u16,
) -> Bool {
    unsafe {
        if count.replace(1) == 0 {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *groups = 0;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentProcessorNumberEx(target: *mut ProcessorNumber) {
    let number = crate::other::GetCurrentProcessorNumber() as u8;
    unsafe {
        *target = ProcessorNumber {
            group: 0,
            number,
            reserved: 0,
        }
    };
}

/// It is a preference: here threads go to the first one that becomes free. Returns the one it had.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadIdealProcessor(_thread: u64, processor: u32) -> u32 {
    /// With this number it is only a query.
    const MAXIMUM: u32 = 64;
    if processor > MAXIMUM {
        fail(error::INVALID_PARAMETER);
        return u32::MAX;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadIdealProcessorEx(
    _thread: u64,
    _ideal: *const ProcessorNumber,
    before: *mut ProcessorNumber,
) -> Bool {
    match before.is_null() {
        true => TRUE,
        false => unsafe { GetThreadIdealProcessorEx(0, before) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadIdealProcessorEx(
    _thread: u64,
    target: *mut ProcessorNumber,
) -> Bool {
    unsafe {
        *target = ProcessorNumber {
            group: 0,
            number: 0,
            reserved: 0,
        }
    };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaNodeProcessorMask(node: u8, mask: *mut u64) -> Bool {
    if node != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe { *mask = processor_mask() };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaNodeProcessorMaskEx(
    node: u16,
    target: *mut GroupAffinity,
) -> Bool {
    if node != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        *target = GroupAffinity {
            mask: processor_mask(),
            group: 0,
            reserved: [0; 3],
        }
    };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaProcessorNodeEx(
    processor: *const ProcessorNumber,
    node: *mut u16,
) -> Bool {
    unsafe {
        let exists = (*processor).group == 0 && ((*processor).number as u32) < processors();
        *node = if exists { 0 } else { u16::MAX };
        if exists {
            TRUE
        } else {
            fail(error::INVALID_PARAMETER)
        }
    }
}

// --- The machine ---

/// `MEMORYSTATUS`.
#[repr(C)]
pub struct OldMemoryStatus {
    length: u32,
    load: u32,
    numbers: [u64; 6],
}

/// The new one, `MEMORYSTATUSEX`: the size and what is in use, and seven amounts.
fn memory() -> [u64; 8] {
    let mut status = [0; 8];
    // SAFETY: it is as big as the structure.
    unsafe { GlobalMemoryStatusEx(status.as_mut_ptr()) };
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalMemoryStatus(target: *mut OldMemoryStatus) {
    let status = memory();
    let mut numbers = [0; 6];
    numbers.copy_from_slice(&status[1..7]);
    unsafe {
        *target = OldMemoryStatus {
            length: size_of::<OldMemoryStatus>() as u32,
            load: (status[0] >> 32) as u32,
            numbers,
        };
    }
}

/// In kilobytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPhysicallyInstalledSystemMemory(target: *mut u64) -> Bool {
    unsafe { *target = memory()[1] / 1024 };
    TRUE
}

/// The edition: Windows 10 Pro.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProductInfo(
    _major: u32,
    _minor: u32,
    _pack_major: u32,
    _pack_minor: u32,
    target: *mut u32,
) -> Bool {
    const PROFESSIONAL: u32 = 0x30;
    if target.is_null() {
        return FALSE;
    }
    unsafe { *target = PROFESSIONAL };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsSystemResumeAutomatic() -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemWow64DirectoryW(target: *mut u16, size: u32) -> u32 {
    let path: alloc::vec::Vec<u16> = FOLDER_32.encode_utf16().collect();
    unsafe { crate::text::copy_text(&path, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemWow64DirectoryA(target: *mut u8, size: u32) -> u32 {
    unsafe { crate::text::copy_text(FOLDER_32.as_bytes(), target, size) }
}

/// Where the DLLs of 32-bit programs that windrost does not have go.
const FOLDER_32: &str = r"C:\Windows\SysWOW64";

macro_rules! only_translated {
    ($($name:ident)*) => { $(
        /// It is only for 32-bit programs.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            const INVALID_FUNCTION: u32 = 1;
            fail(INVALID_FUNCTION)
        }
    )* };
}

only_translated! {
    Wow64DisableWow64FsRedirection Wow64RevertWow64FsRedirection
    Wow64GetThreadContext Wow64SetThreadContext Wow64SuspendThread
}

#[unsafe(no_mangle)]
pub extern "system" fn Wow64EnableWow64FsRedirection(_enable: u8) -> u8 {
    FALSE as u8
}

// --- Tiempo ---

/// The machine does not suspend: it is the time it has been on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryUnbiasedInterruptTime(target: *mut u64) -> Bool {
    if target.is_null() {
        return FALSE;
    }
    unsafe { *target = uptime() as u64 };
    TRUE
}

macro_rules! uptimes {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(target: *mut u64) {
            unsafe { *target = uptime() as u64 };
        }
    )* };
}

uptimes! { QueryUnbiasedInterruptTimePrecise QueryInterruptTime QueryInterruptTimePrecise }

/// How much the time advances in each tick of 15.625 ms, how long it is, and whether it runs on
/// its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimeAdjustment(
    adjustment: *mut u32,
    increment: *mut u32,
    disabled: *mut Bool,
) -> Bool {
    let mut found = [0_u32; 3];
    let (at, size) = (found.as_mut_ptr().cast(), size_of_val(&found) as u32);
    let mut written = 0;
    unsafe {
        let status = NtQuerySystemInformation(system::TIME_ADJUSTMENT, at, size, &mut written);
        if check(status) == FALSE {
            return FALSE;
        }
        (*adjustment, *increment, *disabled) = (found[0], found[1], found[2] as Bool);
    }
    TRUE
}

/// So that the time gets right little by little, without jumps.
#[unsafe(no_mangle)]
pub extern "system" fn SetSystemTimeAdjustment(adjustment: u32, disabled: Bool) -> Bool {
    let data = [adjustment, u32::from(disabled != FALSE)];
    let (at, size) = (data.as_ptr().cast(), size_of_val(&data) as u32);
    // SAFETY: the size is that of the data.
    check(unsafe { NtSetSystemInformation(system::TIME_ADJUSTMENT, at, size) })
}

/// They come from the time elapsed, which is what the kernel measures.
fn cycles(times: impl FnOnce(&mut [i64; 4]) -> Bool, target: *mut u64) -> Bool {
    let mut found = [0; 4];
    if times(&mut found) == FALSE {
        return FALSE;
    }
    let units = (found[2] + found[3]) as u64;
    // SAFETY: the program provides it for that.
    unsafe { *target = units * processor_speed() as u64 / 10 };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryProcessCycleTime(process: u64, target: *mut u64) -> Bool {
    cycles(
        |[created, ended, kernel, user]| unsafe {
            GetProcessTimes(process, created, ended, kernel, user)
        },
        target,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryThreadCycleTime(thread: u64, target: *mut u64) -> Bool {
    cycles(
        |[created, ended, kernel, user]| unsafe {
            GetThreadTimes(thread, created, ended, kernel, user)
        },
        target,
    )
}

/// How long each processor has been idle. Without a buffer, it only says how much it takes up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryIdleProcessorCycleTime(
    size: *mut u32,
    target: *mut u64,
) -> Bool {
    let needed = processors() * 8;
    unsafe {
        let room = size.replace(needed);
        if target.is_null() {
            return TRUE;
        }
        if room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        let (mut idle, mut kernel, mut user) = (0, 0, 0);
        crate::time::GetSystemTimes(&mut idle, &mut kernel, &mut user);
        let each = idle as u64 / processors() as u64 * processor_speed() as u64 / 10;
        core::slice::from_raw_parts_mut(target, processors() as usize).fill(each);
    }
    TRUE
}

// --- What is remembered about the process ---

/// In what order it ends when the machine shuts down, and with which options. It is the Windows
/// default.
static SHUTDOWN: [AtomicU32; 2] = [AtomicU32::new(0x280), AtomicU32::new(0)];

/// It is recorded, but on shutdown they all end at once.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessShutdownParameters(level: u32, flags: u32) -> Bool {
    const HIGHEST: u32 = 0x4FF;
    if level > HIGHEST {
        return fail(error::INVALID_PARAMETER);
    }
    SHUTDOWN[0].store(level, Ordering::Relaxed);
    SHUTDOWN[1].store(flags, Ordering::Relaxed);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessShutdownParameters(
    level: *mut u32,
    flags: *mut u32,
) -> Bool {
    unsafe {
        *level = SHUTDOWN[0].load(Ordering::Relaxed);
        *flags = SHUTDOWN[1].load(Ordering::Relaxed);
    }
    TRUE
}

macro_rules! no_boost {
    ($($name:ident)*) => { $(
        /// Their priority is never raised on waking.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_of: u64, disabled: *mut Bool) -> Bool {
            unsafe { *disabled = TRUE };
            TRUE
        }
    )* };
}

no_boost! { GetThreadPriorityBoost GetProcessPriorityBoost }

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessPriorityBoost(_process: u64, _disable: Bool) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadIOPendingFlag(_thread: u64, pending: *mut Bool) -> Bool {
    unsafe { *pending = FALSE };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessWorkingSetSize(
    process: u64,
    least: *mut usize,
    most: *mut usize,
) -> Bool {
    let none = core::ptr::null_mut();
    unsafe { crate::power::GetProcessWorkingSetSizeEx(process, least, most, none) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWorkingSetSize(
    _process: u64,
    _least: usize,
    _most: usize,
) -> Bool {
    TRUE
}

/// On 64 bits, the protection that prevents data from being executed is always on.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDEPPolicy(_flags: u32) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessMitigationPolicy(_kind: u32, _policy: u64, _size: usize) -> Bool {
    fail(error::NOT_SUPPORTED)
}

/// Which version of Windows the program is for.
#[unsafe(no_mangle)]
pub extern "system" fn GetProcessVersion(_id: u32) -> u32 {
    const SIX_ZERO: u32 = 0x6_0000;
    SIX_ZERO
}

/// It no longer limits anything, but what is asked has to be answered.
#[unsafe(no_mangle)]
pub extern "system" fn SetHandleCount(count: u32) -> u32 {
    count
}

// --- Error reports to Microsoft, which do not exist ---

macro_rules! reports {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            0
        }
    )* };
}

reports! {
    WerRegisterRuntimeExceptionModule WerUnregisterRuntimeExceptionModule
    WerRegisterMemoryBlock WerUnregisterMemoryBlock WerRegisterFile WerUnregisterFile
    WerRegisterCustomMetadata WerUnregisterCustomMetadata WerSetFlags
    WerRegisterExcludedMemoryBlock WerUnregisterExcludedMemoryBlock
    RegisterApplicationRecoveryCallback UnregisterApplicationRecoveryCallback
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WerGetFlags(_process: u64, flags: *mut u32) -> u32 {
    unsafe { *flags = 0 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ApplicationRecoveryFinished(_done: Bool) {}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApplicationRecoveryInProgress(cancelled: *mut Bool) -> u32 {
    unsafe { *cancelled = FALSE };
    0
}

// --- Montones ---

/// The handle is the address.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalHandle(block: *const u8) -> *const u8 {
    block
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalHandle(block: *const u8) -> *const u8 {
    block
}

/// Not locked and not discarded.
#[unsafe(no_mangle)]
pub extern "system" fn GlobalFlags(_block: *const u8) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn LocalFlags(_block: *const u8) -> u32 {
    0
}

/// They are counted on the spot.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDepthSList(list: *mut ListHeader) -> u16 {
    unsafe {
        let lock = &raw mut (*list).lock as u64;
        RtlAcquireSRWLockExclusive(lock);
        let (mut depth, mut at) = (0u16, (*list).first);
        while !at.is_null() {
            depth = depth.wrapping_add(1);
            at = (*at).cast();
        }
        RtlReleaseSRWLockExclusive(lock);
        depth
    }
}

// --- Physical pages handed out by the program itself ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateUserPhysicalPages(
    process: u64,
    count: *mut u64,
    numbers: *mut u64,
) -> Bool {
    check(unsafe { NtAllocateUserPhysicalPages(process, count, numbers) })
}

/// There is only one node.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateUserPhysicalPagesNuma(
    process: u64,
    count: *mut u64,
    numbers: *mut u64,
    node: u32,
) -> Bool {
    match node {
        0 => check(unsafe { NtAllocateUserPhysicalPages(process, count, numbers) }),
        _ => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeUserPhysicalPages(
    process: u64,
    count: *mut u64,
    numbers: *mut u64,
) -> Bool {
    check(unsafe { NtFreeUserPhysicalPages(process, count, numbers) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapUserPhysicalPages(
    address: u64,
    count: u64,
    numbers: *mut u64,
) -> Bool {
    check(unsafe { NtMapUserPhysicalPages(address, count, numbers) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapUserPhysicalPagesScatter(
    addresses: *const u64,
    count: u64,
    numbers: *mut u64,
) -> Bool {
    check(unsafe { NtMapUserPhysicalPagesScatter(addresses, count, numbers) })
}

/// Like `memmove`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMoveMemory(target: *mut u8, source: *const u8, size: usize) {
    unsafe { target.copy_from(source, size) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFillMemory(target: *mut u8, size: usize, value: u8) {
    unsafe { target.write_bytes(value, size) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlZeroMemory(target: *mut u8, size: usize) {
    unsafe { target.write_bytes(0, size) };
}
