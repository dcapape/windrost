//! `ntdll.dll` of windrost: the boundary between the programs and the kernel. It contains the system
//! calls, the DLL loader, the process heap, the synchronization between threads and the exception
//! dispatch.

#![no_std]
#![allow(non_snake_case)]
// The exported functions follow Microsoft's documentation: the caller is responsible for the
// pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

#[macro_use]
mod bridge;
mod alpc;
mod atoms;
mod bitmap;
mod clock;
mod compress;
mod csr;
mod debug;
mod debugger;
mod exception;
mod extended;
mod extended_memory;
mod extra;
mod file;
mod firmware;
mod hard_error;
mod heap;
mod hives;
mod image;
mod inspection;
mod keys;
mod links;
mod loader;
mod locks;
mod lpc;
mod misc;
mod more;
mod names;
mod namespace;
mod narrow;
mod nls;
mod notification;
mod objects;
mod parse;
mod path;
mod pool;
mod process;
mod profile;
mod redblack;
mod resources;
mod rest;
mod rights;
mod rtl;
mod security;
mod strings;
mod sync;
mod syscalls;
mod system;
mod tables;
mod thread;
mod transactions;
mod unwind;
mod variables;

use comun::nt::{Peb, Teb};
use core::arch::asm;

comun::crt!();

// `alloc` comes compiled to be able to unwind the stack and mentions these symbols, although here a
// panic terminates the process and they are never used. In assembly they do not appear among the
// exported functions.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    ".globl _Unwind_Resume",
    // If an exception of a program crosses one of those functions, it keeps searching.
    "rust_eh_personality:",
    "mov eax, 1",
    "ret",
    "_Unwind_Resume:",
    "ud2"
);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it is the Windows way of terminating on the spot (`__fastfail`).
    unsafe { asm!("int 0x29", in("ecx") 7, options(noreturn)) }
}

fn teb() -> *mut Teb {
    let teb;
    // SAFETY: GS always points to the environment block, which starts with its address.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly)) };
    teb
}

fn peb() -> *mut Peb {
    // SAFETY: the kernel fills the block before starting the thread.
    unsafe { (*teb()).peb as *mut Peb }
}

// Windows repeats part of the C library here. They are the same as in `msvcrt`, which is only
// loaded if a program asks for it.
macro_rules! from_msvcrt {
    ($($name:literal)*) => {
        core::arch::global_asm!(
            ".section .drectve,\"yn\"",
            $(concat!(".ascii \" -export:", $name, "=msvcrt.", $name, "\""),)*
            ".text",
        );
    };
}

from_msvcrt! {
    "_stricmp" "_strnicmp" "_wcsicmp" "_wcsnicmp" "atoi" "isalnum"
    "isalpha" "iscntrl" "isdigit" "isgraph" "islower" "isprint"
    "ispunct" "isspace" "isupper" "isxdigit" "memchr" "strcat"
    "strchr" "strcmp" "strcpy" "strcspn" "strncat" "strncmp"
    "strncpy" "strnlen" "strpbrk" "strrchr" "strspn" "strstr"
    "strtol" "strtoul" "tolower" "toupper" "towlower" "towupper"
    "wcscat" "wcschr" "wcscmp" "wcscpy" "wcslen" "wcsncat"
    "wcsncmp" "wcsncpy" "wcsnlen" "wcspbrk" "wcsrchr" "wcsstr"
    "wcstoul" "iswspace" "strcpy_s" "_vsnwprintf_s" "bsearch" "qsort" "ceil" "floor" "cos"
    "sin" "sqrt" "pow" "log" "fabs" "atan"
    "strlen"
}

// Outside the kernel, the names that start with `Zw` are the same functions as those that start
// with `Nt`.
macro_rules! zw {
    ($($name:literal)*) => {
        core::arch::global_asm!(
            ".section .drectve,\"yn\"",
            $(concat!(".ascii \" -export:Zw", $name, "=Nt", $name, "\""),)*
            ".text",
        );
    };
}

zw! {
"QueryDebugFilterState" "CreatePrivateNamespace" "DeletePrivateNamespace"     "AcceptConnectPort" "AccessCheck" "AccessCheckAndAuditAlarm" "AccessCheckByTypeAndAuditAlarm"
    "AccessCheckByTypeResultListAndAuditAlarm" "AccessCheckByTypeResultListAndAuditAlarmByHandle"
    "AddAtom" "AdjustGroupsToken" "AdjustPrivilegesToken" "AlertMultipleThreadByThreadId"
    "AlertResumeThread" "AlertThread" "AlertThreadByThreadId" "AllocateLocallyUniqueId"
    "AllocateReserveObject" "AllocateUuids" "AllocateVirtualMemory" "AllocateVirtualMemoryEx"
    "AlpcAcceptConnectPort" "AlpcCancelMessage" "AlpcConnectPort" "AlpcConnectPortEx"
    "AlpcCreatePort" "AlpcCreatePortSection" "AlpcCreateResourceReserve" "AlpcCreateSectionView"
    "AlpcCreateSecurityContext" "AlpcDeletePortSection" "AlpcDeleteResourceReserve"
    "AlpcDeleteSectionView" "AlpcDeleteSecurityContext" "AlpcDisconnectPort"
    "AlpcImpersonateClientContainerOfPort" "AlpcImpersonateClientOfPort" "AlpcOpenSenderProcess"
    "AlpcOpenSenderThread" "AlpcQueryInformation" "AlpcQueryInformationMessage"
    "AlpcRevokeSecurityContext" "AlpcSendWaitReceivePort" "AlpcSetInformation"
    "ApphelpCacheControl" "AreMappedFilesTheSame" "AssignProcessToJobObject"
    "AssociateWaitCompletionPacket" "CallbackReturn" "CancelIoFile" "CancelIoFileEx" "CancelSynchronousIoFile"
    "CancelTimer" "CancelWaitCompletionPacket" "ClearEvent" "Close" "CloseObjectAuditAlarm"
    "CommitComplete" "CommitEnlistment" "CommitRegistryTransaction" "CommitTransaction"
    "CompareObjects" "CompareTokens" "CompleteConnectPort" "ConnectPort" "Continue" "ContinueEx"
    "ConvertBetweenAuxiliaryCounterAndPerformanceCounter" "CreateDebugObject"
    "CreateDirectoryObject" "CreateEnlistment" "CreateEvent" "CreateFile" "CreateIoCompletion"
    "CreateJobObject" "CreateKey" "CreateKeyTransacted" "CreateKeyedEvent" "CreateLowBoxToken"
    "CreateMailslotFile" "CreateMutant" "CreateNamedPipeFile" "CreatePagingFile" "CreatePort"
    "CreateProcess" "CreateProcessEx" "CreateProfile" "CreateProfileEx" "QueryIntervalProfile" "StartProfile"
    "StopProfile" "CreateRegistryTransaction" "CreateResourceManager" "CreateSection"
    "CreateSectionEx" "CreateSemaphore" "CreateSymbolicLinkObject" "CreateThread" "CreateThreadEx"
    "CreateTimer" "CreateToken" "CreateTransaction" "CreateTransactionManager" "CreateUserProcess"
    "CreateWaitCompletionPacket" "DebugActiveProcess" "DebugContinue" "DelayExecution" "DeleteAtom"
    "DeleteFile" "DeleteKey" "DeleteObjectAuditAlarm" "DeleteValueKey" "DeviceIoControlFile"
    "DisplayString" "DuplicateObject" "DuplicateToken" "EnumerateKey" "EnumerateTransactionObject"
    "EnumerateValueKey" "FilterToken" "FindAtom" "FlushBuffersFile" "FlushBuffersFileEx"
    "FlushInstructionCache" "FlushKey" "FlushProcessWriteBuffers" "FlushVirtualMemory"
    "FreeVirtualMemory" "FsControlFile" "GetContextThread" "GetCurrentProcessorNumber"
    "GetNextProcess" "GetNextThread" "GetNlsSectionPtr" "GetNotificationResourceManager"
    "GetTickCount" "GetWriteWatch" "ImpersonateAnonymousToken" "ImpersonateClientOfPort"
    "InitializeNlsFiles" "InitiatePowerAction" "IsProcessInJob" "ListenPort" "LoadDriver" "LoadKey"
    "LoadKey2" "LoadKeyEx" "LockFile" "LockVirtualMemory" "MakePermanentObject"
    "MakeTemporaryObject" "ManagePartition" "AllocateUserPhysicalPages" "FreeUserPhysicalPages" "MapUserPhysicalPages"
    "MapUserPhysicalPagesScatter" "MapViewOfSection"
    "MapViewOfSectionEx" "NotifyChangeDirectoryFile" "NotifyChangeKey" "NotifyChangeMultipleKeys"
    "OpenDirectoryObject" "OpenEnlistment" "OpenEvent" "OpenFile" "OpenIoCompletion" "OpenJobObject"
    "OpenKey" "OpenKeyEx" "OpenKeyTransacted" "OpenKeyTransactedEx" "OpenKeyedEvent" "OpenMutant"
    "OpenObjectAuditAlarm" "OpenPrivateNamespace" "OpenProcess" "OpenProcessToken"
    "OpenProcessTokenEx" "OpenRegistryTransaction" "OpenResourceManager" "OpenSection"
    "OpenSemaphore" "OpenSymbolicLinkObject" "OpenThread" "OpenThreadToken" "OpenThreadTokenEx"
    "OpenTimer" "OpenTransaction" "OpenTransactionManager" "PowerInformation" "PrePrepareComplete"
    "PrePrepareEnlistment" "PrepareComplete" "PrepareEnlistment" "PrivilegeCheck"
    "PrivilegeObjectAuditAlarm" "PrivilegedServiceAuditAlarm" "PropagationComplete"
    "PropagationFailed" "ProtectVirtualMemory" "PulseEvent" "QueryAttributesFile"
    "QueryDefaultLocale" "QueryDefaultUILanguage" "QueryDirectoryFile" "QueryDirectoryFileEx"
    "QueryDirectoryObject" "QueryEaFile" "QueryEvent" "QueryFullAttributesFile"
    "QueryInformationAtom" "QueryInformationByName" "QueryInformationEnlistment"
    "QueryInformationFile" "QueryInformationJobObject" "QueryInformationProcess"
    "QueryInformationResourceManager" "QueryInformationThread" "QueryInformationToken"
    "QueryInformationTransaction" "QueryInformationTransactionManager" "QueryInstallUILanguage"
    "QueryIoCompletion" "QueryKey" "QueryLicenseValue" "QueryMultipleValueKey" "QueryMutant"
    "QueryObject" "QueryPerformanceCounter" "QueryQuotaInformationFile" "QuerySection"
    "QuerySecurityAttributesToken" "QuerySecurityObject" "QuerySemaphore" "QuerySymbolicLinkObject"
    "QuerySystemEnvironmentValue" "QuerySystemEnvironmentValueEx" "SetSystemEnvironmentValueEx"
    "EnumerateSystemEnvironmentValuesEx" "QuerySystemInformation"
    "QuerySystemInformationEx" "QuerySystemTime" "QueryTimer" "QueryTimerResolution" "QueryValueKey"
    "QueryVirtualMemory" "QueryVolumeInformationFile" "CreateWnfStateName"
    "DeleteWnfStateName" "DeleteWnfStateData" "QueryWnfStateData" "QueryWnfStateNameInformation"
    "SubscribeWnfStateChange" "UnsubscribeWnfStateChange" "GetCompleteWnfStateSubscription"
    "SetWnfProcessNotificationEvent" "QueueApcThread"
    "QueueApcThreadEx" "QueueApcThreadEx2" "RaiseException" "RaiseHardError" "ReadFile"
    "ReadFileScatter" "ReadOnlyEnlistment" "ReadRequestData" "ReadVirtualMemory" "RecoverEnlistment"
    "RecoverResourceManager" "RecoverTransactionManager" "RegisterProtocolAddressInformation"
    "RegisterThreadTerminatePort" "ReleaseKeyedEvent" "ReleaseMutant" "ReleaseSemaphore"
    "RemoveIoCompletion" "RemoveIoCompletionEx" "RemoveProcessDebug" "RenameKey"
    "RenameTransactionManager" "ReplaceKey" "ReplyPort" "RequestPort" "ReplyWaitReceivePort"
    "ReplyWaitReceivePortEx" "RequestWaitReplyPort" "ResetEvent" "ResetWriteWatch" "RestoreKey"
    "ResumeProcess" "ResumeThread" "RollbackComplete" "RollbackEnlistment"
    "RollbackRegistryTransaction" "RollbackTransaction" "RollforwardTransactionManager" "SaveKey"
    "SaveKeyEx" "SecureConnectPort" "SetContextThread" "SetDebugFilterState" "SetDefaultLocale"
    "SetDefaultUILanguage" "SetEaFile" "SetEvent" "SetEventBoostPriority"
    "SetInformationDebugObject" "SetInformationEnlistment" "SetInformationFile"
    "SetInformationJobObject" "SetInformationKey" "SetInformationObject" "SetInformationProcess"
    "SetInformationResourceManager" "SetInformationThread" "SetInformationToken"
    "SetInformationTransaction" "SetInformationTransactionManager" "SetInformationVirtualMemory"
    "SetIntervalProfile" "SetIoCompletion" "SetIoCompletionEx" "SetLdtEntries"
    "SetQuotaInformationFile" "SetSecurityObject" "SetSystemInformation" "SetSystemTime"
    "SetThreadExecutionState" "SetTimer" "SetTimerEx" "SetTimerResolution" "SetValueKey"
    "SetVolumeInformationFile" "ShutdownSystem" "SignalAndWaitForSingleObject" "SinglePhaseReject"
    "SuspendProcess" "SuspendThread" "SystemDebugControl" "TerminateJobObject" "TerminateProcess"
    "TerminateThread" "TestAlert" "TraceControl" "TraceEvent" "UnloadDriver" "UnloadKey"
    "UnlockFile" "UnlockVirtualMemory" "UnmapViewOfSection" "UnmapViewOfSectionEx"
    "UpdateWnfStateData" "WaitForAlertByThreadId" "WaitForDebugEvent" "WaitForKeyedEvent"
    "WaitForMultipleObjects" "WaitForMultipleObjects32" "WaitForSingleObject"
    "WorkerFactoryWorkerReady" "WriteFile" "WriteFileGather" "WriteRequestData" "WriteVirtualMemory"
    "YieldExecution"
}
