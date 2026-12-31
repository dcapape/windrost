//! `ntdll.dll` of mi-os: the boundary between the programs and the kernel. It contains the system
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
mod atoms;
mod bitmap;
mod clock;
mod compress;
mod exception;
mod file;
mod heap;
mod image;
mod keys;
mod links;
mod loader;
mod locks;
mod misc;
mod more;
mod names;
mod narrow;
mod parse;
mod path;
mod pool;
mod resources;
mod rtl;
mod security;
mod strings;
mod sync;
mod syscalls;
mod system;
mod tables;
mod thread;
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
    "AccessCheck" "AccessCheckAndAuditAlarm" "AccessCheckByTypeAndAuditAlarm"
    "AccessCheckByTypeResultListAndAuditAlarm" "AccessCheckByTypeResultListAndAuditAlarmByHandle"
    "AddAtom" "AdjustGroupsToken" "AdjustPrivilegesToken" "AlertMultipleThreadByThreadId"
    "AlertResumeThread" "AlertThreadByThreadId" "AllocateLocallyUniqueId" "AllocateReserveObject"
    "AllocateVirtualMemory" "AllocateVirtualMemoryEx" "AlpcAcceptConnectPort" "AlpcConnectPort"
    "AlpcCreatePort" "AlpcDisconnectPort" "AlpcImpersonateClientOfPort" "AlpcQueryInformation"
    "AlpcSendWaitReceivePort" "AssignProcessToJobObject" "AssociateWaitCompletionPacket"
    "CancelIoFile" "CancelIoFileEx" "CancelSynchronousIoFile" "CancelTimer"
    "CancelWaitCompletionPacket" "ClearEvent" "Close" "CloseObjectAuditAlarm" "CommitComplete"
    "CommitEnlistment" "CommitRegistryTransaction" "CommitTransaction" "ConnectPort" "Continue"
    "ContinueEx" "CreateDebugObject" "CreateDirectoryObject" "CreateEnlistment" "CreateEvent"
    "CreateFile" "CreateIoCompletion" "CreateJobObject" "CreateKey" "CreateKeyTransacted"
    "CreateLowBoxToken" "CreateMutant" "CreateNamedPipeFile" "CreatePagingFile" "CreatePort"
    "CreateRegistryTransaction" "CreateResourceManager" "CreateSection" "CreateSectionEx"
    "CreateSemaphore" "CreateSymbolicLinkObject" "CreateThreadEx" "CreateTimer" "CreateToken"
    "CreateTransaction" "CreateTransactionManager" "CreateWaitCompletionPacket" "DebugActiveProcess"
    "DebugContinue" "DelayExecution" "DeleteAtom" "DeleteFile" "DeleteKey" "DeleteObjectAuditAlarm"
    "DeleteValueKey" "DeviceIoControlFile" "DisplayString" "DuplicateObject" "DuplicateToken"
    "EnumerateKey" "EnumerateTransactionObject" "EnumerateValueKey" "FilterToken" "FindAtom"
    "FlushBuffersFile" "FlushBuffersFileEx" "FlushInstructionCache" "FlushKey"
    "FlushProcessWriteBuffers" "FlushVirtualMemory" "FreeVirtualMemory" "FsControlFile"
    "GetContextThread" "GetCurrentProcessorNumber" "GetNextProcess" "GetNextThread"
    "GetNotificationResourceManager" "GetTickCount" "GetWriteWatch" "ImpersonateAnonymousToken"
    "IsProcessInJob" "LoadDriver" "LoadKey" "LoadKey2" "LoadKeyEx" "LockFile" "LockVirtualMemory"
    "MakePermanentObject" "MakeTemporaryObject" "ManagePartition" "MapViewOfSection"
    "MapViewOfSectionEx" "NotifyChangeDirectoryFile" "NotifyChangeKey" "NotifyChangeMultipleKeys"
    "OpenDirectoryObject" "OpenEnlistment" "OpenEvent" "OpenFile" "OpenKey" "OpenKeyEx"
    "OpenKeyTransacted" "OpenKeyTransactedEx" "OpenMutant" "OpenObjectAuditAlarm" "OpenProcess"
    "OpenProcessToken" "OpenProcessTokenEx" "OpenRegistryTransaction" "OpenResourceManager"
    "OpenSection" "OpenSemaphore" "OpenSymbolicLinkObject" "OpenThread" "OpenThreadToken"
    "OpenThreadTokenEx" "OpenTimer" "OpenTransaction" "OpenTransactionManager" "PowerInformation"
    "PrePrepareComplete" "PrePrepareEnlistment" "PrepareComplete" "PrepareEnlistment"
    "PrivilegeCheck" "PrivilegeObjectAuditAlarm" "PrivilegedServiceAuditAlarm" "PropagationComplete"
    "PropagationFailed" "ProtectVirtualMemory" "PulseEvent" "QueryAttributesFile"
    "QueryDefaultLocale" "QueryDefaultUILanguage" "QueryDirectoryFile" "QueryDirectoryFileEx"
    "QueryDirectoryObject" "QueryEaFile" "QueryEvent" "QueryFullAttributesFile"
    "QueryInformationByName" "QueryInformationEnlistment" "QueryInformationFile"
    "QueryInformationJobObject" "QueryInformationProcess" "QueryInformationResourceManager"
    "QueryInformationThread" "QueryInformationToken" "QueryInformationTransaction"
    "QueryInformationTransactionManager" "QueryInstallUILanguage" "QueryKey" "QueryMultipleValueKey"
    "QueryMutant" "QueryObject" "QueryPerformanceCounter" "QueryQuotaInformationFile" "QuerySection"
    "QuerySecurityAttributesToken" "QuerySecurityObject" "QuerySemaphore" "QuerySymbolicLinkObject"
    "QuerySystemInformation" "QuerySystemTime" "QueryTimer" "QueryTimerResolution" "QueryValueKey"
    "QueryVirtualMemory" "QueryVolumeInformationFile" "QueryWnfStateData" "QueueApcThread"
    "QueueApcThreadEx" "QueueApcThreadEx2" "RaiseException" "ReadFile" "ReadFileScatter"
    "ReadOnlyEnlistment" "ReadVirtualMemory" "RecoverEnlistment" "RecoverResourceManager"
    "RecoverTransactionManager" "RegisterProtocolAddressInformation" "ReleaseMutant"
    "ReleaseSemaphore" "RemoveIoCompletion" "RemoveIoCompletionEx" "RemoveProcessDebug" "RenameKey"
    "RenameTransactionManager" "ReplaceKey" "ResetEvent" "ResetWriteWatch" "RestoreKey"
    "ResumeProcess" "ResumeThread" "RollbackComplete" "RollbackEnlistment"
    "RollbackRegistryTransaction" "RollbackTransaction" "RollforwardTransactionManager" "SaveKey"
    "SaveKeyEx" "SecureConnectPort" "SetContextThread" "SetDebugFilterState" "SetEaFile" "SetEvent"
    "SetInformationDebugObject" "SetInformationEnlistment" "SetInformationFile"
    "SetInformationJobObject" "SetInformationKey" "SetInformationObject" "SetInformationProcess"
    "SetInformationResourceManager" "SetInformationThread" "SetInformationToken"
    "SetInformationTransaction" "SetInformationTransactionManager" "SetInformationVirtualMemory"
    "SetIoCompletion" "SetIoCompletionEx" "SetLdtEntries" "SetQuotaInformationFile"
    "SetSecurityObject" "SetSystemInformation" "SetSystemTime" "SetThreadExecutionState" "SetTimer"
    "SetTimerEx" "SetTimerResolution" "SetValueKey" "SetVolumeInformationFile" "ShutdownSystem"
    "SignalAndWaitForSingleObject" "SinglePhaseReject" "SuspendProcess" "SuspendThread"
    "SystemDebugControl" "TerminateJobObject" "TerminateProcess" "TerminateThread" "TestAlert"
    "UnloadDriver" "UnloadKey" "UnlockFile" "UnlockVirtualMemory" "UnmapViewOfSection"
    "UnmapViewOfSectionEx" "UpdateWnfStateData" "WaitForAlertByThreadId" "WaitForDebugEvent"
    "WaitForMultipleObjects" "WaitForSingleObject" "WriteFile" "WriteFileGather"
    "WriteVirtualMemory" "YieldExecution"
}
