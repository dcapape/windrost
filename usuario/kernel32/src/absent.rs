//! Services of Windows that windrost does not have. Programs ask for them in their file, and would not
//! start without their DLLs, but they know how to do without them if they are told so.

use crate::{Bool, INVALID_HANDLE, error, fail};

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

// --- `wevtapi`: the Windows event log ---

const CHANNEL_NOT_FOUND: u32 = 15007;
const PUBLISHER_NOT_FOUND: u32 = 15002;

refuses! {
    CHANNEL_NOT_FOUND => u64 { EvtQuery EvtSubscribe EvtOpenLog EvtOpenChannelConfig }
    PUBLISHER_NOT_FOUND => u64 { EvtOpenPublisherMetadata }
    error::NOT_SUPPORTED => u64 {
        EvtCreateRenderContext EvtCreateBookmark EvtOpenSession EvtOpenChannelEnum
        EvtOpenPublisherEnum
    }
    error::INVALID_HANDLE => u64 { EvtOpenEventMetadataEnum EvtNextEventMetadata }
    error::INVALID_HANDLE => Bool {
        EvtClose EvtCancel EvtNext EvtSeek EvtRender EvtFormatMessage EvtUpdateBookmark
        EvtGetPublisherMetadataProperty EvtGetEventMetadataProperty EvtGetObjectArraySize
        EvtGetObjectArrayProperty EvtGetChannelConfigProperty EvtSetChannelConfigProperty
        EvtSaveChannelConfig EvtNextChannelPath EvtNextPublisherId EvtGetLogInfo EvtGetQueryInfo
        EvtGetEventInfo
    }
    CHANNEL_NOT_FOUND => Bool { EvtClearLog EvtExportLog EvtArchiveExportedLog }
}

answers! {
    error::NOT_FOUND => u32 { EvtGetExtendedStatus }
    // `tdh`: the meaning of the events that others record.
    error::NOT_FOUND => u32 {
        TdhGetEventInformation TdhGetEventMapInformation TdhGetProperty TdhGetPropertySize
        TdhFormatProperty TdhEnumerateProviders TdhGetManifestEventInformation
    }
}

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

// --- `ktmw32`: changes to several files that are made all at once or not at all ---

macro_rules! no_transactions {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            fail(error::NOT_SUPPORTED);
            INVALID_HANDLE
        }
    )* };
}

no_transactions! { CreateTransaction OpenTransaction CreateTransactionManager OpenTransactionManager }

refuses! {
    error::INVALID_HANDLE => Bool {
        CommitTransaction CommitTransactionAsync RollbackTransaction RollbackTransactionAsync
        GetTransactionId GetTransactionInformation SetTransactionInformation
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

/// `ERROR_NO_SUCH_DEVINST`: no device waits for that driver.
const NO_SUCH_DEVICE: u32 = 0xE000_020B;

refuses! {
    NO_SUCH_DEVICE => Bool {
        UpdateDriverForPlugAndPlayDevicesA UpdateDriverForPlugAndPlayDevicesW DiInstallDevice
        DiUninstallDevice DiRollbackDriver DiShowUpdateDevice
    }
    error::NOT_SUPPORTED => Bool {
        DiInstallDriverA DiInstallDriverW DiUninstallDriverA DiUninstallDriverW
    }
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

/// `sas`: only services can ask for the screen of Ctrl+Alt+Del, and here there is none.
#[unsafe(no_mangle)]
pub extern "system" fn SendSAS(_as_user: Bool) {}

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
