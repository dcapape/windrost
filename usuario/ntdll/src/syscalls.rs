use comun::nt::{IoStatus, ObjectAttributes, Status, UnicodeString, file, syscall};
use core::arch::naked_asm;

macro_rules! system_calls {
    ($($name:ident($($arg:ident: $kind:ty),*) = $number:ident;)*) => { $(
        #[unsafe(naked)]
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> Status {
            // `syscall` destruye RCX: el primer argumento viaja en R10.
            naked_asm!(
                "mov r10, rcx",
                "mov eax, {number}",
                "syscall",
                "ret",
                number = const syscall::$number,
            )
        }
    )* };
}

system_calls! {
    NtTerminateProcess(process: u64, status: u32) = TERMINATE_PROCESS;
    NtDisplayString(string: *const UnicodeString) = DISPLAY_STRING;
    NtWriteFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        buffer: *const u8, length: u32, offset: *const i64, key: *const u32) = WRITE_FILE;
    NtReadFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        buffer: *mut u8, length: u32, offset: *const i64, key: *const u32) = READ_FILE;
    NtClose(handle: u64) = CLOSE;
    NtAllocateVirtualMemory(process: u64, base: *mut u64, zero_bits: u64, size: *mut u64,
        kind: u32, protection: u32) = ALLOCATE_VIRTUAL_MEMORY;
    NtFreeVirtualMemory(process: u64, base: *mut u64, size: *mut u64, kind: u32)
        = FREE_VIRTUAL_MEMORY;
    NtProtectVirtualMemory(process: u64, base: *mut u64, size: *mut u64, protection: u32,
        old: *mut u32) = PROTECT_VIRTUAL_MEMORY;
    NtCreateFile(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        io: *mut IoStatus, allocation: *const i64, file_attributes: u32, share: u32,
        disposition: u32, options: u32, ea: u64, ea_length: u32) = CREATE_FILE;
    NtQueryInformationFile(file: u64, io: *mut IoStatus, buffer: *mut u8, length: u32,
        class: u32) = QUERY_INFORMATION_FILE;
    NtSetInformationFile(file: u64, io: *mut IoStatus, buffer: *const u8, length: u32,
        class: u32) = SET_INFORMATION_FILE;
    NtQueryDirectoryFile(file: u64, event: u64, routine: u64, context: u64,
        io: *mut IoStatus, buffer: *mut u8, length: u32, class: u32, single: u8,
        pattern: *const UnicodeString, restart: u8) = QUERY_DIRECTORY_FILE;
    NtQueryVolumeInformationFile(file: u64, io: *mut IoStatus, buffer: *mut u8, length: u32,
        class: u32) = QUERY_VOLUME_INFORMATION_FILE;
    NtCreateSection(section: *mut u64, access: u32, attributes: *const ObjectAttributes,
        size: *const i64, protection: u32, kind: u32, file: u64) = CREATE_SECTION;
    NtMapViewOfSection(section: u64, process: u64, base: *mut u64, zero_bits: u64,
        commit: u64, offset: *mut i64, size: *mut u64, inherit: u32, kind: u32,
        protection: u32) = MAP_VIEW_OF_SECTION;
    NtUnmapViewOfSection(process: u64, base: u64) = UNMAP_VIEW_OF_SECTION;
    NtDelayExecution(alertable: u8, interval: *const i64) = DELAY_EXECUTION;
    NtYieldExecution() = YIELD_EXECUTION;
    NtQuerySystemTime(time: *mut i64) = QUERY_SYSTEM_TIME;
    NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64)
        = QUERY_PERFORMANCE_COUNTER;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenFile(
    handle: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    io: *mut IoStatus,
    share: u32,
    options: u32,
) -> Status {
    let none = core::ptr::null();
    unsafe {
        NtCreateFile(
            handle,
            access,
            attributes,
            io,
            none,
            0,
            share,
            file::OPEN,
            options,
            0,
            0,
        )
    }
}
