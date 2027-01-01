//! The structures that the drivers and the kernel share, as `wdm.h` and `ntddk.h` document them. The
//! drivers have the places of the fields inside: they cannot change.

use comun::nt::{Status, UnicodeString};
use core::mem::offset_of;

/// `LIST_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ListEntry {
    pub next: *mut ListEntry,
    pub previous: *mut ListEntry,
}

impl ListEntry {
    pub const NONE: Self = Self {
        next: core::ptr::null_mut(),
        previous: core::ptr::null_mut(),
    };

    /// # Safety
    /// `head` must be valid.
    pub unsafe fn init(head: *mut Self) {
        unsafe {
            (*head).next = head;
            (*head).previous = head;
        }
    }

    /// # Safety
    /// As in `init`.
    pub unsafe fn is_empty(head: *mut Self) -> bool {
        unsafe { (*head).next == head }
    }

    /// # Safety
    /// The list must be well formed, and `entry`, outside of it.
    pub unsafe fn insert_after(place: *mut Self, entry: *mut Self) {
        unsafe {
            let next = (*place).next;
            *entry = Self {
                next,
                previous: place,
            };
            (*next).previous = entry;
            (*place).next = entry;
        }
    }

    /// # Safety
    /// `entry` must be in a list.
    pub unsafe fn remove(entry: *mut Self) {
        unsafe {
            let Self { next, previous } = *entry;
            (*previous).next = next;
            (*next).previous = previous;
        }
    }

    /// Takes the first one, or null.
    ///
    /// # Safety
    /// The list must be well formed.
    pub unsafe fn remove_first(head: *mut Self) -> *mut Self {
        unsafe {
            if Self::is_empty(head) {
                return core::ptr::null_mut();
            }
            let first = (*head).next;
            Self::remove(first);
            first
        }
    }
}

pub type Unload = unsafe extern "win64" fn(*mut DriverObject);
pub type Dispatch = unsafe extern "win64" fn(*mut DeviceObject, *mut Irp) -> Status;
pub type AddDevice = unsafe extern "win64" fn(*mut DriverObject, *mut DeviceObject) -> Status;
pub type StartIo = unsafe extern "win64" fn(*mut DeviceObject, *mut Irp);
pub type Cancel = StartIo;
pub type Completion = unsafe extern "win64" fn(*mut DeviceObject, *mut Irp, u64) -> Status;
pub type Deferred = unsafe extern "win64" fn(*mut Dpc, u64, u64, u64);

/// The main functions (`IRP_MJ_...`).
pub mod major {
    pub const CREATE: u8 = 0;
    pub const CLOSE: u8 = 2;
    pub const READ: u8 = 3;
    pub const WRITE: u8 = 4;
    pub const QUERY_INFORMATION: u8 = 5;
    pub const SET_INFORMATION: u8 = 6;
    pub const FLUSH: u8 = 9;
    pub const DEVICE_CONTROL: u8 = 14;
    pub const INTERNAL_DEVICE_CONTROL: u8 = 15;
    pub const SHUTDOWN: u8 = 16;
    pub const CLEANUP: u8 = 18;
    pub const POWER: u8 = 22;
    pub const SYSTEM_CONTROL: u8 = 23;
    pub const PNP: u8 = 27;
    pub const COUNT: usize = 28;
}

/// `DRIVER_OBJECT`.
#[repr(C)]
pub struct DriverObject {
    pub kind: i16,
    pub size: i16,
    pub device: *mut DeviceObject,
    pub flags: u32,
    pub start: u64,
    pub image_size: u32,
    pub section: u64,
    pub extension: *mut DriverExtension,
    pub name: UnicodeString,
    pub hardware: *const UnicodeString,
    pub fast_io: u64,
    pub init: u64,
    pub start_io: Option<StartIo>,
    pub unload: Option<Unload>,
    pub major: [Option<Dispatch>; major::COUNT],
}

impl DriverObject {
    pub const TYPE: i16 = 4;
}

/// `DRIVER_EXTENSION`.
#[repr(C)]
pub struct DriverExtension {
    pub driver: *mut DriverObject,
    pub add_device: Option<AddDevice>,
    pub count: u32,
    pub key: UnicodeString,
}

/// `DEVICE_OBJECT`.
#[repr(C)]
pub struct DeviceObject {
    pub kind: i16,
    pub size: u16,
    pub references: i32,
    pub driver: *mut DriverObject,
    pub next: *mut DeviceObject,
    pub attached: *mut DeviceObject,
    pub current_irp: *mut Irp,
    pub timer: u64,
    pub flags: u32,
    pub characteristics: u32,
    pub vpb: u64,
    pub extension: u64,
    pub device_type: u32,
    pub stack_size: i8,
    pub queue: [u64; 9],
    pub alignment: u32,
    pub device_queue: DeviceQueue,
    pub dpc: Dpc,
    pub active_threads: u32,
    pub security: u64,
    pub lock: [u64; 3],
    pub sector_size: u16,
    pub spare: u16,
    pub object_extension: *mut DeviceExtension,
    pub reserved: u64,
}

impl DeviceObject {
    pub const TYPE: i16 = 3;
    pub const BUFFERED_IO: u32 = 4;
    pub const EXCLUSIVE: u32 = 8;
    pub const DIRECT_IO: u32 = 0x10;
    pub const INITIALIZING: u32 = 0x80;
    /// It is the one that a bus has found.
    pub const FROM_BUS: u32 = 0x1000;
}

/// What only the kernel knows of a device (`DEVOBJ_EXTENSION`, which is not documented).
#[repr(C)]
pub struct DeviceExtension {
    pub kind: i16,
    pub size: u16,
    pub device: *mut DeviceObject,
    /// The one that it is attached to.
    pub below: *mut DeviceObject,
    /// It has been deleted while something used it.
    pub is_deleted: bool,
}

/// `KDEVICE_QUEUE`.
#[repr(C)]
pub struct DeviceQueue {
    pub kind: i16,
    pub size: i16,
    pub entries: ListEntry,
    pub lock: u64,
    pub is_busy: u8,
}

/// `KDEVICE_QUEUE_ENTRY`.
#[repr(C)]
pub struct DeviceQueueEntry {
    pub link: ListEntry,
    pub key: u32,
    pub is_inserted: u8,
}

/// `IO_STATUS_BLOCK`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct IoStatusBlock {
    pub status: Status,
    pub reserved: u32,
    pub information: u64,
}

/// `IRP`.
#[repr(C)]
pub struct Irp {
    pub kind: i16,
    pub size: u16,
    pub mdl: *mut Mdl,
    pub flags: u32,
    pub system_buffer: u64,
    pub thread_link: ListEntry,
    pub io_status: IoStatusBlock,
    pub requestor_mode: u8,
    pub pending_returned: u8,
    pub stack_count: i8,
    pub current_location: i8,
    pub cancel: u8,
    pub cancel_irql: u8,
    pub apc_environment: i8,
    pub allocation: u8,
    pub user_iosb: *mut IoStatusBlock,
    pub user_event: *mut Header,
    pub overlay: [u64; 2],
    pub cancel_routine: Option<Cancel>,
    pub user_buffer: u64,
    pub driver_context: [u64; 4],
    pub thread: u64,
    pub auxiliary: u64,
    pub link: ListEntry,
    pub stack: *mut StackLocation,
    pub file: *mut FileObject,
    pub tail: u64,
}

impl Irp {
    pub const TYPE: i16 = 6;
}

/// `IO_STACK_LOCATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct StackLocation {
    pub major: u8,
    pub minor: u8,
    pub flags: u8,
    pub control: u8,
    pub parameters: [u64; 4],
    pub device: *mut DeviceObject,
    pub file: *mut FileObject,
    pub completion: Option<Completion>,
    pub context: u64,
}

impl StackLocation {
    pub const PENDING: u8 = 1;
    pub const INVOKE_ON_CANCEL: u8 = 0x20;
    pub const INVOKE_ON_SUCCESS: u8 = 0x40;
    pub const INVOKE_ON_ERROR: u8 = 0x80;
}

/// `FILE_OBJECT`.
#[repr(C)]
pub struct FileObject {
    pub kind: i16,
    pub size: i16,
    pub device: *mut DeviceObject,
    pub vpb: u64,
    pub context: [u64; 2],
    pub section: u64,
    pub cache: u64,
    pub final_status: Status,
    pub related: *mut FileObject,
    pub lock_operation: u8,
    pub delete_pending: u8,
    pub read_access: u8,
    pub write_access: u8,
    pub delete_access: u8,
    pub shared: [u8; 3],
    pub flags: u32,
    pub name: UnicodeString,
    pub position: i64,
    pub waiters: u32,
    pub busy: u32,
    pub last_lock: u64,
    pub lock: Header,
    pub event: Header,
    pub completion: u64,
    pub irp_lock: u64,
    pub irps: ListEntry,
    pub extension: u64,
}

impl FileObject {
    pub const TYPE: i16 = 5;
    pub const SYNCHRONOUS: u32 = 2;
}

/// `MDL`. After it, the number of the frame of each page.
#[repr(C)]
pub struct Mdl {
    pub next: *mut Mdl,
    pub size: i16,
    pub flags: i16,
    pub process: u64,
    pub mapped: u64,
    pub start: u64,
    pub byte_count: u32,
    pub byte_offset: u32,
}

impl Mdl {
    pub const MAPPED: i16 = 1;
    pub const LOCKED: i16 = 2;
    pub const NONPAGED_POOL: i16 = 4;
    pub const PARTIAL: i16 = 0x10;
    pub const PARTIAL_MAPPED: i16 = 0x20;
    pub const WRITE: i16 = 0x80;
}

/// `DISPATCHER_HEADER`, which everything that can be waited for starts with. It is also a whole
/// `KEVENT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Header {
    pub kind: u8,
    pub absolute: u8,
    pub size: u8,
    pub inserted: u8,
    pub signaled: i32,
    pub waiters: ListEntry,
}

/// The types of `Header`.
pub mod waitable {
    pub const NOTIFICATION_EVENT: u8 = 0;
    pub const SYNCHRONIZATION_EVENT: u8 = 1;
    pub const MUTANT: u8 = 2;
    pub const SEMAPHORE: u8 = 5;
    pub const THREAD: u8 = 6;
    pub const NOTIFICATION_TIMER: u8 = 8;
    pub const SYNCHRONIZATION_TIMER: u8 = 9;
}

/// `KSEMAPHORE`.
#[repr(C)]
pub struct Semaphore {
    pub header: Header,
    pub limit: i32,
}

/// `KMUTANT`.
#[repr(C)]
pub struct Mutant {
    pub header: Header,
    pub link: ListEntry,
    pub owner: u64,
    pub abandoned: u8,
    pub apc_disable: u8,
}

/// `KTIMER`.
#[repr(C)]
pub struct Timer {
    pub header: Header,
    pub due: u64,
    pub link: ListEntry,
    pub dpc: *mut Dpc,
    pub processor: u32,
    pub period: u32,
}

/// `KDPC`.
#[repr(C)]
pub struct Dpc {
    pub kind: u8,
    pub importance: u8,
    pub processor: u16,
    pub link: ListEntry,
    pub routine: Option<Deferred>,
    pub context: u64,
    pub arguments: [u64; 2],
    /// Not zero while it is in the queue.
    pub data: u64,
}

/// `FAST_MUTEX`.
#[repr(C)]
pub struct FastMutex {
    pub count: i32,
    pub owner: u64,
    pub contention: u32,
    pub event: Header,
    pub irql: u32,
}

/// `WORK_QUEUE_ITEM`.
#[repr(C)]
pub struct WorkItem {
    pub link: ListEntry,
    pub routine: Option<unsafe extern "win64" fn(u64)>,
    pub parameter: u64,
}

/// `KLOCK_QUEUE_HANDLE`.
#[repr(C)]
pub struct LockHandle {
    pub next: u64,
    pub lock: *mut u64,
    pub irql: u8,
}

/// `ERESOURCE`: 104 bytes, which only the kernel uses.
#[repr(C)]
pub struct Resource {
    pub link: ListEntry,
    /// How many times whoever has it for itself has taken it, and who.
    pub exclusive: u32,
    pub shared: u32,
    pub owner: u64,
    /// Those that wait for it for themselves: the others let them go first.
    pub waiting: u32,
    pub reserved: [u32; 17],
}

/// `GENERAL_LOOKASIDE`. It asks for 64 bytes of alignment, but in the extension of a device there are
/// only 16.
#[repr(C)]
pub struct Lookaside {
    pub list: [u64; 2],
    pub depth: u16,
    pub maximum: u16,
    pub total_allocates: u32,
    pub allocate_misses: u32,
    pub total_frees: u32,
    pub free_misses: u32,
    pub kind: u32,
    pub tag: u32,
    pub size: u32,
    pub allocate: u64,
    pub free: u64,
    pub link: ListEntry,
    pub last: [u32; 2],
    pub future: [u32; 2],
    pub padding: [u64; 4],
}

macro_rules! places {
    ($($kind:ty: $size:literal $(, $field:ident = $at:literal)*;)*) => { $(
        const _: () = assert!(size_of::<$kind>() == $size);
        $( const _: () = assert!(offset_of!($kind, $field) == $at); )*
    )* };
}

places! {
    DriverObject: 336, device = 8, extension = 48, unload = 104, major = 112;
    DriverExtension: 40, key = 24;
    DeviceObject: 328, flags = 48, extension = 64, stack_size = 76, queue = 80, alignment = 152,
        device_queue = 160, dpc = 200, active_threads = 264, security = 272, lock = 280,
        sector_size = 304, object_extension = 312;
    Irp: 208, mdl = 8, system_buffer = 24, thread_link = 32, io_status = 48, requestor_mode = 64,
        cancel = 68, allocation = 71, user_iosb = 72, user_event = 80, overlay = 88,
        cancel_routine = 104, user_buffer = 112, driver_context = 120, thread = 152, link = 168,
        stack = 184, file = 192;
    StackLocation: 72, parameters = 8, device = 40, file = 48, completion = 56, context = 64;
    FileObject: 216, device = 8, context = 24, final_status = 56, related = 64, read_access = 74,
        flags = 80, name = 88, position = 104, lock = 128, event = 152;
    Mdl: 48, flags = 10, process = 16, mapped = 24, start = 32, byte_count = 40, byte_offset = 44;
    Header: 24;
    Semaphore: 32, limit = 24;
    Mutant: 56, owner = 40, abandoned = 48;
    Timer: 64, due = 24, dpc = 48, period = 60;
    Dpc: 64, processor = 2, link = 8, routine = 24, context = 32, arguments = 40, data = 56;
    FastMutex: 56, owner = 8, contention = 16, event = 24, irql = 48;
    WorkItem: 32, routine = 16;
    LockHandle: 24, lock = 8, irql = 16;
    DeviceQueue: 40, entries = 8, lock = 24;
    DeviceQueueEntry: 24, key = 16, is_inserted = 20;
    Resource: 104;
    Lookaside: 128, depth = 16, total_allocates = 20, kind = 36, tag = 40, size = 44, allocate = 48,
        free = 56;
}

/// A text of those that the drivers use. Units that are not of a character become `U+FFFD`.
///
/// # Safety
/// It must be null or valid.
pub unsafe fn text(string: *const UnicodeString) -> alloc::string::String {
    // SAFETY: the caller guarantees it.
    let units = unsafe { units(string) };
    char::decode_utf16(units.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// # Safety
/// As in `text`, for as long as the result lasts.
pub unsafe fn units<'a>(string: *const UnicodeString) -> &'a [u16] {
    unsafe {
        if string.is_null() || (*string).buffer.is_null() {
            return &[];
        }
        core::slice::from_raw_parts((*string).buffer, (*string).length as usize / 2)
    }
}
