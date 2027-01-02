//! The functions and the data that the drivers find under the names of `ntoskrnl.exe` and
//! `hal.dll`. What is not here is not pretended: a driver that asks for it is not loaded, and the
//! console says what it was.

use super::layout::{ListEntry, text};
use super::leaf::{driver_equal, driver_move, driver_set};
use super::objects::{KINDS, Kind};
use super::wireless;
use super::{disks, microphone, network, objects as o, pnp};
use super::{dispatcher as d, files as f, hardware, interrupts, io, leaf, memory as m};
use super::{registry as r, seh, strings as s, support as p, threads as t};
use crate::sync::SpinLock;
use comun::nt::{Status, UnicodeString};
use core::arch::naked_asm;
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering::SeqCst};

/// Where something is.
#[derive(Clone, Copy)]
struct Address(*const ());

// SAFETY: only its number is used.
unsafe impl Sync for Address {}

/// `MmGetSystemRoutineAddress`.
unsafe extern "win64" fn routine_address(name: *const UnicodeString) -> u64 {
    find(&unsafe { text(name) }).unwrap_or(0)
}

pub fn find(name: &str) -> Option<u64> {
    let own = EXPORTS.iter().find(|(own, _)| *own == name);
    own.map(|(_, address)| address.0 as u64)
}

// Those that raise an exception in whoever calls them, as if they were not in between.

macro_rules! raising {
    ($($name:ident = $check:path;)*) => { $(
        #[unsafe(naked)]
        unsafe extern "win64" fn $name() {
            naked_asm!(
                "sub rsp, 40",
                "call {check}",
                "add rsp, 40",
                "test eax, eax",
                "jnz 2f",
                "ret",
                "2:",
                "mov ecx, eax",
                "jmp {raise}",
                check = sym $check,
                raise = sym seh::raise_status,
            )
        }
    )* };
}

raising! {
    probe_for_read = m::check_user;
    probe_for_write = m::check_user_write;
    probe_and_lock_pages = m::lock_pages;
}

#[unsafe(naked)]
unsafe extern "win64" fn raise_access_violation() {
    naked_asm!(
        "mov ecx, 0xC0000005",
        "jmp {raise}",
        raise = sym seh::raise_status,
    )
}

#[unsafe(naked)]
unsafe extern "win64" fn raise_misalignment() {
    naked_asm!(
        "mov ecx, 0x80000002",
        "jmp {raise}",
        raise = sym seh::raise_status,
    )
}

/// Here the size goes before the byte.
#[unsafe(naked)]
unsafe extern "win64" fn fill_memory() {
    naked_asm!(
        "xchg rdx, r8",
        "jmp {set}",
        set = sym driver_set,
    )
}

#[unsafe(naked)]
unsafe extern "win64" fn zero_memory() {
    naked_asm!(
        "mov r8, rdx",
        "xor edx, edx",
        "jmp {set}",
        set = sym driver_set,
    )
}

/// As on a Windows with no debugger, it stops the system if nobody treats it.
#[unsafe(naked)]
unsafe extern "win64" fn break_point() {
    naked_asm!("int3", "ret")
}

/// It touches each page that a function is about to use, so that the stack grows. That of the
/// kernel is whole from the start.
#[unsafe(naked)]
unsafe extern "win64" fn check_stack() {
    naked_asm!("ret")
}

// Lists with a lock.

/// The lock of the driver stays as it was: this one serves for all the lists.
static LISTS: SpinLock<()> = SpinLock::new(());

unsafe extern "win64" fn insert_head(
    head: *mut ListEntry,
    entry: *mut ListEntry,
    _lock: *mut u64,
) -> *mut ListEntry {
    let _guard = LISTS.lock();
    unsafe {
        let first = (*head).next;
        ListEntry::insert_after(head, entry);
        if first == head {
            core::ptr::null_mut()
        } else {
            first
        }
    }
}

unsafe extern "win64" fn insert_tail(
    head: *mut ListEntry,
    entry: *mut ListEntry,
    _lock: *mut u64,
) -> *mut ListEntry {
    let _guard = LISTS.lock();
    unsafe {
        let last = (*head).previous;
        ListEntry::insert_after(last, entry);
        if last == head {
            core::ptr::null_mut()
        } else {
            last
        }
    }
}

unsafe extern "win64" fn remove_head(head: *mut ListEntry, _lock: *mut u64) -> *mut ListEntry {
    let _guard = LISTS.lock();
    unsafe { ListEntry::remove_first(head) }
}

unsafe extern "win64" fn push_single(head: *mut u64, entry: *mut u64, _lock: *mut u64) -> u64 {
    let _guard = LISTS.lock();
    unsafe {
        let first = *head;
        *entry = first;
        *head = entry as u64;
        first
    }
}

unsafe extern "win64" fn pop_single(head: *mut u64, _lock: *mut u64) -> u64 {
    let _guard = LISTS.lock();
    unsafe {
        let first = *head;
        if first != 0 {
            *head = *(first as *const u64);
        }
        first
    }
}

extern "win64" fn one() -> u64 {
    1
}

/// `ExUuidCreate`: version 4, of random numbers.
unsafe extern "win64" fn create_guid(target: *mut [u8; 16]) -> Status {
    let halves = [comun::random::next(), comun::random::next()];
    let mut bytes = [0; 16];
    for (part, half) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(halves) {
        *part = half.to_le_bytes();
    }
    bytes[7] = bytes[7] & 0x0F | 0x40;
    bytes[8] = bytes[8] & 0x3F | 0x80;
    unsafe { *target = bytes };
    Status::SUCCESS
}

// Data.

static FILE_TYPE: Address = Address(&raw const KINDS[Kind::File as usize] as *const ());
static EVENT_TYPE: Address = Address(&raw const KINDS[Kind::Event as usize] as *const ());
static THREAD_TYPE: Address = Address(&raw const KINDS[Kind::Thread as usize] as *const ());
static PROCESS_TYPE: Address = Address(&raw const KINDS[Kind::Process as usize] as *const ());
static SEMAPHORE_TYPE: Address = Address(&raw const KINDS[Kind::Semaphore as usize] as *const ());
static KEY_TYPE: Address = Address(&raw const KINDS[Kind::Key as usize] as *const ());
static SECTION_TYPE: Address = Address(&raw const KINDS[Kind::Section as usize] as *const ());
static HIGHEST_USER_ADDRESS: u64 = 0x7FFF_FFFE_FFFF;
static PROBE_ADDRESS: u64 = 0x7FFF_FFFF_0000;
static SYSTEM_START: u64 = 0xFFFF_8000_0000_0000;
static DEBUGGER_ENABLED: AtomicU8 = AtomicU8::new(0);
static DEBUGGER_MISSING: AtomicU8 = AtomicU8::new(1);
static SAFE_BOOT: AtomicU64 = AtomicU64::new(0);
static SYSTEM_PROCESS: AtomicU64 = AtomicU64::new(0);

pub fn prepare() {
    SYSTEM_PROCESS.store(o::system_process(), SeqCst);
}

macro_rules! exports {
    (functions { $($name:ident = $function:expr;)* } data { $($data:ident = $place:expr;)* }) => {
        static EXPORTS: &[(&str, Address)] = &[
            $((stringify!($name), Address($function as *const ())),)*
            $((stringify!($data), Address(&raw const $place as *const ())),)*
        ];
    };
}

exports! {
functions {
    // Memory.
    ExAllocatePool = m::allocate_pool;
    ExAllocatePoolWithTag = m::allocate_pool_with_tag;
    ExAllocatePoolWithQuotaTag = m::allocate_pool_with_tag;
    ExAllocatePoolWithTagPriority = m::allocate_pool_with_priority;
    ExAllocatePool2 = m::allocate_pool_2;
    ExFreePool = m::free_pool;
    ExFreePoolWithTag = m::free_pool_with_tag;
    ExFreePool2 = m::free_pool_with_tag;
    ExInitializeNPagedLookasideList = m::initialize_lookaside;
    ExInitializePagedLookasideList = m::initialize_lookaside;
    ExDeleteNPagedLookasideList = m::delete_lookaside;
    ExDeletePagedLookasideList = m::delete_lookaside;
    InitializeSListHead = m::initialize_list;
    ExpInterlockedPushEntrySList = m::push_entry;
    ExpInterlockedPopEntrySList = m::pop_entry;
    ExpInterlockedFlushSList = m::flush_list;
    ExQueryDepthSList = m::query_depth;
    IoAllocateMdl = m::allocate_mdl;
    IoFreeMdl = m::free_mdl;
    IoBuildPartialMdl = m::build_partial_mdl;
    MmBuildMdlForNonPagedPool = m::build_mdl;
    MmProbeAndLockPages = probe_and_lock_pages;
    MmUnlockPages = m::unlock_pages;
    MmMapLockedPagesSpecifyCache = m::map_pages;
    MmMapLockedPages = m::map_pages_simple;
    MmUnmapLockedPages = m::unmap_pages;
    MmGetPhysicalAddress = m::physical_address;
    MmIsAddressValid = m::is_address_valid;
    MmSizeOfMdl = m::mdl_size_exported;
    MmGetSystemRoutineAddress = routine_address;
    MmLockPagableDataSection = one;
    MmUnlockPagableImageSection = p::nothing;
    MmPageEntireDriver = one;
    MmResetDriverPaging = p::nothing;
    MmIsDriverVerifying = p::zero;
    MmQuerySystemSize = p::system_size;
    ProbeForRead = probe_for_read;
    ProbeForWrite = probe_for_write;
    RtlCopyMemory = driver_move;
    RtlMoveMemory = driver_move;
    RtlCopyMemoryNonTemporal = driver_move;
    RtlCompareMemory = driver_equal;
    RtlFillMemory = fill_memory;
    RtlZeroMemory = zero_memory;
    memcpy = driver_move;
    memmove = driver_move;
    memset = driver_set;
    memcmp = leaf::compare;

    // Priorities and locks.
    KeGetCurrentIrql = d::current_irql;
    KfRaiseIrql = d::raise_irql;
    KeRaiseIrqlToDpcLevel = d::raise_irql_to_dpc;
    KeLowerIrql = d::lower_irql;
    KfLowerIrql = d::lower_irql;
    KeInitializeSpinLock = d::initialize_spin_lock;
    KeAcquireSpinLock = d::acquire_spin_lock_old;
    KeAcquireSpinLockRaiseToDpc = d::acquire_spin_lock;
    KeAcquireSpinLockAtDpcLevel = d::acquire_spin_lock_at_dpc;
    KeTryToAcquireSpinLockAtDpcLevel = d::try_acquire_spin_lock_at_dpc;
    KeReleaseSpinLock = d::release_spin_lock;
    KeReleaseSpinLockFromDpcLevel = d::release_spin_lock_from_dpc;
    KeAcquireInStackQueuedSpinLock = d::acquire_queued_lock;
    KeReleaseInStackQueuedSpinLock = d::release_queued_lock;
    KeAcquireInStackQueuedSpinLockAtDpcLevel = d::acquire_queued_lock_at_dpc;
    KeReleaseInStackQueuedSpinLockFromDpcLevel = d::release_queued_lock_from_dpc;
    ExInterlockedInsertHeadList = insert_head;
    ExInterlockedInsertTailList = insert_tail;
    ExInterlockedRemoveHeadList = remove_head;
    ExInterlockedPushEntryList = push_single;
    ExInterlockedPopEntryList = pop_single;

    // What can be waited for.
    KeInitializeEvent = d::initialize_event;
    KeSetEvent = d::set_event;
    KePulseEvent = d::pulse_event;
    KeResetEvent = d::reset_event;
    KeClearEvent = d::clear_event;
    KeReadStateEvent = d::read_state;
    KeInitializeSemaphore = d::initialize_semaphore;
    KeReleaseSemaphore = d::release_semaphore;
    KeReadStateSemaphore = d::read_state;
    KeInitializeMutex = d::initialize_mutex;
    KeReleaseMutex = d::release_mutex;
    KeReadStateMutex = d::read_state;
    KeWaitForSingleObject = d::wait_for_single_object;
    KeWaitForMutexObject = d::wait_for_single_object;
    KeWaitForMultipleObjects = d::wait_for_multiple_objects;
    KeDelayExecutionThread = d::delay_execution;
    ExAcquireFastMutex = d::acquire_fast_mutex;
    ExTryToAcquireFastMutex = d::try_acquire_fast_mutex;
    ExReleaseFastMutex = d::release_fast_mutex;
    ExAcquireFastMutexUnsafe = d::acquire_fast_mutex_unsafe;
    ExReleaseFastMutexUnsafe = d::release_fast_mutex_unsafe;
    KeAcquireGuardedMutex = d::acquire_fast_mutex;
    KeTryToAcquireGuardedMutex = d::try_acquire_fast_mutex;
    KeReleaseGuardedMutex = d::release_fast_mutex;
    KeEnterCriticalRegion = d::enter_critical_region;
    KeLeaveCriticalRegion = d::enter_critical_region;
    KeEnterGuardedRegion = d::enter_critical_region;
    KeLeaveGuardedRegion = d::enter_critical_region;
    FsRtlEnterFileSystem = d::enter_critical_region;
    FsRtlExitFileSystem = d::enter_critical_region;
    KeAreApcsDisabled = p::zero;
    KeAreAllApcsDisabled = p::zero;
    ExInitializeResourceLite = d::initialize_resource;
    ExReinitializeResourceLite = d::initialize_resource;
    ExDeleteResourceLite = d::delete_resource;
    ExAcquireResourceExclusiveLite = d::acquire_resource_exclusive;
    ExAcquireResourceSharedLite = d::acquire_resource_shared;
    ExAcquireSharedStarveExclusive = d::acquire_resource_shared_starving;
    ExEnterCriticalRegionAndAcquireResourceExclusive = d::enter_and_acquire_exclusive;
    ExEnterCriticalRegionAndAcquireResourceShared = d::enter_and_acquire_shared;
    ExReleaseResourceAndLeaveCriticalRegion = d::release_resource;
    ExReleaseResourceLite = d::release_resource;
    ExReleaseResourceForThreadLite = d::release_resource_for_thread;
    ExConvertExclusiveToSharedLite = d::convert_to_shared;
    ExIsResourceAcquiredExclusiveLite = d::is_acquired_exclusive;
    ExIsResourceAcquiredSharedLite = d::is_acquired_shared;
    ExInitializeRundownProtection = d::initialize_rundown;
    ExReInitializeRundownProtection = d::initialize_rundown;
    ExAcquireRundownProtection = d::acquire_rundown;
    ExReleaseRundownProtection = d::release_rundown;
    ExWaitForRundownProtectionRelease = d::wait_for_rundown;
    ExInitializePushLock = d::initialize_rundown;
    ExAcquirePushLockExclusiveEx = d::acquire_push_exclusive;
    ExAcquirePushLockSharedEx = d::acquire_push_shared;
    ExReleasePushLockExclusiveEx = d::release_push_exclusive;
    ExReleasePushLockSharedEx = d::release_push_shared;

    // What is left for later.
    KeInitializeDpc = d::initialize_dpc;
    KeInitializeThreadedDpc = d::initialize_dpc;
    KeInsertQueueDpc = d::insert_dpc;
    KeRemoveQueueDpc = d::remove_dpc;
    KeFlushQueuedDpcs = d::flush_dpcs;
    KeSetImportanceDpc = d::set_dpc_importance;
    KeSetTargetProcessorDpc = d::set_dpc_target;
    KeInitializeTimer = d::initialize_timer;
    KeInitializeTimerEx = d::initialize_timer_ex;
    KeSetTimer = d::set_timer;
    KeSetTimerEx = d::set_timer_ex;
    KeCancelTimer = d::cancel_timer;
    KeReadStateTimer = d::read_state;
    ExQueueWorkItem = t::queue_work;
    IoAllocateWorkItem = io::allocate_work;
    IoFreeWorkItem = io::free_work;
    IoQueueWorkItem = io::queue_device_work;
    IoQueueWorkItemEx = io::queue_device_work_ex;
    IoSizeofWorkItem = io::size_of_work;
    IoInitializeWorkItem = io::initialize_work;
    IoUninitializeWorkItem = io::uninitialize_work;
    IoInitializeTimer = p::initialize_device_timer;
    IoStartTimer = p::start_device_timer;
    IoStopTimer = p::halt_device_timer;

    // Threads, processes and handles.
    PsCreateSystemThread = t::create;
    PsTerminateSystemThread = t::terminate;
    PsGetCurrentThread = t::current_object;
    KeGetCurrentThread = t::current_object;
    PsGetCurrentThreadId = o::current_thread_id;
    PsGetThreadId = o::thread_id;
    PsGetCurrentProcess = o::current_process;
    IoGetCurrentProcess = o::current_process;
    PsGetCurrentProcessId = o::current_process_id;
    PsGetProcessId = o::process_id;
    PsLookupProcessByProcessId = o::lookup_process;
    PsLookupThreadByThreadId = o::lookup_thread;
    KeSetPriorityThread = t::set_priority;
    KeQueryPriorityThread = t::query_priority;
    ObReferenceObjectByHandle = o::reference_by_handle;
    ObQueryNameString = io::query_name;
    ObReferenceObjectByPointer = o::reference_by_pointer;
    ObfReferenceObject = o::reference;
    ObfDereferenceObject = o::dereference;
    ObDereferenceObjectDeferDelete = o::dereference;
    ObCloseHandle = o::close;
    ZwClose = o::close;
    NtClose = o::close;
    ExGetPreviousMode = p::previous_mode;

    // Devices and requests.
    IoCreateDevice = io::create_device;
    IoDeleteDevice = io::delete_device;
    IoCreateSymbolicLink = io::create_link;
    IoCreateUnprotectedSymbolicLink = io::create_link;
    IoDeleteSymbolicLink = io::delete_link;
    IoAttachDevice = io::attach_device_by_name;
    IoAttachDeviceToDeviceStack = io::attach_device;
    IoAttachDeviceToDeviceStackSafe = io::attach_device_safe;
    IoDetachDevice = io::detach_device;
    IoGetAttachedDevice = io::attached_device;
    IoGetAttachedDeviceReference = io::attached_device_referred;
    IoGetLowerDeviceObject = io::lower_device;
    IoGetRelatedDeviceObject = io::related_device;
    IoGetDeviceObjectPointer = io::device_pointer;
    IoAllocateIrp = io::allocate_irp;
    IoFreeIrp = io::free_irp;
    IoInitializeIrp = io::initialize_irp;
    IoReuseIrp = io::reuse_irp;
    IoSizeofIrp = io::size_of_irp;
    IofCallDriver = io::call_driver;
    IoCallDriver = io::call_driver;
    IofCompleteRequest = io::complete_request;
    IoCompleteRequest = io::complete_request;
    IoSetCompletionRoutineEx = io::set_completion_routine;
    IoBuildDeviceIoControlRequest = io::build_control_request;
    IoBuildSynchronousFsdRequest = io::build_synchronous_request;
    IoBuildAsynchronousFsdRequest = io::build_asynchronous_request;
    IoCancelIrp = io::cancel_irp;
    IoAcquireCancelSpinLock = io::acquire_cancel_lock;
    IoReleaseCancelSpinLock = io::release_cancel_lock;
    IoStartPacket = io::start_packet;
    IoStartNextPacket = io::start_next_packet;
    IoStartNextPacketByKey = io::start_next_packet_by_key;
    KeInitializeDeviceQueue = io::initialize_queue;
    KeInsertDeviceQueue = io::insert_queue;
    KeInsertByKeyDeviceQueue = io::insert_queue_by_key;
    KeRemoveDeviceQueue = io::remove_queue;
    KeRemoveByKeyDeviceQueue = io::remove_queue_by_key;
    KeRemoveEntryDeviceQueue = io::remove_queue_entry;
    IoCsqInitialize = io::initialize_csq;
    IoCsqInitializeEx = io::initialize_csq_ex;
    IoCsqInsertIrp = io::insert_csq;
    IoCsqInsertIrpEx = io::insert_csq_ex;
    IoCsqRemoveIrp = io::remove_csq;
    IoCsqRemoveNextIrp = io::remove_next_csq;
    IoInitializeRemoveLockEx = io::initialize_remove_lock;
    IoAcquireRemoveLockEx = io::acquire_remove_lock;
    IoReleaseRemoveLockEx = io::release_remove_lock;
    IoReleaseRemoveLockAndWaitEx = io::release_remove_lock_and_wait;
    IoGetRequestorProcess = io::requestor_process;
    IoGetRequestorProcessId = io::requestor_process_id;
    IoIs32bitProcess = io::is_32_bit_process;
    IoRegisterShutdownNotification = p::register_shutdown;
    IoRegisterLastChanceShutdownNotification = p::register_shutdown;
    IoUnregisterShutdownNotification = p::unregister_shutdown;
    IoRegisterDriverReinitialization = p::register_reinitialize;
    IoRegisterBootDriverReinitialization = p::register_reinitialize;
    IoAllocateDriverObjectExtension = p::allocate_extension;
    IoGetDriverObjectExtension = p::extension;
    IoAllocateErrorLogEntry = p::zero;
    IoWriteErrorLogEntry = p::nothing;
    IoFreeErrorLogEntry = p::nothing;
    IoGetStackLimits = p::stack_limits;
    IoGetRemainingStackSize = p::remaining_stack;
    IoIsWdmVersionAvailable = p::is_wdm_version;

    // Those that a bus has found, and what they use.
    IoGetDeviceProperty = pnp::property;
    IoOpenDeviceRegistryKey = pnp::open_key;
    IoRegisterDeviceInterface = pnp::register_interface;
    IoOpenDeviceInterfaceRegistryKey = pnp::open_interface_key;
    IoSetDeviceInterfaceState = pnp::set_interface;
    IoInvalidateDeviceRelations = pnp::invalidate_relations;
    IoReportTargetDeviceChangeAsynchronous = pnp::report_change;
    IoInvalidateDeviceState = p::nothing;
    IoWMIRegistrationControl = p::zero;
    PoRequestPowerIrp = pnp::request_power;
    PoSetPowerState = pnp::set_power_state;
    PoCallDriver = io::call_driver;
    PoStartNextPowerIrp = p::nothing;
    PoRegisterDeviceForIdleDetection = p::zero;
    IoConnectInterrupt = interrupts::connect_old;
    IoConnectInterruptEx = interrupts::connect_new;
    IoDisconnectInterrupt = interrupts::disconnect;
    IoDisconnectInterruptEx = interrupts::disconnect_new;
    KeSynchronizeExecution = interrupts::synchronize_execution;
    KeAcquireInterruptSpinLock = interrupts::acquire_lock;
    KeReleaseInterruptSpinLock = interrupts::release_lock;
    IoGetDmaAdapter = hardware::adapter;
    MmMapIoSpace = hardware::map_io;
    MmMapIoSpaceEx = hardware::map_io_protected;
    MmUnmapIoSpace = hardware::unmap_io;
    MmAllocatePagesForMdlEx = m::allocate_pages;
    MmFreePagesFromMdl = m::free_pages;
    MmAllocateContiguousMemory = hardware::allocate_together;
    MmAllocateContiguousMemorySpecifyCache = hardware::allocate_together_cached;
    MmFreeContiguousMemory = hardware::free_together;
    MmFreeContiguousMemorySpecifyCache = hardware::free_together_cached;

    // Only of windrost: what `ndis.sys` uses to offer a card to the network.
    WindrostAttachNetwork = network::attach;
    WindrostDetachNetwork = network::detach;
    WindrostReceiveNetwork = network::receive;
    WindrostChangeNetworkLink = network::change_link;
    // And what those of the wifi cards do.
    WindrostWifi = wireless::host;
    // And what the drivers of windrost use to offer a disk.
    WindrostAttachDisk = disks::attach;
    WindrostLetGoDisk = disks::let_go;
    WindrostDetachDisk = disks::detach;
    // Or a microphone.
    WindrostAttachMicrophone = microphone::attach;
    WindrostDetachMicrophone = microphone::detach;

    // Files and events by their name.
    ZwCreateFile = f::create_file;
    NtCreateFile = f::create_file;
    ZwOpenFile = f::open_file;
    NtOpenFile = f::open_file;
    ZwReadFile = f::read_file;
    NtReadFile = f::read_file;
    ZwWriteFile = f::write_file;
    NtWriteFile = f::write_file;
    ZwFlushBuffersFile = f::flush_file;
    ZwQueryInformationFile = f::query_file;
    NtQueryInformationFile = f::query_file;
    ZwSetInformationFile = f::set_file;
    NtSetInformationFile = f::set_file;
    ZwDeleteFile = f::delete_file;
    ZwDeviceIoControlFile = f::control_file;
    NtDeviceIoControlFile = f::control_file;
    ZwCreateEvent = f::create_event;
    IoCreateNotificationEvent = f::create_notification;
    ZwOpenEvent = f::open_event;
    ZwSetEvent = f::set_event;
    ZwResetEvent = f::reset_event;
    ZwClearEvent = f::clear_event;
    ZwWaitForSingleObject = f::wait_for_object;
    NtWaitForSingleObject = f::wait_for_object;
    ZwLoadDriver = f::load_driver;
    ZwUnloadDriver = f::unload_driver;

    // Registry.
    ZwOpenKey = r::open_key;
    ZwOpenKeyEx = r::open_key_ex;
    ZwCreateKey = r::create_key;
    ZwQueryKey = r::query_key;
    ZwEnumerateKey = r::enumerate_key;
    ZwQueryValueKey = r::query_value;
    ZwEnumerateValueKey = r::enumerate_value;
    ZwSetValueKey = r::set_value;
    ZwDeleteValueKey = r::delete_value;
    ZwDeleteKey = r::delete_key;
    ZwFlushKey = r::flush_key;
    RtlQueryRegistryValues = r::query_values;
    RtlQueryRegistryValuesEx = r::query_values;
    RtlWriteRegistryValue = r::write_registry_value;
    RtlDeleteRegistryValue = r::delete_registry_value;
    RtlCheckRegistryKey = r::check_registry_key;
    RtlCreateRegistryKey = r::create_registry_key;

    // Texts.
    RtlInitUnicodeString = s::init_unicode;
    RtlInitAnsiString = s::init_ansi;
    RtlInitString = s::init_ansi;
    RtlCopyUnicodeString = s::copy_unicode;
    RtlAppendUnicodeToString = s::append_wide;
    RtlAppendUnicodeStringToString = s::append_unicode;
    RtlCompareUnicodeString = s::compare_unicode;
    RtlEqualUnicodeString = s::equal_unicode;
    RtlPrefixUnicodeString = s::prefix_unicode;
    RtlUpcaseUnicodeString = s::upcase_unicode;
    RtlDowncaseUnicodeString = s::downcase_unicode;
    RtlUpcaseUnicodeChar = s::upcase_char;
    RtlDowncaseUnicodeChar = s::downcase_char;
    RtlAnsiStringToUnicodeString = s::ansi_to_unicode;
    RtlUnicodeStringToAnsiString = s::unicode_to_ansi;
    RtlFreeUnicodeString = s::free_unicode;
    RtlUnicodeToMultiByteN = s::unicode_to_multi_byte;
    RtlMultiByteToUnicodeN = s::multi_byte_to_unicode;
    RtlUTF8ToUnicodeN = s::utf8_to_unicode;
    RtlUnicodeToUTF8N = s::unicode_to_utf8;
    RtlAnsiCharToUnicodeChar = s::next_char;
    RtlFreeAnsiString = s::free_ansi;
    RtlIntegerToUnicodeString = s::integer_to_unicode;
    RtlInt64ToUnicodeString = s::int64_to_unicode;
    RtlUnicodeStringToInteger = s::unicode_to_integer;
    RtlHashUnicodeString = s::hash_unicode;
    RtlStringFromGUID = s::guid_to_unicode;
    RtlGUIDFromString = s::unicode_to_guid;
    strlen = s::strlen;
    strnlen = s::strnlen;
    strcmp = s::strcmp;
    strncmp = s::strncmp;
    _stricmp = s::stricmp;
    _strlwr = s::strlwr;
    _strupr = s::strupr;
    _strnicmp = s::strnicmp;
    strcpy = s::strcpy;
    strncpy = s::strncpy;
    strcat = s::strcat;
    strncat = s::strncat;
    strchr = s::strchr;
    strrchr = s::strrchr;
    strstr = s::strstr;
    strcpy_s = s::strcpy_s;
    strcat_s = s::strcat_s;
    wcslen = s::wcslen;
    wcsnlen = s::wcsnlen;
    wcscmp = s::wcscmp;
    wcsncmp = s::wcsncmp;
    _wcsicmp = s::wcsicmp;
    _wcsnicmp = s::wcsnicmp;
    wcscpy = s::wcscpy;
    wcsncpy = s::wcsncpy;
    wcscat = s::wcscat;
    wcsncat = s::wcsncat;
    wcschr = s::wcschr;
    wcsrchr = s::wcsrchr;
    wcsstr = s::wcsstr;
    wcscpy_s = s::wcscpy_s;
    wcscat_s = s::wcscat_s;
    tolower = s::tolower;
    toupper = s::toupper;
    towlower = s::towlower;
    towupper = s::towupper;
    isdigit = s::isdigit;
    isxdigit = s::isxdigit;
    isspace = s::isspace;
    isalpha = s::isalpha;
    isalnum = s::isalnum;
    isupper = s::isupper;
    islower = s::islower;
    isprint = s::isprint;
    atoi = s::atoi;
    atol = s::atoi;
    sprintf = s::sprintf;
    swprintf = s::swprintf;
    sprintf_s = s::sprintf_s;
    swprintf_s = s::swprintf_s;
    _snprintf = s::snprintf;
    _snwprintf = s::snwprintf;
    vsprintf = s::vsprintf;
    _vsnprintf = s::vsnprintf;
    _vsnprintf_s = s::vsnprintf_s;
    _vsnwprintf = s::vsnwprintf;
    DbgPrint = s::print;
    DbgPrintEx = s::print_ex;
    vDbgPrintEx = s::vprint_public;
    vDbgPrintExWithPrefix = s::vprint_with_prefix;
    DbgBreakPoint = break_point;

    // Time, processors and versions.
    KeQuerySystemTimePrecise = p::system_time;
    KeQueryInterruptTime = p::interrupt_time;
    KeQueryUnbiasedInterruptTime = p::interrupt_time;
    KeQueryInterruptTimePrecise = p::interrupt_time_precise;
    KeQueryPerformanceCounter = p::performance_counter;
    KeQueryTimeIncrement = p::time_increment;
    KeStallExecutionProcessor = p::stall;
    ExSystemTimeToLocalTime = p::to_local_time;
    ExLocalTimeToSystemTime = p::from_local_time;
    RtlTimeToTimeFields = p::time_to_fields;
    RtlTimeFieldsToTime = p::fields_to_time;
    KeGetCurrentProcessorNumber = p::processor_number;
    KeGetCurrentProcessorNumberEx = p::processor_number_ex;
    KeGetProcessorNumberFromIndex = p::number_from_index;
    KeGetProcessorIndexFromNumber = p::index_from_number;
    KeQueryActiveProcessorCount = p::processor_count;
    KeQueryActiveProcessorCountEx = p::processor_count_ex;
    KeQueryMaximumProcessorCount = p::processor_count_ex;
    KeQueryMaximumProcessorCountEx = p::processor_count_ex;
    KeQueryActiveProcessors = p::processors;
    RtlGetVersion = p::version;
    PsGetVersion = p::old_version;
    RtlIsNtDdiVersionAvailable = p::is_nt_version;
    ExIsProcessorFeaturePresent = p::processor_feature;
    RtlRandom = p::random;
    RtlRandomEx = p::random;
    ExUuidCreate = create_guid;

    // Maps of bits.
    RtlInitializeBitMap = p::bitmap_init;
    RtlClearAllBits = p::bitmap_clear_all;
    RtlSetAllBits = p::bitmap_set_all;
    RtlSetBits = p::bitmap_set;
    RtlClearBits = p::bitmap_clear;
    RtlSetBit = p::bitmap_set_one;
    RtlClearBit = p::bitmap_clear_one;
    RtlTestBit = p::bitmap_test;
    RtlAreBitsSet = p::bitmap_are_set;
    RtlAreBitsClear = p::bitmap_are_clear;
    RtlFindClearBits = p::bitmap_find_clear;
    RtlFindSetBits = p::bitmap_find_set;
    RtlFindClearBitsAndSet = p::bitmap_find_clear_and_set;
    RtlNumberOfSetBits = p::bitmap_count_set;
    RtlNumberOfClearBits = p::bitmap_count_clear;

    // Exceptions and the end of the system.
    __C_specific_handler = seh::c_specific_handler;
    __chkstk = check_stack;
    RtlUnwindEx = seh::unwind;
    RtlCaptureContext = seh::capture;
    ExRaiseStatus = seh::raise_status;
    RtlRaiseStatus = seh::raise_status;
    ExRaiseAccessViolation = raise_access_violation;
    ExRaiseDatatypeMisalignment = raise_misalignment;
    KeBugCheck = p::bug_check;
    KeBugCheckEx = p::bug_check_ex;
    _purecall = p::pure_call;
    KeRegisterBugCheckCallback = p::register_broken;
    KeDeregisterBugCheckCallback = p::unregister_broken;
    KeRegisterBugCheckReasonCallback = p::register_reason;
    KeDeregisterBugCheckReasonCallback = p::unregister_reason;
    RtlAssert = p::assertion_failed;

    // Traces, which nobody listens to.
    EtwRegister = p::register_events;
    WmiTraceMessage = p::trace;
    WmiTraceMessageVa = p::trace;
    EtwUnregister = p::zero;
    EtwSetInformation = p::zero;
    EtwWrite = p::zero;
    EtwWriteEx = p::zero;
    EtwWriteTransfer = p::zero;
    EtwWriteString = p::zero;
    EtwEventEnabled = p::zero;
    EtwProviderEnabled = p::zero;
}
data {
    IoFileObjectType = FILE_TYPE;
    ExEventObjectType = EVENT_TYPE;
    PsThreadType = THREAD_TYPE;
    PsProcessType = PROCESS_TYPE;
    ExSemaphoreObjectType = SEMAPHORE_TYPE;
    CmKeyObjectType = KEY_TYPE;
    MmSectionObjectType = SECTION_TYPE;
    PsInitialSystemProcess = SYSTEM_PROCESS;
    MmHighestUserAddress = HIGHEST_USER_ADDRESS;
    MmUserProbeAddress = PROBE_ADDRESS;
    MmSystemRangeStart = SYSTEM_START;
    KdDebuggerEnabled = DEBUGGER_ENABLED;
    KdDebuggerNotPresent = DEBUGGER_MISSING;
    InitSafeBootMode = SAFE_BOOT;
    KeNumberProcessors = p::PROCESSORS;
    NtBuildNumber = p::BUILD;
}
}
