use comun::nt::{
    Context, Endpoint, ExceptionRecord, IoStatus, NetworkInformation, NewProcess, ObjectAttributes,
    SocketInformation, Status, UnicodeString, file, syscall,
};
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
    NtQueryVirtualMemory(process: u64, address: u64, class: u32, buffer: *mut u8, length: u64,
        written: *mut u64) = QUERY_VIRTUAL_MEMORY;
    NtCreateThreadEx(thread: *mut u64, access: u32, attributes: *const ObjectAttributes,
        process: u64, start: u64, argument: u64, flags: u32, zero_bits: u64, stack: u64,
        maximum_stack: u64, list: u64) = CREATE_THREAD;
    NtTerminateThread(thread: u64, status: u32) = TERMINATE_THREAD;
    NtResumeThread(thread: u64, suspended: *mut u32) = RESUME_THREAD;
    NtQueryInformationThread(thread: u64, class: u32, buffer: *mut u8, length: u32,
        written: *mut u32) = QUERY_INFORMATION_THREAD;
    NtQueryInformationProcess(process: u64, class: u32, buffer: *mut u8, length: u32,
        written: *mut u32) = QUERY_INFORMATION_PROCESS;
    NtWaitForSingleObject(object: u64, alertable: u8, timeout: *const i64)
        = WAIT_FOR_SINGLE_OBJECT;
    NtWaitForMultipleObjects(count: u32, objects: *const u64, any: u32, alertable: u8,
        timeout: *const i64) = WAIT_FOR_MULTIPLE_OBJECTS;
    NtCreateEvent(event: *mut u64, access: u32, attributes: *const ObjectAttributes, kind: u32,
        signaled: u8) = CREATE_EVENT;
    NtSetEvent(event: u64, before: *mut u32) = SET_EVENT;
    NtResetEvent(event: u64, before: *mut u32) = RESET_EVENT;
    NtCreateMutant(mutant: *mut u64, access: u32, attributes: *const ObjectAttributes,
        owned: u8) = CREATE_MUTANT;
    NtReleaseMutant(mutant: u64, before: *mut u32) = RELEASE_MUTANT;
    NtCreateSemaphore(semaphore: *mut u64, access: u32, attributes: *const ObjectAttributes,
        count: i32, maximum: i32) = CREATE_SEMAPHORE;
    NtReleaseSemaphore(semaphore: u64, count: i32, before: *mut i32) = RELEASE_SEMAPHORE;
    NtOpenNamedObject(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        kind: u32) = OPEN_OBJECT;
    NtDuplicateObject(process: u64, source: u64, target_process: u64, target: *mut u64,
        access: u32, attributes: u32, options: u32) = DUPLICATE_OBJECT;
    NtSetHandleInherit(handle: u64, inherit: u32, now: *mut u32) = SET_INFORMATION_OBJECT;
    NtWaitOnAddress(address: *const u8, undesired: *const u8, size: u64, timeout: *const i64)
        = WAIT_ON_ADDRESS;
    NtWakeByAddress(address: *const u8, all: u64) = WAKE_BY_ADDRESS;
    NtContinue(context: *const Context, alertable: u8) = CONTINUE;
    NtRaiseException(record: *const ExceptionRecord, context: *const Context, first: u8)
        = RAISE_EXCEPTION;
    NtCreateProcessFromRequest(request: *mut NewProcess) = CREATE_USER_PROCESS;
    NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64)
        = NETWORK_INFORMATION;
    NtCreateSocket(socket: *mut u64, kind: u32, inherit: u32) = CREATE_SOCKET;
    NtBindSocket(socket: u64, port: u16) = BIND_SOCKET;
    NtConnectSocket(socket: u64, to: *const Endpoint, timeout: *const i64) = CONNECT_SOCKET;
    NtSendSocket(socket: u64, data: *const u8, size: u32, to: *const Endpoint, sent: *mut u32,
        timeout: *const i64) = SEND_SOCKET;
    NtReceiveSocket(socket: u64, data: *mut u8, size: u32, options: u32, from: *mut Endpoint,
        received: *mut u32, timeout: *const i64) = RECEIVE_SOCKET;
    NtFinishSocket(socket: u64) = FINISH_SOCKET;
    NtQuerySocket(socket: u64, information: *mut SocketInformation) = QUERY_SOCKET;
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
