//! The functions of `ntdll.dll` that Microsoft publishes and few programs use: bitmaps, texts,
//! dates, compression, trees, tables, permissions and files. With `registry`, also those of the
//! registry, which are only tried in windrost. It says what is wrong and ends with how many there are.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use programas::{Text, say, w};

programas::comun::crt!();

#[global_allocator]
static ALLOCATOR: programas::comun::user::ProcessHeap = programas::comun::user::ProcessHeap;

// `alloc` mentions this symbol, although here a panic terminates the program.
core::arch::global_asm!(".globl _Unwind_Resume", "_Unwind_Resume:", "ud2");

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn GetCommandLineW() -> *const u16;
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: *const u16) -> u64;
    fn WaitForSingleObject(object: u64, timeout: u32) -> u32;
    fn CloseHandle(handle: u64) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, operation: *mut u64) -> i32;
    fn ExitProcess(code: u32) -> !;
}

/// Those that are only in the lists of exports: other DLLs of Windows use them, and many programs.
const UNPUBLISHED: &str = "
    AlpcGetHeaderSize AlpcGetMessageAttribute AlpcInitializeMessageAttribute
    CsrAllocateCaptureBuffer CsrAllocateCapturePointer CsrAllocateMessagePointer
    CsrCaptureMessageBuffer CsrCaptureMessageString CsrCaptureTimeout CsrClientCallServer
    CsrClientConnectToServer CsrClientMaxMessage CsrClientSendMessage CsrClientThreadConnect
    CsrFreeCaptureBuffer CsrIdentifyAlertableThread CsrNewThread CsrProbeForRead CsrProbeForWrite
    CsrSetPriorityClass CsrpProcessCallbackRequest DbgPrint DbgUiConnectToDbg DbgUiContinue
    DbgUiConvertStateChangeStructure DbgUiDebugActiveProcess DbgUiGetThreadDebugObject
    DbgUiIssueRemoteBreakin DbgUiRemoteBreakin DbgUiSetThreadDebugObject DbgUiStopDebugging
    DbgUiWaitStateChange DbgUserBreakPoint EtwEventActivityIdControl EtwEventProviderEnabled
    EtwEventWriteEx EtwEventWriteString EtwGetTraceEnableFlags EtwGetTraceEnableLevel
    EtwGetTraceLoggerHandle EtwLogTraceEvent EtwRegisterTraceGuidsA EtwRegisterTraceGuidsW
    EtwTraceMessageVa EtwUnregisterTraceGuids KiRaiseUserExceptionDispatcher KiUserApcDispatcher
    KiUserCallbackDispatcher LdrAccessResource LdrAddRefDll LdrEnumResources
    LdrEnumerateLoadedModules LdrFindEntryForAddress LdrFindResourceDirectory_U LdrFindResource_U
    LdrFlushAlternateResourceModules LdrGetDllFullName LdrGetDllHandleEx LdrGetDllPath
    LdrInitShimEngineDynamic LdrLoadAlternateResourceModule LdrProcessRelocationBlock
    LdrQueryImageFileExecutionOptions LdrQueryProcessModuleInformation LdrRegisterDllNotification
    LdrResolveDelayLoadedAPI LdrSetAppCompatDllRedirectionCallback LdrSetDefaultDllDirectories
    LdrSetDllManifestProber LdrShutdownProcess LdrShutdownThread LdrSystemDllInitBlock
    LdrUnloadAlternateResourceModule LdrUnloadDll LdrUnregisterDllNotification
    LdrVerifyImageMatchesChecksum NtAcceptConnectPort NtAddAtom NtAlertMultipleThreadByThreadId
    NtAlertResumeThread NtAlertThread NtAlertThreadByThreadId NtAllocateUuids NtApphelpCacheControl
    NtAreMappedFilesTheSame NtCallbackReturn NtCompareObjects NtCompareTokens NtCompleteConnectPort
    NtContinueEx NtConvertBetweenAuxiliaryCounterAndPerformanceCounter NtCreateDebugObject
    NtCreateKeyedEvent NtCreateLowBoxToken NtCreateMailslotFile NtCreatePort NtCreateProcess NtCreateProcessEx
    NtCreateThread NtCreateUserProcess NtDebugActiveProcess NtDebugContinue NtDeleteAtom NtFindAtom
    NtFlushInstructionCache NtFlushProcessWriteBuffers NtGetCurrentProcessorNumber
    NtGetNlsSectionPtr NtGetTickCount NtGetWriteWatch NtImpersonateClientOfPort NtInitializeNlsFiles
    NtInitiatePowerAction NtListenPort NtLoadKey NtLoadKey2 NtLoadKeyEx NtMakePermanentObject
    NtMapUserPhysicalPagesScatter NtMapViewOfSectionEx NtOpenIoCompletion NtOpenJobObject
    NtOpenKeyedEvent NtOpenPrivateNamespace NtPulseEvent NtQueryDefaultLocale
    NtQueryDefaultUILanguage NtQueryInformationAtom NtQueryInstallUILanguage NtQueryIoCompletion
    NtQueryLicenseValue NtQuerySystemEnvironmentValue NtQuerySystemEnvironmentValueEx
    NtQuerySystemInformationEx NtQueueApcThreadEx NtQueueApcThreadEx2 NtRaiseHardError
    NtReadFileScatter NtReadRequestData NtRegisterThreadTerminatePort NtReleaseKeyedEvent
    NtRemoveIoCompletion NtRemoveProcessDebug NtReplaceKey NtAllocateUserPhysicalPages NtFreeUserPhysicalPages
    NtMapUserPhysicalPages NtRequestPort NtReplyPort NtReplyWaitReceivePort
    NtReplyWaitReceivePortEx NtRequestWaitReplyPort NtResetWriteWatch NtSetContextThread
    NtSetDebugFilterState NtSetDefaultLocale NtSetDefaultUILanguage NtSetEventBoostPriority
    NtSetInformationDebugObject NtSetInformationObject NtSetIntervalProfile NtSetLdtEntries
    NtSetSystemInformation NtSetThreadExecutionState NtSignalAndWaitForSingleObject
    NtSystemDebugControl NtTraceControl NtTraceEvent NtUnloadKey NtUnmapViewOfSectionEx
    NtWaitForAlertByThreadId NtWaitForDebugEvent NtWaitForKeyedEvent NtWaitForMultipleObjects32
    NtWorkerFactoryWorkerReady NtWriteFileGather NtWriteRequestData NtdllDefWindowProc_A
    NtdllDefWindowProc_W NtdllDialogWndProc_A NtdllDialogWndProc_W RtlAbortRXact
    RtlAcquireResourceExclusive RtlAcquireResourceShared RtlActivateActivationContext
    RtlActivateActivationContextEx RtlAddAccessAllowedObjectAce RtlAddAccessDeniedObjectAce
    RtlAddActionToRXact RtlAddAtomToAtomTable RtlAddAttributeActionToRXact RtlAddAuditAccessAce
    RtlAddAuditAccessAceEx RtlAddAuditAccessObjectAce RtlAddMandatoryAce RtlAddProcessTrustLabelAce
    RtlAddRefActivationContext RtlAddressInSectionTable RtlAllocateHandle RtlAnsiCharToUnicodeChar
    RtlApplyRXact RtlApplyRXactNoFlush RtlAreAllAccessesGranted RtlAreAnyAccessesGranted RtlBarrier
    RtlClosePropertySet RtlCompactHeap RtlComputeCrc32 RtlConsoleMultiByteToUnicodeN
    RtlConvertExclusiveToShared RtlConvertSharedToExclusive RtlConvertToAutoInheritSecurityObject
    RtlConvertUiListToApiList RtlCopyContext RtlCopyExtendedContext RtlCopyLuidAndAttributesArray
    RtlCopyMemory RtlCopyMemoryNonTemporal RtlCopySecurityDescriptor RtlCopySidAndAttributesArray
    RtlCreateActivationContext RtlCreateAndSetSD RtlCreateAtomTable RtlCreateEnvironment
    RtlCreateProcessParameters RtlCreateProcessParametersEx RtlCreatePropertySet RtlCreateTagHeap
    RtlCreateTimer RtlCreateTimerQueue RtlCreateUserProcess RtlCreateUserSecurityObject
    RtlCreateUserStack RtlCreateUserThread RtlCutoverTimeToSystemTime RtlDeNormalizeProcessParams
    RtlDeactivateActivationContext RtlDebugPrintTimes RtlDecodePointer RtlDecodeSystemPointer
    RtlDefaultNpAcl RtlDeleteAtomFromAtomTable RtlDeleteBarrier RtlDeleteOwnersRanges RtlDeleteRange
    RtlDeleteResource RtlDeleteSecurityObject RtlDeleteTimer RtlDeleteTimerQueueEx RtlDeregisterWait
    RtlDeregisterWaitEx RtlDeriveCapabilitySidsFromName RtlDestroyAtomTable RtlDestroyEnvironment
    RtlDestroyHandleTable RtlDestroyProcessParameters RtlDetermineDosPathNameType_U
    RtlDoesFileExists_U RtlDosPathNameToRelativeNtPathName_U
    RtlDosPathNameToRelativeNtPathName_U_WithStatus RtlDosSearchPath_U RtlDumpResource
    RtlEmptyAtomTable RtlEncodePointer RtlEncodeSystemPointer RtlEnumProcessHeaps
    RtlEnumerateProperties RtlEqualComputerName RtlEqualDomainName RtlEqualLuid
    RtlEraseUnicodeString RtlExpandEnvironmentStrings RtlExpandEnvironmentStrings_U RtlExtendHeap
    RtlFillMemoryUlong RtlFinalReleaseOutOfProcessMemoryStream RtlFindActivationContextSectionGuid
    RtlFindActivationContextSectionString RtlFindCharInUnicodeString RtlFindExportedRoutineByName
    RtlFindMessage RtlFindRange RtlFlushPropertySet RtlFormatMessage RtlFormatMessageEx
    RtlFreeActivationContextStack RtlFreeHandle RtlFreeThreadActivationContextStack RtlFreeUserStack
    RtlGetActiveActivationContext RtlGetCurrentProcessorNumberEx RtlGetExePath
    RtlGetExtendedContextLength RtlGetExtendedContextLength2 RtlGetExtendedFeaturesMask RtlGetFrame
    RtlGetFullPathName_UEx RtlGetLocaleFileMappingAddress RtlGetLongestNtPathLength
    RtlGetNativeSystemInformation RtlGetNtGlobalFlags RtlGetProcessHeaps
    RtlGetProcessPreferredUILanguages RtlGetSearchPath RtlGetSystemPreferredUILanguages
    RtlGetSystemTimePrecise RtlGetThreadErrorMode RtlGetThreadPreferredUILanguages
    RtlGetUnloadEventTrace RtlGetUnloadEventTraceEx RtlGetUserInfoHeap
    RtlGetUserPreferredUILanguages RtlGuidToPropertySetName RtlImageDirectoryEntryToData
    RtlImageNtHeader RtlImageRvaToSection RtlImageRvaToVa RtlImpersonateSelf RtlInitBarrier
    RtlInitNlsTables RtlInitializeContext RtlInitializeCriticalSectionEx
    RtlInitializeExtendedContext RtlInitializeExtendedContext2 RtlInitializeHandleTable
    RtlInitializeNtUserPfn RtlInitializeRXact RtlInitializeResource RtlIntegerToChar
    RtlInterlockedPushListSList RtlIsActivationContextActive RtlIsCriticalSectionLocked
    RtlIsCriticalSectionLockedByThread RtlIsCurrentProcess RtlIsCurrentThread RtlIsEcCode
    RtlIsProcessorFeaturePresent RtlIsTextUnicode RtlIsValidHandle RtlIsValidIndexHandle
    RtlIsValidLocaleName RtlLargeIntegerToChar RtlLcidToLocaleName RtlLocaleNameToLcid
    RtlLocateExtendedFeature RtlLocateExtendedFeature2 RtlLocateLegacyContext RtlLockHeap
    RtlLookupAtomInAtomTable RtlLookupFunctionTable RtlMakeSelfRelativeSD RtlMoveMemory
    RtlNewInstanceSecurityObject RtlNewSecurityGrantedAccess RtlNewSecurityObject
    RtlNewSecurityObjectEx RtlNewSecurityObjectWithMultipleInheritance RtlNormalizeProcessParams
    RtlOpenCrossProcessEmulatorWorkConnection RtlOpenCurrentUser RtlPinAtomInAtomTable RtlPopFrame
    RtlPropertySetNameToGuid RtlProtectHeap RtlPushFrame
    RtlQueryActivationContextApplicationSettings RtlQueryAtomInAtomTable
    RtlQueryDynamicTimeZoneInformation RtlQueryEnvironmentVariable RtlQueryEnvironmentVariable_U
    RtlQueryHeapInformation RtlQueryInformationAcl RtlQueryInformationActivationContext
    RtlQueryInterfaceMemoryStream RtlQueryPerformanceCounter RtlQueryPerformanceFrequency
    RtlQueryProcessBackTraceInformation RtlQueryProcessHeapInformation
    RtlQueryProcessLockInformation RtlQueryProperties RtlQueryPropertyNames RtlQueryPropertySet
    RtlQuerySecurityObject RtlQueryTagHeap RtlQueryTimeZoneInformation RtlQueryUnbiasedInterruptTime
    RtlQueueApcWow64Thread RtlQueueWorkItem RtlRbInsertNodeEx RtlRbRemoveNode RtlReadMemoryStream
    RtlReadOutOfProcessMemoryStream RtlRegisterSecureMemoryCacheCallback RtlRegisterWait
    RtlReleaseMemoryStream RtlReleasePath RtlReleaseRelativeName RtlReleaseResource RtlRemoteCall
    RtlResetNtUserPfn RtlResetRtlTranslations RtlRestoreLastWin32Error RtlRetrieveNtUserPfn
    RtlRevertMemoryStream RtlRunDecodeUnicodeString RtlRunEncodeUnicodeString
    RtlSetCriticalSectionSpinCount RtlSetCurrentEnvironment RtlSetEnvironmentVariable
    RtlSetExtendedFeaturesMask RtlSetHeapInformation RtlSetInformationAcl RtlSetIoCompletionCallback
    RtlSetLastWin32ErrorAndNtStatusFromNtStatus RtlSetProcessPreferredUILanguages RtlSetProperties
    RtlSetPropertyClassId RtlSetPropertyNames RtlSetPropertySetClassId RtlSetSearchPathMode
    RtlSetSecurityObject RtlSetThreadErrorMode RtlSetThreadPreferredUILanguages
    RtlSetTimeZoneInformation RtlSetUnicodeCallouts RtlSetUserFlagsHeap RtlSetUserValueHeap
    RtlStartRXact RtlSystemTimeToLocalTime RtlUnlockHeap RtlUpdateTimer RtlUsageHeap RtlValidateHeap
    RtlValidateProcessHeaps RtlVirtualUnwind2 RtlWalkHeap RtlWow64EnableFsRedirection
    RtlWow64EnableFsRedirectionEx RtlWow64GetCpuAreaInfo RtlWow64GetCurrentCpuArea
    RtlWow64GetCurrentMachine RtlWow64GetProcessMachines RtlWow64GetSharedInfoProcess
    RtlWow64GetThreadContext RtlWow64GetThreadSelectorEntry RtlWow64IsWowGuestMachineSupported
    RtlWow64PopAllCrossProcessWorkFromWorkList RtlWow64PopCrossProcessWorkFromFreeList
    RtlWow64PushCrossProcessWorkOntoFreeList RtlWow64PushCrossProcessWorkOntoWorkList
    RtlWow64RequestCrossProcessHeavyFlush RtlWow64SetThreadContext RtlWow64SuspendThread
    RtlWriteMemoryStream RtlZeroHeap RtlZeroMemory RtlZombifyActivationContext RtlpNtCreateKey
    RtlpNtEnumerateSubKey RtlpNtMakeTemporaryKey RtlpNtOpenKey RtlpNtQueryValueKey RtlpNtSetValueKey
    RtlpQueryDefaultUILanguage RtlpUnWaitCriticalSection RtlpWaitForCriticalSection
    TpAllocCleanupGroup TpAllocIoCompletion TpAllocPool TpAllocTimer TpAllocWait TpAllocWork
    TpCallbackLeaveCriticalSectionOnCompletion TpCallbackMayRunLong
    TpCallbackReleaseMutexOnCompletion TpCallbackReleaseSemaphoreOnCompletion
    TpCallbackSetEventOnCompletion TpCallbackUnloadDllOnCompletion TpCancelAsyncIoOperation
    TpDisassociateCallback TpIsTimerSet TpPostWork TpQueryPoolStackInformation TpReleaseCleanupGroup
    TpReleaseCleanupGroupMembers TpReleaseIoCompletion TpReleasePool TpReleaseTimer TpReleaseWait
    TpReleaseWork TpSetPoolMaxThreads TpSetPoolMinThreads TpSetPoolStackInformation TpSetTimer
    TpSetTimerEx TpSetWait TpSimpleTryPost TpStartAsyncIoOperation TpWaitForIoCompletion
    TpWaitForTimer TpWaitForWait TpWaitForWork WinSqmEndSession WinSqmIncrementDWORD
    WinSqmSetIfMaxDWORD WinSqmStartSession ZwAddAtom ZwAlertMultipleThreadByThreadId
    ZwAlertResumeThread ZwAlertThreadByThreadId ZwContinueEx ZwCreateDebugObject ZwCreateLowBoxToken
    ZwCreatePort ZwDebugActiveProcess ZwDebugContinue ZwDeleteAtom ZwFindAtom
    ZwFlushInstructionCache ZwFlushProcessWriteBuffers ZwGetCurrentProcessorNumber ZwGetTickCount
    ZwGetWriteWatch ZwLoadKey ZwLoadKey2 ZwLoadKeyEx ZwMakePermanentObject ZwMapViewOfSectionEx
    ZwPulseEvent ZwQueryDefaultLocale ZwQueryDefaultUILanguage ZwQueryInstallUILanguage
    ZwQueueApcThreadEx ZwQueueApcThreadEx2 ZwReadFileScatter ZwRemoveIoCompletion
    ZwRemoveProcessDebug ZwReplaceKey ZwResetWriteWatch ZwSetContextThread ZwSetDebugFilterState
    ZwSetInformationDebugObject ZwSetInformationObject ZwSetLdtEntries ZwSetSystemInformation
    ZwSetThreadExecutionState ZwSignalAndWaitForSingleObject ZwSystemDebugControl ZwUnloadKey
    ZwUnmapViewOfSectionEx ZwWaitForAlertByThreadId ZwWaitForDebugEvent ZwWriteFileGather
";

/// Those that Microsoft publishes, even if they are not called here.
const NAMES: &str = "
    DbgQueryDebugFilterState DbgSetDebugFilterState EtwEventEnabled NtAccessCheckAndAuditAlarm
    NtAccessCheckByTypeAndAuditAlarm NtAccessCheckByTypeResultListAndAuditAlarm
    NtAccessCheckByTypeResultListAndAuditAlarmByHandle NtAdjustGroupsToken
    NtAllocateVirtualMemoryEx NtCloseObjectAuditAlarm NtCommitComplete NtCommitEnlistment
    NtCommitRegistryTransaction NtCreateEnlistment NtCreateKeyTransacted
    NtCreateRegistryTransaction NtCreateResourceManager NtCreateSectionEx
    NtCreateTransactionManager NtDeleteFile NtDeleteObjectAuditAlarm
    NtEnumerateTransactionObject NtFilterToken NtFlushBuffersFileEx
    NtGetNotificationResourceManager NtImpersonateAnonymousToken NtLoadDriver
    NtMakeTemporaryObject NtManagePartition NtNotifyChangeKey NtOpenEnlistment
    NtOpenKeyTransacted NtOpenKeyTransactedEx NtOpenObjectAuditAlarm NtOpenRegistryTransaction
    NtOpenResourceManager NtOpenTimer NtOpenTransaction NtOpenTransactionManager
    NtPrePrepareComplete NtPrePrepareEnlistment NtPrepareComplete NtPrepareEnlistment
    NtPrivilegeObjectAuditAlarm NtPrivilegedServiceAuditAlarm NtPropagationComplete
    NtPropagationFailed NtQueryDirectoryFileEx NtQueryFullAttributesFile
    NtQueryInformationEnlistment NtQueryInformationResourceManager
    NtQueryInformationTransaction NtQueryInformationTransactionManager NtQueryMultipleValueKey
    NtReadOnlyEnlistment NtRecoverEnlistment NtRecoverResourceManager
    NtRecoverTransactionManager NtRegisterProtocolAddressInformation
    NtRenameTransactionManager NtRestoreKey NtRollbackComplete NtRollbackEnlistment
    NtRollbackRegistryTransaction NtRollforwardTransactionManager NtSaveKey NtSaveKeyEx
    NtSetInformationEnlistment NtSetInformationKey NtSetInformationResourceManager
    NtSetInformationTransaction NtSetInformationTransactionManager
    NtSetInformationVirtualMemory NtSetTimerEx NtSinglePhaseReject NtUnloadDriver
    PfxFindPrefix PfxInitialize PfxInsertPrefix PfxRemovePrefix RtlAddAce
    RtlAllocateAndInitializeSid RtlAllocateAndInitializeSidEx RtlAppendStringToString
    RtlAreBitsClear RtlAreBitsSet RtlAssert RtlClearBit RtlCmDecodeMemIoResource
    RtlCmEncodeMemIoResource RtlCompareAltitudes RtlCompareMemoryUlong RtlCompareString
    RtlCompareUnicodeStrings RtlCompressBuffer RtlContractHashTable RtlCopyBitMap RtlCopyLuid
    RtlCopyString RtlCrc64 RtlCreateHashTable RtlCreateHashTableEx RtlCreateRegistryKey
    RtlCreateServiceSid RtlCreateSystemVolumeInformationFolder RtlCreateVirtualAccountSid
    RtlCustomCPToUnicodeN RtlDecompressBuffer RtlDecompressBufferEx RtlDecompressFragment
    RtlDelete RtlDeleteElementGenericTableAvlEx RtlDeleteHashTable RtlDeleteNoSplay
    RtlDeleteRegistryValue RtlDosPathNameToNtPathName_U_WithStatus RtlEndEnumerationHashTable
    RtlEndStrongEnumerationHashTable RtlEndWeakEnumerationHashTable RtlEnumerateEntryHashTable
    RtlEnumerateGenericTableLikeADirectory RtlEqualString RtlExpandHashTable RtlExtractBitMap
    RtlFindClearRuns RtlFindClosestEncodableLength RtlFindLastBackwardRunClear
    RtlFindLeastSignificantBit RtlFindLongestRunClear RtlFindMostSignificantBit
    RtlFindNextForwardRunClear RtlFindSetBits RtlFindSetBitsAndClear RtlFreeSid
    RtlFreeUTF8String RtlGUIDFromString RtlGenerate8dot3Name RtlGetActiveConsoleId
    RtlGetCallersAddress RtlGetCompressionWorkSpaceSize
    RtlGetConsoleSessionForegroundProcessId RtlGetElementGenericTableAvl
    RtlGetEnabledExtendedFeatures RtlGetNextEntryHashTable RtlGetNtProductType
    RtlGetPersistedStateLocation RtlGetSuiteMask RtlHashUnicodeString RtlIdnToAscii
    RtlIdnToNameprepUnicode RtlIdnToUnicode RtlInitCodePageTable RtlInitEnumerationHashTable
    RtlInitStrongEnumerationHashTable RtlInitUTF8String RtlInitUTF8StringEx
    RtlInitWeakEnumerationHashTable RtlInsertElementGenericTableFull
    RtlInsertElementGenericTableFullAvl RtlInsertEntryHashTable RtlInt64ToUnicodeString
    RtlIoDecodeMemIoResource RtlIoEncodeMemIoResource RtlIsApiSetImplemented
    RtlIsCloudFilesPlaceholder RtlIsDosDeviceName_U RtlIsMultiUsersInSessionSku
    RtlIsNonEmptyDirectoryReparsePointAllowed RtlIsNormalizedString RtlIsPartialPlaceholder
    RtlIsPartialPlaceholderFileHandle RtlIsPartialPlaceholderFileInfo
    RtlIsStateSeparationEnabled RtlIsUntrustedObject RtlLookupElementGenericTableFull
    RtlLookupElementGenericTableFullAvl RtlLookupEntryHashTable
    RtlLookupFirstMatchingElementGenericTableAvl RtlMapGenericMask RtlMultiByteToUnicodeN
    RtlMultiByteToUnicodeSize RtlNormalizeString RtlNtStatusToDosErrorNoTeb
    RtlNumberOfClearBits RtlNumberOfClearBitsInRange RtlNumberOfSetBitsInRange
    RtlNumberOfSetBitsUlongPtr RtlOemStringToUnicodeString RtlOemToUnicodeN RtlPrefixString
    RtlQueryProcessPlaceholderCompatibilityMode RtlQueryRegistryValueWithFallback
    RtlQueryThreadPlaceholderCompatibilityMode RtlQueryValidationRunlevel RtlRandom
    RtlRandomEx RtlRealPredecessor RtlRealSuccessor RtlRemoveEntryHashTable RtlReplaceSidInSd
    RtlRunOnceInitialize RtlSecondsSince1970ToTime RtlSecondsSince1980ToTime
    RtlSelfRelativeToAbsoluteSD RtlSetBit RtlSetProcessPlaceholderCompatibilityMode
    RtlSetThreadPlaceholderCompatibilityMode RtlSplay RtlStringFromGUID
    RtlStronglyEnumerateEntryHashTable RtlSubtreePredecessor RtlSubtreeSuccessor
    RtlTimeFieldsToTime RtlTimeToSecondsSince1980 RtlTimeToTimeFields
    RtlUTF8StringToUnicodeString RtlUnicodeStringToCountedOemString
    RtlUnicodeStringToUTF8String RtlUnicodeToCustomCPN RtlUnicodeToMultiByteN RtlUnicodeToOemN
    RtlUpcaseUnicodeStringToCountedOemString RtlUpcaseUnicodeStringToOemString
    RtlUpcaseUnicodeToCustomCPN RtlUpcaseUnicodeToMultiByteN RtlUpcaseUnicodeToOemN
    RtlUpperChar RtlUpperString RtlValidRelativeSecurityDescriptor RtlValidateUnicodeString
    RtlWalkFrameChain RtlWeaklyEnumerateEntryHashTable RtlWriteRegistryValue
    RtlxAnsiStringToUnicodeSize RtlxOemStringToUnicodeSize RtlxUnicodeStringToAnsiSize
    RtlxUnicodeStringToOemSize ZwAccessCheckAndAuditAlarm ZwAccessCheckByTypeAndAuditAlarm
    ZwAccessCheckByTypeResultListAndAuditAlarm
    ZwAccessCheckByTypeResultListAndAuditAlarmByHandle ZwAdjustGroupsToken
    ZwAdjustPrivilegesToken ZwAllocateLocallyUniqueId ZwAllocateVirtualMemory
    ZwAllocateVirtualMemoryEx ZwCancelIoFileEx ZwCancelTimer ZwCloseObjectAuditAlarm
    ZwCommitComplete ZwCommitEnlistment ZwCommitRegistryTransaction ZwCommitTransaction
    ZwCreateDirectoryObject ZwCreateEnlistment ZwCreateEvent ZwCreateFile ZwCreateKey
    ZwCreateKeyTransacted ZwCreateRegistryTransaction ZwCreateResourceManager ZwCreateSection
    ZwCreateSectionEx ZwCreateTimer ZwCreateTransaction ZwCreateTransactionManager
    ZwDeleteFile ZwDeleteKey ZwDeleteObjectAuditAlarm ZwDeleteValueKey ZwDeviceIoControlFile
    ZwDisplayString ZwDuplicateObject ZwDuplicateToken ZwEnumerateKey
    ZwEnumerateTransactionObject ZwEnumerateValueKey ZwFilterToken ZwFlushBuffersFile
    ZwFlushBuffersFileEx ZwFlushKey ZwFlushVirtualMemory ZwFreeVirtualMemory ZwFsControlFile
    ZwGetNotificationResourceManager ZwImpersonateAnonymousToken ZwLoadDriver ZwLockFile
    ZwMakeTemporaryObject ZwManagePartition ZwMapViewOfSection ZwNotifyChangeKey
    ZwNotifyChangeMultipleKeys ZwOpenDirectoryObject ZwOpenEnlistment ZwOpenEvent ZwOpenFile
    ZwOpenKey ZwOpenKeyEx ZwOpenKeyTransacted ZwOpenKeyTransactedEx ZwOpenObjectAuditAlarm
    ZwOpenProcess ZwOpenProcessToken ZwOpenProcessTokenEx ZwOpenRegistryTransaction
    ZwOpenResourceManager ZwOpenSection ZwOpenSymbolicLinkObject ZwOpenThreadToken
    ZwOpenThreadTokenEx ZwOpenTimer ZwOpenTransaction ZwOpenTransactionManager
    ZwPowerInformation ZwPrePrepareComplete ZwPrePrepareEnlistment ZwPrepareComplete
    ZwPrepareEnlistment ZwPrivilegeCheck ZwPrivilegeObjectAuditAlarm
    ZwPrivilegedServiceAuditAlarm ZwPropagationComplete ZwPropagationFailed
    ZwQueryDirectoryFile ZwQueryDirectoryFileEx ZwQueryDirectoryObject ZwQueryEaFile
    ZwQueryFullAttributesFile ZwQueryInformationByName ZwQueryInformationEnlistment
    ZwQueryInformationFile ZwQueryInformationProcess ZwQueryInformationResourceManager
    ZwQueryInformationThread ZwQueryInformationToken ZwQueryInformationTransaction
    ZwQueryInformationTransactionManager ZwQueryKey ZwQueryMultipleValueKey ZwQueryObject
    ZwQueryQuotaInformationFile ZwQuerySecurityObject ZwQuerySymbolicLinkObject
    ZwQuerySystemInformation ZwQuerySystemTime ZwQueryTimerResolution ZwQueryValueKey
    ZwQueryVirtualMemory ZwQueryVolumeInformationFile ZwReadFile ZwReadOnlyEnlistment
    ZwRecoverEnlistment ZwRecoverResourceManager ZwRecoverTransactionManager
    ZwRegisterProtocolAddressInformation ZwRenameKey ZwRenameTransactionManager ZwRestoreKey
    ZwRollbackComplete ZwRollbackEnlistment ZwRollbackRegistryTransaction
    ZwRollbackTransaction ZwRollforwardTransactionManager ZwSaveKey ZwSaveKeyEx ZwSetEaFile
    ZwSetEvent ZwSetInformationEnlistment ZwSetInformationFile ZwSetInformationKey
    ZwSetInformationResourceManager ZwSetInformationThread ZwSetInformationToken
    ZwSetInformationTransaction ZwSetInformationTransactionManager
    ZwSetInformationVirtualMemory ZwSetQuotaInformationFile ZwSetSecurityObject ZwSetTimer
    ZwSetTimerEx ZwSetValueKey ZwSetVolumeInformationFile ZwSinglePhaseReject
    ZwTerminateProcess ZwUnloadDriver ZwUnlockFile ZwUnmapViewOfSection ZwWaitForSingleObject
    ZwWriteFile vDbgPrintEx vDbgPrintExWithPrefix
";

static WRONG: AtomicU32 = AtomicU32::new(0);

fn address(name: &str) -> u64 {
    let mut ended = [0; 80];
    ended[..name.len()].copy_from_slice(name.as_bytes());
    // SAFETY: the texts end in a null.
    unsafe { GetProcAddress(GetModuleHandleW(w("ntdll.dll").ptr()), ended.as_ptr()) }
}

/// Calls one by its name. Those that take fewer arguments do not look at the rest.
fn call(name: &str, arguments: &[u64]) -> u64 {
    type Any = unsafe extern "system" fn(
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
        u64,
    ) -> u64;
    let address = address(name);
    if address == 0 {
        say!("falta {name}");
        WRONG.fetch_add(1, Relaxed);
        return u64::MAX;
    }
    let mut a = [0; 14];
    a[..arguments.len()].copy_from_slice(arguments);
    // SAFETY: each test passes what the function asks for.
    unsafe {
        let function: Any = core::mem::transmute(address);
        function(
            a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11], a[12], a[13],
        )
    }
}

macro_rules! call {
    ($name:ident $(, $argument:expr)* $(,)?) => {
        call(stringify!($name), &[$($argument as u64),*])
    };
}

/// Those that return an `NTSTATUS` or another 32-bit number.
macro_rules! number {
    ($($all:tt)*) => { call!($($all)*) as u32 };
}

/// And a `BOOLEAN`.
macro_rules! yes {
    ($($all:tt)*) => { call!($($all)*) as u8 != 0 };
}

macro_rules! check {
    ($value:expr, $expected:expr) => {{
        let (value, expected) = (&$value, &$expected);
        if *value != *expected {
            say!("línea {}: {:x?}, y no {:x?}", line!(), value, expected);
            WRONG.fetch_add(1, Relaxed);
        }
    }};
}

#[path = "nativas/alpc.rs"]
mod alpc;
#[path = "nativas/confined.rs"]
mod confined;
#[path = "nativas/deals.rs"]
mod deals;
#[path = "nativas/debugger.rs"]
mod debugger;
#[path = "nativas/firmware.rs"]
mod firmware;
#[path = "nativas/hives.rs"]
mod hives;
#[path = "nativas/memory.rs"]
mod memory;
#[path = "nativas/names.rs"]
mod names;
#[path = "nativas/notices.rs"]
mod notices;
#[path = "nativas/odds.rs"]
mod odds;
#[path = "nativas/ports.rs"]
mod ports;
#[path = "nativas/rights.rs"]
mod rights;
#[path = "nativas/slots.rs"]
mod slots;
#[path = "nativas/state.rs"]
mod state;
#[path = "nativas/traces.rs"]
mod traces;

fn at<T: ?Sized>(value: &mut T) -> u64 {
    (&raw mut *value).cast::<u8>() as u64
}

const BUFFER_TOO_SMALL: u32 = 0xC000_0023;
const BUFFER_OVERFLOW: u32 = 0x8000_0005;
const NOT_FOUND: u32 = 0xC000_0034;
const INVALID_PARAMETER: u32 = 0xC000_000D;

/// `UNICODE_STRING` and `ANSI_STRING`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Str {
    length: u16,
    room: u16,
    buffer: u64,
}

fn wide(buffer: &mut [u16], text: &str) -> Str {
    let mut length = 0;
    for unit in text.encode_utf16() {
        buffer[length] = unit;
        length += 1;
    }
    Str {
        length: length as u16 * 2,
        room: size_of_val(buffer) as u16,
        buffer: buffer.as_ptr() as u64,
    }
}

fn narrow(text: &str) -> Str {
    Str {
        length: text.len() as u16,
        room: text.len() as u16,
        buffer: text.as_ptr() as u64,
    }
}

impl Str {
    fn units(&self) -> &[u16] {
        // SAFETY: it is a valid text.
        unsafe { core::slice::from_raw_parts(self.buffer as _, self.length as usize / 2) }
    }

    fn is(&self, text: &str) -> bool {
        self.units().iter().copied().eq(text.encode_utf16())
    }
}

fn bitmaps() {
    let mut words = [0x0000_00F0_u32, 0xFFFF_0000, 0x1, 0];
    let mut map = [0_u64; 2];
    call!(RtlInitializeBitMap, at(&mut map), at(&mut words), 100);
    let map = at(&mut map);
    check!(number!(RtlNumberOfSetBits, map), 21);
    check!(number!(RtlNumberOfClearBits, map), 79);
    check!(yes!(RtlAreBitsSet, map, 4, 4), true);
    check!(yes!(RtlAreBitsSet, map, 4, 5), false);
    check!(yes!(RtlAreBitsClear, map, 8, 40), true);
    check!(yes!(RtlAreBitsClear, map, 8, 41), false);
    check!(yes!(RtlAreBitsClear, map, 90, 11), false);
    check!(number!(RtlFindSetBits, map, 10, 0), 48);
    check!(number!(RtlFindSetBits, map, 18, 0), u32::MAX);
    check!(number!(RtlNumberOfSetBitsInRange, map, 6, 44), 4);
    check!(number!(RtlNumberOfClearBitsInRange, map, 6, 44), 40);
    let mut start = 0_u32;
    check!(number!(RtlFindLongestRunClear, map, at(&mut start)), 40);
    check!(start, 8);
    check!(
        number!(RtlFindNextForwardRunClear, map, 50, at(&mut start)),
        35
    );
    check!(start, 65);
    check!(
        number!(RtlFindLastBackwardRunClear, map, 60, at(&mut start)),
        40
    );
    check!(start, 8);
    let mut runs = [[0_u32; 2]; 4];
    check!(number!(RtlFindClearRuns, map, at(&mut runs), 4, 1), 3);
    check!(runs[..3], [[8, 40], [65, 35], [0, 4]]);
    call!(RtlSetBit, map, 0);
    call!(RtlClearBit, map, 4);
    check!(words[0], 0xE1);
    check!(number!(RtlFindSetBitsAndClear, map, 3, 1), 5);
    check!(words[0], 1);
    let (mut more, mut other) = ([0_u32; 3], [0_u64; 2]);
    call!(RtlInitializeBitMap, at(&mut other), at(&mut more), 96);
    call!(RtlExtractBitMap, map, at(&mut other), 44, 32);
    check!(more, [0x001F_FFF0_u32, 0, 0]);
    call!(RtlCopyBitMap, at(&mut other), map, 4);
    check!(words[0], 0x01FF_FF01);
    check!(call!(RtlFindMostSignificantBit, 0x8010_u64) as i8, 15);
    check!(call!(RtlFindLeastSignificantBit, 0x8010_u64) as i8, 4);
    check!(call!(RtlFindLeastSignificantBit, 0) as i8, -1);
    check!(number!(RtlNumberOfSetBitsUlongPtr, u64::MAX), 64);
}

fn texts() {
    let (mut one, mut two) = (narrow("Hola"), narrow("hola, mundo"));
    let (one, two) = (at(&mut one), at(&mut two));
    check!(number!(RtlCompareString, one, one, 0), 0);
    check!((number!(RtlCompareString, one, two, 0) as i32) < 0, true);
    check!(yes!(RtlPrefixString, one, two, 1), true);
    check!(yes!(RtlPrefixString, one, two, 0), false);
    check!(yes!(RtlEqualString, one, two, 1), false);
    check!(call!(RtlUpperChar, b'z') as u8, b'Z');
    let mut room = [0_u8; 12];
    let mut target = Str {
        length: 0,
        room: 12,
        buffer: at(&mut room),
    };
    call!(RtlCopyString, at(&mut target), one);
    check!(number!(RtlAppendStringToString, at(&mut target), one), 0);
    check!(&room[..8], b"HolaHola");
    check!(
        number!(RtlAppendStringToString, at(&mut target), two),
        BUFFER_TOO_SMALL
    );
    call!(RtlUpperString, at(&mut target), two);
    check!(&room[..11], b"HOLA, MUNDO");

    let mut units = [0; 40];
    let mut size = 0_u32;
    let accented = "Año";
    let (from, length) = (accented.as_ptr(), accented.len());
    check!(
        number!(
            RtlOemToUnicodeN,
            at(&mut units),
            80,
            at(&mut size),
            from,
            length
        ),
        0
    );
    check!((size, Text(&units).0[1]), (6, 0xF1));
    let mut back = [0_u8; 8];
    let source = at(&mut units);
    check!(
        number!(
            RtlUpcaseUnicodeToOemN,
            at(&mut back),
            8,
            at(&mut size),
            source,
            6
        ),
        0
    );
    check!((size, &back[..4]), (4, "AÑO".as_bytes()));
    let mut utf8 = narrow("€ 5");
    let mut string = Str {
        length: 0,
        room: 0,
        buffer: 0,
    };
    check!(
        number!(
            RtlUTF8StringToUnicodeString,
            at(&mut string),
            at(&mut utf8),
            1
        ),
        0
    );
    check!(string.is("€ 5"), true);
    let mut again = string;
    check!(
        number!(
            RtlUnicodeStringToUTF8String,
            at(&mut again),
            at(&mut string),
            1
        ),
        0
    );
    check!(again.length, 5);
    call!(RtlFreeUTF8String, at(&mut again));
    call!(RtlFreeUnicodeString, at(&mut string));

    let mut name = wide(&mut units, "Ab");
    let mut hash = 0_u32;
    // X65599.
    check!(
        number!(RtlHashUnicodeString, at(&mut name), 1, 0, at(&mut hash)),
        0
    );
    check!(hash, 65 * 65599 + 66);
    let mut place = [0; 40];
    let mut text = wide(&mut place, "");
    let negative = -255_i64 as u64;
    check!(
        number!(RtlInt64ToUnicodeString, negative, 16, at(&mut text)),
        0
    );
    check!(text.is("FFFFFFFFFFFFFF01"), true);
    check!(number!(RtlInt64ToUnicodeString, 120, 10, at(&mut text)), 0);
    check!(text.is("120"), true);
    let (mut low, mut high) = ([0; 20], [0; 20]);
    let (mut low, mut high) = (wide(&mut low, "0320000.5"), wide(&mut high, "320000.51"));
    let compared = number!(RtlCompareAltitudes, at(&mut low), at(&mut high)) as i32;
    check!(compared.signum(), -1);

    let mut guid = [0_u8; 16];
    let written = "{6B29FC40-CA47-1067-B31D-00DD010662DA}";
    let mut text = wide(&mut place, written);
    check!(number!(RtlGUIDFromString, at(&mut text), at(&mut guid)), 0);
    check!(guid[..5], [0x40, 0xFC, 0x29, 0x6B, 0x47]);
    check!(
        number!(RtlStringFromGUID, at(&mut guid), at(&mut string)),
        0
    );
    check!(string.is(written), true);
    call!(RtlFreeUnicodeString, at(&mut string));

    let domain = w("año.es");
    let (mut result, mut count) = ([0_u16; 30], 30);
    let source = domain.ptr();
    check!(
        number!(
            RtlIdnToAscii,
            0,
            source,
            -1_i32,
            at(&mut result),
            at(&mut count)
        ),
        0
    );
    check!(
        result[..count as usize]
            .iter()
            .copied()
            .eq("xn--ao-zja.es\0".encode_utf16()),
        true
    );
    count = 3;
    let status = number!(
        RtlIdnToAscii,
        0,
        source,
        -1_i32,
        at(&mut result),
        at(&mut count)
    );
    check!((status, count), (BUFFER_TOO_SMALL, 14));
    count = 30;
    check!(
        number!(
            RtlNormalizeString,
            2,
            source,
            6,
            at(&mut result),
            at(&mut count)
        ),
        0
    );
    check!(count, 7);
    let mut is_normal = 9_u8;
    check!(
        number!(RtlIsNormalizedString, 1, source, 6, at(&mut is_normal)),
        0
    );
    check!(is_normal, 1);
    check!(
        number!(RtlIsNormalizedString, 2, source, 6, at(&mut is_normal)),
        0
    );
    check!(is_normal, 0);
}

fn dates() {
    let mut fields = [0_i16; 8];
    // The 29th of February of 2024, Thursday, at 13:14:15.678.
    let expected = [2024, 2, 29, 13, 14, 15, 678, 4];
    let mut time = (133_536_860_550_000_000_u64 / 10_000_000 * 10_000_000) + 6_780_000;
    call!(RtlTimeToTimeFields, at(&mut time), at(&mut fields));
    let mut back = 0_u64;
    check!(
        yes!(RtlTimeFieldsToTime, at(&mut fields), at(&mut back)),
        true
    );
    check!(back, time);
    let mut exact = expected;
    check!(
        yes!(RtlTimeFieldsToTime, at(&mut exact), at(&mut back)),
        true
    );
    call!(RtlTimeToTimeFields, at(&mut back), at(&mut fields));
    check!(fields, expected);
    let mut seconds = 0_u32;
    check!(
        yes!(RtlTimeToSecondsSince1970, at(&mut back), at(&mut seconds)),
        true
    );
    check!(seconds, 1_709_212_455);
    check!(
        yes!(RtlTimeToSecondsSince1980, at(&mut back), at(&mut seconds)),
        true
    );
    check!(seconds, 1_709_212_455 - 315_532_800);
    call!(RtlSecondsSince1980ToTime, seconds, at(&mut time));
    check!(time, back - 6_780_000);
    call!(RtlSecondsSince1970ToTime, 0, at(&mut time));
    check!(time, 116_444_736_000_000_000);
    fields[1] = 13;
    check!(
        yes!(RtlTimeFieldsToTime, at(&mut fields), at(&mut back)),
        false
    );
}

fn sums() {
    let text = "123456789";
    check!(call!(RtlCrc64, text.as_ptr(), 9, 0), 0xAE8B_1486_0A79_9888);
    let mut seed = 0_u32;
    for _ in 0..100 {
        check!(number!(RtlRandomEx, at(&mut seed)) < 0x8000_0000, true);
        check!(number!(RtlRandom, at(&mut seed)) < 0x8000_0000, true);
    }
    let mut words = [7_u32, 7, 7, 8];
    check!(call!(RtlCompareMemoryUlong, at(&mut words), 16, 7), 12);
}

const SIZE: usize = 200_000;

#[repr(align(16))]
struct Big(UnsafeCell<[[u8; SIZE + 4096]; 3]>);

// SAFETY: there is a single thread.
unsafe impl Sync for Big {}

static BIG: Big = Big(UnsafeCell::new([[0; SIZE + 4096]; 3]));

fn compression() {
    const LZNT1: u32 = 2;
    const XPRESS: u32 = 3;
    const HUFFMAN: u32 = 4;
    // SAFETY: only this function uses it, once.
    let [source, packed, result] = unsafe { &mut *BIG.0.get() };
    let mut size = 0_u32;
    // The ones without the fourth argument are for the functions that ask for it.
    let mut unpack = |format: u32, data: &[u8], room: usize| {
        let target = at(result);
        let (from, length) = (data.as_ptr(), data.len());
        let size = at(&mut size);
        let status = number!(
            RtlDecompressBufferEx,
            format,
            target,
            room,
            from,
            length,
            size,
            0
        );
        // SAFETY: the function has written there.
        let size = unsafe { *(size as *const u32) } as usize;
        // SAFETY: they do not outlive the next call.
        (status, unsafe {
            core::slice::from_raw_parts(target as *const u8, size)
        })
    };
    // The examples of the documentation.
    let copies = b"\x06\xB0\x10Wine\x05\x30";
    check!(unpack(LZNT1, copies, 100), (0, &b"WineWineWine"[..]));
    check!(
        unpack(LZNT1, b"\x03\x30Wine\0\0\x03\x30Wine", 100),
        (0, &b"Wine"[..])
    );
    check!(
        unpack(LZNT1, b"\x06\xB0\x10Wine\x05\x40", 100).0,
        0xC000_0242
    );
    let alphabet = b"\x3f\0\0\0abcdefghijklmnopqrstuvwxyz";
    check!(unpack(XPRESS, alphabet, 26), (0, &alphabet[4..]));
    let is_abc = |(status, data): (u32, &[u8])| {
        status == 0 && data.len() == 300 && data.chunks(3).all(|part| part == b"abc")
    };
    let many = b"\xff\xff\xff\x1fabc\x17\x00\x0f\xff\x26\x01";
    check!(is_abc(unpack(XPRESS, many, 300)), true);
    let mut coded = [0; 263];
    (coded[0x30], coded[0x31], coded[0x80], coded[0x8F]) = (0x30, 0x23, 0x02, 0x20);
    coded[256..].copy_from_slice(b"\xa8\xdc\0\0\xff\x26\x01");
    check!(is_abc(unpack(HUFFMAN, &coded, 300)), true);
    // And there and back.
    let (mut buffer, mut fragment) = (0_u32, 0_u32);
    for (kind, format) in [LZNT1, XPRESS, HUFFMAN, LZNT1 | 0x100]
        .into_iter()
        .enumerate()
    {
        let sizes = (at(&mut buffer), at(&mut fragment));
        check!(
            number!(RtlGetCompressionWorkSpaceSize, format, sizes.0, sizes.1),
            0
        );
        let mut random = 12345_u32;
        for (step, length) in [1, 2, 3, 100, 4096, 4097, 65536, 65537, SIZE]
            .iter()
            .enumerate()
        {
            for (index, byte) in source[..*length].iter_mut().enumerate() {
                random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
                *byte = match (step + kind) % 3 {
                    // Noise, text and something that repeats from far away.
                    0 => (random >> 16) as u8,
                    1 => b"el perro de San Roque no tiene rabo "[(random >> 16) as usize % 36],
                    _ => (index / 700 * 31 + index % 700 * (index % 700) / 9 + 1) as u8,
                };
            }
            let mut size = 0_u32;
            let (from, to) = (at(source), at(packed));
            let room = packed.len();
            let out = at(&mut size);
            // The noise does not fit in Huffman, which does not store anything as it is.
            let status = number!(
                RtlCompressBuffer,
                format,
                from,
                *length,
                to,
                room,
                4096,
                out,
                0
            );
            if status == BUFFER_TOO_SMALL {
                continue;
            }
            check!((format, length, status), (format, length, 0));
            let (status, data) = unpack(format & 0xFF, &packed[..size as usize], *length);
            check!((format, length, status), (format, length, 0));
            check!(
                (format, length, data == &source[..*length]),
                (format, length, true)
            );
        }
        // Cut or changed, it must not break anything.
        for step in 0..300 {
            packed[step * 7] ^= 0x55;
            unpack(format & 0xFF, &packed[..3000 + step], SIZE);
        }
    }
    source[..100].fill(0);
    let (from, to, out) = (at(source), at(packed), at(&mut buffer));
    check!(
        number!(RtlCompressBuffer, LZNT1, from, 100, to, 200, 4096, out, 0),
        0x117
    );
    check!(
        number!(RtlCompressBuffer, 1, from, 100, to, 200, 4096, out, 0),
        INVALID_PARAMETER
    );
    check!(
        number!(RtlCompressBuffer, 9, from, 100, to, 200, 4096, out, 0),
        0xC000_025F
    );
    // A piece of the second block.
    for (index, byte) in source[..9000].iter_mut().enumerate() {
        *byte = (index / 5) as u8;
    }
    check!(
        number!(RtlCompressBuffer, LZNT1, from, 9000, to, 9000, 4096, out, 0),
        0
    );
    let (target, size) = (at(result), buffer);
    let status = number!(
        RtlDecompressFragment,
        LZNT1,
        target,
        300,
        to,
        size,
        5000,
        at(&mut fragment),
        0
    );
    check!((status, fragment), (0, 300));
    check!(result[..300] == source[5000..5300], true);
}

/// Memory for the elements of the tables: they are never freed.
static TAKEN: AtomicU32 = AtomicU32::new(0);
static PLACE: Big = Big(UnsafeCell::new([[0; SIZE + 4096]; 3]));

extern "system" fn allocate(_table: u64, size: u32) -> u64 {
    PLACE.0.get() as u64 + TAKEN.fetch_add(size.next_multiple_of(16), Relaxed) as u64
}

extern "system" fn free(_table: u64, _block: u64) {}

/// Elements of two numbers, sorted by the first.
extern "system" fn compare(_table: u64, a: *const u32, b: *const u32) -> u32 {
    // SAFETY: they are those of the tests.
    match unsafe { *a }.cmp(unsafe { &*b }) {
        core::cmp::Ordering::Less => 0,
        core::cmp::Ordering::Greater => 1,
        core::cmp::Ordering::Equal => 2,
    }
}

extern "system" fn is_odd(_table: u64, element: *const u32, _data: u64) -> u32 {
    const NO_MATCH: u32 = 0xC000_0272;
    // SAFETY: it is one of those of the test.
    if unsafe { *element } % 2 == 1 {
        0
    } else {
        NO_MATCH
    }
}

/// The element that starts there, or zero.
fn value(address: u64) -> u32 {
    match address {
        0 => 0,
        // SAFETY: the functions of the tables return elements.
        _ => unsafe { *(address as *const u32) },
    }
}

fn tables() {
    let mut table = [0_u64; 13];
    let table = at(&mut table);
    let (compare, take, free) = (
        compare as *const (),
        allocate as *const (),
        free as *const (),
    );
    call!(RtlInitializeGenericTableAvl, table, compare, take, free, 0);
    let (mut node, mut relation, mut is_new) = (0_u64, 9_u32, 9_u8);
    let full = |wanted: u32, node: &mut u64, relation: &mut u32| {
        let mut wanted = [wanted, 0];
        value(call!(
            RtlLookupElementGenericTableFullAvl,
            table,
            at(&mut wanted),
            at(node),
            at(relation),
        ))
    };
    for number in [50_u32, 20, 80, 30, 70, 21, 81] {
        check!(full(number, &mut node, &mut relation), 0);
        check!(relation == 0, number == 50);
        let mut data = [number, number * 2];
        let new = call!(
            RtlInsertElementGenericTableFullAvl,
            table,
            at(&mut data),
            8,
            at(&mut is_new),
            node,
            relation,
        );
        check!((value(new), is_new), (number, 1));
    }
    check!(full(70, &mut node, &mut relation), 70);
    check!(relation, 1);
    check!(value(call!(RtlGetElementGenericTableAvl, table, 2)), 80);
    check!(call!(RtlGetElementGenericTableAvl, table, 7), 0);
    let mut last = 0_u64;
    let mut wanted = [30_u32, 0];
    let first = call!(
        RtlLookupFirstMatchingElementGenericTableAvl,
        table,
        at(&mut wanted),
        at(&mut last),
    );
    check!(value(first), 30);
    let next = |last: &mut u64| {
        value(call!(
            RtlEnumerateGenericTableWithoutSplayingAvl,
            table,
            at(last),
        ))
    };
    check!(next(&mut last), 50);
    // As if they were files, deleting one in the middle.
    let (mut last, mut deleted, mut buffer) = (0_u64, 0_u32, [0_u32; 2]);
    let mut step = |buffer: &mut [u32; 2], accepts: u64| {
        let found = value(call!(
            RtlEnumerateGenericTableLikeADirectory,
            table,
            accepts,
            0,
            1,
            at(&mut last),
            at(&mut deleted),
            at(buffer),
        ));
        buffer[0] = if found == 0 { buffer[0] } else { found };
        found
    };
    check!(step(&mut buffer, 0), 20);
    check!(step(&mut buffer, 0), 21);
    check!(full(21, &mut node, &mut relation), 21);
    call!(RtlDeleteElementGenericTableAvlEx, table, node);
    check!(number!(RtlNumberGenericTableElementsAvl, table), 6);
    check!(step(&mut buffer, 0), 30);
    check!(step(&mut buffer, is_odd as *const () as u64), 81);
    check!(step(&mut buffer, 0), 0);
}

/// `RTL_DYNAMIC_HASH_TABLE_ENTRY`, with a number of its own.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Entry {
    links: [u64; 2],
    signature: u64,
    number: u64,
}

fn hashes() {
    const COUNT: usize = 600;
    // SAFETY: it is zeros, and the rest of the tests are over.
    let entries = unsafe { &mut *BIG.0.get().cast::<[Entry; COUNT]>() };
    *entries = [Entry::default(); COUNT];
    let (mut table, mut place) = (0_u64, [0_u64; 3]);
    check!(yes!(RtlCreateHashTable, at(&mut table), 0, 0), true);
    for (number, entry) in entries.iter_mut().enumerate() {
        entry.number = number as u64;
        // Two with each signature.
        let signature = number as u64 / 2 * 1000;
        check!(
            yes!(RtlInsertEntryHashTable, table, at(entry), signature, 0),
            true
        );
    }
    // The macros read these fields.
    let count = |at: u64| unsafe { *((table + at) as *const u32) };
    check!((count(8), count(20)), (128, COUNT as u32));
    let find = |signature: u64, place: &mut [u64; 3]| {
        let mut found = 0;
        let mut entry = call!(RtlLookupEntryHashTable, table, signature, at(place));
        while entry != 0 {
            let entry_now = unsafe { &*(entry as *const Entry) };
            check!(entry_now.number / 2 * 1000, signature);
            found += 1;
            entry = call!(RtlGetNextEntryHashTable, table, at(place));
        }
        found
    };
    let go_through = || {
        let (mut state, mut found, mut sum) = ([0_u64; 5], 0, 0);
        check!(
            yes!(RtlInitEnumerationHashTable, table, at(&mut state)),
            true
        );
        check!(yes!(RtlExpandHashTable, table), false);
        loop {
            let entry = call!(RtlEnumerateEntryHashTable, table, at(&mut state));
            if entry == 0 {
                break;
            }
            found += 1;
            sum += unsafe { &*(entry as *const Entry) }.number;
        }
        call!(RtlEndEnumerationHashTable, table, at(&mut state));
        (found, sum)
    };
    let all = (COUNT, (COUNT * (COUNT - 1) / 2) as u64);
    check!(go_through(), all);
    for _ in 0..300 {
        check!(yes!(RtlExpandHashTable, table), true);
    }
    check!((count(8), go_through()), (428, all));
    check!(
        (0..COUNT as u64 / 2).all(|one| find(one * 1000, &mut place) == 2),
        true
    );
    for _ in 0..250 {
        check!(yes!(RtlContractHashTable, table), true);
    }
    check!((count(8), go_through()), (178, all));
    check!(
        (0..COUNT as u64 / 2).all(|one| find(one * 1000, &mut place) == 2),
        true
    );
    check!(find(77, &mut place), 0);
    for entry in entries.iter_mut() {
        check!(yes!(RtlRemoveEntryHashTable, table, at(entry), 0), true);
    }
    check!((count(20), count(24)), (0, 0));
    call!(RtlDeleteHashTable, table);
}

fn trees() {
    const COUNT: usize = 60;
    let mut links = [[0_u64; 3]; COUNT];
    let start = at(&mut links);
    let place = |index: usize| start + index as u64 * 24;
    let read = |node: u64| unsafe { *(node as *const [u64; 3]) };
    let write = |node: u64, field: usize, value: u64| unsafe {
        (node as *mut u64).add(field).write(value);
    };
    let mut root = 0;
    let index = |node: u64| ((node - start) / 24) as usize;
    let mut random = 7_usize;
    let mut order = [0; COUNT];
    for (at, one) in order.iter_mut().enumerate() {
        *one = at * 37 % COUNT;
    }
    for &one in &order {
        let new = place(one);
        write(new, 0, new);
        let mut parent = root;
        while parent != 0 {
            let side = if one < index(parent) { 1 } else { 2 };
            let child = read(parent)[side];
            if child == 0 {
                write(parent, side, new);
                write(new, 0, parent);
                break;
            }
            parent = child;
        }
        root = call!(RtlSplay, new);
        check!((root, read(root)[0]), (new, new));
    }
    let count = |root: u64| {
        let mut node = root;
        while read(node)[1] != 0 {
            node = read(node)[1];
        }
        let (mut count, mut last) = (0, None);
        while node != 0 {
            check!(last < Some(index(node)), true);
            if let Some(last) = last {
                check!(index(call!(RtlRealPredecessor, node)), last);
            }
            last = Some(index(node));
            count += 1;
            node = call!(RtlRealSuccessor, node);
        }
        count
    };
    check!(count(root), COUNT);
    let mut left = COUNT;
    for &one in &order {
        random = random * 5 + 1;
        if random & 4 == 0 {
            root = call!(RtlDelete, place(one));
        } else {
            call!(RtlDeleteNoSplay, place(one), at(&mut root));
        }
        left -= 1;
        if left > 0 {
            check!(read(root)[0], root);
            check!(count(root), left);
        }
    }
    check!(root, 0);

    let texts = [r"\a", r"\a\bc", r"\", r"\abc"];
    let mut names = texts.map(narrow);
    let (mut table, mut entries) = ([0_u64; 2], [[0_u64; 7]; 4]);
    let table = at(&mut table);
    call!(PfxInitialize, table);
    for (name, entry) in names.iter_mut().zip(&mut entries) {
        check!(yes!(PfxInsertPrefix, table, at(name), at(entry)), true);
    }
    let mut spare = [0_u64; 7];
    check!(
        yes!(PfxInsertPrefix, table, at(&mut names[1]), at(&mut spare)),
        false
    );
    let first = at(&mut entries);
    let find = |text: &str| {
        let mut name = narrow(text);
        match call!(PfxFindPrefix, table, at(&mut name)) {
            0 => usize::MAX,
            entry => ((entry - first) / 56) as usize,
        }
    };
    check!(find(r"\a\bc\d"), 1);
    check!(find(r"\a\bcd"), 0);
    check!(find(r"\ab"), 2);
    check!(find(r"\abc"), 3);
    check!(find("x"), usize::MAX);
    call!(PfxRemovePrefix, table, first);
    check!(find(r"\a\bcd"), 2);
}

fn resources() {
    const MEMORY: u32 = 3;
    let (mut closest, mut start) = (0_u64, 0_u64);
    check!(
        number!(
            RtlFindClosestEncodableLength,
            0x1_0000_0001_u64,
            at(&mut closest)
        ),
        0
    );
    check!(closest, 0x1_0000_0100);
    let mut assigned = [0_u32; 5];
    let place = at(&mut assigned);
    check!(
        number!(
            RtlCmEncodeMemIoResource,
            place,
            MEMORY,
            closest,
            0xF000_0000_u64
        ),
        0
    );
    check!(assigned, [0x0200_0007, 0xF000_0000, 0, 0x0100_0001, 0]);
    check!(
        call!(RtlCmDecodeMemIoResource, place, at(&mut start)),
        closest
    );
    check!(start, 0xF000_0000);
    check!(
        number!(RtlCmEncodeMemIoResource, place, MEMORY, closest + 1, 0),
        0xC000_0001
    );
    check!(
        number!(RtlCmEncodeMemIoResource, place, 2, 1, 0),
        INVALID_PARAMETER
    );
    let mut wanted = [0_u32; 8];
    let place = at(&mut wanted);
    let numbers = [0x1000_u64, 0x1000, 0, 0xFFFF_FFFF];
    let [length, alignment, least, most] = numbers;
    check!(
        number!(
            RtlIoEncodeMemIoResource,
            place,
            MEMORY,
            length,
            alignment,
            least,
            most
        ),
        0
    );
    let mut back = [0_u64; 3];
    let [a, b, c] = &mut back;
    check!(
        call!(RtlIoDecodeMemIoResource, place, at(a), at(b), at(c)),
        length
    );
    check!(back, [alignment, least, most]);
}

fn permissions() {
    let mut units = [0; 40];
    let mut name = wide(&mut units, "TrustedInstaller");
    let (mut sid, mut size) = ([0_u32; 17], 10_u32);
    let (at_name, at_sid) = (at(&mut name), at(&mut sid));
    check!(
        number!(RtlCreateServiceSid, at_name, at_sid, at(&mut size)),
        BUFFER_TOO_SMALL
    );
    check!(size, 32);
    check!(
        number!(RtlCreateServiceSid, at_name, at_sid, at(&mut size)),
        0
    );
    let expected = [
        80,
        956_008_885,
        3_418_522_649,
        1_831_038_044,
        1_853_292_631,
        2_271_478_464_u32,
    ];
    check!(sid[2..8], expected);
    let (mut authority, mut other) = ([0_u8, 0, 0, 0, 0, 5], 0_u64);
    let (authority, target) = (at(&mut authority), at(&mut other));
    let mut numbers = expected;
    numbers[0] = 81;
    let list = at(&mut numbers);
    check!(
        number!(RtlAllocateAndInitializeSidEx, authority, 6, list, target),
        0
    );
    check!(number!(RtlLengthSid, other), 32);
    check!(yes!(RtlEqualPrefixSid, other, at_sid), false);

    // A descriptor in one piece: the owner, and a rule for it.
    let mut whole = [0_u32; 40];
    (whole[0], whole[1], whole[4]) = (0x8004_0001, 20, 52);
    whole[5..13].copy_from_slice(&sid[..8]);
    (whole[13], whole[14]) = (48 << 16 | 2, 1);
    (whole[15], whole[16]) = (40 << 16, 0x1F_01FF);
    whole[17..25].copy_from_slice(&sid[..8]);
    let place = at(&mut whole);
    check!(
        yes!(RtlValidRelativeSecurityDescriptor, place, 100, 5),
        true
    );
    check!(
        yes!(RtlValidRelativeSecurityDescriptor, place, 99, 5),
        false
    );
    check!(
        yes!(RtlValidRelativeSecurityDescriptor, place, 100, 2),
        false
    );
    let mut changes = 0_u32;
    check!(
        number!(RtlReplaceSidInSd, place, at_sid, other, at(&mut changes)),
        0
    );
    check!((changes, whole[7], whole[19]), (2, 81, 81));
    check!(call!(RtlFreeSid, other), 0);
    let mut sizes = [0_u32; 5];
    let [a, b, c, d, e] = sizes.each_mut().map(at);
    let status = number!(
        RtlSelfRelativeToAbsoluteSD,
        place,
        0,
        a,
        0,
        b,
        0,
        c,
        0,
        d,
        0,
        e
    );
    check!((status, sizes), (BUFFER_TOO_SMALL, [40, 48, 0, 32, 0]));
    let mut mask = 0x8000_0001_u32;
    let mut mapping = [0x10_u32, 0x20, 0x40, 0x80];
    call!(RtlMapGenericMask, at(&mut mask), at(&mut mapping));
    check!(mask, 0x11);
}

/// `OBJECT_ATTRIBUTES`.
fn attributes(name: &mut Str) -> [u64; 6] {
    [48, 0, at(name), 0x40, 0, 0]
}

fn files() {
    const CREATE: u32 = 2;
    let mut units = [0; 60];
    let mut name = wide(&mut units, r"\??\C:\Pruebas\nativas de prueba.txt");
    let mut attributes = attributes(&mut name);
    let (place, mut handle, mut io) = (at(&mut attributes), 0_u64, [0_u64; 2]);
    let state = at(&mut io);
    let created = number!(
        ZwCreateFile,
        at(&mut handle),
        0x12_0116,
        place,
        state,
        0,
        0x80,
        7,
        CREATE,
        0x20,
        0,
        0,
    );
    check!(created, 0);
    check!(
        number!(
            ZwWriteFile,
            handle,
            0,
            0,
            0,
            state,
            "doce letras.".as_ptr(),
            12,
            0,
            0
        ),
        0
    );
    check!(number!(NtFlushBuffersFileEx, handle, 0, 0, 0, state), 0);
    let mut partial = 9_u8;
    check!(
        number!(RtlIsPartialPlaceholderFileHandle, handle, at(&mut partial)),
        0
    );
    check!(partial, 0);
    check!(number!(ZwClose, handle), 0);
    let mut full = [0_u64; 7];
    check!(number!(NtQueryFullAttributesFile, place, at(&mut full)), 0);
    check!((full[5], full[6] as u32 & 0x10), (12, 0));
    check!(number!(NtDeleteFile, place), 0);
    check!(number!(NtDeleteFile, place), NOT_FOUND);
    check!(
        yes!(RtlIsCloudFilesPlaceholder, 0x400, 0x9000_301A_u32),
        true
    );
    check!(
        yes!(RtlIsCloudFilesPlaceholder, 0x400, 0xA000_000C_u32),
        false
    );
    check!(call!(RtlSetThreadPlaceholderCompatibilityMode, 2) as i8, 0);
    check!(call!(RtlQueryThreadPlaceholderCompatibilityMode) as i8, 2);
    check!(call!(RtlSetThreadPlaceholderCompatibilityMode, 3) as i8, -1);

    let mut short = [0; 12];
    let (mut long, mut target) = ([0; 40], wide(&mut short, ""));
    let mut long = wide(&mut long, ".Mi carta, larga.html");
    let mut state = [0_u32; 9];
    for expected in ["MICART~1.HTM", "MICART~2.HTM"] {
        let (from, to) = (at(&mut long), at(&mut target));
        check!(
            number!(RtlGenerate8dot3Name, from, 0, at(&mut state), to),
            0
        );
        check!(target.is(expected), true);
    }
    check!(
        number!(RtlIsDosDeviceName_U, w(r"C:\x\nul").ptr()),
        10 << 16 | 6
    );
    check!(number!(RtlIsDosDeviceName_U, w(r"C:\x\null").ptr()), 0);
}

fn objects() {
    let mut units = [0; 60];
    let mut name = wide(&mut units, r"\BaseNamedObjects\Nativas");
    let mut attributes = attributes(&mut name);
    let place = at(&mut attributes);
    let (mut timer, mut same) = (0_u64, 0_u64);
    check!(
        number!(NtOpenTimer, at(&mut same), 0x1F_0003, place),
        NOT_FOUND
    );
    check!(
        number!(ZwCreateTimer, at(&mut timer), 0x1F_0003, place, 0),
        0
    );
    check!(number!(NtOpenTimer, at(&mut same), 0x1F_0003, place), 0);
    let mut options = [-100_000_i64 as u64, 0, 0, 0, 0, 0];
    check!(number!(NtSetTimerEx, timer, 0, at(&mut options), 48), 0);
    // SAFETY: they are handles from here.
    unsafe {
        check!(WaitForSingleObject(same, 2000), 0);
        check!(number!(NtMakeTemporaryObject, same), 0);
        CloseHandle(same);
        CloseHandle(timer);
    }
    check!(number!(NtMakeTemporaryObject, timer), 0xC000_0008);
    let (mut base, mut size) = (0_u64, 5000_u64);
    let this = u64::MAX;
    let (at_base, at_size) = (at(&mut base), at(&mut size));
    check!(
        number!(
            NtAllocateVirtualMemoryEx,
            this,
            at_base,
            at_size,
            0x3000,
            4,
            0,
            0
        ),
        0
    );
    check!((base != 0, size), (true, 8192));
    let (mut range, mut none) = ([base, size], 0_u32);
    let (range, none) = (at(&mut range), at(&mut none));
    check!(
        number!(NtSetInformationVirtualMemory, this, 0, 1, range, none, 4),
        0
    );
    let mut whole = 0_u64;
    let at_size = at(&mut whole);
    check!(
        number!(ZwFreeVirtualMemory, this, at_base, at_size, 0x8000),
        0
    );
    let (mut section, mut size) = (0_u64, 4096_u64);
    let to = at(&mut section);
    let size = at(&mut size);
    check!(
        number!(
            NtCreateSectionEx,
            to,
            0xF_001F,
            0,
            size,
            4,
            0x800_0000,
            0,
            0,
            0
        ),
        0
    );
    check!(number!(ZwClose, section), 0);
}

#[inline(never)]
fn callers(outer: &mut [u64; 2]) {
    let [caller, before] = outer;
    call!(RtlGetCallersAddress, at(caller), at(before));
    core::hint::black_box(outer);
}

fn system() {
    let mut kind = 0_u32;
    check!(yes!(RtlGetNtProductType, at(&mut kind)), true);
    check!(kind, 1);
    check!(call!(RtlGetEnabledExtendedFeatures, 3), 3);
    check!(
        number!(
            RtlIsApiSetImplemented,
            c"api-ms-win-core-file-l1-1-0".as_ptr()
        ),
        0
    );
    check!(
        number!(RtlIsApiSetImplemented, c"api-nada".as_ptr()),
        0xC000_0482
    );
    check!(number!(RtlNtStatusToDosErrorNoTeb, 0xC000_0022_u32), 5);
    let mut frames = [0_u64; 8];
    let count = number!(RtlWalkFrameChain, at(&mut frames), 8, 0);
    check!(count >= 2, true);
    let mut outer = [0; 2];
    callers(&mut outer);
    check!(outer[0] != 0, true);
    let (default, mut target, mut size) = (w(r"C:\datos"), [0_u16; 20], 0_u32);
    let (place, default) = (at(&mut target), default.ptr());
    let out = at(&mut size);
    let locate = |room: u32| {
        number!(
            RtlGetPersistedStateLocation,
            0,
            0,
            default,
            1,
            place,
            room,
            out
        )
    };
    check!((locate(40), size), (0, 18));
    check!((locate(17), size), (BUFFER_OVERFLOW, 18));
    let mut once = 5_u64;
    call!(RtlRunOnceInitialize, at(&mut once));
    check!(once, 0);
    check!(number!(vDbgPrintEx, 0, 0, c"x".as_ptr(), 0), 0);
    check!(number!(NtMakePermanentObject, 0), 0xC000_0061);
}

fn atoms() {
    let mut table = 0_u64;
    check!(number!(RtlCreateAtomTable, 0, at(&mut table)), 0);
    let (mut first, mut second) = (0_u16, 0_u16);
    let name = w("Nombre");
    check!(
        number!(RtlAddAtomToAtomTable, table, name.ptr(), at(&mut first)),
        0
    );
    check!(first, 0xC000);
    let same = w("nOMBRE");
    check!(
        number!(RtlAddAtomToAtomTable, table, same.ptr(), at(&mut second)),
        0
    );
    check!(second, first);
    check!(
        number!(
            RtlAddAtomToAtomTable,
            table,
            w("#77").ptr(),
            at(&mut second)
        ),
        0
    );
    check!(second, 77);
    let other = w("otro");
    check!(
        number!(
            RtlLookupAtomInAtomTable,
            table,
            other.ptr(),
            at(&mut second)
        ),
        NOT_FOUND
    );
    let (mut uses, mut pinned, mut text) = (0_u32, 9_u32, [0_u16; 8]);
    let mut size = 8_u32;
    let query = |size: &mut u32, uses: &mut u32, pinned: &mut u32, text: &mut [u16; 8]| {
        number!(
            RtlQueryAtomInAtomTable,
            table,
            first,
            at(uses),
            at(pinned),
            at(text),
            at(size)
        )
    };
    check!(
        query(&mut size, &mut uses, &mut pinned, &mut text),
        BUFFER_TOO_SMALL
    );
    check!((size, uses, pinned), (12, 2, 0));
    size = 16;
    check!(query(&mut size, &mut uses, &mut pinned, &mut text), 0);
    check!(text[..7], name.0[..7]);
    check!(number!(RtlPinAtomInAtomTable, table, first), 0);
    check!(
        number!(RtlDeleteAtomFromAtomTable, table, first),
        0x4000_0019
    );
    check!(number!(RtlEmptyAtomTable, table, 0), 0);
    check!(
        number!(RtlLookupAtomInAtomTable, table, name.ptr(), at(&mut second)),
        0
    );
    check!(number!(RtlEmptyAtomTable, table, 1), 0);
    check!(
        number!(RtlDeleteAtomFromAtomTable, table, first),
        0xC000_0008
    );
    check!(number!(RtlDestroyAtomTable, table), 0);

    let mut handles = [0_u64; 6];
    call!(RtlInitializeHandleTable, 2, 24, at(&mut handles));
    let mut index = 9_u32;
    let one = call!(RtlAllocateHandle, at(&mut handles), at(&mut index));
    check!(index, 0);
    check!(yes!(RtlIsValidHandle, at(&mut handles), one), false);
    // SAFETY: it is a block of 24 bytes.
    unsafe { *(one as *mut u64) = 1 };
    check!(yes!(RtlIsValidHandle, at(&mut handles), one), true);
    check!(yes!(RtlIsValidHandle, at(&mut handles), one + 8), false);
    let mut found = 0_u64;
    check!(
        yes!(RtlIsValidIndexHandle, at(&mut handles), 0, at(&mut found)),
        true
    );
    check!(found, one);
    check!(
        call!(RtlAllocateHandle, at(&mut handles), at(&mut index)),
        one + 24
    );
    check!(call!(RtlAllocateHandle, at(&mut handles), 0), 0);
    check!(yes!(RtlFreeHandle, at(&mut handles), one), true);
    check!(call!(RtlAllocateHandle, at(&mut handles), 0), one);
    check!(number!(RtlDestroyHandleTable, at(&mut handles)), 0);
}

fn variables() {
    const MISSING: u32 = 0xC000_0100;
    // In a list apart and, with zero, in that of the program.
    let mut list = 0_u64;
    check!(number!(RtlCreateEnvironment, 0, at(&mut list)), 0);
    for of_program in [false, true] {
        let mut names = [[0_u16; 24]; 5];
        let [a, b, c, d, e] = &mut names;
        let (mut name, mut value) = (wide(a, "NATIVAS_B"), wide(b, "valor"));
        let pointer = if of_program { 0 } else { at(&mut list) };
        let set = number!(
            RtlSetEnvironmentVariable,
            pointer,
            at(&mut name),
            at(&mut value)
        );
        check!(set, 0);
        let (mut first, mut short) = (wide(c, "nativas_a"), wide(d, "x"));
        let set = number!(
            RtlSetEnvironmentVariable,
            pointer,
            at(&mut first),
            at(&mut short)
        );
        check!(set, 0);
        let current = if of_program { 0 } else { list };
        let mut text = [0_u16; 24];
        let mut target = wide(&mut text, "");
        target.room = 6;
        let query = |name: &mut Str, target: &mut Str| {
            number!(RtlQueryEnvironmentVariable_U, current, at(name), at(target))
        };
        check!(query(&mut name, &mut target), BUFFER_TOO_SMALL);
        check!(target.length, 10);
        target.room = 48;
        check!(query(&mut name, &mut target), 0);
        check!(text[..5], w("valor").0[..5]);

        let mut source = wide(e, "%NATIVAS_A%-%NO_%.");
        let mut target = wide(&mut text, "");
        target.room = 48;
        let mut needed = 0_u32;
        let expand = expand_strings(current, at(&mut source), at(&mut target), at(&mut needed));
        check!(expand, 0);
        check!((target.length, needed), (16, 18));
        check!(text[..8], w("x-%NO_%.").0[..8]);

        for one in [&mut name, &mut first] {
            check!(number!(RtlSetEnvironmentVariable, pointer, at(one), 0), 0);
        }
        let current = if of_program { 0 } else { list };
        let gone = number!(
            RtlQueryEnvironmentVariable_U,
            current,
            at(&mut name),
            at(&mut target)
        );
        check!(gone, MISSING);
    }
    check!(number!(RtlDestroyEnvironment, list), 0);
}

fn expand_strings(list: u64, source: u64, target: u64, needed: u64) -> u32 {
    number!(RtlExpandEnvironmentStrings_U, list, source, target, needed)
}

/// Counts the images, and stops at the second one.
extern "system" fn count_images(_entry: u64, count: *mut u32, stop: *mut u8) {
    // SAFETY: both come from the call.
    unsafe {
        *count += 1;
        *stop = (*count == 2) as u8;
    }
}

/// `LdrDllNotification`: the kind, and in the data where the DLL was loaded.
extern "system" fn on_load(kind: u32, data: *const u64, target: *mut u64) {
    // SAFETY: the data has the base after two pointers.
    unsafe { *target = if kind == 1 { *data.add(3) } else { 1 } };
}

fn images() {
    // SAFETY: the name ends in null.
    let base = unsafe { GetModuleHandleW(w("ntdll.dll").ptr()) };
    let headers = call!(RtlImageNtHeader, base);
    check!(value(headers), 0x4550);
    check!(call!(RtlImageNtHeader, base + 8), 0);
    let mut size = 0_u32;
    let exports = call!(RtlImageDirectoryEntryToData, base, 1, 0, at(&mut size));
    check!(exports > base && size > 1000, true);
    let section = call!(RtlImageRvaToSection, headers, base, exports - base);
    check!(section != 0, true);
    let mut last = 0_u64;
    let in_file = call!(
        RtlImageRvaToVa,
        headers,
        base,
        exports - base,
        at(&mut last)
    );
    check!(last, section);
    let (start, offset) = (value(section + 12) as u64, value(section + 20) as u64);
    check!(in_file, exports - start + offset);
    let name = c"RtlImageNtHeader".as_ptr() as u64;
    check!(
        call!(RtlFindExportedRoutineByName, base, name),
        address("RtlImageNtHeader")
    );
    check!(
        number!(RtlComputeCrc32, 0, b"123456789".as_ptr() as u64, 9),
        0xCBF4_3926
    );

    let mut memory = [0x1000_0000_u32, 0, 0x2000_0000, 1];
    let relocations = [0x3000_u16, 0xA008, 0];
    let start = relocations.as_ptr() as u64;
    let next = call!(LdrProcessRelocationBlock, at(&mut memory), 3, start, 0x10);
    check!(next, start + 6);
    check!(memory, [0x1000_0010, 0, 0x2000_0010, 1]);

    let mut entry = 0_u64;
    check!(number!(LdrFindEntryForAddress, exports, at(&mut entry)), 0);
    // SAFETY: the base is there in `LDR_DATA_TABLE_ENTRY`.
    check!(unsafe { *((entry + 0x30) as *const u64) }, base);
    let mut count = 0_u32;
    let counter = count_images as *const () as u64;
    check!(
        number!(LdrEnumerateLoadedModules, 0, counter, at(&mut count)),
        0
    );
    check!(count, 2);
    let mut text = [0_u16; 64];
    let mut path = wide(&mut text, "");
    path.room = 128;
    check!(number!(LdrGetDllFullName, base, at(&mut path)), 0);
    check!(path.length > 18, true);
    check!(number!(LdrAddRefDll, 0, base), 0);
    check!(number!(LdrUnloadDll, base + 8), 0xC000_0135);

    let (mut cookie, mut loaded) = (0_u64, 0_u64);
    let watcher = on_load as *const () as u64;
    let register = number!(
        LdrRegisterDllNotification,
        0,
        watcher,
        at(&mut loaded),
        at(&mut cookie)
    );
    check!(register, 0);
    let mut buffer = [0_u16; 24];
    let mut library = wide(&mut buffer, "version.dll");
    let mut new = 0_u64;
    check!(number!(LdrLoadDll, 0, 0, at(&mut library), at(&mut new)), 0);
    check!(loaded, new);
    check!(number!(LdrUnregisterDllNotification, cookie), 0);
    check!(number!(LdrUnregisterDllNotification, cookie), 0xC000_0135);
}

static DONE: AtomicU32 = AtomicU32::new(0);

/// The one of a job, a timer or a wait of the pool.
extern "system" fn on_work(_instance: u64, context: u64, _object: u64, _result: u32) {
    DONE.fetch_add(context as u32, Relaxed);
}

extern "system" fn on_item(event: u64) -> u32 {
    DONE.fetch_add(100, Relaxed);
    number!(NtSetEvent, event, 0)
}

fn pool() {
    // SAFETY: an event without a name, for this program.
    let event = unsafe { CreateEventW(0, 0, 0, core::ptr::null()) };
    let callback = on_work as *const () as u64;
    let mut work = 0_u64;
    check!(number!(TpAllocWork, at(&mut work), callback, 1, 0), 0);
    call!(TpPostWork, work);
    call!(TpPostWork, work);
    call!(TpWaitForWork, work, 0);
    check!(DONE.swap(0, Relaxed), 2);
    call!(TpReleaseWork, work);

    let mut timer = 0_u64;
    check!(number!(TpAllocTimer, at(&mut timer), callback, 3, 0), 0);
    let mut due = -10_000_i64;
    call!(TpSetTimer, timer, at(&mut due), 0, 0);
    // SAFETY: nobody sets the event: it is only waiting.
    unsafe { WaitForSingleObject(event, 100) };
    call!(TpWaitForTimer, timer, 0);
    check!(DONE.swap(0, Relaxed), 3);
    check!(number!(TpIsTimerSet, timer), 0);
    call!(TpReleaseTimer, timer);

    let mut wait = 0_u64;
    check!(number!(TpAllocWait, at(&mut wait), callback, 5, 0), 0);
    call!(TpSetWait, wait, event, 0);
    check!(number!(NtSetEvent, event, 0), 0);
    for _ in 0..100 {
        if DONE.load(Relaxed) != 0 {
            break;
        }
        let mut pause = -100_000_i64;
        call!(NtDelayExecution, 0, at(&mut pause));
    }
    call!(TpWaitForWait, wait, 0);
    check!(DONE.swap(0, Relaxed), 5);
    call!(TpReleaseWait, wait);

    let item = on_item as *const () as u64;
    check!(number!(RtlQueueWorkItem, item, event, 0), 0);
    // SAFETY: the event is open.
    check!(unsafe { WaitForSingleObject(event, 2000) }, 0);
    check!(DONE.swap(0, Relaxed), 100);
    // SAFETY: nobody uses it anymore.
    unsafe { CloseHandle(event) };
}

static RESOURCE: AtomicU64 = AtomicU64::new(0);

/// Tries the lock that the main thread has, and says so by waking it up.
extern "system" fn on_thread(main: u64) -> u32 {
    let resource = RESOURCE.load(Relaxed);
    let read = yes!(RtlAcquireResourceShared, resource, 0);
    let write = yes!(RtlAcquireResourceExclusive, resource, 0);
    if read {
        call!(RtlReleaseResource, resource);
    }
    number!(NtAlertThreadByThreadId, main);
    // Until the main thread releases it.
    call!(RtlAcquireResourceExclusive, resource, 1);
    call!(RtlReleaseResource, resource);
    read as u32 | (write as u32) << 1
}

fn locks() {
    const ALERTED: u32 = 0x101;
    const TIMEOUT: u32 = 0x102;
    let mut resource = [0_u64; 12];
    let resource = at(&mut resource);
    RESOURCE.store(resource, Relaxed);
    call!(RtlInitializeResource, resource);
    check!(yes!(RtlAcquireResourceExclusive, resource, 0), true);
    check!(yes!(RtlAcquireResourceExclusive, resource, 0), true);
    check!(yes!(RtlAcquireResourceShared, resource, 0), true);
    call!(RtlReleaseResource, resource);
    call!(RtlReleaseResource, resource);
    call!(RtlConvertExclusiveToShared, resource);

    let mut nothing = 0_i64;
    check!(
        number!(NtWaitForAlertByThreadId, 0, at(&mut nothing)),
        TIMEOUT
    );
    // SAFETY: it has no requirements.
    let id = unsafe { GetCurrentThreadId() } as u64;
    check!(number!(NtAlertThreadByThreadId, id), 0);
    check!(
        number!(NtWaitForAlertByThreadId, 0, at(&mut nothing)),
        ALERTED
    );
    check!(
        number!(NtWaitForAlertByThreadId, 0, at(&mut nothing)),
        TIMEOUT
    );
    check!(number!(NtAlertThreadByThreadId, 3), 0xC000_000B);

    let (mut thread, mut who) = (0_u64, [0_u64; 2]);
    let start = on_thread as *const () as u64;
    let created = call(
        "RtlCreateUserThread",
        &[
            u64::MAX,
            0,
            0,
            0,
            0,
            0,
            start,
            id,
            at(&mut thread),
            at(&mut who),
        ],
    );
    check!(created as u32, 0);
    check!(who[1] != 0 && who[1] != id, true);
    check!(number!(NtWaitForAlertByThreadId, 0, 0), ALERTED);
    call!(RtlReleaseResource, resource);
    let mut code = 0_u32;
    // SAFETY: the handle is that of the thread.
    unsafe {
        check!(WaitForSingleObject(thread, 2000), 0);
        GetExitCodeThread(thread, &mut code);
        CloseHandle(thread);
    }
    // It could read, but not write.
    check!(code, 1);

    // SAFETY: events without a name, for this program.
    let events = unsafe { [0; 2].map(|_| CreateEventW(0, 0, 0, core::ptr::null())) };
    let both = number!(NtSignalAndWaitForSingleObject, events[0], events[0], 0, 0);
    check!(both, 0);
    let both = number!(
        NtSignalAndWaitForSingleObject,
        events[0],
        events[1],
        0,
        at(&mut nothing)
    );
    check!(both, TIMEOUT);
    // SAFETY: nobody uses them anymore.
    let _ = events.map(|event| unsafe { CloseHandle(event) });
}

fn others() {
    let mut text = [0xFF_u8; 12];
    check!(number!(RtlIntegerToChar, 0xBEEF, 16, 5, at(&mut text)), 0);
    check!(text[..6], *b"BEEF\0\xFF");
    check!(
        number!(RtlIntegerToChar, 12345, 10, 4, at(&mut text)),
        BUFFER_OVERFLOW
    );
    check!(number!(RtlIntegerToChar, 5, 2, -8_i32, at(&mut text)), 0);
    check!(text[..8], *b"00000101");
    let mut large = u64::MAX;
    let mut long = [0_u8; 24];
    check!(
        number!(RtlLargeIntegerToChar, at(&mut large), 0, 24, at(&mut long)),
        0
    );
    check!(long[..21], *b"18446744073709551615\0");

    let kinds = [r"\\srv\x", r"C:\x", "C:x", r"\x", "x", r"\\.\x", r"\\.", ""];
    for (path, kind) in kinds.iter().zip([1, 2, 3, 4, 5, 6, 7, 0]) {
        check!(
            (*path, number!(RtlDetermineDosPathNameType_U, w(path).ptr())),
            (*path, kind)
        );
    }
    check!(
        yes!(
            RtlDoesFileExists_U,
            w(r"C:\Windows\System32\ntdll.dll").ptr()
        ),
        true
    );
    check!(yes!(RtlDoesFileExists_U, w(r"C:\no\hay").ptr()), false);

    let (mut a, mut b) = ([0_u16; 24], [0_u16; 24]);
    let (mut path, mut marks) = (wide(&mut a, r"C:\uno\dos"), wide(&mut b, r"\/"));
    let mut place = 0_u16;
    let mut find = |flags: u32| {
        let found = number!(
            RtlFindCharInUnicodeString,
            flags,
            at(&mut path),
            at(&mut marks),
            at(&mut place)
        );
        (found, place)
    };
    check!(find(0), (0, 6));
    check!(find(1), (0, 12));

    let pointer = call!(RtlEncodePointer, 0x1234_5678);
    check!(call!(RtlDecodePointer, pointer), 0x1234_5678);
    let mut frames = [[0_u64; 2]; 2];
    let [one, two] = &mut frames;
    call!(RtlPushFrame, at(one));
    call!(RtlPushFrame, at(two));
    check!(call!(RtlGetFrame), at(two));
    call!(RtlPopFrame, at(two));
    call!(RtlPopFrame, at(one));
    check!(call!(RtlGetFrame), 0);

    let mut old = 0_u32;
    check!(number!(RtlSetThreadErrorMode, 0x10, at(&mut old)), 0);
    check!(number!(RtlGetThreadErrorMode), 0x10);
    check!(number!(RtlSetThreadErrorMode, old, 0), 0);
    check!(yes!(RtlAreAllAccessesGranted, 7, 5), true);
    check!(yes!(RtlAreAllAccessesGranted, 5, 7), false);
    check!(yes!(RtlIsCurrentThread, u64::MAX - 1), true);
    check!(yes!(RtlIsCurrentProcess, u64::MAX - 1), false);

    let mut number = 0_u32;
    check!(
        number!(RtlLocaleNameToLcid, w("es-ES").ptr(), at(&mut number), 0),
        0
    );
    check!(number, 0xC0A);
    let mut c = [0_u16; 24];
    let mut name = wide(&mut c, "");
    name.room = 48;
    check!(number!(RtlLcidToLocaleName, 0x409, at(&mut name), 0, 0), 0);
    check!(c[..5], w("en-US").0[..5]);

    let (mut shared, mut again) = (0_u16, 0_u16);
    let atom = w("windrost nativas");
    check!(number!(NtAddAtom, atom.ptr(), 26, at(&mut shared)), 0);
    check!(number!(NtFindAtom, atom.ptr(), 26, at(&mut again)), 0);
    check!(shared >= 0xC000 && shared == again, true);
    check!(number!(NtDeleteAtom, shared), 0);
    check!(
        number!(NtFindAtom, atom.ptr(), 26, at(&mut again)),
        NOT_FOUND
    );

    let (mut active, mut cookie) = (9_u64, 0_u64);
    check!(
        number!(RtlActivateActivationContext, 0, 0, at(&mut cookie)),
        0
    );
    check!(number!(RtlGetActiveActivationContext, at(&mut active)), 0);
    check!(active, 0);
    call!(RtlDeactivateActivationContext, 0, cookie);
    check!(
        number!(RtlCreateActivationContext, at(&mut active), 0),
        INVALID_PARAMETER
    );
    check!(active, u64::MAX);

    let ansi = b"ab";
    let mut next = ansi.as_ptr() as u64;
    check!(
        call!(RtlAnsiCharToUnicodeChar, at(&mut next)) as u16,
        b'a' as u16
    );
    check!(next, ansi.as_ptr() as u64 + 1);
    let (mut base, mut size) = (0_u64, 0_u32);
    let code = address("NtClose");
    let table = call!(RtlLookupFunctionTable, code, at(&mut base), at(&mut size));
    check!(table > base && size > 0 && size.is_multiple_of(12), true);
    check!(number!(RtlWow64EnableFsRedirection, 0), 0xC000_0002);
    check!(number!(NtAlertThread, 0), 0xC000_0008);
    check!(number!(ZwLoadKey, 0, 0), INVALID_PARAMETER);
}

fn registry() {
    const USER: u32 = 5;
    const DWORD: u32 = 4;
    let (path, value) = (w(r"Software\windrost nativas"), w("uno"));
    let (path, value) = (path.ptr(), value.ptr());
    let mut data = 77_u32;
    let data_at = at(&mut data);
    check!(number!(RtlCheckRegistryKey, USER, path), NOT_FOUND);
    check!(
        number!(RtlWriteRegistryValue, USER, path, value, DWORD, data_at, 4),
        0
    );
    check!(number!(RtlCheckRegistryKey, USER, path), 0);
    check!(
        number!(RtlCheckRegistryKey, 2, w("TimeZoneInformation").ptr()),
        0
    );
    check!(
        number!(
            RtlCheckRegistryKey,
            0,
            w(r"\Registry\Machine\Software").ptr()
        ),
        0
    );

    let mut user = Str {
        length: 0,
        room: 0,
        buffer: 0,
    };
    check!(number!(RtlFormatCurrentUserKeyPath, at(&mut user)), 0);
    let mut whole = [0; 120];
    let start = user.units().len();
    whole[..start].copy_from_slice(user.units());
    call!(RtlFreeUnicodeString, at(&mut user));
    let rest = wide(&mut whole[start..], r"\Software\windrost nativas").length;
    let mut name = Str {
        length: start as u16 * 2 + rest,
        room: 240,
        buffer: at(&mut whole),
    };
    let (mut key, mut attributes) = (0_u64, attributes(&mut name));
    let all = 0xF_003F;
    check!(
        number!(ZwOpenKey, at(&mut key), all, at(&mut attributes)),
        0
    );

    let mut units = [0; 10];
    let mut one = wide(&mut units, "uno");
    let (mut kind, mut read, mut size) = (0_u32, 0_u32, 0_u32);
    let mut query = |room: u32| {
        let (one, kind) = (at(&mut one), at(&mut kind));
        let (read, size) = (at(&mut read), at(&mut size));
        number!(
            RtlQueryRegistryValueWithFallback,
            0,
            key,
            one,
            room,
            kind,
            read,
            size
        )
    };
    check!(query(2), BUFFER_OVERFLOW);
    check!(query(4), 0);
    check!((kind, read, size), (DWORD, 77, 4));
    let mut values = [[at(&mut one), 0, 0]; 2];
    let (mut target, mut size) = ([0_u32; 4], 16_u32);
    let (list, to) = (at(&mut values), at(&mut target));
    check!(
        number!(NtQueryMultipleValueKey, key, list, 2, to, at(&mut size), 0),
        0
    );
    let place = (values[1][1] >> 32) as usize / 4;
    check!((target[0], target[place]), (77, 77));

    // SAFETY: the event is closed further down.
    let event = unsafe { CreateEventW(0, 1, 0, core::ptr::null()) };
    let mut io = [0_u64; 2];
    let state = at(&mut io);
    const VALUES: u32 = 4;
    let watched = number!(
        NtNotifyChangeKey,
        key,
        event,
        0,
        0,
        state,
        VALUES,
        0,
        0,
        0,
        1
    );
    check!(watched, 0x103);
    check!(unsafe { WaitForSingleObject(event, 0) }, 0x102);
    check!(number!(RtlDeleteRegistryValue, USER, path, value), 0);
    check!(unsafe { WaitForSingleObject(event, 2000) }, 0);
    check!(io[0] as u32, 0x10C);
    unsafe { CloseHandle(event) };
    check!(
        number!(RtlDeleteRegistryValue, USER, path, value),
        NOT_FOUND
    );
    check!(number!(ZwDeleteKey, key), 0);
    check!(number!(ZwClose, key), 0);
    check!(number!(RtlCheckRegistryKey, USER, path), NOT_FOUND);
}

/// Another copy of this program is only started to be looked at.
const CHILD: u32 = 55;

fn processes() {
    const SUSPENDED: u64 = 1;
    const NAME: &str = r"C:\Pruebas\nativas.exe";
    let (mut units, mut line_units) = ([0; 40], [0; 40]);
    let mut image = wide(&mut units, r"\??\C:\Pruebas\nativas.exe");
    let mut line = wide(&mut line_units, "nativas.exe hija");
    let (mut folder_units, mut title_units) = ([0; 20], [0; 20]);
    // Without its final bar.
    let mut folder = wide(&mut folder_units, r"C:\Pruebas");
    let mut title = wide(&mut title_units, "título");
    let mut list = w("A=1\0B=dos\0");
    let image_at = at(&mut image);
    let mut create = |name, flags: u64| {
        let mut parameters = 0_u64;
        let arguments = [
            at(&mut parameters),
            image_at,
            0,
            at(&mut folder),
            at(&mut line),
            at(&mut list),
            at(&mut title),
            0,
            0,
            0,
            flags,
        ];
        check!(call(name, &arguments) as u32, 0);
        parameters
    };
    // SAFETY: they are those that have just been created, and the texts are after them.
    let read = |parameters: u64, offset: u64| unsafe { *((parameters + offset) as *const u64) };
    let text = |parameters: u64, offset: u64| Str {
        length: read(parameters, offset) as u16,
        room: 0,
        buffer: read(parameters, offset + 8),
    };
    let first = create("RtlCreateProcessParameters", 0);
    check!(read(first, 8) as u32, 0);
    check!(read(first, 0x78) < 0x1_0000, true);
    check!(call!(RtlNormalizeProcessParams, first), first);
    check!(read(first, 8) as u32, 1);
    check!(text(first, 0x70).is("nativas.exe hija"), true);
    check!(text(first, 0x38).is(r"C:\Pruebas"), true);
    check!(text(first, 0xB0).is("título"), true);
    check!(text(first, 0x60).is(r"\??\C:\Pruebas\nativas.exe"), true);
    // "A=1", "B=dos" and the end, in bytes.
    check!(read(first, 0x3F0), 22);
    let known = read(first, 0x78);
    check!(call!(RtlDeNormalizeProcessParams, first), first);
    check!(read(first, 0x78), known - first);

    let mut created = [0_u64; 13];
    check!(core::mem::size_of_val(&created), 104);
    let place = at(&mut created);
    let status = call(
        "RtlCreateUserProcess",
        &[image_at, 0x40, first, 0, 0, 0, 0, 0, 0, place],
    );
    check!(status as u32, 0);
    check!(created[0] as u32, 104);
    // 64-bit and for the console.
    check!(
        (created[9] as u32, created[11] as u32 & 0xFFFF),
        (3, 0x8664)
    );
    check!(number!(NtCompareObjects, created[1], created[1]), 0);
    check!(
        number!(NtCompareObjects, created[1], created[2]),
        0xC000_01AC
    );
    // It is still suspended. In windrost a program cannot create threads in another one yet.
    let stopped = number!(DbgUiIssueRemoteBreakin, created[1]);
    check!(stopped == 0 || stopped == 0xC000_00BB, true);
    check!(unsafe { WaitForSingleObject(created[1], 100) }, 0x102);
    let mut code = 0_u32;
    check!(number!(NtResumeThread, created[2], 0), 0);
    // SAFETY: the handles are those of the program.
    unsafe {
        check!(WaitForSingleObject(created[1], 5000), 0);
        GetExitCodeThread(created[2], &mut code);
        CloseHandle(created[1]);
        CloseHandle(created[2]);
    }
    check!(code, CHILD);
    check!(number!(RtlDestroyProcessParameters, first), 0);

    let second = create("RtlCreateProcessParametersEx", 1);
    check!(text(second, 0x70).is("nativas.exe hija"), true);
    let mut who = [0_u64; 2];
    let mut attributes = [
        72,
        0x2_0005,
        image.length as u64,
        image.buffer,
        0,
        0x1_0003,
        16,
        at(&mut who),
        0,
    ];
    let mut progress = [0_u64; 11];
    progress[0] = 88;
    let (mut process, mut thread) = (0_u64, 0_u64);
    let mut start = |attributes: &mut [u64; 9], flags: u64| {
        let arguments = [
            at(&mut process),
            at(&mut thread),
            0x1F_FFFF,
            0x1F_FFFF,
            0,
            0,
            0,
            flags,
            second,
            at(&mut progress),
            at(attributes),
        ];
        call("NtCreateUserProcess", &arguments) as u32
    };
    check!(start(&mut attributes, SUSPENDED), 0);
    attributes[5] = 0x77;
    check!(start(&mut attributes, SUSPENDED), 0xC000_00BB);
    check!(progress[1] as u32, 6);
    check!(who[0] != 0 && who[1] != 0, true);
    check!(number!(NtResumeThread, thread, 0), 0);
    // SAFETY: the handles are those of the program.
    unsafe {
        check!(WaitForSingleObject(process, 5000), 0);
        GetExitCodeThread(thread, &mut code);
        CloseHandle(process);
        CloseHandle(thread);
    }
    check!(code, CHILD);
    check!(number!(RtlDestroyProcessParameters, second), 0);

    let mut stack = [0_u64; 5];
    check!(
        number!(
            RtlCreateUserStack,
            0x4000,
            0x4_0000,
            0,
            0x1000,
            0x1_0000,
            at(&mut stack)
        ),
        0
    );
    let [_, _, base, limit, allocation] = stack;
    check!((base - allocation, limit - allocation), (0x10_0000, 0x1000));
    // SAFETY: both ends can be written.
    unsafe {
        ((base - 8) as *mut u64).write_volatile(1);
        (limit as *mut u64).write_volatile(1);
    }
    call!(RtlFreeUserStack, allocation);
    let mut now = [0_u64; 6];
    check!(
        number!(
            NtQueryVirtualMemory,
            -1_i64,
            allocation,
            0,
            at(&mut now),
            48,
            0
        ),
        0
    );
    check!(now[4] as u32, 0x1_0000);

    let mut modules = [0_u64; 1024];
    let mut needed = 0_u32;
    let place = at(&mut modules);
    check!(
        number!(LdrQueryProcessModuleInformation, place, 8, at(&mut needed)),
        0xC000_0004
    );
    let status = number!(
        LdrQueryProcessModuleInformation,
        place,
        8192,
        at(&mut needed)
    );
    check!(status, 0);
    check!(needed as u64, 8 + (modules[0] & 0xFFFF_FFFF) * 0x128);
    // SAFETY: the first one is the program.
    let path = unsafe { core::slice::from_raw_parts((place + 8 + 0x28) as *const u8, NAME.len()) };
    check!(path.eq_ignore_ascii_case(NAME.as_bytes()), true);
    check!(modules[3], unsafe { GetModuleHandleW(core::ptr::null()) });
}

/// Fills in `CONTEXT` and `CONTEXT_EX` and goes back.
fn contexts() {
    const AVX: u64 = 0x10_0040;
    const FULL: u64 = 0x10_000F;
    let mut length = 0_u32;
    check!(
        number!(RtlGetExtendedContextLength, FULL, at(&mut length)),
        0
    );
    check!(length, 0x4D0 + 0x20 + 15);
    let mut space = [0_u64; 300];
    let mut extension = 0_u64;
    let status = number!(
        RtlInitializeExtendedContext,
        at(&mut space),
        FULL,
        at(&mut extension)
    );
    check!(status, 0);
    let mut size = 0_u32;
    let context = call!(RtlLocateLegacyContext, extension, at(&mut size));
    check!((extension - context, size), (0x4D0, 0x4D0));
    check!(call!(RtlLocateExtendedFeature, extension, 2, 0), 0);
    if number!(RtlGetEnabledExtendedFeatures, 4) == 0 {
        // Without AVX there are none to add.
        check!(
            number!(RtlGetExtendedContextLength, AVX | FULL, at(&mut length)),
            0xC000_00BB
        );
    } else {
        check!(
            number!(RtlGetExtendedContextLength2, AVX | FULL, at(&mut length), 4),
            0
        );
        check!(length as usize <= size_of_val(&space), true);
        let status = number!(
            RtlInitializeExtendedContext2,
            at(&mut space),
            AVX | FULL,
            at(&mut extension),
            4
        );
        check!(status, 0);
        let high = call!(RtlLocateExtendedFeature2, extension, 2, 0, at(&mut size));
        check!((high % 32, size), (0, 256));
        call!(RtlSetExtendedFeaturesMask, extension, u64::MAX);
        check!(call!(RtlGetExtendedFeaturesMask, extension), 4);
        let mut other_space = [0_u64; 300];
        let mut other = 0_u64;
        let place = at(&mut other_space);
        number!(
            RtlInitializeExtendedContext,
            place,
            AVX | FULL,
            at(&mut other)
        );
        // SAFETY: both have been prepared.
        unsafe { *(high as *mut u64) = 0x1234 };
        check!(
            number!(RtlCopyExtendedContext, other, AVX | FULL, extension),
            0
        );
        let copied = call!(RtlLocateExtendedFeature, other, 2, 0);
        // SAFETY: the same.
        check!(unsafe { *(copied as *const u64) }, 0x1234);
    }

    #[repr(align(16))]
    struct Registers([u64; 154]);
    let mut registers = Registers([7; 154]);
    let place = at(&mut registers);
    call!(RtlInitializeContext, -1_i64, place, 0x11, 0x22, 0x3008);
    let Registers(registers) = registers;
    // RCX, RSP and RIP.
    check!(
        [registers[16], registers[19], registers[31]],
        [0x11, 0x2FF8, 0x22]
    );
    // A function without anything about it: its return is on the stack.
    let mut stack = [0x7777_u64, 0];
    let mut registers = Registers([0; 154]);
    registers.0[19] = at(&mut stack);
    let (mut frame, mut handler) = (0_u64, 1_u64);
    let status = number!(
        RtlVirtualUnwind2,
        0,
        0,
        0,
        0,
        at(&mut registers),
        0,
        0,
        at(&mut frame),
        0,
        0,
        0,
        at(&mut handler),
        0
    );
    check!((status, handler, registers.0[31]), (0, 0, 0x7777));
    check!(registers.0[19], at(&mut stack) + 8);
}

/// Three addresses and a key.
#[derive(Clone, Copy)]
#[repr(C)]
struct Leaf {
    links: [u64; 3],
    key: u64,
}

/// How many black ones there are on each way down, if the tree is well made.
fn height(node: u64, above: u64, least: u64, most: u64) -> Option<u32> {
    if node == 0 {
        return Some(1);
    }
    // SAFETY: it is a leaf of the test.
    let leaf = unsafe { *(node as *const Leaf) };
    let [left, right, parent] = leaf.links;
    let is_red = parent & 1 != 0;
    let is_wrong = |child: u64| {
        // SAFETY: the same.
        is_red && child != 0 && unsafe { (*(child as *const Leaf)).links[2] & 1 != 0 }
    };
    if parent & !7 != above || !(least..=most).contains(&leaf.key) {
        return None;
    }
    if is_wrong(left) || is_wrong(right) {
        return None;
    }
    let a = height(left, node, least, leaf.key)?;
    let b = height(right, node, leaf.key, most)?;
    (a == b).then_some(a + !is_red as u32)
}

fn red_and_black() {
    const COUNT: usize = 200;
    let mut leaves = [Leaf {
        links: [0; 3],
        key: 0,
    }; COUNT];
    let base = at(&mut leaves);
    let place = |at: usize| base + (at * size_of::<Leaf>()) as u64;
    let mut tree = [0_u64; 2];
    let tree_at = at(&mut tree);
    // SAFETY: only this thread looks at them.
    let leaf = |node: u64| unsafe { &mut *(node as *mut Leaf) };
    let root = || unsafe { *(tree_at as *const u64) };
    let least = || unsafe { *(tree_at as *const u64).add(1) };
    let mut random = 12345_u64;
    let mut is_in = [false; COUNT];
    let mut wrong = 0;
    for _ in 0..3000 {
        random = random
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let one = (random >> 33) as usize % COUNT;
        let node = place(one);
        if is_in[one] {
            call!(RtlRbRemoveNode, tree_at, node);
        } else {
            leaf(node).key = random >> 40;
            let (mut above, mut next, mut right) = (0, root(), 0);
            while next != 0 {
                above = next;
                right = (leaf(node).key >= leaf(next).key) as usize;
                next = leaf(next).links[right];
            }
            call!(RtlRbInsertNodeEx, tree_at, above, right, node);
        }
        is_in[one] = !is_in[one];
        let mut first = root();
        while first != 0 && leaf(first).links[0] != 0 {
            first = leaf(first).links[0];
        }
        let is_right = height(root(), 0, 0, u64::MAX).is_some() && first == least();
        wrong += !is_right as u32;
    }
    check!(wrong, 0);
    for (one, is_in) in is_in.into_iter().enumerate() {
        if is_in {
            call!(RtlRbRemoveNode, tree_at, place(one));
        }
    }
    check!((root(), least()), (0, 0));
}

static KEYED: AtomicU64 = AtomicU64::new(0);

extern "system" fn on_keyed(key: u64) -> u32 {
    let event = KEYED.load(Relaxed);
    number!(NtReleaseKeyedEvent, event, key, 0, 0)
}

extern "system" fn on_file(_: u64, context: u64, _: u64, result: *const u64, _: u64) {
    // SAFETY: it is a valid result.
    let [status, count] = unsafe { *result.cast::<[u64; 2]>() };
    DONE.fetch_add(
        if status == 0 {
            (context + count) as u32
        } else {
            1000
        },
        Relaxed,
    );
}

extern "system" fn on_heap(_: u64, count: u64) -> u32 {
    // SAFETY: it is a counter.
    unsafe { *(count as *mut u32) += 1 };
    0
}

fn waits() {
    const TIMEOUT: u32 = 0x102;
    let (mut nothing, mut event, mut thread) = (0_i64, 0_u64, 0_u64);
    check!(
        number!(NtCreateKeyedEvent, at(&mut event), 0x1F_0003, 0, 0),
        0
    );
    KEYED.store(event, Relaxed);
    for release in ["NtWaitForKeyedEvent", "NtReleaseKeyedEvent"] {
        let status = call(release, &[event, 8, 0, at(&mut nothing)]);
        check!(status as u32, TIMEOUT);
    }
    check!(number!(NtWaitForKeyedEvent, event, 9, 0, 0), 0xC000_00EF);
    let start = on_keyed as *const () as u64;
    let place = at(&mut thread);
    check!(
        number!(
            RtlCreateUserThread,
            -1_i64,
            0,
            0,
            0,
            0,
            0,
            start,
            16,
            place,
            0
        ),
        0
    );
    // It waits for whoever has the same key.
    let mut pause = -200_000_i64;
    check!(
        number!(NtWaitForKeyedEvent, event, 24, 0, at(&mut pause)),
        TIMEOUT
    );
    // SAFETY: the handles are open.
    unsafe {
        check!(WaitForSingleObject(thread, 0), TIMEOUT);
        check!(number!(NtWaitForKeyedEvent, event, 16, 0, 0), 0);
        check!(WaitForSingleObject(thread, 2000), 0);
        CloseHandle(thread);
        CloseHandle(event);
    }

    let mut units = [0; 60];
    let mut name = wide(&mut units, r"\BaseNamedObjects\NativasPuerto");
    let mut attributes = attributes(&mut name);
    let place = at(&mut attributes);
    let (mut port, mut same) = (0_u64, 0_u64);
    let all = 0x1F_0003;
    check!(
        number!(NtOpenIoCompletion, at(&mut same), all, place),
        NOT_FOUND
    );
    check!(
        number!(NtCreateIoCompletion, at(&mut port), all, place, 0),
        0
    );
    check!(number!(NtOpenIoCompletion, at(&mut same), all, place), 0);
    check!(number!(NtCompareObjects, port, same), 0);
    check!(number!(NtSetIoCompletion, port, 1, 2, 0, 3), 0);
    let mut pending = 0_u32;
    let status = number!(NtQueryIoCompletion, same, 0, at(&mut pending), 4, 0);
    check!((status, pending), (0, 1));
    let mut narrow = [port as u32, port as u32];
    check!(
        number!(
            NtWaitForMultipleObjects32,
            1,
            at(&mut narrow),
            1,
            0,
            at(&mut nothing)
        ),
        0
    );
    let _ = [port, same].map(|one| unsafe { CloseHandle(one) });
    check!(
        number!(NtOpenIoCompletion, at(&mut same), all, place),
        NOT_FOUND
    );

    let mut name = wide(&mut units, r"\BaseNamedObjects\NativasTrabajo");
    attributes[2] = at(&mut name);
    let place = at(&mut attributes);
    let mut job = 0_u64;
    check!(
        number!(NtOpenJobObject, at(&mut same), all, place),
        NOT_FOUND
    );
    check!(
        number!(NtCreateJobObject, at(&mut job), 0x1F_003F, place),
        0
    );
    check!(number!(NtOpenJobObject, at(&mut same), 0x1F_003F, place), 0);
    check!(number!(NtCompareObjects, job, same), 0);
    let _ = [job, same].map(|one| unsafe { CloseHandle(one) });

    // Reading a file with the thread pool.
    let path = w(r"C:\Pruebas\nativas.exe");
    let mut io = 0_u64;
    // SAFETY: the texts and the memory last longer than the operation.
    unsafe {
        let file = CreateFileW(path.ptr(), 0x8000_0000, 1, 0, 3, 0x4000_0000, 0);
        let callback = on_file as *const () as u64;
        check!(
            number!(TpAllocIoCompletion, at(&mut io), file, callback, 5, 0),
            0
        );
        call!(TpStartAsyncIoOperation, io);
        let (mut data, mut operation) = ([0_u8; 64], [0_u64; 4]);
        ReadFile(
            file,
            data.as_mut_ptr(),
            64,
            core::ptr::null_mut(),
            operation.as_mut_ptr(),
        );
        call!(TpWaitForIoCompletion, io, 0);
        check!((DONE.swap(0, Relaxed), &data[..2]), (69, &b"MZ"[..]));
        call!(TpStartAsyncIoOperation, io);
        call!(TpCancelAsyncIoOperation, io);
        call!(TpWaitForIoCompletion, io, 0);
        call!(TpReleaseIoCompletion, io);
        let mut kind = 0_u16;
        let checked = number!(LdrVerifyImageMatchesChecksum, file, 0, 0, at(&mut kind));
        // Whoever built it may not have written the sum down.
        check!(checked == 0 || checked == 0xC000_0221, true);
        check!(kind & 2, 2);
        CloseHandle(file);
    }
}

fn last() {
    let read = |address: u64| {
        // SAFETY: it is a text that ends in a null.
        let text = unsafe {
            let start = address as *const u16;
            let length = (0..).find(|&at| *start.add(at) == 0).unwrap_or(0);
            core::slice::from_raw_parts(start, length)
        };
        let has = |wanted: &str| {
            let count = wanted.encode_utf16().count();
            let mut windows = text.windows(count);
            windows.any(|one| one.iter().copied().eq(wanted.encode_utf16()))
        };
        (has(r"C:\Pruebas"), has(r"System32"), has(".;"))
    };
    let mut path = 0_u64;
    check!(number!(RtlGetExePath, w("uno").ptr(), at(&mut path)), 0);
    check!(read(path), (true, true, true));
    call!(RtlReleasePath, path);
    check!(number!(RtlGetSearchPath, at(&mut path)), 0);
    check!(read(path), (true, true, true));
    call!(RtlReleasePath, path);
    let (name, mut other) = (w("uno.dll"), 1_u64);
    let system = 0x800;
    check!(
        number!(
            LdrGetDllPath,
            name.ptr(),
            system,
            at(&mut path),
            at(&mut other)
        ),
        0
    );
    check!((read(path), other), ((false, true, false), 0));
    call!(RtlReleasePath, path);
    // Without a folder there is none of its own.
    check!(
        number!(
            LdrGetDllPath,
            name.ptr(),
            0x100,
            at(&mut path),
            at(&mut other)
        ),
        INVALID_PARAMETER
    );
    let (mut full, mut needed) = ([0_u16; 20], 0_u32);
    let name = w(r"C:\uno\..\dos");
    let place = at(&mut full);
    check!(
        number!(
            RtlGetFullPathName_UEx,
            name.ptr(),
            40,
            place,
            0,
            at(&mut needed)
        ),
        0
    );
    check!((needed, full[3]), (12, b'd' as u16));
    check!(
        number!(
            RtlGetFullPathName_UEx,
            name.ptr(),
            4,
            place,
            0,
            at(&mut needed)
        ),
        BUFFER_TOO_SMALL
    );

    let (message, word) = (w("%1 y %2!u!"), w("uno"));
    let more = w("%2!04x!|%1!-5.2s!|%2!3d!%%");
    let mut arguments = [word.ptr() as u64, 7];
    let table = at(&mut arguments);
    let status = number!(
        RtlFormatMessage,
        message.ptr(),
        0,
        0,
        0,
        1,
        table,
        place,
        40,
        at(&mut needed)
    );
    check!((status, needed), (0, 16));
    check!(
        full[..8].iter().copied().eq("uno y 7\0".encode_utf16()),
        true
    );
    let status = number!(
        RtlFormatMessage,
        more.ptr(),
        0,
        0,
        0,
        1,
        table,
        place,
        40,
        0
    );
    check!(status, 0);
    let expected = "0007|un   |  7%\0".encode_utf16();
    check!(full[..16].iter().copied().eq(expected), true);
    let status = number!(
        RtlFormatMessage,
        message.ptr(),
        0,
        0,
        0,
        1,
        table,
        place,
        8,
        0
    );
    check!(status, BUFFER_OVERFLOW);

    let (mut units, mut seed) = ([0; 10], 0_u8);
    let mut text = wide(&mut units, "secreto");
    call!(RtlRunEncodeUnicodeString, at(&mut seed), at(&mut text));
    check!((seed != 0, text.is("secreto")), (true, false));
    call!(RtlRunDecodeUnicodeString, seed, at(&mut text));
    check!(text.is("secreto"), true);

    let mut control = 9_u32;
    let source = *b"a\x01";
    let status = number!(
        RtlConsoleMultiByteToUnicodeN,
        place,
        40,
        at(&mut needed),
        source.as_ptr() as u64,
        2,
        at(&mut control)
    );
    check!((status, needed, control, full[1]), (0, 4, 1, 1));

    // The last Sunday of March of 2026, at two, seen from the first of January.
    let mut rule = [0_i16, 3, 5, 2, 0, 0, 0, 0];
    let mut now_fields = [2026_i16, 1, 1, 0, 0, 0, 0, 0];
    let (mut now, mut time, mut result) = (0_i64, 0_i64, [0_i16; 8]);
    let now_at = at(&mut now);
    check!(yes!(RtlTimeFieldsToTime, at(&mut now_fields), now_at), true);
    let place = at(&mut time);
    check!(
        yes!(RtlCutoverTimeToSystemTime, at(&mut rule), place, now_at, 1),
        true
    );
    call!(RtlTimeToTimeFields, place, at(&mut result));
    check!(result, [2026, 3, 29, 2, 0, 0, 0, 0]);

    let mut heaps = 0_u32;
    let visit = on_heap as *const () as u64;
    check!(number!(RtlEnumProcessHeaps, visit, at(&mut heaps)), 0);
    check!((heaps > 0, yes!(RtlValidateProcessHeaps)), (true, true));

    let (mut one, mut two) = ([0_u8; 24], [0_u8; 24]);
    let uuids = |target: &mut [u8; 24]| {
        let place = at(target);
        let status = number!(NtAllocateUuids, place, place + 8, place + 12, place + 16);
        check!(status, 0);
        u64::from_le_bytes([0, 1, 2, 3, 4, 5, 6, 7].map(|at| target[at]))
    };
    let (first, second) = (uuids(&mut one), uuids(&mut two));
    check!(
        (second - first >= 1000, one[8..22] == two[8..22]),
        (true, true)
    );

    let ntdll = unsafe { GetModuleHandleW(w("ntdll.dll").ptr()) };
    let same = number!(NtAreMappedFilesTheSame, ntdll, ntdll + 0x1000);
    check!(same, 0);
    let program = unsafe { GetModuleHandleW(core::ptr::null()) };
    check!(
        number!(NtAreMappedFilesTheSame, ntdll, program),
        0xC000_00D4
    );

    let mut atom = 0_u16;
    let name = w("nativas átomo");
    check!(number!(NtAddAtom, name.ptr(), 26, at(&mut atom)), 0);
    check!(number!(NtAddAtom, name.ptr(), 26, at(&mut atom)), 0);
    let mut about = [0_u16; 20];
    let place = at(&mut about);
    check!(
        number!(NtQueryInformationAtom, atom, 0, place, 40, at(&mut needed)),
        0
    );
    check!((needed, about[0], about[1], about[2]), (34, 2, 0, 26));
    check!(
        about[3..16]
            .iter()
            .copied()
            .eq("nativas átomo".encode_utf16()),
        true
    );
    check!(number!(NtDeleteAtom, atom), 0);
    check!(number!(NtDeleteAtom, atom), 0);

    let (mut all, mut room) = (0xFFFF_u32, [0_u64; 256]);
    let status = number!(
        NtQuerySystemInformationEx,
        107,
        at(&mut all),
        4,
        at(&mut room),
        2048,
        at(&mut needed)
    );
    check!((status, needed > 0), (0, true));

    // The attributes of a message: security and handle.
    let flags = 0x9000_0000_u64;
    check!(number!(AlpcGetHeaderSize, flags), 8 + 24 + 24);
    let (place, mut size) = (at(&mut room), 0_u64);
    check!(
        number!(
            AlpcInitializeMessageAttribute,
            flags,
            place,
            8,
            at(&mut size)
        ),
        BUFFER_TOO_SMALL
    );
    check!(
        number!(
            AlpcInitializeMessageAttribute,
            flags,
            place,
            64,
            at(&mut size)
        ),
        0
    );
    check!((size, room[0]), (56, flags));
    check!(
        call!(AlpcGetMessageAttribute, place, 0x1000_0000),
        place + 32
    );
    check!(call!(AlpcGetMessageAttribute, place, 0x4000_0000), 0);

    let mut list = 0_u64;
    check!(number!(RtlDefaultNpAcl, at(&mut list)), 0);
    // SAFETY: it is a list of permissions: how many there are is after its size.
    check!(unsafe { *((list + 4) as *const u16) }, 5);
    let mut token = 0_u64;
    check!(number!(NtOpenProcessToken, -1_i64, 8, at(&mut token)), 0);
    let mut equal = 0_u8;
    check!(number!(NtCompareTokens, token, -4_i64, at(&mut equal)), 0);
    check!(equal, 1);
    unsafe { CloseHandle(token) };

    let mut functions = [1_u64, 2, 3];
    let place = at(&mut functions);
    let mut found = [0_u64; 3];
    let targets = [0, 8, 16].map(|offset| at(&mut found) + offset);
    let [a, b, c] = targets;
    // In Windows, `user32` has already done it.
    if number!(RtlRetrieveNtUserPfn, a, b, c) == INVALID_PARAMETER {
        check!(
            number!(
                RtlInitializeNtUserPfn,
                place,
                8,
                place + 8,
                8,
                place + 16,
                8
            ),
            0
        );
        check!(number!(RtlRetrieveNtUserPfn, a, b, c), 0);
        // SAFETY: they are the copies.
        check!(found.map(|one| unsafe { *(one as *const u64) }), [1, 2, 3]);
        check!(number!(RtlResetNtUserPfn), 0);
    }
    call!(DbgUiSetThreadDebugObject, 0x44);
    check!(call!(DbgUiGetThreadDebugObject), 0x44);
    call!(DbgUiSetThreadDebugObject, 0);

    let mut folder = 0_u64;
    let mut wanted = [16_u64, 1, 0];
    check!(
        number!(
            LdrFindResourceDirectory_U,
            ntdll,
            at(&mut wanted),
            3,
            at(&mut folder)
        ),
        INVALID_PARAMETER
    );
    let (mut is_one, mut shared) = (1_u8, [9_u32; 4]);
    check!(
        number!(
            RtlWow64GetSharedInfoProcess,
            -1_i64,
            at(&mut is_one),
            at(&mut shared)
        ),
        0
    );
    check!((is_one, shared), (0, [0; 4]));
    check!(number!(NtInitiatePowerAction, 2, 0, 0, 0), 0xC000_00BB);
    check!(yes!(RtlIsActivationContextActive, 0x1234), false);
}

/// Those of the registry that do not go through its usual places.
fn wrapped_registry() {
    let (mut units, mut key) = ([0; 120], 0_u64);
    let mut user = [0_u64; 2];
    check!(number!(RtlFormatCurrentUserKeyPath, at(&mut user)), 0);
    // SAFETY: it is the text that has just been given.
    let start = unsafe { *(&raw const user).cast::<Str>() };
    let length = start.units().len();
    units[..length].copy_from_slice(start.units());
    call!(RtlFreeUnicodeString, at(&mut user));
    let rest = wide(&mut units[length..], r"\Software\windrost nativas 2").length;
    let mut name = Str {
        length: length as u16 * 2 + rest,
        room: 240,
        buffer: at(&mut units),
    };
    let mut attributes = attributes(&mut name);
    let (place, all) = (at(&mut attributes), 0xF_003F);
    check!(number!(RtlpNtOpenKey, at(&mut key), all, place), NOT_FOUND);
    check!(
        number!(RtlpNtCreateKey, at(&mut key), all, place, 0, 0, 0, 0),
        0
    );
    let mut data = 77_u32;
    check!(number!(RtlpNtSetValueKey, key, 4, at(&mut data), 4), 0);
    let (mut kind, mut found, mut size) = (0_u32, 0_u32, 2_u32);
    let query = |kind: &mut u32, found: &mut u32, size: &mut u32| {
        number!(RtlpNtQueryValueKey, key, at(kind), at(found), at(size), 0)
    };
    check!(query(&mut kind, &mut found, &mut size), BUFFER_OVERFLOW);
    check!(query(&mut kind, &mut found, &mut size), 0);
    check!((kind, found, size), (4, 77, 4));
    let mut below = [0; 20];
    let mut below = wide(&mut below, "");
    check!(
        number!(RtlpNtEnumerateSubKey, key, at(&mut below), 0),
        0x8000_001A
    );
    check!(number!(RtlpNtMakeTemporaryKey, key), 0);
    check!(number!(NtClose, key), 0);
    let mut program = [0; 40];
    let mut program = wide(&mut program, r"C:\Pruebas\nadie.exe");
    let value = w("Debugger");
    check!(
        number!(
            LdrQueryImageFileExecutionOptions,
            at(&mut program),
            value.ptr(),
            1,
            0,
            0,
            0
        ),
        NOT_FOUND
    );
}

/// Whether the command line ends like that.
fn asks(wanted: &str) -> bool {
    // SAFETY: the command line ends in a null.
    let line = unsafe {
        let line = GetCommandLineW();
        let length = (0..).find(|&at| *line.add(at) == 0).unwrap_or(0);
        core::slice::from_raw_parts(line, length)
    };
    let wanted = wanted.encode_utf16();
    let start = line.len().saturating_sub(wanted.clone().count());
    line[start..].iter().copied().eq(wanted)
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    if asks("hija") {
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(CHILD) };
    }
    if asks("depurado") {
        debugger::be_debugged();
    }
    if asks("cliente") {
        // SAFETY: it uses nothing that it is given.
        let code = unsafe { ports::client(0) };
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(code + WRONG.load(Relaxed)) };
    }
    if asks("confinado") {
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(confined::child()) };
    }
    if asks("recibe") {
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(confined::given()) };
    }
    if asks("publica") {
        notices::child();
    }
    if asks("duran") {
        notices::lasting();
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(WRONG.load(Relaxed)) };
    }
    if asks("nucleo") {
        traces::kernel::sessions();
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(WRONG.load(Relaxed)) };
    }
    if asks("espera") {
        debugger::wait_forever();
    }
    let mut count = 0;
    for name in NAMES
        .split_ascii_whitespace()
        .chain(UNPUBLISHED.split_ascii_whitespace())
    {
        count += 1;
        if address(name) == 0 {
            say!("falta {name}");
            WRONG.fetch_add(1, Relaxed);
        }
    }
    say!("{count} funciones");
    let tests: [(&str, fn()); 68] = [
        ("mapas de bits", bitmaps),
        ("textos", texts),
        ("fechas", dates),
        ("sumas", sums),
        ("compresión", compression),
        ("tablas", tables),
        ("dispersión", hashes),
        ("árboles", trees),
        ("recursos", resources),
        ("permisos", permissions),
        ("archivos", files),
        ("objetos", objects),
        ("sistema", system),
        ("átomos", atoms),
        ("variables", variables),
        ("imágenes", images),
        ("tareas", pool),
        ("esperas", locks),
        ("varias", others),
        ("procesos", processes),
        ("contextos", contexts),
        ("rojos y negros", red_and_black),
        ("citas", waits),
        ("últimas", last),
        ("estados", state::queries),
        ("bloqueos", state::kept),
        ("páginas", state::pages),
        ("privilegios", rights::privileges),
        ("derechos", rights::others),
        ("nombres", names::folders),
        ("espacios de nombres", names::namespaces),
        ("reservas", names::reserves),
        ("montículos", memory::heaps),
        ("notas de los bloques", memory::notes),
        ("textos y seguimiento", memory::vectors),
        ("flujos", memory::streams),
        ("tabla de recursos", memory::resources),
        ("cerrojos", memory::locks),
        ("buzones", slots::all),
        ("puertos", ports::lpc),
        ("energía", odds::power),
        ("atributos extendidos", odds::extended),
        ("páginas repartidas", memory::physical),
        ("tablas de letras", odds::tables),
        ("contextos de activación", odds::contexts),
        ("avisos de error", odds::hard_errors),
        ("variables del firmware", firmware::variables),
        ("medidas", odds::profiles),
        ("hilos propios", odds::private_pools),
        ("lugares de la memoria", odds::places),
        ("ajustes del manifiesto", odds::manifests),
        ("copias de un programa", debugger::copies),
        ("llamadas especiales", odds::special_calls),
        ("nombres de avisos", notices::names),
        ("avisos que duran", notices::lasting),
        ("avisos de cambios", notices::subscriptions),
        ("confinamiento", confined::tokens),
        ("trazas", traces::traces),
        ("transacciones", deals::transactions),
        ("participantes", deals::participants),
        ("puertos ALPC", ports::alpc),
        ("lo que llevan los mensajes", alpc::extras),
        ("copias para csrss", ports::captures),
        ("otros hilos", debugger::threads),
        ("depurar", debugger::whole),
        ("procesos sin hilos", debugger::empty),
        ("lo que tiene otro programa", debugger::inspection),
        ("depurar uno que ya estaba", debugger::running),
    ];
    for (name, test) in tests {
        let before = WRONG.load(Relaxed);
        test();
        let wrong = WRONG.load(Relaxed) - before;
        say!("{name}: {wrong} mal");
    }
    if asks("registry") {
        let before = WRONG.load(Relaxed);
        registry();
        wrapped_registry();
        deals::registry();
        traces::kernel::sessions();
        hives::all();
        names::of_administrators();
        confined::profiles();
        say!("registro: {} mal", WRONG.load(Relaxed) - before);
    }
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(WRONG.load(Relaxed)) }
}
