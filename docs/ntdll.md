# `ntdll` functions that do no real work

`ntdll.dll` exports all the functions in Wine's list that exist in 64-bit Windows, so that a program
that asks for any of them can start. Most of them work. This page lists those that do not: they
always give the same answer, because windrost lacks what they are about.

- [What they answer](#what-they-answer)
- [They say it went well, but do nothing](#they-say-it-went-well-but-do-nothing)
- [They return an error](#they-return-an-error)
- [They return nothing, or zero](#they-return-nothing-or-zero)
- [They work in part](#they-work-in-part)
- [They are not exported](#they-are-not-exported)
- [Where they are in the code](#where-they-are-in-the-code)

Each `Nt` function also has its `Zw` name, which is the same function and is not listed.

## What they answer

| Name in this page | Value | Meaning |
|---|---|---|
| Not supported | `0xC00000BB` | `STATUS_NOT_SUPPORTED`. The usual one |
| Not implemented | `0xC0000002` | `STATUS_NOT_IMPLEMENTED` |
| Missing privilege | `0xC0000061` | `STATUS_PRIVILEGE_NOT_HELD`. What Windows gives to someone who is not allowed |
| Name not found | `0xC0000034` | `STATUS_OBJECT_NAME_NOT_FOUND` |
| Invalid request | `0xC0000010` | `STATUS_INVALID_DEVICE_REQUEST` |
| Not found | `0xC0000225` | `STATUS_NOT_FOUND` |

## They say it went well, but do nothing

**Take care with these**: a program cannot tell that nothing has been done.

| Functions | What really happens |
|---|---|
| `NtLockFile`, `NtUnlockFile` | Files are not locked in parts: two programs can write in the same place at once |
| `NtLockVirtualMemory`, `NtUnlockVirtualMemory` | The memory is not kept from going to the page file |
| `NtFlushInstructionCache` | Nothing is needed: x64 processors see the changes in the code |
| `NtSetTimerResolution`, `NtQueryTimerResolution` | The resolution is always the same, and that is what they return |
| `NtSetThreadExecutionState` | It does not keep the computer awake |
| `DbgPrint`, `DbgPrintEx`, `vDbgPrintEx`, `vDbgPrintExWithPrefix`, `DbgQueryDebugFilterState` | The messages are for a debugger, and there is none |
| `RtlSetHeapInformation`, `RtlLockHeap`, `RtlUnlockHeap`, `RtlValidateHeap` | The heap has no options, is not locked from outside and is always said to be valid |
| `RtlCreateHeap`, `RtlDestroyHeap` | All heaps are the one of the process. Destroying one does not free the blocks left in it |
| `RtlEncodePointer`, `RtlDecodePointer` | They return the pointer as it is, without hiding it |
| `RtlZombifyActivationContext` | The context stays as it was |
| `RtlSetCurrentTransaction` | There are no transactions: nothing is part of one |
| `RtlDestroyQueryDebugBuffer` | There is never one to destroy |
| `TpSetPoolMinThreads` | The threads are created when they are needed |
| `WinSqmStartSession`, `WinSqmEndSession`, `WinSqmIncrementDWORD`, `WinSqmSetIfMaxDWORD`, `WinSqmSetDWORD`, `WinSqmIsOptedIn` | Usage data for Microsoft: it is not collected |

## They return an error

### Messages between programs: LPC, ALPC and `csrss`

Windows uses these ports inside. windrost has neither the ports nor the `csrss` process.

- Not supported: `NtAcceptConnectPort`, `NtCompleteConnectPort`, `NtCreatePort`,
  `NtImpersonateClientOfPort`, `NtListenPort`, `NtReadRequestData`, `NtRegisterThreadTerminatePort`,
  `NtReplyPort`, `NtReplyWaitReceivePort`, `NtReplyWaitReceivePortEx`, `NtRequestWaitReplyPort`,
  `NtWriteRequestData`, `NtAlpcAcceptConnectPort`, `NtAlpcCreatePort`, `NtAlpcDisconnectPort`,
  `NtAlpcImpersonateClientOfPort`, `NtAlpcQueryInformation`, `NtAlpcSendWaitReceivePort`,
  `CsrClientCallServer`, `CsrClientConnectToServer`, `CsrClientThreadConnect`,
  `CsrIdentifyAlertableThread`, `CsrNewThread` and `CsrSetPriorityClass`.
- Name not found, because no port has that name: `NtConnectPort`, `NtSecureConnectPort` and
  `NtAlpcConnectPort`.

### Debuggers

A program cannot debug another one. All of them are not supported.

- `NtCreateDebugObject`, `NtDebugActiveProcess`, `NtDebugContinue`, `NtRemoveProcessDebug`,
  `NtWaitForDebugEvent`, `NtSetInformationDebugObject`, `NtSetContextThread`.
- `DbgUiConnectToDbg`, `DbgUiContinue`, `DbgUiDebugActiveProcess`, `DbgUiStopDebugging`,
  `DbgUiWaitStateChange`.
- `RtlQueryProcessDebugInformation`, `RtlQueryProcessBackTraceInformation`,
  `RtlQueryProcessHeapInformation`, `RtlQueryProcessLockInformation`.

### Transactions

Neither files nor the registry have them. All of them are not supported.

- Transactions: `NtCreateTransaction`, `NtOpenTransaction`, `NtCommitTransaction`,
  `NtRollbackTransaction`, `NtQueryInformationTransaction`, `NtSetInformationTransaction`,
  `NtEnumerateTransactionObject`.
- Enlistments: `NtCreateEnlistment`, `NtOpenEnlistment`, `NtQueryInformationEnlistment`,
  `NtSetInformationEnlistment`, `NtRecoverEnlistment`, `NtPrePrepareEnlistment`,
  `NtPrepareEnlistment`, `NtCommitEnlistment`, `NtRollbackEnlistment`, `NtPrePrepareComplete`,
  `NtPrepareComplete`, `NtCommitComplete`, `NtReadOnlyEnlistment`, `NtRollbackComplete`,
  `NtSinglePhaseReject`.
- Resource managers: `NtCreateResourceManager`, `NtOpenResourceManager`, `NtRecoverResourceManager`,
  `NtGetNotificationResourceManager`, `NtQueryInformationResourceManager`,
  `NtSetInformationResourceManager`, `NtRegisterProtocolAddressInformation`, `NtPropagationComplete`,
  `NtPropagationFailed`.
- Transaction managers: `NtCreateTransactionManager`, `NtOpenTransactionManager`,
  `NtRenameTransactionManager`, `NtRollforwardTransactionManager`, `NtRecoverTransactionManager`,
  `NtQueryInformationTransactionManager`, `NtSetInformationTransactionManager`.
- In the registry: `NtCreateRegistryTransaction`, `NtOpenRegistryTransaction`,
  `NtCommitRegistryTransaction`, `NtRollbackRegistryTransaction`, `NtCreateKeyTransacted`,
  `NtOpenKeyTransacted`, `NtOpenKeyTransactedEx`.
- Changes to the registry that are all made or none: `RtlInitializeRXact`, `RtlStartRXact`,
  `RtlAbortRXact`, `RtlAddActionToRXact`, `RtlAddAttributeActionToRXact`, `RtlApplyRXact`,
  `RtlApplyRXactNoFlush`.

### Privileges and security

- Missing privilege:
  - The registry as a file: `NtLoadKey`, `NtLoadKey2`, `NtLoadKeyEx`, `NtUnloadKey`, `NtReplaceKey`,
    `NtSaveKey`, `NtSaveKeyEx`, `NtRestoreKey`.
  - The security log: `NtAccessCheckAndAuditAlarm`, `NtAccessCheckByTypeAndAuditAlarm`,
    `NtAccessCheckByTypeResultListAndAuditAlarm`,
    `NtAccessCheckByTypeResultListAndAuditAlarmByHandle`, `NtOpenObjectAuditAlarm`,
    `NtCloseObjectAuditAlarm`, `NtDeleteObjectAuditAlarm`, `NtPrivilegeObjectAuditAlarm`,
    `NtPrivilegedServiceAuditAlarm`.
  - The system: `NtSetSystemInformation`, `NtSystemDebugControl`, `NtSetDebugFilterState`,
    `DbgSetDebugFilterState`, `NtMakePermanentObject`, `NtSetDefaultLocale`,
    `NtSetDefaultUILanguage`.
  - Asking for a privilege: `RtlAcquirePrivilege`, `RtlAdjustPrivilege`. `RtlReleasePrivilege` has
    nothing to release.
- Not supported: `NtCreateToken`, `NtCreateLowBoxToken`, `NtDuplicateToken`, `NtPrivilegeCheck`,
  `NtQuerySecurityAttributesToken`, `RtlDeriveCapabilitySidsFromName`, `RtlIsUntrustedObject`,
  `RtlConvertUiListToApiList`, `RtlCreateAndSetSD`, `RtlCreateUserSecurityObject`,
  `RtlNewInstanceSecurityObject`, `RtlNewSecurityGrantedAccess`.

### Kernel objects

- Not supported:
  - Folders of objects and links between them: `NtCreateDirectoryObject`, `NtQueryDirectoryObject`,
    `NtCreateSymbolicLinkObject`, `NtQuerySymbolicLinkObject`, `NtOpenPrivateNamespace`.
  - The state of an object: `NtQueryEvent`, `NtQueryMutant`, `NtQuerySemaphore`, `NtQueryTimer`,
    `NtQuerySection`.
  - Going through processes and threads: `NtGetNextProcess`, `NtGetNextThread`.
  - Reserves for completion ports: `NtAllocateReserveObject`, `NtSetIoCompletionEx`,
    `NtWorkerFactoryWorkerReady`.
  - Mailslots: `NtCreateMailslotFile`.
- Name not found: `NtOpenDirectoryObject`, `NtOpenSymbolicLinkObject`, `NtOpenKeyedEvent` (keyed
  events have no name).
- `NtQueryObject` returns `STATUS_INVALID_INFO_CLASS`: it does not report anything yet.

### Processes and threads

All of them are not supported.

- `NtCreateProcessEx` and `NtCreateThread`, those from before `NtCreateUserProcess` and
  `NtCreateThreadEx`, which do work.
- `NtAlertThread`, `NtSetLdtEntries`, `RtlRemoteCall`.
- `RtlpWaitForCriticalSection` and `RtlpUnWaitCriticalSection`, which are halves of a lock. The whole
  one works.

### Memory and heap

All of them are not supported.

- Which pages have been written: `NtGetWriteWatch`, `NtResetWriteWatch`.
- `NtMapUserPhysicalPagesScatter`, `NtManagePartition`, `RtlRegisterSecureMemoryCacheCallback`.
- `RtlExtendHeap`, `RtlUsageHeap`, `RtlWalkHeap`, `RtlZeroHeap`.
- Memory that is not erased on shutdown: `RtlGetNonVolatileToken`, `RtlFreeNonVolatileToken`,
  `RtlFillNonVolatileMemory`, `RtlWriteNonVolatileMemory`, `RtlFlushNonVolatileMemory`,
  `RtlFlushNonVolatileMemoryRanges`, `RtlDrainNonVolatileFlush`.

### Files

- Extended attributes, which no file has: `NtQueryEaFile`, `NtSetEaFile`
  (`0xC000004F`, `STATUS_EAS_NOT_SUPPORTED`).
- Invalid request: `NtQueryQuotaInformationFile`, `NtSetQuotaInformationFile`,
  `NtSetVolumeInformationFile`.
- Not supported: `NtReadFileScatter`, `NtWriteFileGather`.
- Memory streams, with the error of COM (`0x80004001`, `E_NOTIMPL`):
  `RtlQueryInterfaceMemoryStream`, `RtlReadMemoryStream`, `RtlReadOutOfProcessMemoryStream`,
  `RtlRevertMemoryStream`, `RtlWriteMemoryStream`.

### Registry

Not supported: `NtNotifyChangeMultipleKeys`, `NtSetInformationKey`, `RtlQueryRegistryValues` and
`RtlQueryRegistryValuesEx`.

### 32-bit programs

windrost only runs 64-bit programs.

- Not supported: `RtlQueueApcWow64Thread`, `RtlWow64GetCpuAreaInfo`, `RtlWow64GetCurrentCpuArea`,
  `RtlWow64GetThreadContext`, `RtlWow64GetThreadSelectorEntry`, `RtlWow64SetThreadContext`,
  `RtlWow64SuspendThread`.
- Not implemented: `RtlWow64EnableFsRedirection`, `RtlWow64EnableFsRedirectionEx`.

### System, languages and traces

- Not supported:
  - Notices of changes in Windows (WNF): `NtQueryWnfStateData`, `NtUpdateWnfStateData`,
    `RtlSubscribeWnfStateChangeNotification`, `RtlUnsubscribeWnfStateChangeNotification`.
  - Traces and measurements: `NtTraceControl`, `NtTraceEvent`, `NtSetIntervalProfile`,
    `RtlRaiseCustomSystemEventTrigger`.
  - The numbers that follow a request between services: `RtlInitializeCorrelationVector`,
    `RtlExtendCorrelationVector`, `RtlIncrementCorrelationVector`, `RtlValidateCorrelationVector`.
  - The language tables of Windows, which are not in files here: `NtGetNlsSectionPtr`,
    `NtInitializeNlsFiles`, `RtlGetLocaleFileMappingAddress`.
  - `NtPowerInformation`, `NtRaiseHardError`,
    `NtConvertBetweenAuxiliaryCounterAndPerformanceCounter`.
- The variables of the firmware. Not implemented: `NtQuerySystemEnvironmentValue`,
  `NtQuerySystemEnvironmentValueEx`.
- Name not found: `NtQueryLicenseValue`. Not found: `NtApphelpCacheControl` (the compatibility
  database).
- Not found, because the program does not come in a Windows package: `RtlQueryPackageIdentity`,
  `RtlQueryPackageIdentityEx`.
- Traces for another program, which nobody collects. They return `ERROR_INVALID_HANDLE`:
  `EtwLogTraceEvent`, `EtwTraceMessage`, `EtwTraceMessageVa`. `EtwGetTraceLoggerHandle` also fails.

### DLLs and resources

- Not supported: `LdrEnumResources`, `LdrInitShimEngineDynamic`,
  `LdrSetAppCompatDllRedirectionCallback`.
- Not implemented: `LdrResSearchResource`. `LdrFindResource_U` does work.
- `RtlQueryActivationContextApplicationSettings` always says that the setting is not there.

### Property sets and ranges

Not supported: `RtlClosePropertySet`, `RtlCreatePropertySet`, `RtlEnumerateProperties`,
`RtlFlushPropertySet`, `RtlPropertySetNameToGuid`, `RtlQueryProperties`, `RtlQueryPropertyNames`,
`RtlQueryPropertySet`, `RtlSetProperties`, `RtlSetPropertyClassId`, `RtlSetPropertyNames`,
`RtlSetPropertySetClassId`, `RtlDeleteOwnersRanges`, `RtlDeleteRange` and `RtlFindRange`.

## They return nothing, or zero

| Functions | Why |
|---|---|
| `CsrAllocateCaptureBuffer`, `CsrAllocateCapturePointer`, `CsrAllocateMessagePointer`, `CsrCaptureMessageBuffer`, `CsrCaptureMessageString`, `CsrCaptureTimeout`, `CsrFreeCaptureBuffer`, `CsrClientMaxMessage`, `CsrClientSendMessage`, `CsrpProcessCallbackRequest` | There is no `csrss` to send messages to |
| `RtlIsEcCode`, `RtlOpenCrossProcessEmulatorWorkConnection`, `RtlWow64PopAllCrossProcessWorkFromWorkList`, `RtlWow64PopCrossProcessWorkFromFreeList`, `RtlWow64PushCrossProcessWorkOntoFreeList`, `RtlWow64PushCrossProcessWorkOntoWorkList`, `RtlWow64RequestCrossProcessHeavyFlush`, `RtlWow64GetSharedInfoProcess` | No other processor is imitated |
| `LdrLoadAlternateResourceModule`, `LdrUnloadAlternateResourceModule`, `LdrFlushAlternateResourceModules` | No module is loaded with the resources in another language |
| `RtlSetUserValueHeap`, `RtlSetUserFlagsHeap`, `RtlGetUserInfoHeap`, `RtlCreateTagHeap`, `RtlQueryTagHeap`, `RtlCompactHeap`, `RtlProtectHeap` | The blocks of the heap have neither values, marks nor tags of the program |
| `RtlSetCriticalSectionSpinCount` | The locks do not keep that number |
| `RtlCreateQueryDebugBuffer`, `RtlDebugPrintTimes`, `RtlDumpResource`, `DbgPrompt` | There is no debugger |
| `RtlFreeActivationContextStack`, `RtlFreeThreadActivationContextStack`, `RtlResetRtlTranslations`, `RtlSetUnicodeCallouts`, `LdrSetDllManifestProber` | They return nothing, and here they have nothing to do |
| `RtlReleaseMemoryStream`, `RtlFinalReleaseOutOfProcessMemoryStream` | The streams that they would count cannot be created |
| `RtlGuidToPropertySetName` | There are no property sets |
| `RtlGetCurrentTransaction` | There are no transactions |
| `EtwGetTraceEnableLevel` | Nobody listens to the traces |
| `RtlGetReturnAddressHijackTarget`, `RtlNormalizeSecurityDescriptor` | There is nothing to return or to change |

`RtlOsDeploymentState` always returns 1, a standard installation.

## They work in part

- **Keyed events** (`NtWaitForKeyedEvent`, `NtReleaseKeyedEvent`) only work inside one program.
- **Threads in another program** cannot be created yet, so `DbgUiIssueRemoteBreakin` fails.
- **`RtlFormatMessage`** accepts neither a line width nor ANSI arguments.
- **`NtCompareTokens`** compares the user, the groups and the integrity level, which is all that they
  have here.
- **`NtCallbackReturn`** always says that there is no call to return from: the kernel does not call
  `user32`.
- **Events of ETW** (`EtwEventWrite` and the like) are accepted, but nothing listens to them.

## They are not exported

Wine lists 28 more names that only exist in the 32-bit `ntdll`. 64-bit Windows does not have them, and
neither does windrost:

- Arithmetic with 64 bits: `RtlConvertLongToLargeInteger`, `RtlConvertUlongToLargeInteger`,
  `RtlEnlargedIntegerMultiply`, `RtlEnlargedUnsignedDivide`, `RtlEnlargedUnsignedMultiply`,
  `RtlExtendedIntegerMultiply`, `RtlExtendedLargeIntegerDivide`, `RtlExtendedMagicDivide`,
  `RtlInterlockedCompareExchange64`, `RtlLargeIntegerAdd`, `RtlLargeIntegerArithmeticShift`,
  `RtlLargeIntegerDivide`, `RtlLargeIntegerNegate`, `RtlLargeIntegerShiftLeft`,
  `RtlLargeIntegerShiftRight` and `RtlLargeIntegerSubtract`.
- From a 32-bit program to a 64-bit one, with their `Zw` names: `NtWow64AllocateVirtualMemory64`,
  `NtWow64GetNativeSystemInformation`, `NtWow64IsProcessorFeaturePresent`,
  `NtWow64QueryInformationProcess64`, `NtWow64ReadVirtualMemory64` and
  `NtWow64WriteVirtualMemory64`.

## Where they are in the code

In `usuario/ntdll/src`, the lists `answers!` (a fixed answer) and `nothing!` (nothing, or zero) of
`misc.rs`, `rest.rs` and `parse.rs`. The few others are functions of their own. When one starts to
work, take it out of its list and of this page.

`C:\Pruebas\nativas.exe` checks that they are exported and the answer of some of them. None has been
compared with a real Windows.
