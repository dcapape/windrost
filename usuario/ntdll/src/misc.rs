//! Assorted functions: the version, messages for a debugger, bitmaps and what only exists in other
//! editions of Windows.

use crate::rtl::RtlGetCurrentPeb;
use crate::sync::CriticalSection;
use crate::syscalls::{NtClose, NtDriverControl, NtOpenFile, NtQueryInformationFile};
use comun::nt::{
    Context, FileBasicInformation, IoStatus, ObjectAttributes, Status, UnicodeString, file,
};

// --- The version ---

/// The build number has at the top the mark that Windows is a finished version.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetNtVersionNumbers(
    major: *mut u32,
    minor: *mut u32,
    build: *mut u32,
) {
    const FINAL: u32 = 0xF000_0000;
    let numbers = comun::nt::WINDOWS_VERSION;
    let marked = [numbers[0], numbers[1], numbers[2] | FINAL];
    for (target, number) in [major, minor, build].into_iter().zip(marked) {
        if !target.is_null() {
            unsafe { *target = number };
        }
    }
}

/// A Windows with several people working at the same time, which is another product.
#[unsafe(no_mangle)]
pub extern "system" fn RtlIsMultiSessionSku() -> u8 {
    0
}

/// `Windows.Desktop`: the version, in a number, the family and the form of the machine.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetDeviceFamilyInfoEnum(
    version: *mut u64,
    family: *mut u32,
    form: *mut u32,
) {
    const DESKTOP: u32 = 3;
    let [major, minor, build] = comun::nt::WINDOWS_VERSION.map(u64::from);
    unsafe {
        if !version.is_null() {
            *version = major << 48 | minor << 32 | build << 16;
        }
        if !family.is_null() {
            *family = DESKTOP;
        }
        if !form.is_null() {
            *form = DESKTOP;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetNtSystemRoot() -> *const u16 {
    static ROOT: [u16; 11] = {
        let (text, mut units, mut at) = (br"C:\Windows", [0; 11], 0);
        while at < text.len() {
            units[at] = text[at] as u16;
            at += 1;
        }
        units
    };
    ROOT.as_ptr()
}

// --- Debugging ---

#[unsafe(no_mangle)]
pub extern "system" fn DbgPrompt(_question: *const u8, answer: *mut u8, size: u32) -> u32 {
    if size > 0 && !answer.is_null() {
        // SAFETY: it is a place of the caller's, of that size.
        unsafe { *answer = 0 };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgBreakPoint() {
    // SAFETY: it is the exception a debugger expects.
    unsafe { core::arch::asm!("int3", options(nomem, nostack)) };
}

#[unsafe(no_mangle)]
pub extern "system" fn DbgUserBreakPoint() {
    DbgBreakPoint();
}

/// The addresses each function on the stack returns to, from where `context` was captured. Returns
/// how many.
unsafe fn walk(context: &mut Context, skip: u32, frames: &mut [u64]) -> usize {
    // The first is the function that captured it.
    for _ in 0..skip {
        if !unsafe { crate::exception::unwind_one(context) } {
            return 0;
        }
    }
    for (at, frame) in frames.iter_mut().enumerate() {
        if !unsafe { crate::exception::unwind_one(context) } {
            return at;
        }
        *frame = context.rip;
    }
    frames.len()
}

unsafe fn places<'a>(frames: *mut u64, count: u32) -> &'a mut [u64] {
    match count {
        0 => &mut [],
        // SAFETY: the caller guarantees it.
        count => unsafe { core::slice::from_raw_parts_mut(frames, count as usize) },
    }
}

/// Starts with the caller of this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCaptureStackBackTrace(
    skip: u32,
    count: u32,
    frames: *mut u64,
    hash: *mut u32,
) -> u16 {
    // SAFETY: it is a structure of numbers.
    let mut context: Context = unsafe { core::mem::zeroed() };
    unsafe {
        crate::exception::RtlCaptureContext(&mut context);
        let frames = places(frames, count.min(u16::MAX.into()));
        let found = walk(&mut context, skip, frames);
        if let Some(hash) = hash.as_mut() {
            let parts = frames[..found].iter().map(|&frame| frame as u32);
            *hash = parts.fold(0, u32::wrapping_add);
        }
        found as u16
    }
}

/// The options are for the kernel to look at the stack of a program: here there is only its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlWalkFrameChain(frames: *mut u64, count: u32, flags: u32) -> u32 {
    if flags != 0 {
        return 0;
    }
    // SAFETY: it is a structure of numbers.
    let mut context: Context = unsafe { core::mem::zeroed() };
    unsafe {
        crate::exception::RtlCaptureContext(&mut context);
        walk(&mut context, 0, places(frames, count)) as u32
    }
}

/// Who has called the caller, and who has called that one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlGetCallersAddress(caller: *mut u64, before: *mut u64) {
    // SAFETY: it is a structure of numbers.
    let mut context: Context = unsafe { core::mem::zeroed() };
    let mut found = [0; 2];
    unsafe {
        crate::exception::RtlCaptureContext(&mut context);
        walk(&mut context, 1, &mut found);
        (*caller, *before) = (found[0], found[1]);
    }
}

/// Texts in ANSI. Nobody answers what to do, so it stops there.
#[unsafe(no_mangle)]
pub extern "system" fn RtlAssert(_what: u64, _file: u64, _line: u32, _message: u64) {
    DbgBreakPoint();
}

// --- Archivos ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryAttributesFile(
    attributes: *const ObjectAttributes,
    target: *mut FileBasicInformation,
) -> Status {
    let (mut handle, mut io) = (0, IoStatus::default());
    let share = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
    unsafe {
        let status = NtOpenFile(
            &mut handle,
            file::READ_ATTRIBUTES | file::SYNCHRONIZE,
            attributes,
            &mut io,
            share,
            file::OPEN_REPARSE_POINT,
        );
        if !status.is_success() {
            return status;
        }
        let size = size_of::<FileBasicInformation>() as u32;
        let class = file::BASIC_INFORMATION;
        let status = NtQueryInformationFile(handle, &mut io, target.cast(), size, class);
        NtClose(handle);
        status
    }
}

/// `STATUS_EAS_NOT_SUPPORTED`: the disk is FAT.
const NO_ATTRIBUTES: Status = Status(0xC000_004F);

answers! {
    NO_ATTRIBUTES => { NtQueryEaFile NtSetEaFile }
    Status::INVALID_DEVICE_REQUEST => {
        NtQueryQuotaInformationFile NtSetQuotaInformationFile NtSetVolumeInformationFile
    }
    // The messages are for a debugger, and there is none: neither are there any to choose. And
    // nobody collects how programs are used.
    Status::SUCCESS => {
        WinSqmStartSession WinSqmEndSession WinSqmIncrementDWORD WinSqmSetIfMaxDWORD
        DbgPrint DbgPrintEx vDbgPrintEx vDbgPrintExWithPrefix DbgQueryDebugFilterState
    }
    // Only for administrators with privileges that nobody has here: drivers, whole pieces of the
    // registry and the security log.
    Status::PRIVILEGE_NOT_HELD => {
        NtLoadKey NtLoadKey2 NtLoadKeyEx NtUnloadKey NtReplaceKey NtMakePermanentObject
        NtSetSystemInformation NtSystemDebugControl NtSetDebugFilterState
        DbgSetDebugFilterState NtSaveKey NtSaveKeyEx NtRestoreKey
        NtAccessCheckAndAuditAlarm NtAccessCheckByTypeAndAuditAlarm
        NtAccessCheckByTypeResultListAndAuditAlarm
        NtAccessCheckByTypeResultListAndAuditAlarmByHandle NtOpenObjectAuditAlarm
        NtCloseObjectAuditAlarm NtDeleteObjectAuditAlarm NtPrivilegeObjectAuditAlarm
        NtPrivilegedServiceAuditAlarm
    }
    // Memory never goes out to disk, and files are not locked in parts.
    Status::SUCCESS => {
        NtLockVirtualMemory NtUnlockVirtualMemory NtLockFile NtUnlockFile
    }
    // What only a Windows with 32-bit programs has.
    Status(0xC000_0002) => { RtlWow64EnableFsRedirection RtlWow64EnableFsRedirectionEx }
    Status::OBJECT_NAME_NOT_FOUND => {
        NtOpenDirectoryObject NtOpenSymbolicLinkObject
        NtAlpcConnectPort NtConnectPort NtSecureConnectPort
    }
    Status::NOT_SUPPORTED => {
        NtQueryDirectoryObject NtQuerySymbolicLinkObject NtCreateDirectoryObject
        NtCreateSymbolicLinkObject NtGetNextThread NtGetNextProcess NtCreateToken
        NtDuplicateToken NtPrivilegeCheck NtQuerySecurityAttributesToken
        NtCreateTransaction NtCommitTransaction NtRollbackTransaction NtPowerInformation
        NtAlpcAcceptConnectPort NtAlpcCreatePort NtAlpcDisconnectPort NtAlpcQueryInformation
        NtAlpcImpersonateClientOfPort NtAlpcSendWaitReceivePort NtNotifyChangeMultipleKeys
        NtQueryWnfStateData NtUpdateWnfStateData NtQuerySection NtQueryEvent NtQuerySemaphore
        NtQueryTimer NtQueryMutant NtAllocateReserveObject NtSetIoCompletionEx
        RtlSubscribeWnfStateChangeNotification
        RtlUnsubscribeWnfStateChangeNotification RtlQueryProcessDebugInformation
        RtlQueryRegistryValues RtlQueryRegistryValuesEx RtlDeriveCapabilitySidsFromName NtSetContextThread NtCreateDebugObject NtDebugActiveProcess NtDebugContinue
        NtRemoveProcessDebug NtWaitForDebugEvent NtSetInformationDebugObject NtGetWriteWatch
        NtResetWriteWatch NtSetLdtEntries NtCreatePort NtCreateLowBoxToken NtReadFileScatter
        NtWriteFileGather
        NtManagePartition NtSetInformationKey
        RtlIsUntrustedObject
        // Transactions, on disk and in the registry: as those of `kernel32`.
        NtOpenTransaction NtQueryInformationTransaction NtSetInformationTransaction
        NtEnumerateTransactionObject
        NtCreateEnlistment NtOpenEnlistment NtQueryInformationEnlistment
        NtSetInformationEnlistment NtRecoverEnlistment NtPrePrepareEnlistment
        NtPrepareEnlistment NtCommitEnlistment NtRollbackEnlistment NtPrePrepareComplete
        NtPrepareComplete NtCommitComplete NtReadOnlyEnlistment NtRollbackComplete
        NtSinglePhaseReject
        NtCreateResourceManager NtOpenResourceManager NtRecoverResourceManager
        NtGetNotificationResourceManager NtQueryInformationResourceManager
        NtSetInformationResourceManager NtRegisterProtocolAddressInformation
        NtPropagationComplete NtPropagationFailed
        NtCreateTransactionManager NtOpenTransactionManager NtRenameTransactionManager
        NtRollforwardTransactionManager NtRecoverTransactionManager
        NtQueryInformationTransactionManager NtSetInformationTransactionManager
        NtCreateRegistryTransaction NtOpenRegistryTransaction NtCommitRegistryTransaction
        NtRollbackRegistryTransaction NtCreateKeyTransacted NtOpenKeyTransacted
        NtOpenKeyTransactedEx
    }
    // STATUS_NO_PACKAGE.
    Status(0xC000_0225) => { RtlQueryPackageIdentity RtlQueryPackageIdentityEx }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetCurrentTransaction() -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSetCurrentTransaction(_transaction: u64) -> u8 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateQueryDebugBuffer(_size: u32, _shared: u8) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyQueryDebugBuffer(_buffer: u64) -> Status {
    Status::SUCCESS
}

/// Usage data for Microsoft, which is not collected here.
#[unsafe(no_mangle)]
pub extern "system" fn WinSqmSetDWORD(_session: u64, _id: u32, _value: u32) {}

#[unsafe(no_mangle)]
pub extern "system" fn WinSqmIsOptedIn() -> u32 {
    0
}

// --- The clock ---

/// How often a timer can fire, in units of 100 ns. Here it is fixed.
const RESOLUTION: u32 = 10_000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryTimerResolution(
    longest: *mut u32,
    shortest: *mut u32,
    current: *mut u32,
) -> Status {
    unsafe { (*longest, *shortest, *current) = (RESOLUTION, RESOLUTION, RESOLUTION) };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetTimerResolution(
    _wanted: u32,
    _set: u8,
    current: *mut u32,
) -> Status {
    unsafe { *current = RESOLUTION };
    Status::SUCCESS
}

// --- Process locks ---

static PROCESS_LOCK: CriticalSection = CriticalSection::new();

#[unsafe(no_mangle)]
pub extern "system" fn RtlAcquirePebLock() {
    PROCESS_LOCK.enter();
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlReleasePebLock() {
    PROCESS_LOCK.leave();
}

// --- Memoria ---

/// All heaps are that of the process.
#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateHeap(
    _flags: u32,
    _base: u64,
    _reserve: usize,
    _commit: usize,
    _lock: u64,
    _parameters: u64,
) -> u64 {
    // SAFETY: the block exists since before the program starts.
    unsafe { (*RtlGetCurrentPeb()).process_heap }
}

/// The blocks that were left inside are still there: it is not known which ones they are.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyHeap(_heap: u64) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareMemory(a: *const u8, b: *const u8, size: usize) -> usize {
    let same = |&at: &usize| unsafe { *a.add(at) == *b.add(at) };
    (0..size).take_while(same).count()
}

/// The same, with words. The sizes are in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlConvertDeviceFamilyInfoToString(
    family_size: *mut u32,
    form_size: *mut u32,
    family: *mut u16,
    form: *mut u16,
) -> Status {
    let mut status = Status::SUCCESS;
    for (text, size, target) in [
        ("Windows.Desktop", family_size, family),
        ("Desktop", form_size, form),
    ] {
        let needed = (text.len() as u32 + 1) * 2;
        // SAFETY: the caller guarantees it.
        unsafe {
            let room = size.replace(needed);
            if target.is_null() || room < needed {
                status = Status(0xC000_0023); // no cabe
                continue;
            }
            for (at, unit) in text.encode_utf16().chain([0]).enumerate() {
                target.add(at).write(unit);
            }
        }
    }
    status
}

/// Searching the resources for several languages at once, which is not there: `kernel32` searches
/// them on its own.
#[unsafe(no_mangle)]
pub extern "system" fn LdrResSearchResource() -> Status {
    const NOT_IMPLEMENTED: Status = Status(0xC000_0002);
    NOT_IMPLEMENTED
}

/// Loads the driver of a service, by the path of its key.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtLoadDriver(service: *const UnicodeString) -> Status {
    NtDriverControl(comun::driver::control::LOAD, service as u64, 0, 0, 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtUnloadDriver(service: *const UnicodeString) -> Status {
    NtDriverControl(comun::driver::control::UNLOAD, service as u64, 0, 0, 0)
}

/// Touches each page a function with many variables is going to use, in order, so that the stack
/// grows. The size arrives in `rax`, and only `r10` and `r11` can be changed.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn __chkstk() {
    core::arch::naked_asm!(
        "mov r10, rax",
        "mov r11, rsp",
        "2:",
        "cmp r10, 0x1000",
        "jb 3f",
        "sub r11, 0x1000",
        "test byte ptr [r11], 0",
        "sub r10, 0x1000",
        "jmp 2b",
        "3:",
        "sub r11, r10",
        "test byte ptr [r11], 0",
        "ret",
    )
}
