//! Functions of `ntdll.dll`, which `windows-sys` does not have. The letters are those of
//! [`crate::signatures`]: an `o` is an `IO_STATUS_BLOCK` that can be filled later.

use crate::signatures::{self, Signature};

const FUNCTIONS: &[(&str, &str)] = &[
    // Those of `ddraw.dll`.
    ("i c=displays i", "DirectDrawEnumerateA DirectDrawEnumerateW"),
    ("i c=displays i u", "DirectDrawEnumerateExA DirectDrawEnumerateExW"),
    ("i i Im i", "DirectDrawCreate"),
    ("i i Im i i", "DirectDrawCreateEx"),
    ("i u Im i", "DirectDrawCreateClipper"),
    ("i u", "Direct3DCreate9 D3DPERF_SetOptions"),
    ("i u Im", "Direct3DCreate9Ex"),
    ("i u i", "D3DPERF_BeginEvent D3DPERF_SetMarker D3DPERF_SetRegion"),
    (
        "i",
        "D3DPERF_EndEvent D3DPERF_GetStatus D3DPERF_QueryRepeatFrame",
    ),
    ("i i Im", "QOSCreateHandle"),
    ("i i", "QOSCloseHandle"),
    ("i i i i i u i", "QOSAddSocketToFlow"),
    ("i i i u u", "QOSRemoveSocketFromFlow"),
    // With a name that the documentation does not have.
    ("i", "GetEnvironmentStringsA"),
    ("i i", "DllGetVersion"),
    ("u i u", "SystemFunction036"),
    ("i i u u", "SystemFunction040 SystemFunction041"),
    ("- i i u", "RaiseFailFastException"),
    ("- i i", "DnsRecordListFree"),
    ("i u i i u", "CreateStatusWindow"),
    ("- i i i u", "DrawStatusText"),
    ("i t i", "ImageList_AddIcon"),
    ("u t", "ImageList_GetFlags"),
    ("u t u", "ImageList_SetFlags"),
    ("i t i i", "ImageList_GetImageRect"),
    ("i i i i", "Str_GetPtrA Str_GetPtrW"),
    ("i i i", "Str_SetPtrA"),
    ("i u", "Alloc"),
    ("i i u", "ReAlloc GetNextWindow"),
    ("i i", "Free IsWindowInDestroy"),
    ("u i", "GetSize"),
    ("i i kMSG", "IsDialogMessage"),
    // Files.
    ("i Im u kOBJECT_ATTRIBUTES mIO_STATUS_BLOCK u u u u u u u u u i", "NtCreateNamedPipeFile"),
    ("i i i c=finished i o i u i i", "NtReadFile NtWriteFile"),
    ("i i i c=finished i o u i u i u", "NtDeviceIoControlFile NtFsControlFile"),
    ("i i mIO_STATUS_BLOCK i u u", "NtQueryInformationFile NtQueryVolumeInformationFile"),
    ("i i i c=finished i o i u u u kUNICODE_STRING u", "NtQueryDirectoryFile"),
    ("i i i c=finished i o i u u kUNICODE_STRING", "NtQueryDirectoryFileEx"),
    ("i i i c=finished i o i u u u", "NtNotifyChangeDirectoryFile"),
    ("i kOBJECT_ATTRIBUTES i", "NtQueryAttributesFile NtQueryFullAttributesFile"),
    ("i kOBJECT_ATTRIBUTES", "NtDeleteFile"),
    ("i i mIO_STATUS_BLOCK", "NtFlushBuffersFile NtCancelIoFile"),
    ("i i i mIO_STATUS_BLOCK", "NtCancelIoFileEx"),
    ("i i i c=finished i o i i i u u", "NtLockFile"),
    ("i i mIO_STATUS_BLOCK i i i", "NtUnlockFile"),
    // Objects.
    ("i i", "NtClose NtClearEvent NtFlushKey NtDeleteKey NtMakeTemporaryObject NtAlertThreadByThreadId
        NtAlertThread NtCancelSynchronousIoFile"),
    ("i i i i Im u u u", "NtDuplicateObject"),
    ("i i u i u", "NtSetInformationObject NtSetInformationProcess NtSetInformationThread"),
    ("i i u i", "NtWaitForSingleObject"),
    ("i u a0,i u u i", "NtWaitForMultipleObjects"),
    ("i i i u i", "NtSignalAndWaitForSingleObject NtWaitForKeyedEvent NtReleaseKeyedEvent"),
    ("i u i", "NtDelayExecution"),
    ("i", "NtYieldExecution NtTestAlert RtlGetLastNtStatus DbgBreakPoint DbgUserBreakPoint"),
    ("i Im u kOBJECT_ATTRIBUTES u u", "NtCreateEvent"),
    ("i Im u kOBJECT_ATTRIBUTES u", "NtCreateMutant NtCreateTimer NtCreateKeyedEvent
        NtCreateIoCompletion NtOpenKeyEx"),
    ("i Im u kOBJECT_ATTRIBUTES i i", "NtCreateSemaphore"),
    ("i Im u kOBJECT_ATTRIBUTES", "NtOpenEvent NtOpenMutant NtOpenSemaphore NtOpenTimer NtOpenSection
        NtOpenKeyedEvent NtOpenDirectoryObject NtOpenSymbolicLinkObject NtCreateDirectoryObject NtOpenKey
        NtOpenIoCompletion"),
    ("i i i", "NtSetEvent NtResetEvent NtPulseEvent NtReleaseMutant NtCancelTimer NtSuspendThread
        NtResumeThread NtQuerySystemTimeEx NtWaitForAlertByThreadId"),
    ("i i u i", "NtReleaseSemaphore"),
    ("i i u i u i", "NtQueryEvent NtQuerySemaphore NtQueryMutant NtQueryTimer NtQueryKey NtQueryObject"),
    ("i i i c=timer i u i i", "NtSetTimer"),
    ("i i i i i u", "NtSetIoCompletion"),
    ("i i Im Im mIO_STATUS_BLOCK i", "NtRemoveIoCompletion"),
    ("i i mUNICODE_STRING i", "NtQuerySymbolicLinkObject"),
    ("i Im u kOBJECT_ATTRIBUTES kUNICODE_STRING", "NtCreateSymbolicLinkObject"),
    ("i Im u kOBJECT_ATTRIBUTES", "NtCreateJobObject NtOpenJobObject"),
    ("i i i", "NtAssignProcessToJobObject NtIsProcessInJob NtCompareObjects NtAreMappedFilesTheSame"),
    ("i i u", "NtTerminateJobObject"),
    ("i i", "NtSuspendProcess NtResumeProcess NtQueryDefaultUILanguage NtQueryInstallUILanguage"),
    ("i i u u u Im", "NtGetNextProcess"),
    ("i i i u u u Im", "NtGetNextThread"),
    ("i u i", "NtSetThreadExecutionState NtQueryDefaultLocale RtlSetThreadErrorMode"),
    // Memory.
    ("i i Zm u Zm u u", "NtAllocateVirtualMemory"),
    ("i i Zm Zm u", "NtFreeVirtualMemory"),
    ("i i Zm Zm u i", "NtProtectVirtualMemory"),
    ("i i u i u Zm", "NtReadVirtualMemory NtWriteVirtualMemory"),
    ("i i u u", "NtFlushInstructionCache"),
    ("i i Zm Zm u", "NtLockVirtualMemory NtUnlockVirtualMemory"),
    ("-", "NtFlushProcessWriteBuffers RtlAcquirePebLock RtlReleasePebLock"),
    ("u i", "RtlLockHeap RtlUnlockHeap"),
    ("i Im u kOBJECT_ATTRIBUTES i u u i", "NtCreateSection"),
    ("i i i Zm u u i Zm u u u", "NtMapViewOfSection"),
    ("i i u", "NtUnmapViewOfSection"),
    ("i u u", "LdrUnlockLoaderLock"),
    // Processes.
    ("i i u", "NtTerminateProcess NtTerminateThread"),
    ("i Im u kOBJECT_ATTRIBUTES kCLIENT_ID", "NtOpenProcess NtOpenThread"),
    ("i i u Im", "NtOpenProcessToken"),
    ("i i u u Im", "NtOpenThreadToken"),
    ("- i", "RtlExitUserThread RtlExitUserProcess"),
    ("i i i", "NtQueryPerformanceCounter"),
    ("i i", "NtQuerySystemTime"),
    ("u", "NtGetTickCount RtlGetLastWin32Error RtlGetCurrentProcessorNumber"),
    ("i i i i", "NtQueryTimerResolution"),
    ("i u u i", "NtSetTimerResolution"),
    // The registry.
    ("i Im u kOBJECT_ATTRIBUTES u kUNICODE_STRING u i", "NtCreateKey"),
    ("i i kUNICODE_STRING u u i u", "NtSetValueKey"),
    ("i i kUNICODE_STRING u i u i", "NtQueryValueKey"),
    ("i i u u i u i", "NtEnumerateKey NtEnumerateValueKey"),
    ("i i kUNICODE_STRING", "NtDeleteValueKey"),
    // Texts.
    ("- mUNICODE_STRING i", "RtlInitUnicodeString RtlInitAnsiString RtlInitString"),
    ("i mUNICODE_STRING i", "RtlInitUnicodeStringEx RtlInitAnsiStringEx RtlAppendUnicodeToString"),
    ("u mUNICODE_STRING i", "RtlCreateUnicodeString RtlCreateUnicodeStringFromAsciiz"),
    ("- mUNICODE_STRING", "RtlFreeUnicodeString RtlFreeAnsiString RtlFreeOemString RtlEraseUnicodeString"),
    ("i mUNICODE_STRING kUNICODE_STRING u", "RtlAnsiStringToUnicodeString RtlUnicodeStringToAnsiString
        RtlOemStringToUnicodeString RtlUnicodeStringToOemString RtlUpcaseUnicodeString
        RtlDowncaseUnicodeString"),
    ("i mUNICODE_STRING kUNICODE_STRING", "RtlAppendUnicodeStringToString"),
    ("- mUNICODE_STRING kUNICODE_STRING", "RtlCopyUnicodeString RtlCopyString"),
    ("i kUNICODE_STRING kUNICODE_STRING u", "RtlCompareUnicodeString RtlCompareString"),
    ("u kUNICODE_STRING kUNICODE_STRING u", "RtlEqualUnicodeString RtlEqualString RtlPrefixUnicodeString"),
    ("i kUNICODE_STRING u i", "RtlUnicodeStringToInteger"),
    ("i kUNICODE_STRING u u i", "RtlHashUnicodeString"),
    ("i u u mUNICODE_STRING", "RtlIntegerToUnicodeString"),
    ("i u u i i", "RtlIntegerToChar"),
    ("i i u i", "RtlCharToInteger"),
    ("u u", "RtlUpcaseUnicodeChar RtlDowncaseUnicodeChar"),
    ("i i u i i u", "RtlUnicodeToMultiByteN RtlMultiByteToUnicodeN RtlUnicodeToUTF8N RtlUTF8ToUnicodeN
        RtlUnicodeToOemN RtlOemToUnicodeN"),
    ("i i i u", "RtlUnicodeToMultiByteSize RtlMultiByteToUnicodeSize"),
    ("i i mUNICODE_STRING", "RtlStringFromGUID"),
    ("i kUNICODE_STRING i", "RtlGUIDFromString"),
    ("i mUNICODE_STRING i u", "RtlConvertSidToUnicodeString"),
    // Paths.
    ("u i mUNICODE_STRING Im i", "RtlDosPathNameToNtPathName_U"),
    ("i i mUNICODE_STRING Im i", "RtlDosPathNameToNtPathName_U_WithStatus"),
    ("u i u i Im", "RtlGetFullPathName_U"),
    ("u i", "RtlIsDosDeviceName_U RtlDetermineDosPathNameType_U RtlUniform RtlRandom RtlRandomEx
        RtlLengthSid RtlValidSid"),
    ("u u i", "RtlGetCurrentDirectory_U"),
    ("i kUNICODE_STRING", "RtlSetCurrentDirectory_U"),
    ("u i i i u i Im", "RtlDosSearchPath_U"),
    ("i i kUNICODE_STRING mUNICODE_STRING", "RtlQueryEnvironmentVariable_U"),
    ("i i kUNICODE_STRING mUNICODE_STRING i", "RtlExpandEnvironmentStrings_U"),
    // Memory of the program, numbers and dates.
    ("i i u u", "RtlAllocateHeap"),
    ("u i u i", "RtlFreeHeap RtlValidateHeap"),
    ("i i u i u", "RtlReAllocateHeap"),
    ("u i u i", "RtlSizeHeap"),
    ("i u i u u i i", "RtlCreateHeap"),
    ("i i", "RtlDestroyHeap"),
    ("u i i u", "RtlCompareMemory"),
    ("- i u u", "RtlFillMemory"),
    ("- i u", "RtlZeroMemory"),
    ("- i i u", "RtlMoveMemory RtlCopyMemory"),
    ("u u i u", "RtlComputeCrc32"),
    ("u i", "RtlNtStatusToDosError RtlNtStatusToDosErrorNoTeb"),
    ("- u", "RtlSetLastWin32Error RtlRestoreLastWin32Error"),
    ("u u", "RtlIsProcessorFeaturePresent"),
    ("u", "NtGetCurrentProcessorNumber RtlDllShutdownInProgress RtlGetThreadErrorMode"),
    ("i i", "RtlQueryPerformanceCounter RtlQueryPerformanceFrequency"),
    ("u i i i", "RtlIsTextUnicode"),
    ("i i i u", "RtlImageRvaToSection RtlLocaleNameToLcid"),
    ("i u mUNICODE_STRING u u", "RtlLcidToLocaleName"),
    ("i i i u i u Zm", "RtlQueryEnvironmentVariable"),
    ("i i", "RtlGetVersion"),
    ("- i i i", "RtlGetNtVersionNumbers"),
    ("- i i", "RtlTimeToTimeFields RtlSecondsSince1970ToTime"),
    ("u i i", "RtlTimeFieldsToTime RtlTimeToSecondsSince1970 RtlEqualSid"),
    ("i i i", "RtlSystemTimeToLocalTime RtlLocalTimeToSystemTime"),
    ("i u i i", "RtlCopySid"),
    ("i u u u i", "RtlAdjustPrivilege"),
    ("u u u", "RtlAreAllAccessesGranted RtlAreAnyAccessesGranted"),
    ("u u u u u i", "RtlGetProductInfo"),
    ("i i i u i", "RtlWaitOnAddress"),
    ("- i", "RtlWakeAddressAll RtlWakeAddressSingle"),
    ("i u i u i u i", "RtlDecompressBuffer"),
    ("i u i u i u u i i", "RtlCompressBuffer"),
    ("i u i i", "RtlGetCompressionWorkSpaceSize"),
    // Modules.
    ("i i i kUNICODE_STRING Im", "LdrGetDllHandle LdrLoadDll"),
    ("i i", "LdrUnloadDll LdrDisableThreadCalloutsForDll"),
    ("i u i Zm", "LdrLockLoaderLock"),
    ("i u i", "LdrAddRefDll"),
    ("i i i Im i", "LdrAccessResource"),
    ("i i", "RtlImageNtHeader"),
    ("i i Im", "RtlPcToFileHeader"),
    ("i i u u i", "RtlImageDirectoryEntryToData"),
];

/// Those of the program that it calls.
const SHAPES: &[(&str, &str)] = &[
    ("displays", "i i i i i i"),
    ("finished", "- i o u"),
    ("timer", "- i u i"),
];

pub fn function(name: &str) -> Option<&'static Signature> {
    // `Zw...` and `Nt...` are the same for a program.
    let other = name
        .strip_prefix("Zw")
        .map(|rest| alloc::format!("Nt{rest}"));
    let name = other.as_deref().unwrap_or(name);
    let found = FUNCTIONS
        .iter()
        .find(|group| group.1.split_ascii_whitespace().any(|one| one == name))?;
    signatures::parse(found.0, "S")
}

pub fn shape(name: &str) -> Option<&'static str> {
    SHAPES.iter().find(|one| one.0 == name).map(|one| one.1)
}

/// The functions of the DLLs of programs that Windows looks for.
const EXPORTS: &[(&str, &str)] = &[
    ("@DllGetClassObject", "i i i Y1"),
    ("@DllCanUnloadNow", "i"),
    ("@DllRegisterServer", "i"),
    ("@DllUnregisterServer", "i"),
    ("@DllInstall", "i i i"),
    ("@DllGetVersion", "i i"),
    ("@CPlApplet", "i i u i i"),
];

/// The name of the signature of one of them, and what it says.
pub fn export(name: &str) -> Option<&'static (&'static str, &'static str)> {
    EXPORTS.iter().find(|one| &one.0[1..] == name)
}
