//! Lo que quedaba por contestar de `advapi32`, `userenv` y `wtsapi32`: quién puede hacer qué, y
//! las partes de Windows que mi-os no tiene.

use crate::memory::LocalAlloc;
use crate::registry::more::*;
use crate::registry::*;
use crate::security::{Access, GetLengthSid, IsValidSid};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

/// Lo que siempre contesta lo mismo, con el error anotado.
macro_rules! absent {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            fail($error)
        }
    )*)* };
}

/// Lo que devuelve el error, o algo fijo.
macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

const NO_PRIVILEGE: u32 = 1314;
const NO_SERVICE: u32 = 1060;
const NO_SHUTDOWN: u32 = 1116;

absent! {
    // Nadie lleva un diario de quién abre qué, y apuntarlo pide un permiso que no se da.
    NO_PRIVILEGE => {
        AccessCheckAndAuditAlarmA AccessCheckAndAuditAlarmW AccessCheckByTypeAndAuditAlarmA
        AccessCheckByTypeAndAuditAlarmW AccessCheckByTypeResultListAndAuditAlarmA
        AccessCheckByTypeResultListAndAuditAlarmByHandleA
        AccessCheckByTypeResultListAndAuditAlarmByHandleW
        AccessCheckByTypeResultListAndAuditAlarmW ObjectCloseAuditAlarmA ObjectCloseAuditAlarmW
        ObjectDeleteAuditAlarmA ObjectDeleteAuditAlarmW ObjectOpenAuditAlarmA
        ObjectOpenAuditAlarmW ObjectPrivilegeAuditAlarmA ObjectPrivilegeAuditAlarmW
        PrivilegedServiceAuditAlarmA PrivilegedServiceAuditAlarmW
        AuditComputeEffectivePolicyBySid AuditComputeEffectivePolicyByToken
        AuditEnumerateCategories AuditEnumeratePerUserPolicy AuditEnumerateSubCategories
        AuditLookupCategoryGuidFromCategoryId AuditLookupCategoryIdFromCategoryGuid
        AuditLookupCategoryNameA AuditLookupCategoryNameW AuditLookupSubCategoryNameA
        AuditLookupSubCategoryNameW AuditQueryGlobalSaclA AuditQueryGlobalSaclW
        AuditQueryPerUserPolicy AuditQuerySecurity AuditQuerySystemPolicy AuditSetGlobalSaclA
        AuditSetGlobalSaclW AuditSetPerUserPolicy AuditSetSecurity AuditSetSystemPolicy
        LookupPrivilegeDisplayNameA LookupPrivilegeDisplayNameW
        InitiateSystemShutdownExA InitiateSystemShutdownExW WTSShutdownSystem
        LogonUserA LogonUserExA CreateProfile DeleteProfileA DeleteProfileW
    }
    NO_SHUTDOWN => { AbortSystemShutdownW }
    error::NOT_SUPPORTED => {
        AccessCheckByTypeResultList AdjustTokenGroups
        ConvertToAutoInheritPrivateObjectSecurity SetPrivateObjectSecurityEx
        // El disco no cifra ni guarda permisos.
        DecryptFileA EncryptFileA EncryptFileW EncryptionDisable
        // La marca de las contraseñas guardadas la tiene quien las guarda.
        CredProtectA CredProtectW CredUnprotectA CredUnprotectW CredWriteA
        CredWriteDomainCredentialsA CredWriteDomainCredentialsW CredMarshalCredentialA
        CredUnmarshalCredentialA
        SaferGetPolicyInformation SaferSetLevelInformation SaferSetPolicyInformation
        SaferRecordEventLogEntry
        OpenThreadWaitChainSession GetThreadWaitChain
        CryptHashSessionKey CryptSetProviderA CryptSetProviderW CryptSetProviderExA
        CryptSetProviderExW
        NotifyBootConfigStatus SetServiceBits OperationStart OperationEnd
        FreeGPOListA FreeGPOListW GetGPOListA GetGPOListW GenerateGPNotification RefreshPolicy
        RefreshPolicyEx
        WTSConnectSessionA WTSConnectSessionW WTSCreateListenerA WTSCreateListenerW
        WTSEnableChildSessions WTSEnumerateListenersA WTSEnumerateListenersW
        WTSEnumerateServersA WTSEnumerateServersW WTSGetChildSessionId
        WTSGetListenerSecurityA WTSGetListenerSecurityW WTSQueryListenerConfigA
        WTSQueryListenerConfigW WTSQueryUserConfigA WTSQueryUserConfigW
        WTSSetListenerSecurityA WTSSetListenerSecurityW WTSSetUserConfigA WTSSetUserConfigW
        WTSStartRemoteControlSessionA WTSStartRemoteControlSessionW
        WTSStopRemoteControlSession WTSVirtualChannelClose WTSVirtualChannelPurgeInput
        WTSVirtualChannelPurgeOutput WTSVirtualChannelQuery WTSVirtualChannelRead
        WTSVirtualChannelWrite WTSWaitSystemEvent WTSVirtualChannelOpen WTSVirtualChannelOpenEx
    }
    error::NOT_FOUND => {
        CredReadA CredEnumerateA CredFindBestCredentialA CredFindBestCredentialW
        CredGetTargetInfoA CredGetTargetInfoW CredReadDomainCredentialsA
        CredReadDomainCredentialsW CredRenameA CredRenameW
    }
    NO_SERVICE => {
        GetServiceDisplayNameA GetServiceDisplayNameW GetServiceKeyNameA GetServiceKeyNameW
    }
    // No hay servicios ni registros de sucesos: ningún manejador de esos vale.
    error::INVALID_HANDLE => {
        BackupEventLogA BackupEventLogW ClearEventLogA GetEventLogInformation
        NotifyChangeEventLog ChangeServiceConfigA ControlServiceExA ControlServiceExW
        QueryServiceConfigA QueryServiceConfig2A QueryServiceDynamicInformation
        QueryServiceLockStatusA QueryServiceLockStatusW QueryServiceObjectSecurity
        EnumServicesStatusExA OpenBackupEventLogA
    }
    // Leer credenciales de un texto que no es ninguna no es un error.
    0 => { CredIsMarshaledCredentialA CredIsMarshaledCredentialW IsTokenUntrusted }
}

const NOT_SUPPORTED: u32 = error::NOT_SUPPORTED;
const INVALID_HANDLE: u32 = error::INVALID_HANDLE;
const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
/// `ERROR_WMI_INSTANCE_NOT_FOUND`
const NO_TRACE: u32 = 4201;
/// `ERROR_UNKNOWN_PRODUCT`
const NO_PRODUCT: u32 = 1605;

answers! {
    NOT_SUPPORTED => u32 {
        // Archivos cifrados.
        AddUsersToEncryptedFile DuplicateEncryptionInfoFile GetEncryptedFileMetadata
        OpenEncryptedFileRawA OpenEncryptedFileRawW QueryRecoveryAgentsOnEncryptedFile
        QueryUsersOnEncryptedFile ReadEncryptedFileRaw RemoveUsersFromEncryptedFile
        SetEncryptedFileMetadata SetUserFileEncryptionKey SetUserFileEncryptionKeyEx
        WriteEncryptedFileRaw
        GetAuditedPermissionsFromAclA GetAuditedPermissionsFromAclW GetInheritanceSourceA
        GetInheritanceSourceW FreeInheritedFromArray SetNamedSecurityInfoA
        TreeResetNamedSecurityInfoA TreeResetNamedSecurityInfoW TreeSetNamedSecurityInfoA
        TreeSetNamedSecurityInfoW BuildSecurityDescriptorA LookupSecurityDescriptorPartsA
        LookupSecurityDescriptorPartsW
        // Medidas de otros programas.
        PerfAddCounters PerfDeleteCounters PerfEnumerateCounterSet
        PerfEnumerateCounterSetInstances PerfOpenQueryHandle PerfQueryCounterData
        PerfQueryCounterInfo PerfQueryCounterSetRegistrationInfo
        // Programas que ofrece la red de una empresa.
        GetLocalManagedApplicationData GetLocalManagedApplications
        GetManagedApplicationCategories GetManagedApplications InstallApplication
        UninstallApplication GetAppliedGPOListA GetAppliedGPOListW ProcessGroupPolicyCompleted
        ProcessGroupPolicyCompletedEx MSChapSrvChangePassword MSChapSrvChangePassword2
        NotifyServiceStatusChangeA
    }
    INVALID_HANDLE => u32 {
        PerfCloseQueryHandle PerfSetULongCounterValue PerfSetULongLongCounterValue
        PerfIncrementULongCounterValue PerfIncrementULongLongCounterValue
        PerfDecrementULongCounterValue PerfDecrementULongLongCounterValue
        CreateTraceInstanceId TraceEventInstance TraceMessageVa QueryTraceProcessingHandle
        ProcessTraceAddBufferToBufferStream ProcessTraceBufferDecrementReference
        ProcessTraceBufferIncrementReference
        RegCreateKeyTransactedA RegOpenKeyTransactedA RegDeleteKeyTransactedA
        RegDeleteKeyTransactedW
    }
    NO_PRODUCT => u32 { CommandLineFromMsiDescriptor }
    // `HRESULT` de que no se puede.
    0x8007_0032 => u32 {
        DeriveRestrictedAppContainerSidFromAppContainerSidAndRestrictedName
        RsopAccessCheckByType RsopFileAccessCheck RsopResetPolicySettingStatus
        RsopSetPolicySettingStatus
    }
    NO_TRACE => u32 {
        ControlTraceA FlushTraceA QueryTraceA StopTraceA UpdateTraceA UpdateTraceW
        RemoveTraceCallback SetTraceCallback
    }
    error::ACCESS_DENIED => u32 {
        StartTraceA EventAccessControl EventAccessQuery EventAccessRemove InitiateShutdownA
        TraceQueryInformation TraceSetInformation
        EnumerateTraceGuids EnumerateTraceGuidsEx
    }
    // `INVALID_PROCESSTRACE_HANDLE`
    u64::MAX => u64 {
        OpenTraceA OpenTraceFromBufferStream OpenTraceFromFile OpenTraceFromRealTimeLogger
        OpenTraceFromRealTimeLoggerWithAllocationOptions
    }
    NO_PRIVILEGE => u32 {
        RegLoadKeyA RegUnLoadKeyA RegSaveKeyA RegSaveKeyExA RegRestoreKeyA RegReplaceKeyA
        RegReplaceKeyW
        // Una parte del registro que se lee de un archivo tampoco se puede.
        RegLoadAppKeyA RegLoadAppKeyW
    }
    // Las cuentas de la red de una empresa.
    STATUS_ACCESS_DENIED => u32 {
        LsaCreateTrustedDomainEx LsaDeleteTrustedDomain LsaEnumerateAccountRights
        LsaEnumerateAccountsWithUserRight LsaEnumerateTrustedDomains
        LsaEnumerateTrustedDomainsEx LsaGetAppliedCAPIDs LsaLookupNames LsaLookupNames2
        LsaLookupSids LsaLookupSids2 LsaOpenTrustedDomainByName LsaQueryCAPs
        LsaQueryDomainInformationPolicy LsaQueryForestTrustInformation
        LsaQueryForestTrustInformation2 LsaQueryTrustedDomainInfo
        LsaQueryTrustedDomainInfoByName LsaRemoveAccountRights LsaSetCAPs
        LsaSetDomainInformationPolicy LsaSetForestTrustInformation
        LsaSetForestTrustInformation2 LsaSetInformationPolicy LsaSetTrustedDomainInfoByName
        LsaSetTrustedDomainInformation LsaStorePrivateData
    }
    0 => u32 {
        AuditFree CloseEncryptedFileRaw FreeEncryptedFileMetadata
        FreeEncryptionCertificateHashList CloseThreadWaitChainSession
        RegisterWaitChainCOMCallback WTSSetRenderHint
        // En 64 bits solo hay un registro: no se refleja en otro.
        RegDisableReflectionKey RegEnableReflectionKey
        // Un aviso de que alguien aprovecha un fallo conocido, que nadie recoge.
        CveEventWrite
    }
}

// --- `SID` ---

unsafe fn bytes<'a>(sid: *const u8) -> &'a [u8] {
    // SAFETY: lo garantiza quien llama.
    unsafe { core::slice::from_raw_parts(sid, GetLengthSid(sid) as usize) }
}

/// Si solo se diferencian, como mucho, en el último número.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualPrefixSid(one: *const u8, two: *const u8) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let (one, two) = unsafe { (bytes(one), bytes(two)) };
    let is_same = one.len() == two.len() && one[..one.len() - 4] == two[..two.len() - 4];
    is_same as Bool
}

/// La parte del equipo o del dominio: `S-1-5-21` y tres números.
unsafe fn domain<'a>(sid: *const u8) -> Option<&'a [u8]> {
    /// La autoridad y el primer número.
    const START: [u8; 10] = [0, 0, 0, 0, 0, 5, 21, 0, 0, 0];
    const LENGTH: usize = 24;
    // SAFETY: lo garantiza quien llama.
    let sid = unsafe {
        match IsValidSid(sid) {
            FALSE => return None,
            _ => bytes(sid),
        }
    };
    (sid.len() >= LENGTH && sid[2..12] == START).then_some(sid)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowsAccountDomainSid(
    sid: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    /// `ERROR_NON_ACCOUNT_SID`
    const NOT_AN_ACCOUNT: u32 = 1257;
    const LENGTH: u32 = 24;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(found) = domain(sid) else {
            return fail(NOT_AN_ACCOUNT);
        };
        let room = size.replace(LENGTH);
        if target.is_null() || room < LENGTH {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(found.as_ptr(), LENGTH as usize);
        *target.add(1) = 4;
    }
    TRUE
}

/// Si son del mismo equipo. Los que no son de ninguno se comparan enteros.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualDomainSid(
    one: *const u8,
    two: *const u8,
    equal: *mut Bool,
) -> Bool {
    /// `ERROR_NON_DOMAIN_SID`
    const NOT_A_DOMAIN: u32 = 1258;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if IsValidSid(one) == FALSE || IsValidSid(two) == FALSE {
            return fail(1337); // ERROR_INVALID_SID
        }
        let (Some(one), Some(two)) = (domain(one), domain(two)) else {
            return fail(NOT_A_DOMAIN);
        };
        *equal = (one[2..24] == two[2..24]) as Bool;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSidToSidA(
    text: *const u8,
    target: *mut *mut u8,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::descriptor::ConvertStringSidToSidW(pointer(&to_wide(text)), target) }
}

// --- Permisos ---

#[unsafe(no_mangle)]
pub extern "system" fn AreAllAccessesGranted(granted: u32, wanted: u32) -> Bool {
    (granted & wanted == wanted) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn AreAnyAccessesGranted(granted: u32, wanted: u32) -> Bool {
    (granted & wanted != 0) as Bool
}

/// Lo que hace falta para leer cada parte de un descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QuerySecurityAccessMask(what: u32, target: *mut u32) {
    const READ_CONTROL: u32 = 0x2_0000;
    const SACL: u32 = 8;
    const OTHERS: u32 = 0x1_00F7;
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = rights(what, SACL, OTHERS, READ_CONTROL) };
}

/// Y para cambiarla.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityAccessMask(what: u32, target: *mut u32) {
    const WRITE_DAC: u32 = 0x4_0000;
    const WRITE_OWNER: u32 = 0x8_0000;
    const SACL: u32 = 8;
    /// De quién es, de qué grupo y con qué confianza.
    const OWNERS: u32 = 0x13;
    /// La lista de permisos.
    const LIST: u32 = 4;
    let list = rights(what, SACL, LIST, WRITE_DAC);
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = list | rights(what, 0, OWNERS, WRITE_OWNER) };
}

fn rights(what: u32, audit: u32, others: u32, needed: u32) -> u32 {
    const ACCESS_SYSTEM_SECURITY: u32 = 0x100_0000;
    let audit = if what & audit != 0 {
        ACCESS_SYSTEM_SECURITY
    } else {
        0
    };
    let others = if what & others != 0 { needed } else { 0 };
    audit | others
}

/// El byte del descriptor que se queda quien reparte los permisos.
const CONTROL_VALID: u16 = 0x4000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorRMControl(
    descriptor: *const u8,
    target: *mut u8,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let is_valid = *crate::acl::control(descriptor) & CONTROL_VALID != 0;
        *target = if is_valid { *descriptor.add(1) } else { 0 };
        if is_valid { 0 } else { 13 } // ERROR_INVALID_DATA
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityDescriptorRMControl(
    descriptor: *mut u8,
    value: *const u8,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let control = crate::acl::control(descriptor);
        match value.is_null() {
            true => {
                *control &= !CONTROL_VALID;
                *descriptor.add(1) = 0;
            }
            false => {
                *control |= CONTROL_VALID;
                *descriptor.add(1) = *value;
            }
        }
    }
    0
}

/// Solo se puede cambiar la versión.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetAclInformation(
    list: *mut u8,
    source: *const u32,
    size: u32,
    class: u32,
) -> Bool {
    const REVISION: u32 = 1;
    if class != REVISION || size < 4 || list.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let revision = source.read_unaligned();
        if !(2..=4).contains(&revision) {
            return fail(error::INVALID_PARAMETER);
        }
        *list = revision as u8;
    }
    TRUE
}

type Guid = [u8; 16];

/// Una regla para una parte de un objeto o para los que se creen dentro.
unsafe fn add_object_rule(
    list: *mut u8,
    revision: u32,
    start: [u8; 2],
    rights: u32,
    guids: [*const Guid; 2],
    sid: *const u8,
) -> Bool {
    const REVISION: u32 = 4;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if IsValidSid(sid) == FALSE {
            return fail(1337); // ERROR_INVALID_SID
        }
        if revision != REVISION {
            return fail(1306); // ERROR_REVISION_MISMATCH
        }
        let guids = guids.map(|guid| guid.as_ref());
        let present = guids.iter().enumerate();
        let present: u32 = present
            .map(|(at, guid)| (guid.is_some() as u32) << at)
            .sum();
        let mut rule = Vec::from(start);
        rule.extend([0; 2]);
        rule.extend(rights.to_le_bytes());
        rule.extend(present.to_le_bytes());
        rule.extend(guids.into_iter().flatten().flatten());
        rule.extend(bytes(sid));
        let size = rule.len() as u16;
        rule[2..4].copy_from_slice(&size.to_le_bytes());
        crate::acl::AddAce(list, revision, u32::MAX, rule.as_ptr() as _, size as u32)
    }
}

macro_rules! object_rules {
    ($($name:ident = $kind:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            list: *mut u8,
            revision: u32,
            flags: u32,
            rights: u32,
            object: *const Guid,
            inherited: *const Guid,
            sid: *const u8,
        ) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                let start = [$kind, flags as u8];
                add_object_rule(list, revision, start, rights, [object, inherited], sid)
            }
        }
    )* };
}

object_rules! {
    AddAccessAllowedObjectAce = 5;
    AddAccessDeniedObjectAce = 6;
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn AddAuditAccessObjectAce(
    list: *mut u8,
    revision: u32,
    flags: u32,
    rights: u32,
    object: *const Guid,
    inherited: *const Guid,
    sid: *const u8,
    success: Bool,
    failure: Bool,
) -> Bool {
    const AUDIT: u8 = 7;
    let when = ((success != FALSE) as u8) << 6 | ((failure != FALSE) as u8) << 7;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let start = [AUDIT, flags as u8 | when];
        add_object_rule(list, revision, start, rights, [object, inherited], sid)
    }
}

macro_rules! private {
    ($($name:ident($($given:ident: $kind:ty),*);)*) => { $(
        /// Con las reglas de siempre: aquí no se distinguen clases de objeto.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            parent: *const u8,
            creator: *const u8,
            target: *mut u64,
            $($given: $kind,)*
            is_folder: Bool,
            _flags: u32,
            token: u64,
            mapping: u64,
        ) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                crate::entries::CreatePrivateObjectSecurity(
                    parent, creator, target, is_folder, token, mapping,
                )
            }
        }
    )* };
}

private! {
    CreatePrivateObjectSecurityEx(_kind: u64);
    CreatePrivateObjectSecurityWithMultipleInheritance(_kinds: u64, _count: u32);
}

// --- A quién se refiere un permiso (`TRUSTEE`) ---

/// Otro, la operación y la forma, el tipo y a quién.
type Trustee = [u64; 4];

/// Va en la mitad alta: la baja es la operación.
const IS_NAME: u64 = 1 << 32;
const IS_OBJECTS_AND_SID: u64 = 3 << 32;
const IS_OBJECTS_AND_NAME: u64 = 4 << 32;

/// `OBJECTS_AND_SID`.
#[repr(C)]
pub struct ObjectsAndSid {
    present: u32,
    object: Guid,
    inherited: Guid,
    sid: u64,
}

/// `OBJECTS_AND_NAME_W`.
#[repr(C)]
pub struct ObjectsAndName {
    present: u32,
    kind: u32,
    object: u64,
    inherited: u64,
    name: u64,
}

macro_rules! trustees {
    ($($with_name:ident $with_objects_sid:ident $with_objects_name:ident
       $form:ident $kind:ident $name:ident $other:ident $operation:ident $impersonate:ident;)*) =>
    { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $with_name(target: *mut Trustee, name: u64) {
            // SAFETY: lo garantiza quien llama.
            unsafe { *target = [0, IS_NAME, 0, name] };
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $with_objects_sid(
            target: *mut Trustee,
            place: *mut ObjectsAndSid,
            object: *const Guid,
            inherited: *const Guid,
            sid: u64,
        ) {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                let (object, inherited) = (object.as_ref(), inherited.as_ref());
                *place = ObjectsAndSid {
                    present: object.is_some() as u32 | (inherited.is_some() as u32) << 1,
                    object: object.copied().unwrap_or_default(),
                    inherited: inherited.copied().unwrap_or_default(),
                    sid,
                };
                *target = [0, IS_OBJECTS_AND_SID, 0, place as u64];
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $with_objects_name(
            target: *mut Trustee,
            place: *mut ObjectsAndName,
            kind: u32,
            object: u64,
            inherited: u64,
            name: u64,
        ) {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                *place = ObjectsAndName {
                    present: (object != 0) as u32 | ((inherited != 0) as u32) << 1,
                    kind,
                    object,
                    inherited,
                    name,
                };
                *target = [0, IS_OBJECTS_AND_NAME, 0, place as u64];
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $form(trustee: *const Trustee) -> u32 {
            // SAFETY: lo garantiza quien llama.
            unsafe { ((*trustee)[1] >> 32) as u32 }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $kind(trustee: *const Trustee) -> u32 {
            // SAFETY: igual.
            unsafe { (*trustee)[2] as u32 }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(trustee: *const Trustee) -> u64 {
            // SAFETY: igual.
            unsafe { (*trustee)[3] }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $other(trustee: *const Trustee) -> u64 {
            // SAFETY: igual.
            unsafe { (*trustee)[0] }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $operation(trustee: *const Trustee) -> u32 {
            // SAFETY: igual.
            unsafe { (*trustee)[1] as u32 }
        }

        /// En nombre de otro.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $impersonate(target: *mut Trustee, other: u64) {
            // SAFETY: igual.
            unsafe {
                (*target)[0] = other;
                (*target)[1] = (*target)[1] & !0xFFFF_FFFF | 1;
            }
        }
    )* };
}

trustees! {
    BuildTrusteeWithNameA BuildTrusteeWithObjectsAndSidA
        BuildTrusteeWithObjectsAndNameA GetTrusteeFormA GetTrusteeTypeA GetTrusteeNameA
        GetMultipleTrusteeA GetMultipleTrusteeOperationA BuildImpersonateTrusteeA;
    BuildTrusteeWithNameW BuildTrusteeWithObjectsAndSidW
        BuildTrusteeWithObjectsAndNameW GetTrusteeFormW GetTrusteeTypeW GetTrusteeNameW
        GetMultipleTrusteeW GetMultipleTrusteeOperationW BuildImpersonateTrusteeW;
}

/// El nombre se guarda como viene, así que da igual de qué letras sea.
macro_rules! same {
    ($($name:ident = $other:path, ($($arg:ident: $kind:ty),*) $(-> $result:ty)?;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) $(-> $result)? {
            // SAFETY: lo garantiza quien llama.
            unsafe { $other($($arg),*) }
        }
    )* };
}

same! {
    BuildTrusteeWithSidA = crate::security::BuildTrusteeWithSidW, (target: *mut u64, sid: u64);
    BuildExplicitAccessWithNameA = crate::security::BuildExplicitAccessWithNameW,
        (target: *mut Access, name: u64, rights: u32, mode: u32, inheritance: u32);
    GetEffectiveRightsFromAclA = crate::security::GetEffectiveRightsFromAclW,
        (list: u64, trustee: u64, rights: *mut u32) -> u32;
    // Los que salen de una lista llevan un `SID`, no un nombre.
    GetExplicitEntriesFromAclA = crate::entries::GetExplicitEntriesFromAclW,
        (list: *const u8, count: *mut u32, target: *mut *mut Access) -> u32;
}

macro_rules! impersonate {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            target: *mut Access,
            name: u64,
            other: u64,
            rights: u32,
            mode: u32,
            inheritance: u32,
        ) {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                *target = Access { rights, mode, inheritance, trustee: [other, IS_NAME | 1, 0, name] };
            }
        }
    )* };
}

impersonate! { BuildImpersonateExplicitAccessWithNameA BuildImpersonateExplicitAccessWithNameW }

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn GetNamedSecurityInfoA(
    name: *const u8,
    kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = to_wide(name);
        let name = pointer(&name);
        crate::security::GetNamedSecurityInfoW(
            name, kind, wanted, owner, group, list, audit, descriptor,
        )
    }
}

/// El disco no cifra, así que ninguno puede estarlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileEncryptionStatusW(name: *const u16, status: *mut u32) -> Bool {
    const DISK_CANNOT: u32 = 4;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if crate::file::GetFileAttributesW(name) == u32::MAX {
            return FALSE;
        }
        *status = DISK_CANNOT;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileEncryptionStatusA(name: *const u8, status: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { FileEncryptionStatusW(pointer(&to_wide(name)), status) }
}

/// Qué clases de contraseña se pueden guardar: ninguna.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CredGetSessionTypes(count: u32, target: *mut u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write_bytes(0, count as usize) };
    TRUE
}

macro_rules! unprotected {
    ($($name:ident)*) => { $(
        /// Ninguna está protegida.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_text: u64, kind: *mut u32) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe { *kind = 0 };
            TRUE
        }
    )* };
}

unprotected! { CredIsProtectedA CredIsProtectedW }

/// Ningún seguimiento en marcha.
macro_rules! no_traces {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(_target: u64, _size: u32, count: *mut u32) -> u32 {
            // SAFETY: lo garantiza quien llama.
            unsafe { *count = 0 };
            0
        }
    )* };
}

no_traces! { QueryAllTracesA QueryAllTracesW }

/// No se arranca de una hibernación.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckForHiberboot(target: *mut u8, _forget: u8) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    0
}

// --- Qué programas se dejan abrir (`Safer`): todos ---

const TRUSTED: u32 = 0x4_0000;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferCreateLevel(
    _scope: u32,
    level: u32,
    _open: u32,
    target: *mut u64,
    _reserved: u64,
) -> Bool {
    if !matches!(level, 0 | 0x1000 | 0x1_0000 | 0x2_0000 | TRUSTED) {
        return fail(error::INVALID_PARAMETER);
    }
    // Un manejador que lleva el nivel, y que no puede ser cero.
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = level as u64 | 1 };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SaferCloseLevel(_level: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferIdentifyLevel(
    _count: u32,
    _properties: u64,
    target: *mut u64,
    _reserved: u64,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = TRUSTED as u64 | 1 };
    TRUE
}

/// Solo se sabe cuál es.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferGetLevelInformation(
    level: u64,
    class: u32,
    target: *mut u32,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const LEVEL: u32 = 1;
    if class != LEVEL {
        return fail(error::NOT_FOUND);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if !needed.is_null() {
            *needed = 4;
        }
        if size < 4 {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *target = level as u32 & !1;
    }
    TRUE
}

/// Un programa con menos permisos no se puede hacer; sin quitarle nada, sí.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferComputeTokenFromLevel(
    level: u64,
    token: u64,
    target: *mut u64,
    flags: u32,
    _reserved: u64,
) -> Bool {
    /// Pedir nulo si no hay nada que quitar.
    const NULL_IF_EQUAL: u32 = 1;
    if level as u32 & !1 != TRUSTED {
        return fail(error::NOT_SUPPORTED);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        match flags & NULL_IF_EQUAL {
            0 => crate::security::DuplicateToken(token, 2, target),
            _ => TRUE,
        }
    }
}

// --- El registro ---

/// Copia el texto a uno de los largos, que dura hasta que acaba la llamada.
macro_rules! w {
    ($text:expr) => {
        pointer(&to_wide($text))
    };
}

macro_rules! wrappers {
    ($($name:ident = $wide:path, ($($arg:ident: $kind:ty),*), ($($given:expr),*) -> $result:ty;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> $result {
            // SAFETY: lo garantiza quien llama.
            unsafe { $wide($($given),*) }
        }
    )* };
}

const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;

wrappers! {
    RegCopyTreeA = RegCopyTreeW, (from: u64, path: *const u8, to: u64), (from, w!(path), to) -> u32;
    RegDeleteKeyValueA = RegDeleteKeyValueW, (key: u64, path: *const u8, name: *const u8),
        (key, w!(path), w!(name)) -> u32;
    RegDeleteKeyExA = RegDeleteKeyExW, (key: u64, path: *const u8, view: u32, reserved: u32),
        (key, w!(path), view, reserved) -> u32;
    RegConnectRegistryExW = RegConnectRegistryW,
        (machine: *const u16, key: u64, _flags: u32, result: *mut u64),
        (machine, key, result) -> u32;
    RegConnectRegistryExA = RegConnectRegistryA,
        (machine: *const u8, key: u64, _flags: u32, result: *mut u64),
        (machine, key, result) -> u32;
    RegOpenUserClassesRoot = RegOpenKeyExA,
        (_token: u64, _options: u32, access: u32, result: *mut u64),
        (CURRENT_USER, c"Software\\Classes".as_ptr().cast(), 0, access, result) -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryReflectionKey(_key: u64, is_off: *mut Bool) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *is_off = TRUE };
    0
}

/// `VALENTW`: el nombre, y lo que se encuentra.
#[repr(C)]
pub struct Value {
    name: u64,
    size: u32,
    data: *mut u8,
    kind: u32,
}

/// Todos juntos en un mismo sitio, uno detrás de otro.
unsafe fn many(
    values: *mut Value,
    count: u32,
    target: *mut u8,
    total: *mut u32,
    query: impl Fn(u64, *mut u32, *mut u8, *mut u32) -> u32,
) -> u32 {
    /// `ERROR_CANTREAD`
    const CANNOT_READ: u32 = 1012;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let values = core::slice::from_raw_parts_mut(values, count as usize);
        let mut needed = 0;
        for value in values.iter_mut() {
            value.size = 0;
            if query(
                value.name,
                &mut value.kind,
                ptr::null_mut(),
                &mut value.size,
            ) != 0
            {
                return CANNOT_READ;
            }
            needed += value.size.next_multiple_of(4);
        }
        let room = total.replace(needed);
        if target.is_null() || room < needed {
            return error::MORE_DATA;
        }
        let mut place = target;
        for value in values {
            value.data = place;
            if query(value.name, &mut value.kind, place, &mut value.size) != 0 {
                return CANNOT_READ;
            }
            place = place.add(value.size.next_multiple_of(4) as usize);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryMultipleValuesW(
    key: u64,
    values: *mut Value,
    count: u32,
    target: *mut u8,
    total: *mut u32,
) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        many(values, count, target, total, |name, kind, data, size| {
            RegQueryValueExW(key, name as _, ptr::null(), kind, data, size)
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryMultipleValuesA(
    key: u64,
    values: *mut Value,
    count: u32,
    target: *mut u8,
    total: *mut u32,
) -> u32 {
    // SAFETY: igual.
    unsafe {
        many(values, count, target, total, |name, kind, data, size| {
            RegQueryValueExA(key, name as _, ptr::null(), kind, data, size)
        })
    }
}

/// Windows tampoco la tiene en letras de un byte.
#[unsafe(no_mangle)]
pub extern "system" fn RegLoadMUIStringA() -> u32 {
    120 // ERROR_CALL_NOT_IMPLEMENTED
}

// --- El cifrado de antes ---

macro_rules! narrow_provider {
    ($name:ident = $wide:path, ($($arg:ident: $kind:ty),*)) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            $($arg: $kind,)*
            name: *mut u8,
            size: *mut u32,
        ) -> Bool {
            let mut text = [0u16; 128];
            let mut length = size_of_val(&text) as u32;
            // SAFETY: lo garantiza quien llama.
            unsafe {
                if $wide($($arg,)* text.as_mut_ptr(), &mut length) == FALSE {
                    return FALSE;
                }
                let text = String::from_utf16_lossy(wide(text.as_ptr()));
                let needed = text.len() as u32 + 1;
                let room = size.replace(needed);
                if name.is_null() {
                    return TRUE;
                }
                if room < needed {
                    return fail(error::MORE_DATA);
                }
                copy_text(text.as_bytes(), name, needed);
            }
            TRUE
        }
    };
}

narrow_provider! {
    CryptEnumProvidersA = crate::crypto::CryptEnumProvidersW,
        (index: u32, reserved: *const u32, flags: u32, kind: *mut u32)
}
narrow_provider! {
    CryptGetDefaultProviderA = crate::crypto::CryptGetDefaultProviderW,
        (kind: u32, reserved: *const u32, flags: u32)
}

/// `PROV_RSA_AES`, la única clase.
const PROVIDER_KIND: u32 = 24;
const KIND_NAME: &str = "RSA Full and AES";

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumProviderTypesW(
    index: u32,
    _reserved: u64,
    _flags: u32,
    kind: *mut u32,
    name: *mut u16,
    size: *mut u32,
) -> Bool {
    let text: Vec<u16> = KIND_NAME.encode_utf16().collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { provider_type(index, kind, &text, name, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptEnumProviderTypesA(
    index: u32,
    _reserved: u64,
    _flags: u32,
    kind: *mut u32,
    name: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { provider_type(index, kind, KIND_NAME.as_bytes(), name, size) }
}

unsafe fn provider_type<T: Copy + Default>(
    index: u32,
    kind: *mut u32,
    text: &[T],
    name: *mut T,
    size: *mut u32,
) -> Bool {
    if index > 0 {
        return fail(259); // ERROR_NO_MORE_ITEMS
    }
    let needed = (text.len() + 1) as u32 * size_of::<T>() as u32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *kind = PROVIDER_KIND;
        let room = size.replace(needed);
        if name.is_null() {
            return TRUE;
        }
        if room < needed {
            return fail(error::MORE_DATA);
        }
        copy_text(text, name, text.len() as u32 + 1);
    }
    TRUE
}

/// `RtlEncryptMemory` y `RtlDecryptMemory`, que solo tienen número en Windows: lo que hace
/// `crypt32`, con el resultado en forma de `NTSTATUS`.
unsafe fn protect(name: &core::ffi::CStr, data: *mut u8, size: u32, flags: u32) -> u32 {
    const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
    const STATUS_NOT_FOUND: u32 = 0xC000_0135;
    const BLOCK: u32 = 16;
    if !size.is_multiple_of(BLOCK) {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: las funciones son estas; lo demás lo garantiza quien llama.
    unsafe {
        let module = crate::module::LoadLibraryA(c"crypt32.dll".as_ptr().cast());
        let function = crate::module::GetProcAddress(module, name.as_ptr().cast());
        if function == 0 {
            return STATUS_NOT_FOUND;
        }
        type Function = unsafe extern "system" fn(*mut u8, u32, u32) -> Bool;
        let function = core::mem::transmute::<u64, Function>(function);
        match function(data, size, flags) {
            FALSE => STATUS_INVALID_PARAMETER,
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemFunction040(data: *mut u8, size: u32, flags: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { protect(c"CryptProtectMemory", data, size, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemFunction041(data: *mut u8, size: u32, flags: u32) -> u32 {
    // SAFETY: igual.
    unsafe { protect(c"CryptUnprotectMemory", data, size, flags) }
}

// --- `userenv` ---

const ALL_USERS: &str = r"C:\ProgramData";

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAllUsersProfileDirectoryW(
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    let path: Vec<u16> = ALL_USERS.encode_utf16().collect();
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::other::copy_sized(&path, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAllUsersProfileDirectoryA(
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe { crate::other::copy_sized(ALL_USERS.as_bytes(), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDefaultUserProfileDirectoryA(
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    // SAFETY: igual.
    unsafe { crate::other::copy_sized(br"C:\Users\Default", target, size) }
}

/// Solo hay un usuario.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsForUserW(
    _token: u64,
    source: *const u16,
    target: *mut u16,
    size: u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let needed = unsafe { crate::environment::ExpandEnvironmentStringsW(source, target, size) };
    match needed {
        0 => FALSE,
        needed if needed > size => fail(error::INSUFFICIENT_BUFFER),
        _ => TRUE,
    }
}

// --- `wtsapi32` ---

/// Pregunta algo a quien usa la sesión, con un cuadro de los de siempre.
unsafe fn ask(title: *const u16, text: *const u16, style: u32, answer: *mut u32) -> Bool {
    // SAFETY: la función es esta; lo demás lo garantiza quien llama.
    unsafe {
        let module = crate::module::LoadLibraryA(c"user32.dll".as_ptr().cast());
        let function = crate::module::GetProcAddress(module, c"MessageBoxW".as_ptr().cast());
        if function == 0 {
            return fail(error::NOT_SUPPORTED);
        }
        type Function = unsafe extern "system" fn(u64, *const u16, *const u16, u32) -> i32;
        let function = core::mem::transmute::<u64, Function>(function);
        let chosen = function(0, text, title, style);
        if !answer.is_null() {
            *answer = chosen as u32;
        }
    }
    TRUE
}

/// Un texto con su tamaño en bytes, acabado en nulo.
unsafe fn sized(text: *const u16, size: u32) -> Vec<u16> {
    if text.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: lo garantiza quien llama.
    let text = unsafe { core::slice::from_raw_parts(text, size as usize / 2) };
    [text, &[0]].concat()
}

/// El tiempo límite no se vigila: el cuadro espera a que se conteste.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn WTSSendMessageW(
    _server: u64,
    _session: u32,
    title: *const u16,
    title_size: u32,
    text: *const u16,
    text_size: u32,
    style: u32,
    _seconds: u32,
    answer: *mut u32,
    _wait: Bool,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let (title, text) = (sized(title, title_size), sized(text, text_size));
        ask(title.as_ptr(), text.as_ptr(), style, answer)
    }
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn WTSSendMessageA(
    _server: u64,
    _session: u32,
    title: *const u8,
    title_size: u32,
    text: *const u8,
    text_size: u32,
    style: u32,
    _seconds: u32,
    answer: *mut u32,
    _wait: Bool,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let widen = |text: *const u8, size: u32| -> Vec<u16> {
            if text.is_null() {
                return alloc::vec![0];
            }
            let text = core::slice::from_raw_parts(text, size as usize);
            String::from_utf8_lossy(text)
                .encode_utf16()
                .chain([0])
                .collect()
        };
        let (title, text) = (widen(title, title_size), widen(text, text_size));
        ask(title.as_ptr(), text.as_ptr(), style, answer)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSTerminateProcess(_server: u64, id: u32, code: u32) -> Bool {
    const TERMINATE: u32 = 1;
    let process = crate::processes::OpenProcess(TERMINATE, FALSE, id);
    if process == 0 {
        return FALSE;
    }
    let result = crate::process::TerminateProcess(process, code);
    crate::file::CloseHandle(process);
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSIsChildSessionsEnabled(enabled: *mut Bool) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { *enabled = FALSE };
    TRUE
}

/// `WTS_CURRENT_SERVER_HANDLE`: solo está este equipo.
macro_rules! this_computer {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_name: u64) -> u64 {
            0
        }
    )* };
}

this_computer! { WTSOpenServerExA WTSOpenServerExW }

/// Las listas largas (`WTS_SESSION_INFO_1`, `WTS_PROCESS_INFO_EX`) y la de letras de un byte
/// van en un solo bloque, con los textos detrás.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSFreeMemoryExW(_class: u32, block: *mut u8, _count: u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::sessions::WTSFreeMemory(block) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSFreeMemoryExA(class: u32, block: *mut u8, count: u32) -> Bool {
    // SAFETY: igual.
    unsafe { WTSFreeMemoryExW(class, block, count) }
}

/// Una fila, y dónde va el puntero a cada uno de sus textos.
type Row<T> = (T, Vec<(usize, Vec<u8>)>);

/// Junta las filas y sus textos.
unsafe fn table<T: Copy>(rows: &[Row<T>], target: *mut *mut u8, count: *mut u32) -> Bool {
    let start = rows.len() * size_of::<T>();
    let texts = rows.iter().flat_map(|row| &row.1);
    let data = LocalAlloc(0, start + texts.map(|text| text.1.len()).sum::<usize>());
    if data.is_null() {
        return fail(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: se ha reservado para todas las filas y sus textos.
    unsafe {
        let mut place = data.add(start);
        for (at, (row, texts)) in rows.iter().enumerate() {
            let row_at = data.cast::<T>().add(at);
            row_at.write(*row);
            for (offset, text) in texts {
                place.copy_from_nonoverlapping(text.as_ptr(), text.len());
                row_at
                    .cast::<u8>()
                    .add(*offset)
                    .cast::<u64>()
                    .write(place as u64);
                place = place.add(text.len());
            }
        }
        (*target, *count) = (data, rows.len() as u32);
    }
    TRUE
}

fn narrow_text(text: &str) -> Vec<u8> {
    [text.as_bytes(), &[0]].concat()
}

/// Con el nulo alineado: los textos cortos van en grupos de dos.
fn wide_text(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

/// Cada proceso, con la forma que se pida (`WTS_PROCESS_INFO` o `WTS_PROCESS_INFO_EX`).
unsafe fn processes(
    level: u32,
    target: *mut *mut u8,
    count: *mut u32,
    encode: fn(&str) -> Vec<u8>,
) -> Bool {
    if target.is_null() || count.is_null() || level > 1 {
        return fail(error::INVALID_PARAMETER);
    }
    let Ok(all) = crate::processes::all() else {
        return fail(error::NOT_ENOUGH_MEMORY);
    };
    let session = comun::nt::SESSION as u64;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if level == 0 {
            let rows = all.iter().map(|process| {
                let name = encode(&String::from_utf16_lossy(process.name()));
                let start = session | process.information.id << 32;
                ([start, 0, 0], alloc::vec![(8, name)])
            });
            return table(&rows.collect::<Vec<_>>(), target, count);
        }
        let rows = all.iter().map(|process| {
            let name = encode(&String::from_utf16_lossy(process.name()));
            let start = session | process.information.id << 32;
            let counts =
                process.information.threads as u64 | (process.information.handles as u64) << 32;
            ([start, 0, 0, counts, 0, 0, 0, 0], alloc::vec![(8, name)])
        });
        table(&rows.collect::<Vec<_>>(), target, count)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSEnumerateProcessesA(
    _server: u64,
    _reserved: u32,
    _version: u32,
    target: *mut *mut u8,
    count: *mut u32,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { processes(0, target, count, narrow_text) }
}

macro_rules! long_lists {
    ($($processes:ident $sessions:ident $encode:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $processes(
            _server: u64,
            level: *mut u32,
            _session: u32,
            target: *mut *mut u8,
            count: *mut u32,
        ) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe { processes(*level, target, count, $encode) }
        }

        /// `WTS_SESSION_INFO_1`: la única sesión.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $sessions(
            _server: u64,
            level: *mut u32,
            _filter: u32,
            target: *mut *mut u8,
            count: *mut u32,
        ) -> Bool {
            // SAFETY: lo garantiza quien llama.
            unsafe {
                if *level != 1 {
                    return fail(error::INVALID_PARAMETER);
                }
                // Número y estado, sesión, estación, equipo, usuario, dominio y granja.
                let texts = alloc::vec![
                    (16, $encode("Console")),
                    (32, $encode(crate::other::USER)),
                    (40, $encode(crate::system::COMPUTER)),
                ];
                let row = [0u64, comun::nt::SESSION as u64, 0, 0, 0, 0, 0];
                table(&[(row, texts)], target, count)
            }
        }
    )* };
}

long_lists! {
    WTSEnumerateProcessesExA WTSEnumerateSessionsExA narrow_text;
    WTSEnumerateProcessesExW WTSEnumerateSessionsExW wide_text;
}
