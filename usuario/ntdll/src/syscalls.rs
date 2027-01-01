use comun::nt::{
    BluetoothDevice, BluetoothInformation, ClientId, CompletionPacket, Context, Endpoint,
    ExceptionRecord, GpuFence, GpuInformation, GpuMemory, IoStatus, NetworkCounters,
    NetworkInformation, NetworkSettings, NewProcess, ObjectAttributes, SocketInformation,
    SocketRequest, SoundInformation, SoundSession, Status, UnicodeString, WifiEvent,
    WifiInformation, WifiNetwork, file, syscall,
};
use core::arch::naked_asm;

macro_rules! system_calls {
    ($($(#[$export:meta])? $name:ident($($arg:ident: $kind:ty),*) = $number:ident;)*) => { $(
        #[unsafe(naked)]
        $(#[$export])?
        pub unsafe extern "system" fn $name($($arg: $kind),*) -> Status {
            // `syscall` destroys RCX: the first argument travels in R10.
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
    #[unsafe(no_mangle)] NtTerminateProcess(process: u64, status: u32) = TERMINATE_PROCESS;
    #[unsafe(no_mangle)] NtDisplayString(string: *const UnicodeString) = DISPLAY_STRING;
    #[unsafe(no_mangle)] NtWriteFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        buffer: *const u8, length: u32, offset: *const i64, key: *const u32) = WRITE_FILE;
    #[unsafe(no_mangle)] NtReadFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        buffer: *mut u8, length: u32, offset: *const i64, key: *const u32) = READ_FILE;
    #[unsafe(no_mangle)] NtUserWindowControl(operation: u32, window: u64, a: u64, b: u64, c: u64, d: u64)
        = WINDOW_CONTROL;
    close(handle: u64) = CLOSE;
    #[unsafe(no_mangle)] NtAllocateVirtualMemory(process: u64, base: *mut u64, zero_bits: u64, size: *mut u64,
        kind: u32, protection: u32) = ALLOCATE_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtFreeVirtualMemory(process: u64, base: *mut u64, size: *mut u64, kind: u32)
        = FREE_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtProtectVirtualMemory(process: u64, base: *mut u64, size: *mut u64, protection: u32,
        old: *mut u32) = PROTECT_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtCreateFile(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        io: *mut IoStatus, allocation: *const i64, file_attributes: u32, share: u32,
        disposition: u32, options: u32, ea: u64, ea_length: u32) = CREATE_FILE;
    #[unsafe(no_mangle)] NtQueryInformationFile(file: u64, io: *mut IoStatus, buffer: *mut u8, length: u32,
        class: u32) = QUERY_INFORMATION_FILE;
    #[unsafe(no_mangle)] NtSetInformationFile(file: u64, io: *mut IoStatus, buffer: *const u8, length: u32,
        class: u32) = SET_INFORMATION_FILE;
    #[unsafe(no_mangle)] NtQueryDirectoryFile(file: u64, event: u64, routine: u64, context: u64,
        io: *mut IoStatus, buffer: *mut u8, length: u32, class: u32, single: u8,
        pattern: *const UnicodeString, restart: u8) = QUERY_DIRECTORY_FILE;
    #[unsafe(no_mangle)] NtQueryVolumeInformationFile(file: u64, io: *mut IoStatus, buffer: *mut u8, length: u32,
        class: u32) = QUERY_VOLUME_INFORMATION_FILE;
    #[unsafe(no_mangle)] NtCreateSection(section: *mut u64, access: u32, attributes: *const ObjectAttributes,
        size: *const i64, protection: u32, kind: u32, file: u64) = CREATE_SECTION;
    #[unsafe(no_mangle)] NtMapViewOfSection(section: u64, process: u64, base: *mut u64, zero_bits: u64,
        commit: u64, offset: *mut i64, size: *mut u64, inherit: u32, kind: u32,
        protection: u32) = MAP_VIEW_OF_SECTION;
    #[unsafe(no_mangle)] NtUnmapViewOfSection(process: u64, base: u64) = UNMAP_VIEW_OF_SECTION;
    // Only in mi-os: the Vulkan drivers talk to the graphics card with these.
    #[unsafe(no_mangle)] NtOpenGpu(gpu: *mut u64, information: *mut GpuInformation, protocol: *mut u8,
        size: u32) = OPEN_GPU;
    #[unsafe(no_mangle)] NtSubmitGpu(gpu: u64, ring: u32, orders: *const u8, size: u32, fence: *mut u64)
        = SUBMIT_GPU;
    #[unsafe(no_mangle)] NtWaitGpu(gpu: u64, fences: *const GpuFence, count: u32, any: u8,
        timeout: *const i64) = WAIT_GPU;
    #[unsafe(no_mangle)] NtCreateGpuMemory(memory: *mut u64, gpu: u64, request: *mut GpuMemory)
        = CREATE_GPU_MEMORY;
    #[unsafe(no_mangle)] NtMapGpuMemory(memory: u64, address: *mut u64) = MAP_GPU_MEMORY;
    // The same, with the calls of the driver of Linux.
    #[unsafe(no_mangle)] NtOpenDrm(drm: *mut u64) = OPEN_DRM;
    #[unsafe(no_mangle)] NtControlDrm(drm: u64, number: u32, data: *mut u8, size: u32, error: *mut u32)
        = CONTROL_DRM;
    #[unsafe(no_mangle)] NtMapDrm(drm: u64, offset: u64, size: u64, address: *mut u64) = MAP_DRM;
    // A whole image in that memory, to see it in a window without copying it. If it cannot be, it has to be
    // drawn. With no address, it only says whether the screen could show one of that size.
    #[unsafe(no_mangle)] NtShowPicture(window: u64, address: *const u8, pitch: u32, width: u32, height: u32)
        = SHOW_PICTURE;
    #[unsafe(no_mangle)] NtFlushVirtualMemory(process: u64, base: *mut u64, size: *mut u64, io: *mut IoStatus)
        = FLUSH_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtYieldExecution() = YIELD_EXECUTION;
    #[unsafe(no_mangle)] NtQuerySystemTime(time: *mut i64) = QUERY_SYSTEM_TIME;
    #[unsafe(no_mangle)] NtCreatePagingFile(path: *const UnicodeString, smallest: *const i64,
        largest: *const i64, priority: u32) = CREATE_PAGING_FILE;
    #[unsafe(no_mangle)] NtSetSystemTime(new: *const i64, before: *mut i64) = SET_SYSTEM_TIME;
    #[unsafe(no_mangle)] NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64)
        = QUERY_PERFORMANCE_COUNTER;
    #[unsafe(no_mangle)] NtQueryVirtualMemory(process: u64, address: u64, class: u32, buffer: *mut u8, length: u64,
        written: *mut u64) = QUERY_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtCreateThreadEx(thread: *mut u64, access: u32, attributes: *const ObjectAttributes,
        process: u64, start: u64, argument: u64, flags: u32, zero_bits: u64, stack: u64,
        maximum_stack: u64, list: u64) = CREATE_THREAD;
    #[unsafe(no_mangle)] NtTerminateThread(thread: u64, status: u32) = TERMINATE_THREAD;
    #[unsafe(no_mangle)] NtResumeProcess(process: u64) = RESUME_PROCESS;
    #[unsafe(no_mangle)] NtResumeThread(thread: u64, suspended: *mut u32) = RESUME_THREAD;
    #[unsafe(no_mangle)] NtQueryInformationThread(thread: u64, class: u32, buffer: *mut u8, length: u32,
        written: *mut u32) = QUERY_INFORMATION_THREAD;
    #[unsafe(no_mangle)] NtQueryInformationProcess(process: u64, class: u32, buffer: *mut u8, length: u32,
        written: *mut u32) = QUERY_INFORMATION_PROCESS;
    #[unsafe(no_mangle)] NtSetInformationThread(thread: u64, class: u32, buffer: *const u8, length: u32)
        = SET_INFORMATION_THREAD;
    #[unsafe(no_mangle)] NtSetInformationProcess(process: u64, class: u32, buffer: *const u8, length: u32)
        = SET_INFORMATION_PROCESS;
    #[unsafe(no_mangle)] NtQuerySystemInformation(class: u32, buffer: *mut u8, length: u32, written: *mut u32)
        = QUERY_SYSTEM_INFORMATION;
    #[unsafe(no_mangle)] NtOpenProcess(process: *mut u64, access: u32, attributes: *const ObjectAttributes,
        who: *const ClientId) = OPEN_PROCESS;
    #[unsafe(no_mangle)] NtOpenThread(thread: *mut u64, access: u32, attributes: *const ObjectAttributes,
        who: *const ClientId) = OPEN_THREAD;
    #[unsafe(no_mangle)] NtSuspendThread(thread: u64, before: *mut u32) = SUSPEND_THREAD;
    #[unsafe(no_mangle)] NtSuspendProcess(process: u64) = SUSPEND_PROCESS;
    #[unsafe(no_mangle)] NtGetContextThread(thread: u64, context: *mut Context) = GET_CONTEXT_THREAD;
    NtSetThreadRegisters(thread: u64, context: *const Context) = SET_CONTEXT_THREAD;
    NtControlThreadAlert(thread: u64) = ALERT_THREAD;
    #[unsafe(no_mangle)] NtCreateTimer(timer: *mut u64, access: u32, attributes: *const ObjectAttributes,
        kind: u32) = CREATE_TIMER;
    #[unsafe(no_mangle)] NtSetTimer(timer: u64, due: *const i64, routine: u64, context: u64, resume: u8,
        period: i32, before: *mut u8) = SET_TIMER;
    #[unsafe(no_mangle)] NtCancelTimer(timer: u64, signaled: *mut u8) = CANCEL_TIMER;
    #[unsafe(no_mangle)] NtReadVirtualMemory(process: u64, address: u64, buffer: *mut u8, length: u64,
        read: *mut u64) = READ_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtWriteVirtualMemory(process: u64, address: u64, buffer: *const u8, length: u64,
        written: *mut u64) = WRITE_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtFlushBuffersFile(file: u64, io_status: *mut IoStatus) = FLUSH_BUFFERS_FILE;
    #[unsafe(no_mangle)] NtCreateEvent(event: *mut u64, access: u32, attributes: *const ObjectAttributes, kind: u32,
        signaled: u8) = CREATE_EVENT;
    #[unsafe(no_mangle)] NtSetEvent(event: u64, before: *mut u32) = SET_EVENT;
    #[unsafe(no_mangle)] NtResetEvent(event: u64, before: *mut u32) = RESET_EVENT;
    #[unsafe(no_mangle)] NtCreateMutant(mutant: *mut u64, access: u32, attributes: *const ObjectAttributes,
        owned: u8) = CREATE_MUTANT;
    #[unsafe(no_mangle)] NtReleaseMutant(mutant: u64, before: *mut u32) = RELEASE_MUTANT;
    #[unsafe(no_mangle)] NtCreateSemaphore(semaphore: *mut u64, access: u32, attributes: *const ObjectAttributes,
        count: i32, maximum: i32) = CREATE_SEMAPHORE;
    #[unsafe(no_mangle)] NtReleaseSemaphore(semaphore: u64, count: i32, before: *mut i32) = RELEASE_SEMAPHORE;
    #[unsafe(no_mangle)] NtOpenNamedObject(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        kind: u32) = OPEN_OBJECT;
    #[unsafe(no_mangle)] NtDuplicateObject(process: u64, source: u64, target_process: u64, target: *mut u64,
        access: u32, attributes: u32, options: u32) = DUPLICATE_OBJECT;
    #[unsafe(no_mangle)] NtTokenControl(operation: u32, object: u64, a: u64, b: u64) = TOKEN_CONTROL;
    #[unsafe(no_mangle)] NtSecurityControl(operation: u32, object: u64, parts: u32, descriptor: u64, size: u64,
        needed: *mut u32) = SECURITY_CONTROL;
    #[unsafe(no_mangle)] NtRedirectorControl(operation: u32, a: u64, b: u64, c: u64, d: u64) = REDIRECTOR_CONTROL;
    #[unsafe(no_mangle)] NtDriverControl(operation: u32, a: u64, b: u64, c: u64, d: u64) = DRIVER_CONTROL;
    #[unsafe(no_mangle)] NtSetHandleInherit(handle: u64, inherit: u32, now: *mut u32) = SET_INFORMATION_OBJECT;
    #[unsafe(no_mangle)] NtCompareObjects(first: u64, second: u64) = COMPARE_OBJECTS;
    #[unsafe(no_mangle)] NtCreateWaitCompletionPacket(packet: *mut u64, access: u32,
        attributes: *const ObjectAttributes) = CREATE_WAIT_PACKET;
    #[unsafe(no_mangle)] NtAssociateWaitCompletionPacket(packet: u64, port: u64, object: u64,
        key: u64, context: u64, status: u32, information: u64,
        signaled: *mut u8) = ASSOCIATE_WAIT_PACKET;
    #[unsafe(no_mangle)] NtCancelWaitCompletionPacket(packet: u64, queued: u8) = CANCEL_WAIT_PACKET;
    #[unsafe(no_mangle)] NtWaitOnAddress(address: *const u8, undesired: *const u8, size: u64, timeout: *const i64)
        = WAIT_ON_ADDRESS;
    #[unsafe(no_mangle)] NtWakeByAddress(address: *const u8, all: u64) = WAKE_BY_ADDRESS;
    #[unsafe(no_mangle)] NtContinue(context: *const Context, alertable: u8) = CONTINUE;
    #[unsafe(no_mangle)] NtRaiseException(record: *const ExceptionRecord, context: *const Context, first: u8)
        = RAISE_EXCEPTION;
    #[unsafe(no_mangle)] NtCreateProcessFromRequest(request: *mut NewProcess) = CREATE_USER_PROCESS;
    #[unsafe(no_mangle)] NtCreateAnonymousPipe(reader: *mut u64, writer: *mut u64, inherit: u32) = CREATE_PIPE;
    #[unsafe(no_mangle)] NtFsControlFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        code: u32, input: *const u8, input_size: u32, output: *mut u8, output_size: u32) = FS_CONTROL_FILE;
    #[unsafe(no_mangle)] NtCreateNamedPipeFile(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        io: *mut IoStatus, share: u32, disposition: u32, options: u32, kind: u32, mode: u32,
        completion: u32, instances: u32, incoming: u32, outgoing: u32, timeout: *const i64)
        = CREATE_NAMED_PIPE;
    #[unsafe(no_mangle)] NtNotifyChangeDirectoryFile(file: u64, event: u64, routine: u64, context: u64,
        io: *mut IoStatus, buffer: *mut u8, length: u32, filter: u32, with_folders: u8)
        = NOTIFY_CHANGE_DIRECTORY_FILE;
    #[unsafe(no_mangle)] NtLockFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        start: *const i64, length: *const i64, key: u32, fail_now: u8, exclusive: u8) = LOCK_FILE;
    #[unsafe(no_mangle)] NtUnlockFile(file: u64, io: *mut IoStatus, start: *const i64, length: *const i64,
        key: u32) = UNLOCK_FILE;
    #[unsafe(no_mangle)] NtLockVirtualMemory(process: u64, base: *mut u64, size: *mut u64, list: u32)
        = LOCK_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtUnlockVirtualMemory(process: u64, base: *mut u64, size: *mut u64, list: u32)
        = UNLOCK_VIRTUAL_MEMORY;
    #[unsafe(no_mangle)] NtGetWriteWatch(process: u64, flags: u32, base: u64, size: u64, pages: *mut u64,
        count: *mut u64, page: *mut u32) = GET_WRITE_WATCH;
    #[unsafe(no_mangle)] NtResetWriteWatch(process: u64, base: u64, size: u64) = RESET_WRITE_WATCH;
    #[unsafe(no_mangle)] NtQueryStateOfObject(handle: u64, what: u32, numbers: *mut [u64; 4], text: *mut u8,
        size: u32, needed: *mut u32) = QUERY_STATE;
    #[unsafe(no_mangle)] NtCreateExtra(handle: *mut u64, access: u32, attributes: *const ObjectAttributes,
        kind: u32, data: *const u8, size: u32) = CREATE_EXTRA;
    #[unsafe(no_mangle)] NtObjectControl(operation: u32, object: u64, a: u64, b: u64, c: u64, d: u64)
        = OBJECT_CONTROL;
    NtControlPhysicalPages(operation: u32, process: u64, count: u64, numbers: *mut u64, place: u64)
        = PHYSICAL_PAGES;
    #[unsafe(no_mangle)] NtQueryEaFile(file: u64, io: *mut IoStatus, buffer: *mut u8, length: u32, single: u8,
        names: *const u8, names_length: u32, index: *const u32, restart: u8) = QUERY_EA_FILE;
    #[unsafe(no_mangle)] NtSetEaFile(file: u64, io: *mut IoStatus, buffer: *const u8, length: u32) = SET_EA_FILE;
    #[unsafe(no_mangle)] NtSetVolumeInformationFile(file: u64, io: *mut IoStatus, buffer: *const u8, length: u32,
        class: u32) = SET_VOLUME_INFORMATION_FILE;
    queue_special_apc(thread: u64, routine: u64, a: u64, b: u64, c: u64) = QUEUE_SPECIAL_APC;
    NtProfile(operation: u32, a: u64, b: u64) = PROFILE;
    notify(operation: u32, a: u64, b: u64, c: u64, d: u64) = NOTIFICATION;
    NtFirmwareVariable(operation: u32, a: u64, b: u64, c: u64, d: u64, e: u64) = FIRMWARE_VARIABLE;
    // What the functions of the traces are made with. Windows does not have it.
    #[unsafe(no_mangle)] NtTrace(operation: u32, a: u64, b: u64, c: u64, d: u64, e: u64) = TRACE;
    #[unsafe(no_mangle)] NtTransactionControl(operation: u32, object: u64, a: u64, b: u64, c: u64, d: u64)
        = TRANSACTION_CONTROL;
    NtControlPort(operation: u32, port: u64, place: u64) = PORT_CONTROL;
    #[unsafe(no_mangle)] NtGetNextProcess(process: u64, access: u32, attributes: u32, flags: u32,
        next: *mut u64) = NEXT_PROCESS;
    #[unsafe(no_mangle)] NtGetNextThread(process: u64, thread: u64, access: u32, attributes: u32, flags: u32,
        next: *mut u64) = NEXT_THREAD;
    #[unsafe(no_mangle)] NtReadFileScatter(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        pages: *const u64, length: u32, offset: *const i64, key: *const u32) = READ_FILE_SCATTER;
    #[unsafe(no_mangle)] NtWriteFileGather(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        pages: *const u64, length: u32, offset: *const i64, key: *const u32) = WRITE_FILE_GATHER;
    #[unsafe(no_mangle)] NtCancelIoFileEx(file: u64, operation: *const IoStatus, io: *mut IoStatus) = CANCEL_IO;
    #[unsafe(no_mangle)] NtDeviceIoControlFile(file: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        code: u32, input: *const u8, input_size: u32, output: *mut u8, output_size: u32) = DEVICE_IO_CONTROL;
    #[unsafe(no_mangle)] NtShutdownSystem(action: u32) = SHUTDOWN_SYSTEM;
    #[unsafe(no_mangle)] NtCreateIoCompletion(port: *mut u64, access: u32, attributes: *const ObjectAttributes,
        threads: u32) = CREATE_IO_COMPLETION;
    #[unsafe(no_mangle)] NtQueryIoCompletion(port: u64, class: u32, target: *mut u8, size: u32, needed: *mut u32)
        = QUERY_IO_COMPLETION;
    #[unsafe(no_mangle)] NtSetIoCompletion(port: u64, key: u64, context: u64, status: u32, information: u64)
        = SET_IO_COMPLETION;
    #[unsafe(no_mangle)] NtQueueApcThread(thread: u64, routine: u64, a: u64, b: u64, c: u64) = QUEUE_APC;
    #[unsafe(no_mangle)] NtConsoleControl(operation: u32, console: u64, a: u64, b: u64, c: u64, d: u64)
        = CONSOLE_CONTROL;
    #[unsafe(no_mangle)] NtQueryNetwork(information: *mut NetworkInformation, timeout: *const i64)
        = NETWORK_INFORMATION;
    #[unsafe(no_mangle)] NtSetNetwork(operation: u32, settings: *const NetworkSettings) = SET_NETWORK;
    #[unsafe(no_mangle)] NtQueryNetworkCounters(counters: *mut NetworkCounters) = NETWORK_COUNTERS;
    #[unsafe(no_mangle)] NtQueryFirewall(what: u32, data: *mut u8, room: u32, needed: *mut u32) = QUERY_FIREWALL;
    #[unsafe(no_mangle)] NtSetFirewall(data: *const u8, size: u32) = SET_FIREWALL;
    #[unsafe(no_mangle)] NtCreateSocket(socket: *mut u64, kind: u32, inherit: u32) = CREATE_SOCKET;
    #[unsafe(no_mangle)] NtBindSocket(socket: u64, local: *const Endpoint) = BIND_SOCKET;
    #[unsafe(no_mangle)] NtConnectSocket(socket: u64, to: *const Endpoint, timeout: *const i64) = CONNECT_SOCKET;
    #[unsafe(no_mangle)] NtSendSocket(socket: u64, data: *const u8, size: u32, to: *const Endpoint, sent: *mut u32,
        timeout: *const i64) = SEND_SOCKET;
    #[unsafe(no_mangle)] NtReceiveSocket(socket: u64, data: *mut u8, size: u32, options: u32, from: *mut Endpoint,
        received: *mut u32, timeout: *const i64) = RECEIVE_SOCKET;
    #[unsafe(no_mangle)] NtFinishSocket(socket: u64) = FINISH_SOCKET;
    #[unsafe(no_mangle)] NtCreateSound(stream: *mut u64, frames: u32) = CREATE_SOUND;
    #[unsafe(no_mangle)] NtWriteSound(stream: u64, frames: *const [i16; 2], count: u32, written: *mut u32) = WRITE_SOUND;
    #[unsafe(no_mangle)] NtCreateRecording(recording: *mut u64, frames: u32) = CREATE_RECORDING;
    #[unsafe(no_mangle)] NtReadSound(recording: u64, frames: *mut [i16; 2], most: u32, read: *mut u32) = READ_SOUND;
    #[unsafe(no_mangle)] NtControlSound(stream: u64, action: u32, value: u64) = CONTROL_SOUND;
    #[unsafe(no_mangle)] NtQuerySound(stream: u64, information: *mut SoundInformation) = QUERY_SOUND;
    #[unsafe(no_mangle)] NtListSound(sessions: *mut SoundSession, most: u32, count: *mut u32) = LIST_SOUND;
    #[unsafe(no_mangle)] NtControlBluetooth(action: u32, address: u64, value: u64, text: *const u8, length: u32)
        = CONTROL_BLUETOOTH;
    #[unsafe(no_mangle)] NtQueryBluetooth(information: *mut BluetoothInformation) = QUERY_BLUETOOTH;
    #[unsafe(no_mangle)] NtListBluetooth(devices: *mut BluetoothDevice, most: u32, count: *mut u32) = LIST_BLUETOOTH;
    #[unsafe(no_mangle)] NtControlWifi(action: u32, value: u64, data: *const u8, length: u32) = CONTROL_WIFI;
    #[unsafe(no_mangle)] NtQueryWifi(information: *mut WifiInformation) = QUERY_WIFI;
    #[unsafe(no_mangle)] NtListWifi(networks: *mut WifiNetwork, most: u32, count: *mut u32) = LIST_WIFI;
    #[unsafe(no_mangle)] NtWaitWifi(event: *mut WifiEvent, timeout: *const i64) = WAIT_WIFI;
    #[unsafe(no_mangle)] NtQuerySocket(socket: u64, information: *mut SocketInformation) = QUERY_SOCKET;
    #[unsafe(no_mangle)] NtCreateJobObject(job: *mut u64, access: u32, attributes: *const ObjectAttributes)
        = CREATE_JOB_OBJECT;
    #[unsafe(no_mangle)] NtAssignProcessToJobObject(job: u64, process: u64) = ASSIGN_PROCESS_TO_JOB_OBJECT;
    #[unsafe(no_mangle)] NtSetInformationJobObject(job: u64, class: u32, buffer: *const u8, length: u32)
        = SET_INFORMATION_JOB_OBJECT;
    #[unsafe(no_mangle)] NtQueryInformationJobObject(job: u64, class: u32, buffer: *mut u8, length: u32,
        written: *mut u32) = QUERY_INFORMATION_JOB_OBJECT;
    #[unsafe(no_mangle)] NtTerminateJobObject(job: u64, status: u32) = TERMINATE_JOB_OBJECT;
    #[unsafe(no_mangle)] NtIsProcessInJob(process: u64, job: u64) = IS_PROCESS_IN_JOB;
    #[unsafe(no_mangle)] NtSetSocket(socket: u64, option: u32, value: u64) = SET_SOCKET;
    #[unsafe(no_mangle)] NtListenSocket(socket: u64, most: u32) = LISTEN_SOCKET;
    #[unsafe(no_mangle)] NtAcceptSocket(socket: u64, accepted: *mut u64, inherit: u32, peer: *mut Endpoint,
        timeout: *const i64) = ACCEPT_SOCKET;
    #[unsafe(no_mangle)] NtStartSocket(socket: u64, event: u64, routine: u64, context: u64, io: *mut IoStatus,
        kind: u32, request: *const SocketRequest) = START_SOCKET;
    #[unsafe(no_mangle)] NtCancelSynchronousIoFile(thread: u64, request: *const IoStatus, io: *mut IoStatus)
        = CANCEL_THREAD_IO;
}

// These waits can end to serve pending calls: the ones further down serve them before returning.
system_calls! {
    delay_execution(alertable: u8, interval: *const i64) = DELAY_EXECUTION;
    wait_for_one(object: u64, alertable: u8, timeout: *const i64) = WAIT_FOR_SINGLE_OBJECT;
    wait_for_many(count: u32, objects: *const u64, any: u32, alertable: u8,
        timeout: *const i64) = WAIT_FOR_MULTIPLE_OBJECTS;
    take_apc(target: *mut [u64; 4]) = TAKE_APC;
    take_packets(port: u64, packets: *mut CompletionPacket, maximum: u32, taken: *mut u32,
        timeout: *const i64, alertable: u8) = REMOVE_IO_COMPLETION;
}

/// Serves the pending calls if the wait has ended because of them.
pub fn deliver(status: Status) -> Status {
    if status == Status::USER_APC {
        let mut apc = [0; 4];
        // SAFETY: the target is valid and the program chose the function.
        unsafe {
            while take_apc(&mut apc).is_success() {
                let [routine, a, b, c] = apc;
                let routine: extern "system" fn(u64, u64, u64) = core::mem::transmute(routine);
                routine(a, b, c);
            }
        }
    }
    status
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtDelayExecution(alertable: u8, interval: *const i64) -> Status {
    deliver(unsafe { delay_execution(alertable, interval) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForSingleObject(
    object: u64,
    alertable: u8,
    timeout: *const i64,
) -> Status {
    deliver(unsafe { wait_for_one(object, alertable, timeout) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtWaitForMultipleObjects(
    count: u32,
    objects: *const u64,
    any: u32,
    alertable: u8,
    timeout: *const i64,
) -> Status {
    deliver(unsafe { wait_for_many(count, objects, any, alertable, timeout) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRemoveIoCompletionEx(
    port: u64,
    packets: *mut CompletionPacket,
    maximum: u32,
    taken: *mut u32,
    timeout: *const i64,
    alertable: u8,
) -> Status {
    deliver(unsafe { take_packets(port, packets, maximum, taken, timeout, alertable) })
}

#[unsafe(no_mangle)]
pub extern "system" fn NtTestAlert() -> Status {
    // SAFETY: it is about this thread.
    let status = unsafe { NtControlThreadAlert(0) };
    deliver(Status::USER_APC);
    status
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

/// Registry keys do not belong to the kernel, but they are closed the same way.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtClose(handle: u64) -> Status {
    if crate::bridge::is_key(handle) {
        return crate::bridge::close_key(handle);
    }
    // SAFETY: if the handle is not valid, the kernel rejects it.
    unsafe { close(handle) }
}
