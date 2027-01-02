//! Services of Windows that windrost does not have. Programs ask for them in their file, and would not
//! start without their DLLs, but they know how to do without them if they are told so.

use crate::registry::RegGetValueW;
use crate::{Bool, error, fail};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::window::operation;
use core::ptr::null_mut;

/// Functions that give the error themselves.
macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

/// Functions that give zero and leave the error for `GetLastError`.
macro_rules! refuses {
    ($($error:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail($error);
            0
        }
    )*)* };
}

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;

// --- `cldapi`: folders stored in the cloud that are downloaded when they are opened ---

const CLOUD_NOT_SUPPORTED: i32 = 0x8007_017B_u32 as i32;
const NOT_A_CLOUD_FILE: i32 = 0x8007_0178_u32 as i32;
const NOT_UNDER_SYNC_ROOT: i32 = 0x8007_0186_u32 as i32;

answers! {
    CLOUD_NOT_SUPPORTED => i32 {
        CfGetPlatformInfo CfRegisterSyncRoot CfConnectSyncRoot CfCreatePlaceholders
        CfConvertToPlaceholder CfOpenFileWithOplock CfExecute CfReportProviderProgress
        CfReportProviderProgress2 CfReportSyncStatus CfUpdateSyncProviderStatus
        CfQuerySyncProviderStatus CfGetTransferKey
    }
    NOT_UNDER_SYNC_ROOT => i32 {
        CfUnregisterSyncRoot CfGetSyncRootInfoByPath CfGetSyncRootInfoByHandle
    }
    NOT_A_CLOUD_FILE => i32 {
        CfGetPlaceholderInfo CfGetPlaceholderRangeInfo CfUpdatePlaceholder CfRevertPlaceholder
        CfHydratePlaceholder CfDehydratePlaceholder CfSetPinState CfSetInSyncState
        CfSetCorrelationVector CfGetCorrelationVector
    }
    E_HANDLE => i32 { CfDisconnectSyncRoot }
    // `CF_PLACEHOLDER_STATE_NO_STATES`: it is an ordinary file.
    0 => u32 {
        CfGetPlaceholderStateFromAttributeTag CfGetPlaceholderStateFromFileInfo
        CfGetPlaceholderStateFromFindData
    }
}

// --- `rstrtmgr`: closing whoever has a file open and opening it again later ---

answers! {
    error::NOT_SUPPORTED => u32 { RmStartSession RmJoinSession }
    error::INVALID_HANDLE => u32 {
        RmEndSession RmRegisterResources RmGetList RmShutdown RmRestart RmCancelCurrentTask
        RmAddFilter RmRemoveFilter RmGetFilterList
    }
}

// --- `newdev`: installing drivers of Windows ---

refuses! {
    // The rest is in `devices/newdev.rs`. The Device Manager has its own assistant.
    error::NOT_SUPPORTED => Bool { DiShowUpdateDevice }
}

// --- `tbs`: the security chip of the computer ---

/// `TBS_E_TPM_NOT_FOUND`.
const NO_CHIP: u32 = 0x8028_400F;

answers! {
    NO_CHIP => u32 {
        Tbsi_Context_Create Tbsi_GetDeviceInfo Tbsi_Get_TCG_Log Tbsi_Get_TCG_Log_Ex
        Tbsi_Get_OwnerAuth Tbsi_Physical_Presence_Command Tbsip_Context_Close
        Tbsip_Submit_Command Tbsip_Cancel_Commands
    }
}

// --- `winbio`: fingerprints and faces ---

/// `WINBIO_E_UNSUPPORTED_FACTOR`: there is no reader for that.
const NO_READER: i32 = 0x8009_8001_u32 as i32;

answers! {
    NO_READER => i32 {
        WinBioEnumBiometricUnits WinBioEnumDatabases WinBioEnumEnrollments
        WinBioEnumServiceProviders WinBioOpenSession
    }
    E_HANDLE => i32 {
        WinBioCloseSession WinBioCancel WinBioVerify WinBioIdentify WinBioWait
        WinBioLocateSensor
    }
    // There is nothing to free.
    0 => i32 { WinBioFree }
}

// --- `fwpuclnt`: the filters of the Windows firewall ---

/// `EPT_S_NOT_REGISTERED`: what Windows answers when the service is stopped.
const NO_FILTERING: u32 = 1753;

answers! {
    NO_FILTERING => u32 {
        FwpmGetAppIdFromFileName0 FwpmCalloutDeleteByKey0 FwpmEngineClose0 FwpmFilterAdd0
        FwpmFilterCreateEnumHandle0 FwpmFilterDeleteById0 FwpmFilterDeleteByKey0
        FwpmFilterDestroyEnumHandle0 FwpmFilterEnum0 FwpmSubLayerAdd0 FwpmSubLayerDeleteByKey0
        FwpmTransactionBegin0 FwpmTransactionCommit0 FwpmTransactionAbort0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FwpmEngineOpen0(
    _server: *const u16,
    _authentication: u32,
    _identity: u64,
    _session: u64,
    engine: *mut u64,
) -> u32 {
    if !engine.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *engine = 0 };
    }
    NO_FILTERING
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FwpmFreeMemory0(block: *mut u64) {
    if !block.is_null() {
        // SAFETY: the caller guarantees it. No function here gives a block.
        unsafe { *block = 0 };
    }
}

// --- `httpapi`: the web server that Windows shares among its programs ---

answers! {
    error::NOT_SUPPORTED => u32 {
        HttpInitialize HttpCreateServerSession HttpCreateRequestQueue HttpCreateHttpHandle
    }
    error::INVALID_HANDLE => u32 {
        HttpTerminate HttpCreateUrlGroup HttpCloseServerSession HttpCloseUrlGroup
        HttpCloseRequestQueue HttpShutdownRequestQueue HttpAddUrlToUrlGroup
        HttpRemoveUrlFromUrlGroup HttpSetUrlGroupProperty HttpReceiveHttpRequest
        HttpReceiveRequestEntityBody HttpSendHttpResponse HttpSendResponseEntityBody
        HttpCancelHttpRequest HttpAddUrl HttpRemoveUrl
    }
}

// --- The rest ---

/// `dbgeng`: the Windows debugger.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DebugCreate(_id: *const u8, target: *mut u64) -> i32 {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

answers! {
    // `ndfapi`: the wizard that looks for what is wrong with the network.
    E_NOTIMPL => i32 {
        NdfCreateIncident NdfCreateWebIncident NdfCreateWebIncidentEx NdfCreateDNSIncident
        NdfCreateConnectivityIncident NdfCreateWinSockIncident NdfCreateSharingIncident
        NdfCreateNetConnectionIncident
    }
    E_HANDLE => i32 {
        NdfExecuteDiagnosis NdfDiagnoseIncident NdfRepairIncident NdfCancelIncident
        NdfCloseIncident NdfGetTraceFile
    }
    // `nci`: the names of the network cards.
    error::NOT_SUPPORTED => u32 { NciSetConnectionName NciGetConnectionName }
}

/// `sas`: as if Ctrl+Alt+Del had been pressed. Only the services can, and only if the policy
/// `SoftwareSASGeneration` lets them, which as in Windows is not so if nobody has said anything.
#[unsafe(no_mangle)]
pub extern "system" fn SendSAS(_as_user: Bool) {
    const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
    const PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    const ONLY_DWORD: u32 = 0x10;
    const SERVICES: u32 = 1;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtUserWindowControl(what: u32, window: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
    }
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (path, name) = (units(PATH), units("SoftwareSASGeneration"));
    let (mut policy, mut size) = (0u32, 4);
    // SAFETY: the texts end in a null, there is room for a number, and what is asked of the kernel,
    // which checks who does it, has no pointers.
    unsafe {
        let status = RegGetValueW(
            LOCAL_MACHINE,
            path.as_ptr(),
            name.as_ptr(),
            ONLY_DWORD,
            null_mut(),
            (&raw mut policy).cast(),
            &mut size,
        );
        if status == 0 && policy & SERVICES != 0 {
            NtUserWindowControl(operation::ASK_ATTENTION, 0, 0, 0, 0, 0);
        }
    }
}

refuses! {
    // `ext-ms-win-advapi32-safer`: no rule forbids running anything.
    error::NOT_FOUND => Bool { SaferiSearchMatchingHashRules }
}

// --- `credui`: the window that asks for a password ---

/// `ERROR_NO_SUCH_LOGON_SESSION`: what `credentials.rs` answers. Nobody asks for one here yet.
const NO_STORE: u32 = 1312;

answers! {
    NO_STORE => u32 {
        CredUIPromptForCredentialsA CredUIPromptForCredentialsW
        CredUIPromptForWindowsCredentialsA CredUIPromptForWindowsCredentialsW
        CredUICmdLinePromptForCredentialsA CredUICmdLinePromptForCredentialsW
        CredUIConfirmCredentialsA CredUIConfirmCredentialsW CredUIReadSSOCredW
        CredUIStoreSSOCredW SspiPromptForCredentialsA SspiPromptForCredentialsW
    }
}

refuses! {
    error::NOT_SUPPORTED => Bool {
        CredPackAuthenticationBufferA CredPackAuthenticationBufferW
        CredUnPackAuthenticationBufferA CredUnPackAuthenticationBufferW
    }
}

/// Splits `domain\user`. In `user@domain` everything is the user.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredUIParseUserNameW(
    name: *const u16,
    user: *mut u16,
    user_size: u32,
    domain: *mut u16,
    domain_size: u32,
) -> u32 {
    use crate::text::{copy_text, wide};
    const INVALID_ACCOUNT_NAME: u32 = 1315;
    if name.is_null() || user.is_null() || domain.is_null() || user_size == 0 || domain_size == 0 {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the text and the two places.
    unsafe {
        let name = wide(name);
        let (before, after) = match name.iter().position(|&unit| unit == b'\\' as u16) {
            Some(at) => (&name[..at], &name[at + 1..]),
            None if name.contains(&(b'@' as u16)) => (&name[..0], name),
            None => return INVALID_ACCOUNT_NAME,
        };
        if after.is_empty() {
            return INVALID_ACCOUNT_NAME;
        }
        if after.len() >= user_size as usize || before.len() >= domain_size as usize {
            return error::INSUFFICIENT_BUFFER;
        }
        copy_text(after, user, user_size);
        copy_text(before, domain, domain_size);
    }
    0
}

// --- `esent`: the databases of Windows for programs ---

/// `JET_errFeatureNotAvailable`.
const NO_DATABASES: i32 = -1001;

answers! {
    NO_DATABASES => i32 {
        JetAttachDatabase2W JetAttachDatabaseW JetBeginSessionA JetBeginSessionW JetBeginTransaction
        JetCloseDatabase JetCloseTable JetCommitTransaction JetCreateInstance2W JetCreateInstanceW
        JetDetachDatabase2W JetDetachDatabaseW JetEndSession JetGetSystemParameterW
        JetGetTableColumnInfoW JetGetDatabaseFileInfoW JetInit JetInit3W JetMakeKey JetMove
        JetOpenDatabaseW JetOpenTableW JetRetrieveColumn JetRetrieveColumns JetSeek
        JetSetCurrentIndexW JetSetSystemParameterW JetTerm JetTerm2
    }
}

// --- `wer`: telling the maker of a program why it has failed ---

/// `E_FAIL`.
const NO_REPORTS: i32 = 0x8000_4005_u32 as i32;

answers! {
    NO_REPORTS => i32 {
        WerReportCreate WerReportSetParameter WerReportAddFile WerReportAddDump WerReportSubmit
        WerReportSetUIOption WerReportCloseHandle WerAddExcludedApplication
        WerRemoveExcludedApplication
    }
}

// --- `xmllite`: reading and writing XML ---

answers! {
    E_NOTIMPL => i32 {
        CreateXmlReader CreateXmlReaderInputWithEncodingCodePage
        CreateXmlReaderInputWithEncodingName CreateXmlWriter
        CreateXmlWriterOutputWithEncodingCodePage CreateXmlWriterOutputWithEncodingName
    }
}

// --- `ninput`: the gestures of the fingers on a touch screen ---

answers! {
    E_NOTIMPL => i32 {
        CreateInteractionContext DestroyInteractionContext
        SetInteractionConfigurationInteractionContext SetPropertyInteractionContext
        RegisterOutputCallbackInteractionContext ProcessPointerFramesInteractionContext
        ProcessInertiaInteractionContext ResetInteractionContext StopInteractionContext
        AddPointerInteractionContext RemovePointerInteractionContext
    }
}

// --- `virtdisk`: disks that are a file ---

answers! {
    error::NOT_SUPPORTED => u32 {
        OpenVirtualDisk CreateVirtualDisk AttachVirtualDisk DetachVirtualDisk ExpandVirtualDisk
        CompactVirtualDisk MergeVirtualDisk ResizeVirtualDisk GetVirtualDiskInformation
        GetVirtualDiskPhysicalPath GetVirtualDiskOperationProgress SetVirtualDiskInformation
        GetStorageDependencyInformation GetAllAttachedVirtualDiskPhysicalPaths
    }
}

// --- `msdmo`: effects and converters of sound and video ---

answers! {
    E_NOTIMPL => i32 {
        MoInitMediaType MoFreeMediaType MoCopyMediaType MoCreateMediaType MoDeleteMediaType
        MoDuplicateMediaType DMOEnum DMOGetName DMOGetTypes DMORegister DMOUnregister
    }
}
