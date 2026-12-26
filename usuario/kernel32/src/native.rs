//! Lo que se usa de `ntdll.dll`.

use comun::nt::{IoStatus, ObjectAttributes, Peb, ProcessParameters, Status, UnicodeString};

#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *const u8,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn NtTerminateProcess(process: u64, status: u32) -> Status;
    pub fn NtWriteFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        buffer: *const u8,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> Status;
    pub fn NtReadFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        buffer: *mut u8,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> Status;
    pub fn NtClose(handle: u64) -> Status;
    pub fn NtAllocateVirtualMemory(
        process: u64,
        base: *mut u64,
        zero_bits: u64,
        size: *mut u64,
        kind: u32,
        protection: u32,
    ) -> Status;
    pub fn NtFreeVirtualMemory(process: u64, base: *mut u64, size: *mut u64, kind: u32) -> Status;
    pub fn NtProtectVirtualMemory(
        process: u64,
        base: *mut u64,
        size: *mut u64,
        protection: u32,
        old: *mut u32,
    ) -> Status;
    pub fn NtCreateFile(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        allocation: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        ea: u64,
        ea_length: u32,
    ) -> Status;
    pub fn NtQueryInformationFile(
        file: u64,
        io: *mut IoStatus,
        buffer: *mut u8,
        length: u32,
        class: u32,
    ) -> Status;
    pub fn NtSetInformationFile(
        file: u64,
        io: *mut IoStatus,
        buffer: *const u8,
        length: u32,
        class: u32,
    ) -> Status;
    pub fn NtQueryDirectoryFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        buffer: *mut u8,
        length: u32,
        class: u32,
        single: u8,
        pattern: *const UnicodeString,
        restart: u8,
    ) -> Status;
    pub fn NtQueryVolumeInformationFile(
        file: u64,
        io: *mut IoStatus,
        buffer: *mut u8,
        length: u32,
        class: u32,
    ) -> Status;
    pub fn NtDelayExecution(alertable: u8, interval: *const i64) -> Status;
    pub fn NtQuerySystemTime(time: *mut i64) -> Status;
    pub fn NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64) -> Status;

    pub fn RtlGetCurrentPeb() -> *mut Peb;
    pub fn RtlExitUserProcess(status: u32) -> !;
    pub fn RtlGetLastWin32Error() -> u32;
    pub fn RtlSetLastWin32Error(error: u32);
    pub fn RtlNtStatusToDosError(status: Status) -> u32;
    pub fn RtlAllocateHeap(heap: u64, flags: u32, size: usize) -> *mut u8;
    pub fn RtlReAllocateHeap(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: u64, flags: u32, block: *mut u8) -> u8;
    pub fn RtlSizeHeap(heap: u64, flags: u32, block: *mut u8) -> usize;
    pub fn RtlFreeUnicodeString(string: *mut UnicodeString);
    pub fn RtlDosPathNameToNtPathName_U(
        path: *const u16,
        result: *mut UnicodeString,
        file_part: *mut *mut u16,
        relative: u64,
    ) -> u8;
    pub fn RtlGetFullPathName_U(
        path: *const u16,
        size: u32,
        buffer: *mut u16,
        file_part: *mut *mut u16,
    ) -> u32;
    pub fn RtlGetCurrentDirectory_U(size: u32, buffer: *mut u16) -> u32;
    pub fn RtlSetCurrentDirectory_U(path: *const UnicodeString) -> Status;

    pub fn LdrLoadDll(
        search_path: *const u16,
        flags: *const u32,
        name: *const UnicodeString,
        base: *mut u64,
    ) -> Status;
    pub fn LdrGetDllHandle(
        search_path: *const u16,
        flags: *const u32,
        name: *const UnicodeString,
        base: *mut u64,
    ) -> Status;
    pub fn LdrGetProcedureAddress(
        base: u64,
        name: *const AnsiString,
        ordinal: u32,
        address: *mut u64,
    ) -> Status;
}

pub fn peb() -> *mut Peb {
    // SAFETY: no tiene requisitos.
    unsafe { RtlGetCurrentPeb() }
}

pub fn parameters() -> *mut ProcessParameters {
    // SAFETY: el núcleo rellena el bloque antes de arrancar el proceso.
    unsafe { (*peb()).parameters }
}
