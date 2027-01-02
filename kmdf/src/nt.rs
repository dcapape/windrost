//! What the kernel offers to the drivers, as `wdm.h` documents it. Only what is used here.

#![allow(non_snake_case, reason = "they are the names that they have")]

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;

pub const SUCCESS: i32 = 0;
pub const TIMEOUT: i32 = 0x102;
pub const PENDING: i32 = 0x103;
pub const OBJECT_NAME_EXISTS: i32 = 0x4000_0000;
pub const BUFFER_OVERFLOW: i32 = 0x8000_0005_u32 as i32;
pub const NO_MORE_ENTRIES: i32 = 0x8000_001A_u32 as i32;
pub const UNSUCCESSFUL: i32 = 0xC000_0001_u32 as i32;
pub const INVALID_PARAMETER: i32 = 0xC000_000D_u32 as i32;
pub const NO_SUCH_DEVICE: i32 = 0xC000_000E_u32 as i32;
pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010_u32 as i32;
pub const MORE_PROCESSING_REQUIRED: i32 = 0xC000_0016_u32 as i32;
pub const BUFFER_TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
pub const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024_u32 as i32;
pub const OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034_u32 as i32;
pub const INSUFFICIENT_RESOURCES: i32 = 0xC000_009A_u32 as i32;
pub const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;
pub const CANCELLED: i32 = 0xC000_0120_u32 as i32;
pub const INVALID_DEVICE_STATE: i32 = 0xC000_0184_u32 as i32;
pub const INVALID_BUFFER_SIZE: i32 = 0xC000_0206_u32 as i32;
pub const NOT_FOUND: i32 = 0xC000_0225_u32 as i32;
pub const POWER_STATE_INVALID: i32 = 0xC000_02D3_u32 as i32;
/// Those of the framework.
pub const WDF_BUSY: i32 = 0xC020_0204_u32 as i32;
pub const WDF_PAUSED: i32 = 0xC020_0203_u32 as i32;
pub const WDF_PARENT_NOT_SPECIFIED: i32 = 0xC020_0212_u32 as i32;
pub const WDF_REQUEST_ALREADY_PENDING: i32 = 0xC020_0207_u32 as i32;

/// `NonPagedPoolNx`.
pub const NON_PAGED: u32 = 512;

pub fn is_good(status: i32) -> bool {
    status >= 0
}

pub type Result<T = ()> = core::result::Result<T, i32>;

pub fn check(status: i32) -> Result {
    if is_good(status) { Ok(()) } else { Err(status) }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    /// In bytes.
    pub length: u16,
    pub maximum: u16,
    pub buffer: *mut u16,
}

impl UnicodeString {
    pub const NONE: Self = Self {
        length: 0,
        maximum: 0,
        buffer: null_mut(),
    };

    /// That of a text that ends in a null.
    pub fn of(text: &[u16]) -> Self {
        let size = (text.len() * 2) as u16;
        Self {
            length: size - 2,
            maximum: size,
            buffer: text.as_ptr().cast_mut(),
        }
    }

    pub unsafe fn units<'a>(text: *const Self) -> &'a [u16] {
        if text.is_null() || (*text).buffer.is_null() {
            return &[];
        }
        core::slice::from_raw_parts((*text).buffer, usize::from((*text).length) / 2)
    }

    /// Its units, and a null.
    pub unsafe fn copy(text: *const Self) -> alloc::vec::Vec<u16> {
        let mut units = Self::units(text).to_vec();
        units.push(0);
        units
    }
}

pub type Guid = [u32; 4];
pub type Dispatch = unsafe extern "win64" fn(*mut Device, *mut Irp) -> i32;
pub type Cancel = unsafe extern "win64" fn(*mut Device, *mut Irp);
pub type Deferred = unsafe extern "win64" fn(*mut Dpc, *mut c_void, *mut c_void, *mut c_void);
pub type Completion = unsafe extern "win64" fn(*mut Device, *mut Irp, *mut c_void) -> i32;

pub mod major {
    pub const CREATE: u8 = 0;
    pub const CLOSE: u8 = 2;
    pub const READ: u8 = 3;
    pub const WRITE: u8 = 4;
    pub const CONTROL: u8 = 14;
    pub const INTERNAL_CONTROL: u8 = 15;
    pub const SHUTDOWN: u8 = 16;
    pub const CLEANUP: u8 = 18;
    pub const POWER: u8 = 22;
    pub const PNP: u8 = 27;
    pub const COUNT: usize = 28;
}

#[repr(C)]
pub struct Driver {
    pub kind: i16,
    pub size: i16,
    pub device: *mut Device,
    pub flags: u32,
    pub start: u64,
    pub image_size: u32,
    pub section: u64,
    pub extension: *mut DriverExtension,
    pub name: UnicodeString,
    pub hardware: *const UnicodeString,
    pub fast_io: u64,
    pub init: u64,
    pub start_io: u64,
    pub unload: Option<unsafe extern "win64" fn(*mut Driver)>,
    pub major: [Option<Dispatch>; major::COUNT],
}

#[repr(C)]
pub struct DriverExtension {
    pub driver: *mut Driver,
    pub add_device: Option<unsafe extern "win64" fn(*mut Driver, *mut Device) -> i32>,
    pub count: u32,
    pub key: UnicodeString,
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
    pub device_type: u32,
    pub stack_size: i8,
    pub queue: [u64; 9],
    pub alignment: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ListEntry {
    pub next: *mut ListEntry,
    pub previous: *mut ListEntry,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoStatus {
    pub status: i32,
    pub information: u64,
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

impl Mdl {
    /// `MmGetMdlVirtualAddress`.
    pub unsafe fn address(mdl: *const Self) -> *mut u8 {
        (*mdl).start.add((*mdl).byte_offset as usize)
    }

    /// `MmGetSystemAddressForMdlSafe`.
    pub unsafe fn system_address(mdl: *mut Self) -> *mut u8 {
        const MAPPED: i16 = 1;
        const NON_PAGED_POOL: i16 = 4;
        const NORMAL_PRIORITY: u32 = 16;
        const NO_EXECUTE: u32 = 0x4000_0000;
        const CACHED: u32 = 1;
        if (*mdl).flags & (MAPPED | NON_PAGED_POOL) != 0 {
            return (*mdl).mapped;
        }
        MmMapLockedPagesSpecifyCache(mdl, 0, CACHED, 0, 0, NORMAL_PRIORITY | NO_EXECUTE)
    }
}

#[repr(C)]
pub struct Irp {
    pub kind: i16,
    pub size: u16,
    pub mdl: *mut Mdl,
    pub flags: u32,
    pub system_buffer: *mut u8,
    pub thread_link: ListEntry,
    pub io: IoStatus,
    pub mode: u8,
    pub pending_returned: u8,
    pub stack_count: i8,
    pub location: i8,
    pub cancel: u8,
    pub cancel_irql: u8,
    pub others: [u8; 2],
    pub user_iosb: u64,
    pub user_event: u64,
    pub overlay: [u64; 2],
    pub cancel_routine: Option<Cancel>,
    pub user_buffer: *mut u8,
    pub driver_context: [*mut c_void; 4],
    pub thread: u64,
    pub auxiliary: u64,
    pub link: ListEntry,
    pub stack: *mut Stack,
    pub file: *mut File,
}

impl Irp {
    /// `IoSetCancelRoutine`: the one that it had.
    pub unsafe fn set_cancel(irp: *mut Self, routine: Option<Cancel>) -> Option<Cancel> {
        let place = (&raw mut (*irp).cancel_routine).cast::<*mut c_void>();
        let place = core::sync::atomic::AtomicPtr::from_ptr(place);
        let new = routine.map_or(null_mut(), |routine| routine as *mut c_void);
        let old = place.swap(new, core::sync::atomic::Ordering::SeqCst);
        // A null is `None`.
        core::mem::transmute::<*mut c_void, Option<Cancel>>(old)
    }

    pub unsafe fn is_cancelled(irp: *const Self) -> bool {
        (&raw const (*irp).cancel).read_volatile() != 0
    }

    /// `IoSkipCurrentIrpStackLocation`.
    pub unsafe fn skip(irp: *mut Self) {
        (*irp).location += 1;
        (*irp).stack = (*irp).stack.add(1);
    }

    /// `IoSetNextIrpStackLocation`.
    pub unsafe fn unskip(irp: *mut Self) {
        (*irp).location -= 1;
        (*irp).stack = (*irp).stack.sub(1);
    }

    /// `IoCopyCurrentIrpStackLocationToNext`.
    pub unsafe fn copy_to_next(irp: *mut Self) {
        let current = (*irp).stack;
        let next = current.sub(1);
        next.copy_from_nonoverlapping(current, 1);
        (*next).control = 0;
        (*next).completion = None;
    }

    /// `IoSetCompletionRoutine`, whatever happens.
    pub unsafe fn when_done(irp: *mut Self, routine: Completion, context: *mut c_void) {
        const ALWAYS: u8 = 0xE0;
        let next = (*irp).stack.sub(1);
        (*next).completion = Some(routine);
        (*next).context = context;
        (*next).control = ALWAYS;
    }

    /// `IoMarkIrpPending`.
    pub unsafe fn mark_pending(irp: *mut Self) {
        (*(*irp).stack).control |= 1;
    }

    pub unsafe fn finish(irp: *mut Self, status: i32, information: u64) -> i32 {
        (*irp).io = IoStatus {
            status,
            information,
        };
        IofCompleteRequest(irp, 0);
        status
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stack {
    pub major: u8,
    pub minor: u8,
    pub flags: u8,
    pub control: u8,
    pub parameters: [u64; 4],
    pub device: *mut Device,
    pub file: *mut File,
    pub completion: Option<Completion>,
    pub context: *mut c_void,
}

/// `FILE_OBJECT`, up to its name.
#[repr(C)]
pub struct File {
    pub kind: i16,
    pub size: i16,
    pub device: *mut Device,
    pub others: [u64; 7],
    pub access: [u8; 8],
    pub flags: u32,
    pub name: UnicodeString,
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Stack>() == 72);
    assert!(offset_of!(Irp, io) == 48 && offset_of!(Irp, cancel_irql) == 69);
    assert!(offset_of!(Irp, cancel_routine) == 104 && offset_of!(Irp, driver_context) == 120);
    assert!(offset_of!(Irp, stack) == 184 && offset_of!(Irp, file) == 192);
    assert!(offset_of!(File, flags) == 80 && offset_of!(File, name) == 88);
    assert!(offset_of!(Device, stack_size) == 76 && offset_of!(Device, alignment) == 152);
    assert!(offset_of!(Driver, major) == 112);
};

#[repr(C)]
pub struct Event([u64; 3]);

impl Event {
    /// It has to be in its place before `prepare`.
    pub const NEW: Self = Self([0; 3]);

    /// One that stays on once it is set (`NotificationEvent`).
    pub unsafe fn prepare(event: *mut Self) {
        KeInitializeEvent(event, 0, 0);
    }

    pub unsafe fn set(event: *mut Self) {
        KeSetEvent(event, 0, 0);
    }

    pub unsafe fn wait(event: *mut Self, timeout: Option<i64>) -> i32 {
        let timeout = timeout
            .as_ref()
            .map_or(core::ptr::null(), core::ptr::from_ref);
        KeWaitForSingleObject(event.cast(), 0, 0, 0, timeout)
    }
}

#[repr(C)]
pub struct Timer([u64; 8]);

impl Timer {
    pub const NEW: Self = Self([0; 8]);
}

#[repr(C)]
pub struct Dpc([u64; 8]);

impl Dpc {
    pub const NEW: Self = Self([0; 8]);
}

#[repr(C)]
pub struct WorkItem {
    pub link: ListEntry,
    pub routine: Option<unsafe extern "win64" fn(*mut c_void)>,
    pub parameter: *mut c_void,
}

#[repr(C)]
pub struct Attributes {
    pub size: u32,
    pub root: u64,
    pub name: *const UnicodeString,
    pub flags: u32,
    pub security: u64,
    pub quality: u64,
}

impl Attributes {
    pub fn new(root: u64, name: *const UnicodeString) -> Self {
        const KERNEL_AND_ANY_CASE: u32 = 0x240;
        Self {
            size: size_of::<Self>() as u32,
            root,
            name,
            flags: KERNEL_AND_ANY_CASE,
            security: 0,
            quality: 0,
        }
    }
}

/// `IO_CONNECT_INTERRUPT_PARAMETERS`, of the version that has everything.
#[repr(C)]
pub struct Connect {
    pub version: u32,
    pub device: *mut Device,
    pub result: *mut u64,
    pub service: unsafe extern "win64" fn(u64, *mut c_void) -> u8,
    pub context: *mut c_void,
    pub lock: *mut u64,
    pub synchronize_level: u8,
    pub saves_float: u8,
    pub is_shared: u8,
    pub vector: u32,
    pub level: u8,
    pub mode: u32,
    pub affinity: u64,
}

#[repr(C)]
pub struct Disconnect {
    pub version: u32,
    pub interrupt: u64,
}

/// `DEVICE_DESCRIPTION`.
#[repr(C)]
#[derive(Default)]
pub struct Description {
    pub version: u32,
    pub is_master: u8,
    pub scatters: u8,
    pub rest: [u8; 2],
    pub is_32_bit: u8,
    pub others: [u8; 2],
    pub is_64_bit: u8,
    pub bus: u32,
    pub channel: u32,
    pub interface: u32,
    pub width: u32,
    pub speed: u32,
    pub maximum: u32,
    pub port: u32,
}

#[repr(C)]
pub struct Adapter {
    version: u16,
    size: u16,
    pub operations: *const Operations,
}

pub type Scattered = unsafe extern "win64" fn(*mut Device, *mut Irp, *mut Pieces, *mut c_void);

/// `DMA_OPERATIONS`.
#[repr(C)]
pub struct Operations {
    size: u32,
    pub put: unsafe extern "win64" fn(*mut Adapter),
    pub allocate: unsafe extern "win64" fn(*mut Adapter, u32, *mut u64, u8) -> *mut u8,
    pub free: unsafe extern "win64" fn(*mut Adapter, u32, u64, *mut u8, u8),
    others: [u64; 7],
    pub scatter: unsafe extern "win64" fn(
        *mut Adapter,
        *mut Device,
        *mut Mdl,
        *mut u8,
        u32,
        Scattered,
        *mut c_void,
        u8,
    ) -> i32,
    pub gather: unsafe extern "win64" fn(*mut Adapter, *mut Pieces, u8),
}

/// `SCATTER_GATHER_LIST`, without its pieces.
#[repr(C)]
pub struct Pieces {
    pub count: u32,
    pub reserved: u64,
}

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn KeBugCheckEx(code: u32, a: u64, b: u64, c: u64, d: u64);
    pub fn ExAllocatePoolWithTag(kind: u32, size: usize, tag: u32) -> *mut u8;
    pub fn ExFreePoolWithTag(block: *mut u8, tag: u32);
    pub fn ExQueueWorkItem(item: *mut WorkItem, queue: u32);
    pub fn IoCreateDevice(
        driver: *mut Driver,
        extension: u32,
        name: *const UnicodeString,
        kind: u32,
        characteristics: u32,
        exclusive: u8,
        device: *mut *mut Device,
    ) -> i32;
    pub fn IoDeleteDevice(device: *mut Device);
    pub fn IoAttachDeviceToDeviceStack(source: *mut Device, target: *mut Device) -> *mut Device;
    pub fn IoDetachDevice(target: *mut Device);
    pub fn IoCreateSymbolicLink(link: *const UnicodeString, target: *const UnicodeString) -> i32;
    pub fn IoDeleteSymbolicLink(link: *const UnicodeString) -> i32;
    pub fn IoRegisterDeviceInterface(
        device: *mut Device,
        class: *const Guid,
        rest: *const UnicodeString,
        name: *mut UnicodeString,
    ) -> i32;
    pub fn IoSetDeviceInterfaceState(name: *const UnicodeString, on: u8) -> i32;
    pub fn IoRegisterShutdownNotification(device: *mut Device) -> i32;
    pub fn IoUnregisterShutdownNotification(device: *mut Device);
    pub fn IoInvalidateDeviceRelations(device: *mut Device, kind: u32);
    pub fn IoGetDeviceProperty(
        device: *mut Device,
        property: u32,
        size: u32,
        target: *mut c_void,
        needed: *mut u32,
    ) -> i32;
    pub fn IoOpenDeviceRegistryKey(
        device: *mut Device,
        which: u32,
        access: u32,
        handle: *mut u64,
    ) -> i32;
    pub fn IoGetDeviceObjectPointer(
        name: *const UnicodeString,
        access: u32,
        file: *mut *mut File,
        device: *mut *mut Device,
    ) -> i32;
    pub fn IoGetRequestorProcessId(irp: *mut Irp) -> u32;
    pub fn IoIs32bitProcess(irp: *mut Irp) -> u8;
    pub fn IoAllocateIrp(stack_size: i8, quota: u8) -> *mut Irp;
    pub fn IoFreeIrp(irp: *mut Irp);
    pub fn IoReuseIrp(irp: *mut Irp, status: i32);
    pub fn IofCompleteRequest(irp: *mut Irp, boost: i8);
    pub fn IofCallDriver(device: *mut Device, irp: *mut Irp) -> i32;
    pub fn IoCancelIrp(irp: *mut Irp) -> u8;
    pub fn IoReleaseCancelSpinLock(irql: u8);
    pub fn IoBuildSynchronousFsdRequest(
        major: u32,
        device: *mut Device,
        buffer: *mut c_void,
        size: u32,
        offset: *const i64,
        event: *mut Event,
        status: *mut IoStatus,
    ) -> *mut Irp;
    pub fn IoAllocateMdl(
        address: *mut u8,
        size: u32,
        secondary: u8,
        quota: u8,
        irp: *mut Irp,
    ) -> *mut Mdl;
    pub fn IoFreeMdl(mdl: *mut Mdl);
    pub fn IoGetDmaAdapter(
        device: *mut Device,
        description: *const Description,
        registers: *mut u32,
    ) -> *mut Adapter;
    pub fn IoConnectInterruptEx(parameters: *mut Connect) -> i32;
    pub fn IoDisconnectInterruptEx(parameters: *mut Disconnect);
    pub fn KeAcquireInterruptSpinLock(interrupt: u64) -> u8;
    pub fn KeReleaseInterruptSpinLock(interrupt: u64, irql: u8);
    pub fn MmBuildMdlForNonPagedPool(mdl: *mut Mdl);
    pub fn MmUnlockPages(mdl: *mut Mdl);
    pub fn MmMapLockedPagesSpecifyCache(
        mdl: *mut Mdl,
        mode: u8,
        cache: u32,
        address: u64,
        bug_check: u32,
        priority: u32,
    ) -> *mut u8;
    fn MmProbeAndLockPages(mdl: *mut Mdl, mode: u8, operation: u32);
    pub fn ObfReferenceObject(object: *mut c_void) -> i64;
    pub fn ObfDereferenceObject(object: *mut c_void) -> i64;
    pub fn PoStartNextPowerIrp(irp: *mut Irp);
    pub fn PoCallDriver(device: *mut Device, irp: *mut Irp) -> i32;
    pub fn RtlFreeUnicodeString(text: *mut UnicodeString);
    pub fn KeGetCurrentIrql() -> u8;
    pub fn KfRaiseIrql(irql: u8) -> u8;
    pub fn KeLowerIrql(irql: u8);
    pub fn KeGetCurrentThread() -> u64;
    pub fn KeAcquireSpinLockRaiseToDpc(lock: *mut u64) -> u8;
    pub fn KeReleaseSpinLock(lock: *mut u64, irql: u8);
    pub fn KeEnterCriticalRegion();
    pub fn KeLeaveCriticalRegion();
    pub fn KeInitializeEvent(event: *mut Event, kind: u32, signaled: u8);
    pub fn KeSetEvent(event: *mut Event, increment: i32, wait: u8) -> i32;
    pub fn KeWaitForSingleObject(
        object: *mut c_void,
        reason: u32,
        mode: u8,
        alertable: u8,
        timeout: *const i64,
    ) -> i32;
    pub fn KeInitializeTimer(timer: *mut Timer);
    pub fn KeSetTimerEx(timer: *mut Timer, due: i64, period: i32, dpc: *mut Dpc) -> u8;
    pub fn KeCancelTimer(timer: *mut Timer) -> u8;
    pub fn KeInitializeDpc(dpc: *mut Dpc, routine: Deferred, context: *mut c_void);
    pub fn KeInsertQueueDpc(dpc: *mut Dpc, one: *mut c_void, two: *mut c_void) -> u8;
    pub fn KeRemoveQueueDpc(dpc: *mut Dpc) -> u8;
    pub fn KeFlushQueuedDpcs();
    pub fn ZwClose(handle: u64) -> i32;
    pub fn ZwOpenKey(handle: *mut u64, access: u32, attributes: *const Attributes) -> i32;
    pub fn ZwCreateKey(
        handle: *mut u64,
        access: u32,
        attributes: *const Attributes,
        index: u32,
        class: *const UnicodeString,
        options: u32,
        disposition: *mut u32,
    ) -> i32;
    pub fn ZwDeleteKey(handle: u64) -> i32;
    pub fn ZwQueryValueKey(
        handle: u64,
        name: *const UnicodeString,
        class: u32,
        target: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    pub fn ZwSetValueKey(
        handle: u64,
        name: *const UnicodeString,
        index: u32,
        kind: u32,
        data: *const c_void,
        size: u32,
    ) -> i32;
    pub fn ZwDeleteValueKey(handle: u64, name: *const UnicodeString) -> i32;
    fn __C_specific_handler();
}

// Those with any number of arguments are of the C convention, which here is the same one.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn DbgPrint(text: *const c_char, ...) -> i32;
    // What the compiler uses on its own.
    fn memcpy(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memmove(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memset(target: *mut c_void, byte: i32, size: usize) -> *mut c_void;
    fn memcmp(one: *const c_void, other: *const c_void, size: usize) -> i32;
    fn strlen(text: *const c_char) -> usize;
}

type Copier = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void;
type Fill = unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void;
type Compare = unsafe extern "C" fn(*const c_void, *const c_void, usize) -> i32;

/// So that the linker finds them.
#[used]
static USED: (Copier, Copier, Fill, Compare) = (memcpy, memmove, memset, memcmp);

#[used]
static LENGTH: unsafe extern "C" fn(*const c_char) -> usize = strlen;

#[used]
static HANDLER: unsafe extern "win64" fn() = __C_specific_handler;

// `__try { MmProbeAndLockPages(...); return 0; } __except (1) { return GetExceptionCode(); }`. Rust
// does not have it: the table that the compiler of C would make is written here.
core::arch::global_asm!(
    ".globl lock_pages_guarded",
    ".def lock_pages_guarded; .scl 2; .type 32; .endef",
    ".seh_proc lock_pages_guarded",
    "lock_pages_guarded:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    ".Llock_start:",
    "call {lock}",
    "nop",
    ".Llock_end:",
    "xor eax, eax",
    ".Llock_leave:",
    "add rsp, 40",
    "ret",
    // The code of the exception comes in `rax`.
    ".Llock_failed:",
    "jmp .Llock_leave",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long .Llock_start@IMGREL, .Llock_end@IMGREL, 1, .Llock_failed@IMGREL",
    ".text",
    ".seh_endproc",
    lock = sym MmProbeAndLockPages,
);

unsafe extern "win64" {
    /// `MmProbeAndLockPages`, with its exception as the result.
    pub fn lock_pages_guarded(mdl: *mut Mdl, mode: u8, operation: u32) -> i32;
}
