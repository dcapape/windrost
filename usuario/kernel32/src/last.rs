//! The functions that were missing from `kernel32`, `powrprof`, `setupapi`, `cfgmgr32`, `netapi32`
//! and `dbghelp`. Almost all of them ask for something that mi-os does not have (power plans, INF
//! files, domains, Windows symbols) and say so with the corresponding error.

use crate::memory::{LocalAlloc, LocalReAlloc, LocalSize};
use crate::processes::{K32EnumProcessModules, K32GetModuleBaseNameW, K32GetModuleInformation};
use crate::serial::{BuildCommDCBA, BuildCommDCBW, Settings};
use crate::{Bool, FALSE, TRUE, error, fail};
use core::ptr;

// --- `kernel32` ---

/// Capabilities are granted by app stores: nobody has any.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenCapability(
    _token: u64,
    _capability: *const u8,
    has_it: *mut Bool,
) -> Bool {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe { *has_it = FALSE };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenMembershipEx(
    token: u64,
    sid: *const u8,
    _flags: u32,
    member: *mut Bool,
) -> Bool {
    unsafe { crate::security::CheckTokenMembership(token, sid, member) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalAddAtomExW(name: *const u16, _flags: u32) -> u16 {
    unsafe { crate::atoms::GlobalAddAtomW(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalAddAtomExA(name: *const u8, _flags: u32) -> u16 {
    unsafe { crate::local_atoms::GlobalAddAtomA(name) }
}

/// The timeouts of a port. `TO=ON` and `TO=OFF`, from the `mode` commands, are not looked at.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBAndTimeoutsW(
    text: *const u16,
    target: *mut Settings,
    waits: *mut [u32; 5],
) -> Bool {
    unsafe {
        if !waits.is_null() {
            *waits = [0; 5];
        }
        BuildCommDCBW(text, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildCommDCBAndTimeoutsA(
    text: *const u8,
    target: *mut Settings,
    waits: *mut [u32; 5],
) -> Bool {
    unsafe {
        if !waits.is_null() {
            *waits = [0; 5];
        }
        BuildCommDCBA(text, target)
    }
}

/// `LOADPARMS32`: only the line and how the window is shown matter.
#[repr(C)]
pub struct LoadWith {
    environment: *const u8,
    line: *const u8,
    show: *const [u16; 2],
}

/// The one from before `CreateProcess`. The line starts with a byte holding its length.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadModule(name: *const u8, with: *const LoadWith) -> u32 {
    unsafe {
        if name.is_null() || with.is_null() {
            fail(error::INVALID_PARAMETER);
            return 0;
        }
        let with = &*with;
        let mut line = alloc::vec::Vec::from(b"\"");
        line.extend_from_slice(core::ffi::CStr::from_ptr(name.cast()).to_bytes());
        line.push(b'"');
        if !with.line.is_null() && *with.line != 0 {
            line.push(b' ');
            let length = *with.line as usize;
            line.extend_from_slice(core::slice::from_raw_parts(with.line.add(1), length));
        }
        line.push(0);
        let show = with.show.as_ref().map_or(1, |show| show[1]);
        crate::misc::WinExec(line.as_ptr(), show as u32)
    }
}

/// Countries, by their two-letter name.
#[unsafe(no_mangle)]
pub extern "system" fn EnumSystemGeoNames(
    class: u32,
    callback: extern "system" fn(*const u16, u64) -> Bool,
    data: u64,
) -> Bool {
    const NATION: u32 = 16;
    if class != NATION {
        return fail(error::INVALID_FLAGS);
    }
    for name in crate::regions::names() {
        let name: alloc::vec::Vec<u16> = name.encode_utf16().chain([0]).collect();
        if callback(name.as_ptr(), data) == 0 {
            break;
        }
    }
    TRUE
}

/// One processor, in the first group.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaNodeProcessorMask2(
    node: u16,
    masks: *mut [u64; 2],
    count: u16,
    needed: *mut u16,
) -> Bool {
    unsafe {
        if !needed.is_null() {
            *needed = 1;
        }
        if masks.is_null() || count == 0 {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *masks = [0; 2];
        let Ok(node) = u8::try_from(node) else {
            return fail(error::INVALID_PARAMETER);
        };
        crate::topology::GetNumaNodeProcessorMask(node, masks.cast())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryIdleProcessorCycleTimeEx(
    group: u16,
    size: *mut u32,
    target: *mut u64,
) -> Bool {
    match group {
        0 => unsafe { crate::topology::QueryIdleProcessorCycleTime(size, target) },
        _ => fail(error::INVALID_PARAMETER),
    }
}

/// `TP_POOL_STACK_INFORMATION`: the usual ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryThreadpoolStackInformation(
    _pool: u64,
    sizes: *mut [u64; 2],
) -> Bool {
    unsafe { *sizes = [0x10_0000, 0x1000] };
    TRUE
}

/// Without AVX registers, only the usual ones are there: x87 and SSE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetXStateFeaturesMask(_context: u64, mask: *mut u64) -> Bool {
    unsafe { *mask = 0 };
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadEnabledXStateFeatures() -> u64 {
    crate::system::GetEnabledXStateFeatures()
}

/// The registers have to be those of the caller: it jumps, without entering.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub extern "system" fn RtlCaptureContext2(_context: *mut u8) {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlCaptureContext(context: *mut u8);
    }
    core::arch::naked_asm!("jmp {}", sym RtlCaptureContext)
}

/// It does not keep track of which pages have been touched: that requires reserving them that way,
/// and it is not possible.
#[unsafe(no_mangle)]
pub extern "system" fn GetWriteWatch() -> u32 {
    fail(error::INVALID_PARAMETER);
    u32::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetWriteWatch() -> u32 {
    GetWriteWatch()
}

/// With nobody registered for recovery.
#[unsafe(no_mangle)]
pub extern "system" fn GetApplicationRecoveryCallback() -> u32 {
    const NOT_IMPLEMENTED: u32 = 0x8000_4001;
    NOT_IMPLEMENTED
}

/// There are no store programs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckIsMSIXPackage(_name: *const u16, is_it: *mut Bool) -> u32 {
    unsafe { *is_it = FALSE };
    0
}

// --- `netapi32`: the blocks ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferAllocate(size: u32, target: *mut *mut u8) -> u32 {
    unsafe {
        *target = LocalAlloc(0, size as usize).cast();
        if (*target).is_null() {
            error::NOT_ENOUGH_MEMORY
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferReallocate(
    old: *mut u8,
    size: u32,
    target: *mut *mut u8,
) -> u32 {
    /// `LMEM_MOVEABLE`: it can be moved.
    const MOVES: u32 = 2;
    unsafe {
        if old.is_null() {
            return NetApiBufferAllocate(size, target);
        }
        *target = LocalReAlloc(old, size as usize, MOVES).cast();
        if (*target).is_null() {
            error::NOT_ENOUGH_MEMORY
        } else {
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetApiBufferSize(block: *mut u8, size: *mut u32) -> u32 {
    unsafe {
        *size = LocalSize(block) as u32;
    }
    0
}

// --- `dbghelp`: the images ---

/// Where the sections start and how many there are.
unsafe fn sections(headers: *const u8) -> &'static [[u32; 10]] {
    unsafe {
        let count = headers.add(6).cast::<u16>().read_unaligned() as usize;
        let optional = headers.add(20).cast::<u16>().read_unaligned() as usize;
        core::slice::from_raw_parts(headers.add(24 + optional).cast(), count)
    }
}

/// The section where an address of the already loaded image falls.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageRvaToSection(
    headers: *const u8,
    _base: u64,
    address: u32,
) -> *const [u32; 10] {
    let found = unsafe { sections(headers) }.iter().find(|section| {
        // After the name: size in memory, address, size in the file and where it is.
        let [_, _, _, start, size, ..] = **section;
        (start..start + size).contains(&address)
    });
    found.map_or(ptr::null(), |section| section)
}

/// The same, in the file as is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageRvaToVa(
    headers: *const u8,
    base: u64,
    address: u32,
    last: *mut *const [u32; 10],
) -> u64 {
    unsafe {
        let section = ImageRvaToSection(headers, base, address);
        let Some(&[_, _, _, start, _, place, ..]) = section.as_ref() else {
            return 0;
        };
        if !last.is_null() {
            *last = section;
        }
        base + (address - start + place) as u64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageDirectoryEntryToDataEx(
    base: u64,
    is_loaded: u8,
    index: u16,
    size: *mut u32,
    section: *mut *const [u32; 10],
) -> u64 {
    unsafe {
        let found = crate::symbols::ImageDirectoryEntryToData(base, is_loaded, index, size);
        let headers = base + (base as *const u32).add(15).read_unaligned() as u64;
        if !section.is_null() {
            *section = match found {
                0 => ptr::null(),
                _ => ImageRvaToSection(headers as *const u8, base, (found - base) as u32),
            };
        }
        found
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetModuleBase(process: u64, address: u32) -> u32 {
    crate::symbols::SymGetModuleBase64(process, address as u64) as u32
}

type OnModule = unsafe extern "system" fn(*const u16, u64, u32, u64) -> Bool;

/// The DLLs of a process.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModulesW64(
    process: u64,
    each: OnModule,
    argument: u64,
) -> Bool {
    let mut modules = [0u64; 512];
    let mut needed = 0;
    unsafe {
        let size = size_of_val(&modules) as u32;
        if K32EnumProcessModules(process, modules.as_mut_ptr(), size, &mut needed) == 0 {
            return FALSE;
        }
        for &base in modules.iter().take(needed as usize / 8) {
            let mut name = [0u16; 260];
            K32GetModuleBaseNameW(process, base, name.as_mut_ptr(), name.len() as u32);
            // `MODULEINFO`: where, how big it is and where it starts.
            let mut information = [0u64; 3];
            let place = information.as_mut_ptr().cast();
            K32GetModuleInformation(process, base, place, 24);
            if each(name.as_ptr(), base, information[1] as u32, argument) == 0 {
                break;
            }
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModulesExW(
    process: u64,
    each: OnModule,
    argument: u64,
) -> Bool {
    unsafe { EnumerateLoadedModulesW64(process, each, argument) }
}

type OnNarrowModule = unsafe extern "system" fn(*const u8, u64, u32, u64) -> Bool;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModules64(
    process: u64,
    each: OnNarrowModule,
    argument: u64,
) -> Bool {
    /// Who to notify, and with what.
    struct Next(OnNarrowModule, u64);
    unsafe extern "system" fn narrow(name: *const u16, base: u64, size: u32, next: u64) -> Bool {
        unsafe {
            let Next(each, argument) = *(next as *const Next);
            let name = alloc::string::String::from_utf16_lossy(crate::text::wide(name)) + "\0";
            each(name.as_ptr(), base, size, argument)
        }
    }
    let next = Next(each, argument);
    unsafe { EnumerateLoadedModulesW64(process, narrow, (&raw const next) as u64) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModulesEx(
    process: u64,
    each: OnNarrowModule,
    argument: u64,
) -> Bool {
    unsafe { EnumerateLoadedModules64(process, each, argument) }
}

// --- `cfgmgr32` and `powrprof` ---

/// 4.0, the only one there has ever been.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Version() -> u16 {
    0x0400
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Version_Ex(_machine: u64) -> u16 {
    CM_Get_Version()
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Is_Version_Available(version: u16) -> Bool {
    (version <= CM_Get_Version()) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Is_Version_Available_Ex(version: u16, _machine: u64) -> Bool {
    CM_Is_Version_Available(version)
}

/// It can be shut down, but not put to sleep.
#[unsafe(no_mangle)]
pub extern "system" fn IsPwrShutdownAllowed() -> u8 {
    1
}

// --- What does not exist ---

macro_rules! refusals {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            fail($error) as u64
        }
    )*)* };
}

/// Those that return the error, or something fixed.
macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

macro_rules! nothing {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() {}
    )* };
}

const NOT_IMPLEMENTED: u32 = 0x8000_4001;
/// `CR_CALL_NOT_IMPLEMENTED`.
const NO_CALL: u32 = 0x20;
/// `NERR_ServerNotStarted`: nobody shares anything with other machines.
const NO_SERVER: u32 = 2114;
/// `ERROR_NO_SUCH_DOMAIN`.
const NO_DOMAIN: u32 = 1355;
const NO_ACCOUNT: u32 = 0xC000_00BB;
/// "Cancel" has been pressed: `DPROMPT_CANCEL`.
const CANCELLED: u32 = 1;
/// `INVALID_HANDLE_VALUE`.
const NONE: u64 = u64::MAX;

refusals! {
    error::NOT_SUPPORTED => {
        CancelDeviceWakeupRequest RequestDeviceWakeup GetFileMUIInfo GetFileMUIPath
        GetProcessorSystemCycleTime GetThreadInformation GetUILanguageInfo HeapSummary
        SetMailslotInfo EnumSystemFirmwareTables GetAppContainerNamedObjectPath
        IsUserCetAvailableInEnvironment RegisterWaitUntilOOBECompleted
        SetThreadPreferredUILanguages2 CanUserWritePwrScheme DeletePwrScheme
        DevicePowerClose DevicePowerEnumDevices DevicePowerOpen EnumPwrSchemes
        GetActivePwrScheme GetCurrentPowerPolicies GetPwrCapabilities
        GetPwrDiskSpindownRange IsAdminOverrideActive IsPwrHibernateAllowed
        IsPwrSuspendAllowed PowerIsSettingRangeDefined ReadGlobalPwrPolicy
        ReadProcessorPwrScheme ReadPwrScheme SetActivePwrScheme ValidatePowerPolicies
        WriteGlobalPwrPolicy WriteProcessorPwrScheme WritePwrScheme
        SetupAddInstallSectionToDiskSpaceListA SetupAddInstallSectionToDiskSpaceListW
        SetupAddSectionToDiskSpaceListA SetupAddSectionToDiskSpaceListW
        SetupAddToDiskSpaceListA SetupAddToDiskSpaceListW SetupAddToSourceListA
        SetupAddToSourceListW SetupAdjustDiskSpaceListA SetupAdjustDiskSpaceListW
        SetupCancelTemporarySourceList SetupConfigureWmiFromInfSectionA
        SetupConfigureWmiFromInfSectionW SetupDestroyDiskSpaceList SetupDiAskForOEMDisk
        SetupDiBuildClassInfoList SetupDiBuildClassInfoListExA SetupDiBuildClassInfoListExW
        SetupDiCancelDriverInfoSearch SetupDiClassGuidsFromNameA
        SetupDiClassGuidsFromNameExA SetupDiClassNameFromGuidA SetupDiClassNameFromGuidExA
        SetupDiClassNameFromGuidExW SetupDiCreateDeviceInterfaceA
        SetupDiCreateDeviceInterfaceW SetupDiDeleteDevRegKey
        SetupDiDeleteDeviceInterfaceRegKey SetupDiDestroyClassImageList
        SetupDiGetActualModelsSectionA SetupDiGetActualModelsSectionW
        SetupDiGetActualSectionToInstallA SetupDiGetActualSectionToInstallExA
        SetupDiGetActualSectionToInstallExW SetupDiGetActualSectionToInstallW
        SetupDiGetClassBitmapIndex SetupDiGetClassDescriptionA SetupDiGetClassDescriptionExA
        SetupDiGetClassDescriptionExW SetupDiGetClassDescriptionW
        SetupDiGetClassDevPropertySheetsA SetupDiGetClassDevPropertySheetsW
        SetupDiGetClassImageIndex SetupDiGetClassImageList SetupDiGetClassImageListExA
        SetupDiGetClassImageListExW SetupDiGetClassInstallParamsA SetupDiGetClassPropertyExW
        SetupDiGetClassPropertyKeys SetupDiGetClassPropertyKeysExW SetupDiGetClassPropertyW
        SetupDiGetClassRegistryPropertyA SetupDiGetClassRegistryPropertyW
        SetupDiGetCustomDevicePropertyA SetupDiGetCustomDevicePropertyW
        SetupDiGetDeviceInfoListClass SetupDiGetDeviceInfoListDetailA
        SetupDiGetDeviceInterfacePropertyKeys SetupDiGetDriverInstallParamsA
        SetupDiGetHwProfileFriendlyNameA SetupDiGetHwProfileFriendlyNameExA
        SetupDiGetHwProfileFriendlyNameExW SetupDiGetHwProfileFriendlyNameW
        SetupDiGetHwProfileList SetupDiGetHwProfileListExA SetupDiGetHwProfileListExW
        SetupDiGetINFClassA SetupDiGetSelectedDriverA SetupDiInstallClassA
        SetupDiInstallClassExA SetupDiInstallClassExW SetupDiInstallClassW
        SetupDiInstallDevice SetupDiInstallDeviceInterfaces SetupDiInstallDriverFiles
        SetupDiLoadClassIcon SetupDiLoadDeviceIcon SetupDiRegisterCoDeviceInstallers
        SetupDiRemoveDeviceInterface SetupDiSelectBestCompatDrv SetupDiSelectDevice
        SetupDiSelectOEMDrv SetupDiSetClassPropertyExW SetupDiSetClassPropertyW
        SetupDiSetClassRegistryPropertyA SetupDiSetClassRegistryPropertyW
        SetupDiSetDeviceInterfaceDefault SetupDiSetDeviceInterfacePropertyW
        SetupDiSetDriverInstallParamsA SetupDiSetSelectedDriverA SetupDiUnremoveDevice
        SetupEnumInfSectionsA SetupEnumInfSectionsW SetupFindFirstLineA
        SetupFindNextMatchLineA SetupFreeSourceListA SetupFreeSourceListW
        SetupGetBackupInformationA SetupGetBackupInformationW SetupGetBinaryField
        SetupGetFileCompressionInfoExA SetupGetFileCompressionInfoExW SetupGetFileQueueCount
        SetupGetFileQueueFlags SetupGetInfDriverStoreLocationA
        SetupGetInfDriverStoreLocationW SetupGetInfFileListA SetupGetInfInformationA
        SetupGetInfPublishedNameA SetupGetInfPublishedNameW SetupGetLineByIndexA
        SetupGetLineByIndexW SetupGetLineTextA SetupGetLineTextW SetupGetMultiSzFieldA
        SetupGetMultiSzFieldW SetupGetNonInteractiveMode SetupGetSourceFileLocationA
        SetupGetSourceFileLocationW SetupGetSourceFileSizeA SetupGetSourceFileSizeW
        SetupGetSourceInfoA SetupGetStringFieldA SetupGetTargetPathA SetupGetTargetPathW
        SetupInstallFileA SetupInstallFileExA SetupInstallFileExW SetupInstallFileW
        SetupInstallFilesFromInfSectionA SetupInstallFromInfSectionA
        SetupInstallServicesFromInfSectionA SetupInstallServicesFromInfSectionExA
        SetupInstallServicesFromInfSectionExW SetupLogErrorA SetupLogErrorW SetupLogFileA
        SetupLogFileW SetupOpenAppendInfFileA SetupOpenAppendInfFileW SetupOpenLog
        SetupPrepareQueueForRestoreA SetupPrepareQueueForRestoreW
        SetupQueryDrivesInDiskSpaceListA SetupQueryDrivesInDiskSpaceListW SetupQueryFileLogA
        SetupQueryFileLogW SetupQueryInfFileInformationA SetupQueryInfFileInformationW
        SetupQueryInfOriginalFileInformationA SetupQueryInfOriginalFileInformationW
        SetupQueryInfVersionInformationA SetupQuerySourceListA SetupQuerySourceListW
        SetupQuerySpaceRequiredOnDriveA SetupQuerySpaceRequiredOnDriveW SetupQueueCopyA
        SetupQueueCopyIndirectA SetupQueueCopyIndirectW SetupQueueCopySectionA
        SetupQueueCopySectionW SetupQueueDefaultCopyA SetupQueueDefaultCopyW
        SetupQueueDeleteA SetupQueueDeleteSectionA SetupQueueDeleteSectionW
        SetupQueueDeleteW SetupQueueRenameA SetupQueueRenameSectionA
        SetupQueueRenameSectionW SetupQueueRenameW SetupRemoveFileLogEntryA
        SetupRemoveFileLogEntryW SetupRemoveFromDiskSpaceListA SetupRemoveFromDiskSpaceListW
        SetupRemoveFromSourceListA SetupRemoveFromSourceListW
        SetupRemoveInstallSectionFromDiskSpaceListA
        SetupRemoveInstallSectionFromDiskSpaceListW SetupRemoveSectionFromDiskSpaceListA
        SetupRemoveSectionFromDiskSpaceListW SetupScanFileQueueA SetupSetDirectoryIdA
        SetupSetDirectoryIdExA SetupSetDirectoryIdExW SetupSetDirectoryIdW
        SetupSetFileQueueAlternatePlatformA SetupSetFileQueueAlternatePlatformW
        SetupSetFileQueueFlags SetupSetNonInteractiveMode SetupSetPlatformPathOverrideA
        SetupSetPlatformPathOverrideW SetupSetSourceListA SetupSetSourceListW
        SetupTerminateFileLog SetupUninstallNewlyCopiedInfs SetupUninstallOEMInfA
        SetupVerifyInfFileA SetupGetThreadLogToken SetupDiDrawMiniIcon SetupGetFieldCount
        SetupDiGetWizardPage SetupCreateDiskSpaceListA SetupCreateDiskSpaceListW
        SetupDuplicateDiskSpaceListA SetupDuplicateDiskSpaceListW
    }
    // The Windows symbols are not here: only the functions that each DLL exports are known.
    error::INVALID_ADDRESS => {
        DbgHelpCreateUserDump DbgHelpCreateUserDumpW EnumDirTree EnumDirTreeW
        EnumerateLoadedModules FindDebugInfoFile FindDebugInfoFileEx FindDebugInfoFileExW
        FindExecutableImage FindExecutableImageEx FindExecutableImageExW FindFileInPath
        FindFileInSearchPath GetSymLoadError GetTimestampForLoadedLibrary
        MiniDumpReadDumpStream RangeMapAddPeImageSections RangeMapCreate RangeMapRead
        RangeMapRemove RangeMapWrite ReportSymbolLoadSummary SearchTreeForFile
        SearchTreeForFileW StackWalk StackWalk2 SymAddSourceStream SymAddSourceStreamA
        SymAddSourceStreamW SymAddSymbol SymAddSymbolW SymAddrIncludeInlineTrace
        SymCompareInlineTrace SymDeleteSymbol SymDeleteSymbolW SymEnumLines SymEnumLinesW
        SymEnumProcesses SymEnumSourceFileTokens SymEnumSourceFiles SymEnumSourceFilesW
        SymEnumSourceLines SymEnumSourceLinesW SymEnumSym SymEnumSymbols SymEnumSymbolsEx
        SymEnumSymbolsExW SymEnumSymbolsForAddr SymEnumSymbolsForAddrW SymEnumSymbolsW
        SymEnumTypes SymEnumTypesByName SymEnumTypesByNameW SymEnumTypesW
        SymEnumerateModules SymEnumerateModules64 SymEnumerateModulesW64 SymEnumerateSymbols
        SymEnumerateSymbols64 SymEnumerateSymbolsW SymEnumerateSymbolsW64
        SymFindDebugInfoFile SymFindDebugInfoFileW SymFindExecutableImage
        SymFindExecutableImageW SymFindFileInPath SymFindFileInPathW SymFromIndex
        SymFromIndexW SymFromInlineContext SymFromInlineContextW SymFromName SymFromNameW
        SymFromToken SymFromTokenW SymFunctionTableAccess
        SymFunctionTableAccess64AccessRoutines SymGetExtendedOption SymGetFileLineOffsets64
        SymGetHomeDirectory SymGetHomeDirectoryW SymGetLineFromAddr
        SymGetLineFromInlineContext SymGetLineFromInlineContextW SymGetLineFromName
        SymGetLineFromName64 SymGetLineFromNameW64 SymGetLineNext SymGetLineNext64
        SymGetLineNextW64 SymGetLinePrev SymGetLinePrev64 SymGetLinePrevW64 SymGetModuleInfo
        SymGetModuleInfoW SymGetModuleInfoW64 SymGetOmaps SymGetScope SymGetScopeW
        SymGetSearchPath SymGetSourceFile SymGetSourceFileChecksum SymGetSourceFileChecksumW
        SymGetSourceFileFromToken SymGetSourceFileFromTokenByTokenName
        SymGetSourceFileFromTokenByTokenNameW SymGetSourceFileFromTokenW
        SymGetSourceFileToken SymGetSourceFileTokenByTokenName
        SymGetSourceFileTokenByTokenNameW SymGetSourceFileTokenW SymGetSourceFileW
        SymGetSourceVarFromToken SymGetSourceVarFromTokenW SymGetSymFromAddr
        SymGetSymFromAddr64 SymGetSymFromName SymGetSymFromName64 SymGetSymNext
        SymGetSymNext64 SymGetSymPrev SymGetSymPrev64 SymGetSymbolFile SymGetSymbolFileW
        SymGetTypeFromName SymGetTypeFromNameW SymGetTypeInfo SymGetTypeInfoEx
        SymGetUnwindInfo SymLoadModule SymLoadModule64 SymLoadModuleEx SymMatchFileName
        SymMatchFileNameW SymMatchString SymMatchStringA SymMatchStringW SymNext SymNextW
        SymPrev SymPrevW SymQueryInlineTrace SymRegisterCallback SymRegisterCallback64
        SymRegisterCallbackW64 SymRegisterFunctionEntryCallback
        SymRegisterFunctionEntryCallback64 SymSearch SymSearchW SymSetContext
        SymSetExtendedOption SymSetHomeDirectory SymSetHomeDirectoryW SymSetParentWindow
        SymSetScopeFromAddr SymSetScopeFromIndex SymSetScopeFromInlineContext
        SymSetSearchPath SymSrvDeltaName SymSrvDeltaNameW SymSrvGetFileIndexString
        SymSrvGetFileIndexStringW SymSrvGetFileIndexes SymSrvGetFileIndexesW
        SymSrvGetSupplement SymSrvGetSupplementW SymSrvIsStore SymSrvIsStoreW
        SymSrvStoreFile SymSrvStoreFileW SymSrvStoreSupplement SymSrvStoreSupplementW
        SymUnDName SymUnDName64 SymUnloadModule SymUnloadModule64 UnDecorateSymbolNameW
    }
}

answers! {
    error::NOT_SUPPORTED => u32 {
        DevicePowerSetDeviceState PowerCanRestoreIndividualDefaultPowerScheme
        PowerCreatePossibleSetting PowerCreateSetting PowerDeleteScheme PowerDuplicateScheme
        PowerEnumerate PowerImportPowerScheme PowerOpenSystemPowerKey PowerOpenUserPowerKey
        PowerReadACDefaultIndex PowerReadDCDefaultIndex PowerReadDescription
        PowerReadFriendlyName PowerReadIconResourceSpecifier PowerReadPossibleDescription
        PowerReadPossibleFriendlyName PowerReadPossibleValue PowerReadSettingAttributes
        PowerReadValueIncrement PowerReadValueMax PowerReadValueMin
        PowerReadValueUnitsSpecifier PowerRemovePowerSetting PowerReplaceDefaultPowerSchemes
        PowerReportThermalEvent PowerRestoreDefaultPowerSchemes
        PowerRestoreIndividualDefaultPowerScheme PowerSettingAccessCheck
        PowerSettingAccessCheckEx PowerWriteACDefaultIndex PowerWriteDCDefaultIndex
        PowerWriteDescription PowerWriteFriendlyName PowerWriteIconResourceSpecifier
        PowerWritePossibleDescription PowerWritePossibleFriendlyName PowerWritePossibleValue
        PowerWriteValueIncrement PowerWriteValueMax PowerWriteValueMin
        PowerWriteValueUnitsSpecifier SetupDecompressOrCopyFileA
        SetupGetFileCompressionInfoA SetupGetFileCompressionInfoW DavAddConnection
        DavDeleteConnection I_NetLogonControl2 NetAccessAdd NetAccessDel NetAccessEnum
        NetAccessGetInfo NetAccessGetUserPerms NetAccessSetInfo NetAddAlternateComputerName
        NetEnumerateComputerNames NetGetDisplayInformationIndex NetGroupAdd NetGroupAddUser
        NetGroupDel NetGroupDelUser NetGroupGetUsers NetGroupSetInfo NetGroupSetUsers
        NetLocalGroupAdd NetLocalGroupAddMember NetLocalGroupAddMembers NetLocalGroupDel
        NetLocalGroupDelMember NetLocalGroupDelMembers NetLocalGroupSetInfo
        NetLocalGroupSetMembers NetQueryDisplayInformation NetRemoteComputerSupports
        NetRemoteTOD NetRemoveAlternateComputerName NetSetPrimaryComputerName
        NetUserGetGroups NetUserSetGroups NetValidateName NetWkstaSetInfo
        NetWkstaTransportAdd NetWkstaTransportDel NetWkstaTransportEnum NetWkstaUserGetInfo
        NetWkstaUserSetInfo PerfStartProvider
    }
    NO_SERVER => u32 {
        NetAlertRaise NetAlertRaiseEx NetAuditClear NetAuditRead NetAuditWrite NetConfigGet
        NetConfigGetAll NetConfigSet NetConnectionEnum NetDfsAdd NetDfsAddFtRoot
        NetDfsAddRootTarget NetDfsAddStdRoot NetDfsEnum NetDfsGetClientInfo
        NetDfsGetFtContainerSecurity NetDfsGetInfo NetDfsGetSecurity
        NetDfsGetStdContainerSecurity NetDfsGetSupportedNamespaceVersion NetDfsMove
        NetDfsRemove NetDfsRemoveFtRoot NetDfsRemoveFtRootForced NetDfsRemoveRootTarget
        NetDfsRemoveStdRoot NetDfsSetClientInfo NetDfsSetFtContainerSecurity NetDfsSetInfo
        NetDfsSetSecurity NetDfsSetStdContainerSecurity NetErrorLogClear NetErrorLogRead
        NetErrorLogWrite NetFileClose NetFileEnum NetFileGetInfo NetMessageBufferSend
        NetMessageNameAdd NetMessageNameDel NetMessageNameEnum NetMessageNameGetInfo
        NetReplExportDirAdd NetReplExportDirDel NetReplExportDirEnum NetReplExportDirGetInfo
        NetReplExportDirLock NetReplExportDirSetInfo NetReplExportDirUnlock NetReplGetInfo
        NetReplImportDirAdd NetReplImportDirDel NetReplImportDirEnum NetReplImportDirGetInfo
        NetReplImportDirLock NetReplImportDirUnlock NetReplSetInfo NetScheduleJobAdd
        NetScheduleJobDel NetScheduleJobEnum NetScheduleJobGetInfo NetServerAliasAdd
        NetServerAliasDel NetServerAliasEnum NetServerComputerNameAdd
        NetServerComputerNameDel NetServerDiskEnum NetServerSetInfo NetServerTransportAdd
        NetServerTransportAddEx NetServerTransportDel NetServerTransportEnum
        NetServiceControl NetServiceEnum NetServiceGetInfo NetServiceInstall NetSessionDel
        NetSessionGetInfo NetShareCheck NetShareDelEx NetShareDelSticky NetShareEnumSticky
        NetShareSetInfo NetUseDel NetUseEnum NetUseGetInfo
    }
    NO_DOMAIN => u32 {
        DsAddressToSiteNamesA DsAddressToSiteNamesExA DsAddressToSiteNamesExW
        DsAddressToSiteNamesW DsDeregisterDnsHostRecordsA DsDeregisterDnsHostRecordsW
        DsEnumerateDomainTrustsA DsEnumerateDomainTrustsW DsGetDcNextA DsGetDcNextW
        DsGetDcOpenA DsGetDcOpenW DsGetDcSiteCoverageA DsGetDcSiteCoverageW
        DsGetForestTrustInformationW DsGetSiteNameA DsMergeForestTrustInformationW
        DsValidateSubnetNameA DsValidateSubnetNameW NetCreateProvisioningPackage
        NetGetJoinableOUs NetJoinDomain NetProvisionComputerAccount NetRenameMachineInDomain
        NetRequestOfflineDomainJoin NetRequestProvisioningPackageInstall NetUnjoinDomain
    }
    NO_ACCOUNT => u32 {
        NetAddServiceAccount NetEnumerateServiceAccounts NetIsServiceAccount
        NetQueryServiceAccount NetRemoveServiceAccount
    }
    NO_CALL => u32 {
        CM_Add_Empty_Log_Conf CM_Add_Empty_Log_Conf_Ex CM_Add_IDA CM_Add_IDW CM_Add_ID_ExA
        CM_Add_ID_ExW CM_Add_Range CM_Add_Res_Des CM_Add_Res_Des_Ex CM_Connect_MachineA
        CM_Create_DevNodeA CM_Create_DevNodeW CM_Create_DevNode_ExA CM_Create_DevNode_ExW
        CM_Create_Range_List CM_Delete_Class_Key CM_Delete_Class_Key_Ex
        CM_Delete_DevNode_Key CM_Delete_DevNode_Key_Ex CM_Delete_Device_Interface_KeyA
        CM_Delete_Device_Interface_KeyW CM_Delete_Device_Interface_Key_ExA
        CM_Delete_Device_Interface_Key_ExW CM_Delete_Range CM_Detect_Resource_Conflict
        CM_Detect_Resource_Conflict_Ex CM_Disable_DevNode_Ex CM_Dup_Range_List
        CM_Enable_DevNode_Ex CM_Enumerate_Classes CM_Enumerate_Classes_Ex
        CM_Enumerate_EnumeratorsA CM_Enumerate_EnumeratorsW CM_Enumerate_Enumerators_ExA
        CM_Enumerate_Enumerators_ExW CM_Find_Range CM_First_Range CM_Free_Log_Conf
        CM_Free_Log_Conf_Ex CM_Free_Range_List CM_Free_Res_Des CM_Free_Res_Des_Ex
        CM_Free_Resource_Conflict_Handle CM_Get_Child_Ex CM_Get_Class_Key_NameA
        CM_Get_Class_Key_NameW CM_Get_Class_Key_Name_ExA CM_Get_Class_Key_Name_ExW
        CM_Get_Class_NameA CM_Get_Class_NameW CM_Get_Class_Name_ExA CM_Get_Class_Name_ExW
        CM_Get_Class_PropertyW CM_Get_Class_Property_ExW CM_Get_Class_Property_Keys
        CM_Get_Class_Property_Keys_Ex CM_Get_Class_Registry_PropertyA
        CM_Get_Class_Registry_PropertyW CM_Get_Depth CM_Get_Depth_Ex
        CM_Get_DevNode_Custom_PropertyA CM_Get_DevNode_Custom_PropertyW
        CM_Get_DevNode_Custom_Property_ExA CM_Get_DevNode_Custom_Property_ExW
        CM_Get_DevNode_Property_ExW CM_Get_DevNode_Property_Keys
        CM_Get_DevNode_Property_Keys_Ex CM_Get_DevNode_Registry_Property_ExA
        CM_Get_DevNode_Registry_Property_ExW CM_Get_Device_ID_ExA CM_Get_Device_ID_ListA
        CM_Get_Device_ID_List_ExA CM_Get_Device_ID_List_ExW CM_Get_Device_ID_List_SizeA
        CM_Get_Device_ID_List_Size_ExA CM_Get_Device_ID_List_Size_ExW
        CM_Get_Device_ID_Size_Ex CM_Get_Device_Interface_AliasA
        CM_Get_Device_Interface_Alias_ExA CM_Get_Device_Interface_Alias_ExW
        CM_Get_Device_Interface_ListA CM_Get_Device_Interface_List_ExA
        CM_Get_Device_Interface_List_ExW CM_Get_Device_Interface_List_SizeA
        CM_Get_Device_Interface_List_Size_ExA CM_Get_Device_Interface_List_Size_ExW
        CM_Get_Device_Interface_Property_ExW CM_Get_Device_Interface_Property_KeysW
        CM_Get_Device_Interface_Property_Keys_ExW CM_Get_First_Log_Conf_Ex
        CM_Get_Global_State CM_Get_Global_State_Ex CM_Get_HW_Prof_FlagsA
        CM_Get_HW_Prof_FlagsW CM_Get_HW_Prof_Flags_ExA CM_Get_HW_Prof_Flags_ExW
        CM_Get_Hardware_Profile_InfoA CM_Get_Hardware_Profile_InfoW
        CM_Get_Hardware_Profile_Info_ExA CM_Get_Hardware_Profile_Info_ExW
        CM_Get_Log_Conf_Priority CM_Get_Log_Conf_Priority_Ex CM_Get_Next_Log_Conf
        CM_Get_Next_Log_Conf_Ex CM_Get_Next_Res_Des_Ex CM_Get_Parent_Ex
        CM_Get_Res_Des_Data_Ex CM_Get_Res_Des_Data_Size_Ex CM_Get_Resource_Conflict_Count
        CM_Get_Resource_Conflict_DetailsA CM_Get_Resource_Conflict_DetailsW
        CM_Get_Sibling_Ex CM_Intersect_Range_List CM_Invert_Range_List
        CM_Is_Dock_Station_Present CM_Is_Dock_Station_Present_Ex CM_Locate_DevNode_ExA
        CM_Merge_Range_List CM_Modify_Res_Des CM_Modify_Res_Des_Ex CM_Move_DevNode
        CM_Move_DevNode_Ex CM_Next_Range CM_Open_Class_KeyA CM_Open_Class_KeyW
        CM_Open_Class_Key_ExA CM_Open_Class_Key_ExW CM_Open_DevNode_Key_Ex
        CM_Open_Device_Interface_KeyA CM_Open_Device_Interface_Key_ExA
        CM_Open_Device_Interface_Key_ExW CM_Query_And_Remove_SubTreeA
        CM_Query_And_Remove_SubTreeW CM_Query_And_Remove_SubTree_ExA
        CM_Query_And_Remove_SubTree_ExW CM_Query_Arbitrator_Free_Data
        CM_Query_Arbitrator_Free_Data_Ex CM_Query_Arbitrator_Free_Size
        CM_Query_Arbitrator_Free_Size_Ex CM_Query_Remove_SubTree CM_Query_Remove_SubTree_Ex
        CM_Query_Resource_Conflict_List CM_Reenumerate_DevNode_Ex CM_Register_Device_Driver
        CM_Register_Device_Driver_Ex CM_Register_Device_InterfaceA
        CM_Register_Device_InterfaceW CM_Register_Device_Interface_ExA
        CM_Register_Device_Interface_ExW CM_Remove_SubTree CM_Remove_SubTree_Ex
        CM_Request_Device_EjectA CM_Request_Device_Eject_ExA CM_Request_Device_Eject_ExW
        CM_Request_Eject_PC CM_Request_Eject_PC_Ex CM_Run_Detection CM_Run_Detection_Ex
        CM_Set_Class_PropertyW CM_Set_Class_Property_ExW CM_Set_Class_Registry_PropertyA
        CM_Set_Class_Registry_PropertyW CM_Set_DevNode_Problem CM_Set_DevNode_Problem_Ex
        CM_Set_DevNode_PropertyW CM_Set_DevNode_Property_ExW
        CM_Set_DevNode_Registry_PropertyA CM_Set_DevNode_Registry_PropertyW
        CM_Set_DevNode_Registry_Property_ExA CM_Set_DevNode_Registry_Property_ExW
        CM_Set_Device_Interface_PropertyW CM_Set_Device_Interface_Property_ExW
        CM_Set_HW_Prof CM_Set_HW_Prof_Ex CM_Set_HW_Prof_FlagsA CM_Set_HW_Prof_FlagsW
        CM_Set_HW_Prof_Flags_ExA CM_Set_HW_Prof_Flags_ExW CM_Setup_DevNode
        CM_Setup_DevNode_Ex CM_Test_Range_Available CM_Uninstall_DevNode
        CM_Uninstall_DevNode_Ex CM_Unregister_Device_InterfaceA
        CM_Unregister_Device_InterfaceW CM_Unregister_Device_Interface_ExA
        CM_Unregister_Device_Interface_ExW
    }
    NOT_IMPLEMENTED => u32 {
        SwDeviceGetLifetime SwDeviceInterfacePropertySet SwDeviceInterfaceRegister
        SwDeviceInterfaceSetState SwDevicePropertySet
    }
    CANCELLED => u32 {
        SetupBackupErrorA SetupBackupErrorW SetupCopyErrorA SetupCopyErrorW
        SetupDeleteErrorA SetupDeleteErrorW SetupPromptForDiskA SetupPromptForDiskW
        SetupRenameErrorA SetupRenameErrorW
    }
    -1 => i32 {
        SetupGetLineCountA SetupGetLineCountW SetupPromptReboot
    }
    NONE => u64 {
        SetupInitializeFileLogA SetupInitializeFileLogW SetupDiCreateDevRegKeyA
        SetupDiCreateDeviceInterfaceRegKeyA SetupDiOpenClassRegKeyExA
    }
    0 => u32 {
        CMP_WaitNoPendingInstallEvents
    }
}

nothing! {
    FreeMemoryJobObject RestoreThreadPreferredUILanguages SetupCloseLog SetupSetThreadLogToken
    SetupWriteTextLog SetupWriteTextLogError SetupWriteTextLogInfLine SwMemFree DsGetDcCloseW
    RangeMapFree RemoveInvalidModuleList SetCheckUserInterruptShared SetSymLoadError
}

/// Without counters of its own there is nobody to ask.
#[unsafe(no_mangle)]
pub extern "system" fn PerfQueryInstance() -> u64 {
    fail(error::NOT_FOUND) as u64
}
