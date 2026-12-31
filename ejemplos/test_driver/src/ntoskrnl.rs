//! What the kernel offers to the drivers, as `wdm.h` and `ntddk.h` document it.

#![allow(non_snake_case, reason = "they are the names that they have")]

use core::ffi::{c_char, c_void};

pub const SUCCESS: i32 = 0;
pub const PENDING: i32 = 0x103;
pub const BUFFER_OVERFLOW: i32 = 0x8000_0005_u32 as i32;
pub const DEVICE_BUSY: i32 = 0x8000_0011_u32 as i32;
pub const ACCESS_VIOLATION: i32 = 0xC000_0005_u32 as i32;
pub const INVALID_PARAMETER: i32 = 0xC000_000D_u32 as i32;
pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010_u32 as i32;
pub const END_OF_FILE: i32 = 0xC000_0011_u32 as i32;
pub const INSUFFICIENT_RESOURCES: i32 = 0xC000_009A_u32 as i32;
pub const DEVICE_NOT_READY: i32 = 0xC000_00A3_u32 as i32;
pub const TIMEOUT: i32 = 0x102;
pub const CANCELLED: i32 = 0xC000_0120_u32 as i32;

#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *mut u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ListEntry {
    pub next: *mut ListEntry,
    pub previous: *mut ListEntry,
}

impl ListEntry {
    pub const NEW: Self = Self {
        next: core::ptr::null_mut(),
        previous: core::ptr::null_mut(),
    };
}

pub type Dispatch = unsafe extern "win64" fn(*mut Device, *mut Irp) -> i32;
pub type Deferred = unsafe extern "win64" fn(*mut Dpc, u64, u64, u64);

#[repr(C)]
pub struct Driver {
    pub kind: i16,
    pub size: i16,
    pub device: *mut Device,
    pub flags: u32,
    pub start: u64,
    pub image_size: u32,
    pub section: u64,
    pub extension: u64,
    pub name: UnicodeString,
    pub hardware: *const UnicodeString,
    pub fast_io: u64,
    pub init: u64,
    pub start_io: u64,
    pub unload: Option<unsafe extern "win64" fn(*mut Driver)>,
    pub major: [Option<Dispatch>; 28],
}

#[repr(C)]
pub struct Device {
    pub kind: i16,
    pub size: u16,
    pub references: i32,
    pub driver: *mut Driver,
    pub next: *mut Device,
    pub attached: *mut Device,
    pub current_irp: *mut Irp,
    pub timer: u64,
    pub flags: u32,
    pub characteristics: u32,
    pub vpb: u64,
    pub extension: *mut c_void,
}

#[repr(C)]
pub struct Mdl {
    pub next: *mut Mdl,
    pub size: i16,
    pub flags: i16,
    pub process: u64,
    pub mapped: *mut u8,
    pub start: *mut u8,
    pub byte_count: u32,
    pub byte_offset: u32,
}

#[repr(C)]
pub struct Irp {
    pub kind: i16,
    pub size: u16,
    pub mdl: *mut Mdl,
    pub flags: u32,
    pub system_buffer: *mut u8,
    pub thread_link: ListEntry,
    pub status: i32,
    pub information: u64,
    pub modes: [u8; 8],
    pub user_iosb: u64,
    pub user_event: u64,
    pub overlay: [u64; 2],
    pub cancel_routine: u64,
    pub user_buffer: *mut u8,
    pub driver_context: [u64; 4],
    pub thread: u64,
    pub auxiliary: u64,
    pub link: ListEntry,
    pub stack: *mut Stack,
}

#[repr(C)]
pub struct Stack {
    pub major: u8,
    pub minor: u8,
    pub flags: u8,
    pub control: u8,
    pub parameters: [u64; 4],
}

#[repr(C)]
pub struct Event(pub [u64; 3]);
#[repr(C)]
pub struct Semaphore(pub [u64; 4]);
#[repr(C)]
pub struct Mutex(pub [u64; 7]);
#[repr(C)]
pub struct Timer(pub [u64; 8]);
#[repr(C)]
pub struct Dpc(pub [u64; 8]);
#[repr(C)]
pub struct Csq(pub [u64; 8]);
#[repr(C)]
pub struct Resource(pub [u64; 13]);
#[repr(C)]
pub struct WorkItem {
    pub link: ListEntry,
    pub routine: Option<unsafe extern "win64" fn(*mut c_void)>,
    pub parameter: *mut c_void,
}

#[repr(C)]
pub struct FastMutex {
    count: i32,
    owner: u64,
    contention: u32,
    event: Event,
    irql: u32,
}

impl FastMutex {
    pub const NEW: Self = Self {
        count: 1,
        owner: 0,
        contention: 0,
        event: Event([0; 3]),
        irql: 0,
    };
}

/// The one of `wdm.h`, which is not a function of the kernel.
pub unsafe fn ExInitializeFastMutex(mutex: *mut FastMutex) {
    unsafe {
        mutex.write(FastMutex::NEW);
        KeInitializeEvent(&raw mut (*mutex).event, 1, 0);
    }
}

#[repr(C)]
pub struct Query {
    pub routine: *const c_void,
    pub flags: u32,
    pub name: *const u16,
    pub context: *mut c_void,
    pub default_type: u32,
    pub default_data: *const c_void,
    pub default_size: u32,
}

#[repr(C)]
pub struct Attributes {
    pub size: u32,
    pub root: u64,
    pub name: *mut UnicodeString,
    pub flags: u32,
    pub security: u64,
    pub quality: u64,
}

impl Attributes {
    pub fn new(name: &mut UnicodeString) -> Self {
        const KERNEL_AND_ANY_CASE: u32 = 0x240;
        Self {
            size: size_of::<Self>() as u32,
            root: 0,
            name,
            flags: KERNEL_AND_ANY_CASE,
            security: 0,
            quality: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct IoStatus {
    pub status: i32,
    pub information: u64,
}

/// A text of UTF-16 with a null, made when compiling.
#[macro_export]
macro_rules! wide {
    ($text:expr) => {{
        const TEXT: &str = $text;
        const UNITS: [u16; TEXT.len() + 1] = {
            let mut units = [0; TEXT.len() + 1];
            let mut index = 0;
            while index < TEXT.len() {
                units[index] = TEXT.as_bytes()[index] as u16;
                index += 1;
            }
            units
        };
        const { &UNITS }
    }};
}

pub fn string(text: &'static [u16]) -> UnicodeString {
    let mut string = UnicodeString {
        length: 0,
        maximum: 0,
        buffer: core::ptr::null_mut(),
    };
    // SAFETY: the text ends in a null.
    unsafe { RtlInitUnicodeString(&mut string, text.as_ptr()) };
    string
}

type CsqChange = unsafe extern "win64" fn(*mut Csq, *mut Irp);

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn KeBugCheckEx(code: u32, a: u64, b: u64, c: u64, d: u64);
    pub fn RtlInitUnicodeString(string: *mut UnicodeString, text: *const u16);
    pub fn RtlQueryRegistryValues(
        relative: u32,
        path: *const u16,
        table: *const Query,
        context: *mut c_void,
        environment: *mut c_void,
    ) -> i32;
    pub fn IoCreateDevice(
        driver: *mut Driver,
        extension: u32,
        name: *mut UnicodeString,
        kind: u32,
        characteristics: u32,
        exclusive: u8,
        device: *mut *mut Device,
    ) -> i32;
    pub fn IoDeleteDevice(device: *mut Device);
    pub fn IoCreateSymbolicLink(link: *mut UnicodeString, target: *mut UnicodeString) -> i32;
    pub fn IoDeleteSymbolicLink(link: *mut UnicodeString) -> i32;
    pub fn IofCompleteRequest(irp: *mut Irp, boost: i8);
    pub fn IofCallDriver(device: *mut Device, irp: *mut Irp) -> i32;
    pub fn IoBuildDeviceIoControlRequest(
        code: u32,
        device: *mut Device,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        internal: u8,
        event: *mut Event,
        status: *mut IoStatus,
    ) -> *mut Irp;
    pub fn IoGetDeviceObjectPointer(
        name: *mut UnicodeString,
        access: u32,
        file: *mut u64,
        device: *mut *mut Device,
    ) -> i32;
    pub fn ObfDereferenceObject(object: u64) -> i64;
    pub fn IoCsqInitialize(
        queue: *mut Csq,
        insert: CsqChange,
        remove: CsqChange,
        peek: unsafe extern "win64" fn(*mut Csq, *mut Irp, *mut c_void) -> *mut Irp,
        acquire: unsafe extern "win64" fn(*mut Csq, *mut u8),
        release: unsafe extern "win64" fn(*mut Csq, u8),
        cancelled: CsqChange,
    ) -> i32;
    pub fn IoCsqInsertIrp(queue: *mut Csq, irp: *mut Irp, context: *mut c_void);
    pub fn IoCsqRemoveNextIrp(queue: *mut Csq, context: *mut c_void) -> *mut Irp;
    pub fn IoAllocateMdl(
        address: *mut u8,
        size: u32,
        secondary: u8,
        quota: u8,
        irp: *mut Irp,
    ) -> *mut Mdl;
    pub fn IoFreeMdl(mdl: *mut Mdl);
    pub fn IoAllocateWorkItem(device: *mut Device) -> *mut c_void;
    pub fn IoFreeWorkItem(work: *mut c_void);
    pub fn IoQueueWorkItem(
        work: *mut c_void,
        routine: unsafe extern "win64" fn(*mut Device, *mut c_void),
        queue: u32,
        context: *mut c_void,
    );
    pub fn MmBuildMdlForNonPagedPool(mdl: *mut Mdl);
    pub fn MmProbeAndLockPages(mdl: *mut Mdl, mode: u8, operation: u32);
    pub fn MmUnlockPages(mdl: *mut Mdl);
    pub fn MmMapLockedPagesSpecifyCache(
        mdl: *mut Mdl,
        mode: u8,
        cache: u32,
        address: u64,
        bug_check: u32,
        priority: u32,
    ) -> *mut u8;
    pub fn MmIsAddressValid(address: *const c_void) -> u8;
    pub fn MmGetSystemRoutineAddress(name: *mut UnicodeString) -> u64;
    pub fn ExAcquireFastMutex(mutex: *mut FastMutex);
    pub fn ExReleaseFastMutex(mutex: *mut FastMutex);
    pub fn ExAllocatePoolWithTag(kind: u32, size: usize, tag: u32) -> *mut u8;
    pub fn ExFreePoolWithTag(block: *mut u8, tag: u32);
    pub fn ExInitializeResourceLite(resource: *mut Resource) -> i32;
    pub fn ExDeleteResourceLite(resource: *mut Resource) -> i32;
    pub fn ExAcquireResourceExclusiveLite(resource: *mut Resource, wait: u8) -> u8;
    pub fn ExAcquireResourceSharedLite(resource: *mut Resource, wait: u8) -> u8;
    pub fn ExReleaseResourceLite(resource: *mut Resource);
    pub fn ExQueueWorkItem(item: *mut WorkItem, queue: u32);
    pub fn KeEnterCriticalRegion();
    pub fn KeLeaveCriticalRegion();
    pub fn KeGetCurrentIrql() -> u8;
    pub fn KeAcquireSpinLockRaiseToDpc(lock: *mut u64) -> u8;
    pub fn KeReleaseSpinLock(lock: *mut u64, irql: u8);
    pub fn KeInitializeEvent(event: *mut Event, kind: u32, signaled: u8);
    pub fn KeSetEvent(event: *mut Event, increment: i32, wait: u8) -> i32;
    pub fn KeResetEvent(event: *mut Event) -> i32;
    pub fn KeReadStateEvent(event: *mut Event) -> i32;
    pub fn KeInitializeSemaphore(semaphore: *mut Semaphore, count: i32, limit: i32);
    pub fn KeReleaseSemaphore(
        semaphore: *mut Semaphore,
        increment: i32,
        adjustment: i32,
        wait: u8,
    ) -> i32;
    pub fn KeInitializeMutex(mutex: *mut Mutex, level: u32);
    pub fn KeReleaseMutex(mutex: *mut Mutex, wait: u8) -> i32;
    pub fn KeWaitForSingleObject(
        object: *mut c_void,
        reason: u32,
        mode: u8,
        alertable: u8,
        timeout: *const i64,
    ) -> i32;
    pub fn KeWaitForMultipleObjects(
        count: u32,
        objects: *const *mut c_void,
        any: u32,
        reason: u32,
        mode: u8,
        alertable: u8,
        timeout: *const i64,
        blocks: *mut c_void,
    ) -> i32;
    pub fn KeDelayExecutionThread(mode: u8, alertable: u8, interval: *const i64) -> i32;
    pub fn KeInitializeTimer(timer: *mut Timer);
    pub fn KeSetTimer(timer: *mut Timer, due: i64, dpc: *mut Dpc) -> u8;
    pub fn KeSetTimerEx(timer: *mut Timer, due: i64, period: i32, dpc: *mut Dpc) -> u8;
    pub fn KeCancelTimer(timer: *mut Timer) -> u8;
    pub fn KeInitializeDpc(dpc: *mut Dpc, routine: Deferred, context: *mut c_void);
    pub fn KeInsertQueueDpc(dpc: *mut Dpc, one: u64, two: u64) -> u8;
    pub fn KeFlushQueuedDpcs();
    pub fn KeQueryInterruptTime() -> u64;
    pub fn PsCreateSystemThread(
        handle: *mut u64,
        access: u32,
        attributes: *mut Attributes,
        process: u64,
        client: *mut c_void,
        start: unsafe extern "win64" fn(*mut c_void),
        context: *mut c_void,
    ) -> i32;
    pub fn PsTerminateSystemThread(status: i32) -> i32;
    pub fn PsGetCurrentProcessId() -> u64;
    pub fn ObReferenceObjectByHandle(
        handle: u64,
        access: u32,
        kind: u64,
        mode: u8,
        object: *mut *mut c_void,
        information: *mut c_void,
    ) -> i32;
    pub fn ZwClose(handle: u64) -> i32;
    pub fn ZwCreateFile(
        handle: *mut u64,
        access: u32,
        attributes: *mut Attributes,
        status: *mut IoStatus,
        allocation: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: *mut c_void,
        extended_size: u32,
    ) -> i32;
    pub fn ZwReadFile(
        handle: u64,
        event: u64,
        routine: u64,
        context: u64,
        status: *mut IoStatus,
        buffer: *mut c_void,
        size: u32,
        offset: *const i64,
        key: *const u32,
    ) -> i32;
    pub fn ZwWriteFile(
        handle: u64,
        event: u64,
        routine: u64,
        context: u64,
        status: *mut IoStatus,
        buffer: *const c_void,
        size: u32,
        offset: *const i64,
        key: *const u32,
    ) -> i32;
    pub fn ZwDeleteFile(attributes: *mut Attributes) -> i32;
    pub fn ZwCreateKey(
        handle: *mut u64,
        access: u32,
        attributes: *mut Attributes,
        index: u32,
        class: *mut UnicodeString,
        options: u32,
        disposition: *mut u32,
    ) -> i32;
    pub fn ZwSetValueKey(
        handle: u64,
        name: *mut UnicodeString,
        index: u32,
        kind: u32,
        data: *const c_void,
        size: u32,
    ) -> i32;
    pub fn ZwQueryValueKey(
        handle: u64,
        name: *mut UnicodeString,
        class: u32,
        target: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    pub fn ZwDeleteKey(handle: u64) -> i32;
    pub fn RtlAppendUnicodeToString(target: *mut UnicodeString, text: *const u16) -> i32;
    pub fn RtlCompareUnicodeString(
        one: *const UnicodeString,
        other: *const UnicodeString,
        any_case: u8,
    ) -> i32;
    pub fn RtlUnicodeStringToInteger(
        string: *const UnicodeString,
        base: u32,
        value: *mut u32,
    ) -> i32;
}

// Those with any number of arguments are of the C convention, which here is the same one.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn DbgPrint(text: *const c_char, ...) -> i32;
    pub fn _snprintf(target: *mut u8, size: usize, text: *const c_char, ...) -> i32;
    // What the compiler uses on its own.
    fn memcpy(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memmove(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memset(target: *mut c_void, byte: i32, size: usize) -> *mut c_void;
    fn memcmp(one: *const c_void, other: *const c_void, size: usize) -> i32;
}

type Copy = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void;
type Fill = unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void;
type Compare = unsafe extern "C" fn(*const c_void, *const c_void, usize) -> i32;

/// So that the linker finds them.
#[used]
static USED: (Copy, Copy, Fill, Compare) = (memcpy, memmove, memset, memcmp);

// What in C is `__try { ProbeForRead(...); ProbeForWrite(...); memcpy(...); } __except (1) { return
// GetExceptionCode(); }`. Rust does not have it: the table that the compiler of C would make is
// written here.
core::arch::global_asm!(
    ".globl copy_guarded",
    ".def copy_guarded; .scl 2; .type 32; .endef",
    ".seh_proc copy_guarded",
    "copy_guarded:",
    "push rsi",
    ".seh_pushreg rsi",
    "push rdi",
    ".seh_pushreg rdi",
    "push rbx",
    ".seh_pushreg rbx",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rbx, r8",
    ".Lcopy_start:",
    "mov rcx, rsi",
    "mov rdx, rbx",
    "mov r8d, 1",
    "call {probe_read}",
    "mov rcx, rdi",
    "mov rdx, rbx",
    "mov r8d, 1",
    "call {probe_write}",
    "mov rcx, rbx",
    "rep movsb",
    "nop",
    ".Lcopy_end:",
    "xor eax, eax",
    ".Lcopy_leave:",
    "add rsp, 32",
    "pop rbx",
    "pop rdi",
    "pop rsi",
    "ret",
    // The code of the exception comes in `rax`.
    ".Lcopy_failed:",
    "jmp .Lcopy_leave",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long .Lcopy_start@IMGREL, .Lcopy_end@IMGREL, 1, .Lcopy_failed@IMGREL",
    ".text",
    ".seh_endproc",
    probe_read = sym ProbeForRead,
    probe_write = sym ProbeForWrite,
);

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn ProbeForRead(address: *const u8, size: usize, alignment: u32);
    fn ProbeForWrite(address: *mut u8, size: usize, alignment: u32);
    fn __C_specific_handler();
}

#[used]
static HANDLER: unsafe extern "win64" fn() = __C_specific_handler;

unsafe extern "win64" {
    /// Copies between two places of the program. If one is not good, it returns the exception.
    pub fn copy_guarded(target: *mut u8, source: *const u8, size: usize) -> i32;
}
