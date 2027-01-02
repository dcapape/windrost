//! What is used from `ntdll.dll`.

use comun::nt::{
    ClientId, CompletionPacket, Context, ExceptionRecord, IoStatus, NewProcess, ObjectAttributes,
    Peb, ProcessParameters, StateChange, Status, UnicodeString,
};

#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *const u8,
}

/// `RTL_HEAP_WALK_ENTRY`.
#[repr(C)]
pub struct HeapWalkEntry {
    pub data: u64,
    pub size: u64,
    pub overhead: u8,
    pub region: u8,
    pub flags: u16,
    pub sizes: [u32; 2],
    pub limits: [u64; 2],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    pub fn RtlGetCurrentTransaction() -> u64;
    pub fn RtlSetCurrentTransaction(transaction: u64) -> u8;
    pub fn RtlInitUnicodeString(string: *mut UnicodeString, text: *const u16);
    pub fn NtDriverControl(operation: u32, a: u64, b: u64, c: u64, d: u64) -> Status;
    pub fn NtTransactionControl(
        operation: u32,
        object: u64,
        a: u64,
        b: u64,
        c: u64,
        d: u64,
    ) -> Status;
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
    pub fn NtSetSystemTime(new: *const i64, before: *mut i64) -> Status;
    pub fn NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64) -> Status;

    pub fn NtYieldExecution() -> Status;
    pub fn NtQueryVirtualMemory(
        process: u64,
        address: u64,
        class: u32,
        buffer: *mut u8,
        length: u64,
        written: *mut u64,
    ) -> Status;
    pub fn NtCreateThreadEx(
        thread: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        process: u64,
        start: u64,
        argument: u64,
        flags: u32,
        zero_bits: u64,
        stack: u64,
        maximum_stack: u64,
        list: u64,
    ) -> Status;
    pub fn NtTerminateThread(thread: u64, status: u32) -> Status;
    pub fn NtResumeThread(thread: u64, suspended: *mut u32) -> Status;
    pub fn NtQueryInformationThread(
        thread: u64,
        class: u32,
        buffer: *mut u8,
        length: u32,
        written: *mut u32,
    ) -> Status;
    pub fn NtQueryInformationProcess(
        process: u64,
        class: u32,
        buffer: *mut u8,
        length: u32,
        written: *mut u32,
    ) -> Status;
    pub fn NtSetInformationThread(
        thread: u64,
        class: u32,
        buffer: *const u8,
        length: u32,
    ) -> Status;
    pub fn NtSetInformationProcess(
        process: u64,
        class: u32,
        buffer: *const u8,
        length: u32,
    ) -> Status;
    pub fn NtQuerySystemInformation(
        class: u32,
        buffer: *mut u8,
        length: u32,
        written: *mut u32,
    ) -> Status;
    pub fn NtOpenProcess(
        process: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        who: *const ClientId,
    ) -> Status;
    pub fn NtOpenThread(
        thread: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        who: *const ClientId,
    ) -> Status;
    pub fn NtSuspendThread(thread: u64, before: *mut u32) -> Status;
    pub fn NtSuspendProcess(process: u64) -> Status;
    pub fn NtResumeProcess(process: u64) -> Status;
    pub fn NtGetContextThread(thread: u64, context: *mut Context) -> Status;
    pub fn NtCreateTimer(
        timer: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        kind: u32,
    ) -> Status;
    pub fn NtSetTimer(
        timer: u64,
        due: *const i64,
        routine: u64,
        context: u64,
        resume: u8,
        period: i32,
        before: *mut u8,
    ) -> Status;
    pub fn NtCancelTimer(timer: u64, signaled: *mut u8) -> Status;
    pub fn NtReadVirtualMemory(
        process: u64,
        address: u64,
        buffer: *mut u8,
        length: u64,
        read: *mut u64,
    ) -> Status;
    pub fn NtWriteVirtualMemory(
        process: u64,
        address: u64,
        buffer: *const u8,
        length: u64,
        written: *mut u64,
    ) -> Status;
    pub fn NtLockVirtualMemory(process: u64, base: *mut u64, size: *mut u64, list: u32) -> Status;
    pub fn NtUnlockVirtualMemory(process: u64, base: *mut u64, size: *mut u64, list: u32)
    -> Status;
    pub fn NtGetWriteWatch(
        process: u64,
        flags: u32,
        base: u64,
        size: u64,
        pages: *mut u64,
        count: *mut u64,
        page: *mut u32,
    ) -> Status;
    pub fn NtResetWriteWatch(process: u64, base: u64, size: u64) -> Status;
    pub fn NtReadFileScatter(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        pages: *const u64,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> Status;
    pub fn NtWriteFileGather(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        pages: *const u64,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> Status;
    pub fn NtLockFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        start: *const i64,
        length: *const i64,
        key: u32,
        fail_now: u8,
        exclusive: u8,
    ) -> Status;
    pub fn NtUnlockFile(
        file: u64,
        io: *mut IoStatus,
        start: *const i64,
        length: *const i64,
        key: u32,
    ) -> Status;
    pub fn NtFlushBuffersFile(file: u64, io_status: *mut IoStatus) -> Status;
    pub fn NtWaitForSingleObject(object: u64, alertable: u8, timeout: *const i64) -> Status;
    pub fn NtWaitForMultipleObjects(
        count: u32,
        objects: *const u64,
        any: u32,
        alertable: u8,
        timeout: *const i64,
    ) -> Status;
    pub fn NtCreateSection(
        section: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        size: *const i64,
        protection: u32,
        kind: u32,
        file: u64,
    ) -> Status;
    pub fn NtMapViewOfSection(
        section: u64,
        process: u64,
        base: *mut u64,
        zero_bits: u64,
        commit: u64,
        offset: *mut i64,
        size: *mut u64,
        inherit: u32,
        kind: u32,
        protection: u32,
    ) -> Status;
    pub fn NtUnmapViewOfSection(process: u64, base: u64) -> Status;
    pub fn NtFlushVirtualMemory(
        process: u64,
        base: *mut u64,
        size: *mut u64,
        io: *mut IoStatus,
    ) -> Status;
    pub fn NtCreateEvent(
        event: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        kind: u32,
        signaled: u8,
    ) -> Status;
    pub fn NtSetEvent(event: u64, before: *mut u32) -> Status;
    pub fn NtResetEvent(event: u64, before: *mut u32) -> Status;
    pub fn NtCreateMutant(
        mutant: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        owned: u8,
    ) -> Status;
    pub fn NtReleaseMutant(mutant: u64, before: *mut u32) -> Status;
    pub fn NtCreateSemaphore(
        semaphore: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        count: i32,
        maximum: i32,
    ) -> Status;
    pub fn NtReleaseSemaphore(semaphore: u64, count: i32, before: *mut i32) -> Status;
    pub fn NtOpenNamedObject(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        kind: u32,
    ) -> Status;
    pub fn NtDuplicateObject(
        process: u64,
        source: u64,
        target_process: u64,
        target: *mut u64,
        access: u32,
        attributes: u32,
        options: u32,
    ) -> Status;
    pub fn NtTokenControl(operation: u32, object: u64, a: u64, b: u64) -> Status;
    pub fn NtCompareObjects(first: u64, second: u64) -> Status;
    pub fn NtSetVolumeInformationFile(
        file: u64,
        io: *mut IoStatus,
        buffer: *const u8,
        length: u32,
        class: u32,
    ) -> Status;
    pub fn NtAllocateUserPhysicalPages(process: u64, count: *mut u64, numbers: *mut u64) -> Status;
    pub fn NtFreeUserPhysicalPages(process: u64, count: *mut u64, numbers: *mut u64) -> Status;
    pub fn NtMapUserPhysicalPages(address: u64, count: u64, numbers: *mut u64) -> Status;
    pub fn NtMapUserPhysicalPagesScatter(
        addresses: *const u64,
        count: u64,
        numbers: *mut u64,
    ) -> Status;
    pub fn NtSecurityControl(
        operation: u32,
        object: u64,
        parts: u32,
        descriptor: u64,
        size: u64,
        needed: *mut u32,
    ) -> Status;
    pub fn NtSetHandleInherit(handle: u64, inherit: u32, now: *mut u32) -> Status;
    pub fn NtCreateProcessFromRequest(request: *mut NewProcess) -> Status;
    pub fn NtCreateAnonymousPipe(reader: *mut u64, writer: *mut u64, inherit: u32) -> Status;
    pub fn NtCreateNamedPipeFile(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        share: u32,
        disposition: u32,
        options: u32,
        messages: u32,
        read_messages: u32,
        no_wait: u32,
        instances: u32,
        incoming: u32,
        outgoing: u32,
        timeout: *const i64,
    ) -> Status;
    pub fn NtFsControlFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        code: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
    ) -> Status;
    pub fn NtDeviceIoControlFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        code: u32,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
    ) -> Status;
    pub fn NtNotifyChangeDirectoryFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        buffer: *mut u8,
        length: u32,
        filter: u32,
        with_folders: u8,
    ) -> Status;
    pub fn NtCancelIoFileEx(file: u64, operation: *const IoStatus, io: *mut IoStatus) -> Status;
    pub fn NtCreateIoCompletion(
        port: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        threads: u32,
    ) -> Status;
    pub fn NtCreatePrivateNamespace(
        target: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        boundary: u64,
    ) -> Status;
    pub fn NtOpenPrivateNamespace(
        target: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        boundary: u64,
    ) -> Status;
    pub fn NtDeletePrivateNamespace(namespace: u64) -> Status;
    pub fn RtlCreateBoundaryDescriptor(name: *const UnicodeString, flags: u32) -> u64;
    pub fn RtlDeleteBoundaryDescriptor(descriptor: u64);
    pub fn RtlAddSIDToBoundaryDescriptor(descriptor: *mut u64, sid: *const u8) -> Status;
    pub fn RtlAddIntegrityLabelToBoundaryDescriptor(
        descriptor: *mut u64,
        label: *const u8,
    ) -> Status;
    pub fn NtSetSystemInformation(class: u32, data: *const u8, size: u32) -> Status;
    pub fn NtObjectControl(operation: u32, object: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
    pub fn NtSetIoCompletion(
        port: u64,
        key: u64,
        context: u64,
        status: u32,
        information: u64,
    ) -> Status;
    pub fn NtRemoveIoCompletionEx(
        port: u64,
        packets: *mut CompletionPacket,
        maximum: u32,
        taken: *mut u32,
        timeout: *const i64,
        alertable: u8,
    ) -> Status;
    pub fn NtQueueApcThread(thread: u64, routine: u64, a: u64, b: u64, c: u64) -> Status;
    pub fn NtCancelSynchronousIoFile(
        thread: u64,
        request: *const IoStatus,
        io: *mut IoStatus,
    ) -> Status;
    pub fn NtConsoleControl(operation: u32, console: u64, a: u64, b: u64, c: u64, d: u64)
    -> Status;

    // Only `ntdll` looks at the objects of these functions: here their address is enough.
    pub fn RtlInitializeCriticalSection(section: u64) -> Status;
    pub fn RtlInitializeCriticalSectionAndSpinCount(section: u64, spins: u32) -> Status;
    pub fn RtlSetCriticalSectionSpinCount(section: u64, count: u32) -> u32;
    pub fn RtlRegisterSecureMemoryCacheCallback(callback: u64) -> Status;
    pub fn RtlDeregisterSecureMemoryCacheCallback(callback: u64) -> Status;
    pub fn RtlFlushSecureMemoryCache(start: u64, size: usize) -> u8;
    pub fn RtlEnterCriticalSection(section: u64) -> Status;
    pub fn RtlTryEnterCriticalSection(section: u64) -> u32;
    pub fn RtlLeaveCriticalSection(section: u64) -> Status;
    pub fn RtlDeleteCriticalSection(section: u64) -> Status;
    pub fn RtlInitializeSRWLock(lock: u64);
    pub fn RtlAcquireSRWLockExclusive(lock: u64);
    pub fn RtlTryAcquireSRWLockExclusive(lock: u64) -> u8;
    pub fn RtlReleaseSRWLockExclusive(lock: u64);
    pub fn RtlAcquireSRWLockShared(lock: u64);
    pub fn RtlTryAcquireSRWLockShared(lock: u64) -> u8;
    pub fn RtlReleaseSRWLockShared(lock: u64);
    pub fn RtlInitializeConditionVariable(variable: u64);
    pub fn RtlWakeConditionVariable(variable: u64);
    pub fn RtlWakeAllConditionVariable(variable: u64);
    pub fn RtlSleepConditionVariableCS(variable: u64, section: u64, timeout: *const i64) -> Status;
    pub fn RtlSleepConditionVariableSRW(
        variable: u64,
        lock: u64,
        timeout: *const i64,
        flags: u32,
    ) -> Status;
    pub fn RtlWaitOnAddress(
        address: u64,
        undesired: u64,
        size: usize,
        timeout: *const i64,
    ) -> Status;
    pub fn RtlWakeAddressSingle(address: u64);
    pub fn RtlWakeAddressAll(address: u64);
    pub fn RtlRunOnceExecuteOnce(once: u64, function: u64, parameter: u64, context: u64) -> Status;
    pub fn RtlRunOnceBeginInitialize(once: u64, flags: u32, context: u64) -> Status;
    pub fn RtlRunOnceComplete(once: u64, flags: u32, context: u64) -> Status;
    pub fn RtlTlsAlloc() -> u32;
    pub fn RtlTlsFree(index: u32) -> u8;
    pub fn RtlTlsSetValue(index: u32, value: u64) -> u8;
    pub fn RtlTlsGetValue(index: u32, value: *mut u64) -> u8;
    pub fn RtlProcessFlsData(table: u64, flags: u32);
    pub fn RtlFlsAlloc(callback: u64, index: *mut u32) -> Status;
    pub fn RtlFlsFree(index: u32) -> Status;
    pub fn RtlFlsSetValue(index: u32, value: u64) -> Status;
    pub fn RtlFlsGetValue(index: u32, value: *mut u64) -> Status;
    pub fn RtlExitUserThread(status: u32) -> !;
    pub fn RtlRaiseException(record: *mut ExceptionRecord);
    pub fn RtlSetUnhandledExceptionFilter(filter: u64) -> u64;
    pub fn RtlAddVectoredExceptionHandler(first: u32, handler: u64) -> u64;
    pub fn RtlRemoveVectoredExceptionHandler(handler: u64) -> u32;
    pub fn LdrDisableThreadCalloutsForDll(base: u64) -> Status;

    pub fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64;

    pub fn RtlGetCurrentPeb() -> *mut Peb;
    pub fn RtlExitUserProcess(status: u32) -> !;
    pub fn RtlGetLastWin32Error() -> u32;
    pub fn RtlSetLastWin32Error(error: u32);
    pub fn RtlNtStatusToDosError(status: Status) -> u32;
    pub fn RtlAllocateHeap(heap: u64, flags: u32, size: usize) -> *mut u8;
    pub fn RtlReAllocateHeap(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: u64, flags: u32, block: *mut u8) -> u8;
    pub fn RtlSizeHeap(heap: u64, flags: u32, block: *mut u8) -> usize;
    pub fn RtlCreateHeap(
        flags: u32,
        base: usize,
        reserve: usize,
        commit: usize,
        lock: u64,
        parameters: u64,
    ) -> u64;
    pub fn RtlDestroyHeap(heap: u64) -> u64;
    pub fn RtlSetHeapInformation(heap: u64, class: u32, data: *const u32, size: usize) -> Status;
    pub fn RtlQueryHeapInformation(
        heap: u64,
        class: u32,
        target: *mut u32,
        size: usize,
        needed: *mut usize,
    ) -> Status;
    pub fn RtlWalkHeap(heap: u64, entry: *mut HeapWalkEntry) -> Status;
    pub fn RtlUsageHeap(heap: u64, flags: u32, target: *mut u64) -> Status;
    pub fn RtlValidateHeap(heap: u64, flags: u32, block: u64) -> u8;
    pub fn RtlCompactHeap(heap: u64, flags: u32) -> usize;
    pub fn NtSetContextThread(thread: u64, context: *const Context) -> Status;
    pub fn NtSetInformationDebugObject(
        object: u64,
        class: u32,
        data: *const u32,
        size: u32,
        needed: *mut u32,
    ) -> Status;
    pub safe fn DbgUiConnectToDbg() -> Status;
    pub safe fn DbgUiGetThreadDebugObject() -> u64;
    pub fn DbgUiWaitStateChange(change: *mut StateChange, timeout: *const i64) -> Status;
    pub fn DbgUiConvertStateChangeStructure(change: *const StateChange, event: *mut u64) -> Status;
    pub fn DbgUiContinue(who: *const ClientId, answer: Status) -> Status;
    pub fn DbgUiDebugActiveProcess(process: u64) -> Status;
    pub fn DbgUiStopDebugging(process: u64) -> Status;
    pub fn DbgUiIssueRemoteBreakin(process: u64) -> Status;
    pub fn NtCreateMailslotFile(
        handle: *mut u64,
        access: u32,
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        options: u32,
        capacity: u32,
        largest: u32,
        timeout: *const i64,
    ) -> Status;
    pub fn RtlLockHeap(heap: u64) -> u8;
    pub fn RtlUnlockHeap(heap: u64) -> u8;
    pub fn RtlGetProcessHeaps(room: u32, target: *mut u64) -> u32;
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

    pub fn LdrSetDllDirectory(path: *const UnicodeString) -> Status;
    pub fn LdrGetDllDirectory(target: *mut UnicodeString) -> Status;
    pub fn LdrAddDllDirectory(path: *const UnicodeString, cookie: *mut u64) -> Status;
    pub fn LdrRemoveDllDirectory(cookie: u64) -> Status;
    pub fn RtlAddVectoredContinueHandler(first: u32, handler: u64) -> u64;
    pub fn RtlRemoveVectoredContinueHandler(handler: u64) -> u32;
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
    // SAFETY: it has no requirements.
    unsafe { RtlGetCurrentPeb() }
}

pub fn parameters() -> *mut ProcessParameters {
    // SAFETY: the kernel fills in the block before starting the process.
    unsafe { (*peb()).parameters }
}
