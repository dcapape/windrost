//! What a driver made with KMDF uses, as the headers that Microsoft publishes say (`wdf*.h`). Each
//! function is asked for by its number in the table that `WdfVersionBind` gives.

#![allow(non_snake_case, reason = "they are the names that they have")]

use core::ffi::c_void;
use core::ptr::{null, null_mut};

pub type Handle = *mut c_void;
pub type Guid = (u32, u16, u16, [u8; 8]);

/// `UNICODE_STRING`.
#[repr(C)]
pub struct Text {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u16,
}

/// A text that ends in a null, of two bytes for each letter.
#[macro_export]
macro_rules! text {
    ($text:literal) => {{
        const TEXT: &[u8] = $text.as_bytes();
        static WIDE: [u16; TEXT.len() + 1] = {
            let mut wide = [0; TEXT.len() + 1];
            let mut at = 0;
            while at < TEXT.len() {
                wide[at] = TEXT[at] as u16;
                at += 1;
            }
            wide
        };
        $crate::wdf::Text {
            length: TEXT.len() as u16 * 2,
            maximum: TEXT.len() as u16 * 2 + 2,
            buffer: WIDE.as_ptr(),
        }
    }};
}

#[repr(C)]
struct BindInfo {
    size: u32,
    component: *const u16,
    version: [u32; 3],
    count: u32,
    table: *mut *const *const c_void,
    module: *const c_void,
}

/// The functions of the version 1.15: what the drivers of today are usually made with.
const COUNT: u32 = 444;

static mut TABLE: *const *const c_void = null();
static mut GLOBALS: Handle = null_mut();
static mut INFO: BindInfo = BindInfo {
    size: size_of::<BindInfo>() as u32,
    component: null(),
    version: [1, 15, 0],
    count: COUNT,
    table: &raw mut TABLE,
    module: null(),
};

#[link(name = "wdfldr.sys", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn WdfVersionBind(driver: Handle, key: *const Text, info: Handle, globals: *mut Handle) -> i32;
    fn WdfVersionUnbind(key: *const Text, info: Handle, globals: Handle) -> i32;
}

/// What goes inside each driver, and starts it.
pub unsafe fn bind(driver: Handle, key: *const Text) -> i32 {
    unsafe {
        INFO.component = text!("KmdfLibrary").buffer;
        WdfVersionBind(driver, key, (&raw mut INFO).cast(), &raw mut GLOBALS)
    }
}

pub unsafe fn unbind(key: *const Text) {
    unsafe { WdfVersionUnbind(key, (&raw mut INFO).cast(), GLOBALS) };
}

macro_rules! functions {
    ($($number:literal $name:ident($($argument:ident: $kind:ty),*) $(-> $result:ty)?;)*) => {
        $(pub unsafe fn $name($($argument: $kind),*) $(-> $result)? {
            unsafe {
                let function: unsafe extern "win64" fn(Handle, $($kind),*) $(-> $result)? =
                    core::mem::transmute(*TABLE.add($number));
                function(GLOBALS, $($argument),*)
            }
        })*
    };
}

functions! {
    6 WdfChildListBeginIteration(list: Handle, iterator: Handle);
    7 WdfChildListRetrieveNextDevice(list: Handle, iterator: Handle, device: *mut Handle, info: *mut RetrieveInfo) -> i32;
    8 WdfChildListEndIteration(list: Handle, iterator: Handle);
    9 WdfChildListAddOrUpdateChildDescriptionAsPresent(list: Handle, id: Handle, address: Handle) -> i32;
    10 WdfChildListUpdateChildDescriptionAsMissing(list: Handle, id: Handle) -> i32;
    21 WdfCommonBufferCreate(enabler: Handle, size: usize, attributes: *const Attributes, buffer: *mut Handle) -> i32;
    22 WdfCommonBufferGetAlignedVirtualAddress(buffer: Handle) -> *mut u8;
    23 WdfCommonBufferGetAlignedLogicalAddress(buffer: Handle) -> u64;
    48 WdfDeviceOpenRegistryKey(device: Handle, which: u32, access: u32, attributes: *const Attributes, key: *mut Handle) -> i32;
    55 WdfDeviceInitSetPnpPowerEventCallbacks(init: Handle, calls: *const PowerCalls);
    71 WdfDeviceInitSetFileObjectConfig(init: Handle, config: *const FileConfig, attributes: *const Attributes);
    75 WdfDeviceCreate(init: *mut Handle, attributes: *const Attributes, device: *mut Handle) -> i32;
    77 WdfDeviceCreateDeviceInterface(device: Handle, class: *const Guid, rest: *const Text) -> i32;
    80 WdfDeviceCreateSymbolicLink(device: Handle, link: *const Text) -> i32;
    81 WdfDeviceQueryProperty(device: Handle, which: u32, size: u32, target: Handle, needed: *mut u32) -> i32;
    94 WdfDmaEnablerCreate(device: Handle, config: *const DmaConfig, attributes: *const Attributes, enabler: *mut Handle) -> i32;
    98 WdfDmaTransactionCreate(enabler: Handle, attributes: *const Attributes, transaction: *mut Handle) -> i32;
    100 WdfDmaTransactionInitializeUsingRequest(transaction: Handle, request: Handle, program: ProgramDma, direction: u32) -> i32;
    101 WdfDmaTransactionExecute(transaction: Handle, context: Handle) -> i32;
    102 WdfDmaTransactionRelease(transaction: Handle) -> i32;
    103 WdfDmaTransactionDmaCompleted(transaction: Handle, status: *mut i32) -> u8;
    106 WdfDmaTransactionGetBytesTransferred(transaction: Handle) -> usize;
    108 WdfDmaTransactionGetRequest(transaction: Handle) -> Handle;
    116 WdfDriverCreate(driver: Handle, key: *const Text, attributes: *const Attributes, config: *const DriverConfig, handle: *mut Handle) -> i32;
    130 WdfFdoInitSetDefaultChildListConfig(init: Handle, config: *const ChildListConfig, attributes: *const Attributes);
    131 WdfFdoQueryForInterface(device: Handle, kind: *const Guid, target: Handle, size: u16, version: u16, data: Handle) -> i32;
    132 WdfFdoGetDefaultChildList(device: Handle) -> Handle;
    139 WdfFileObjectGetDevice(file: Handle) -> Handle;
    141 WdfInterruptCreate(device: Handle, config: *const InterruptConfig, attributes: *const Attributes, interrupt: *mut Handle) -> i32;
    142 WdfInterruptQueueDpcForIsr(interrupt: Handle) -> u8;
    144 WdfInterruptAcquireLock(interrupt: Handle);
    145 WdfInterruptReleaseLock(interrupt: Handle);
    149 WdfInterruptGetInfo(interrupt: Handle, target: *mut InterruptInfo);
    151 WdfInterruptGetDevice(interrupt: Handle) -> Handle;
    152 WdfIoQueueCreate(device: Handle, config: *const QueueConfig, attributes: *const Attributes, queue: *mut Handle) -> i32;
    157 WdfIoQueueGetDevice(queue: Handle) -> Handle;
    158 WdfIoQueueRetrieveNextRequest(queue: Handle, request: *mut Handle) -> i32;
    171 WdfIoTargetStart(target: Handle) -> i32;
    172 WdfIoTargetStop(target: Handle, action: u32);
    194 WdfMemoryGetBuffer(memory: Handle, size: *mut usize) -> *mut u8;
    197 WdfMemoryCopyFromBuffer(memory: Handle, offset: usize, source: *const u8, size: usize) -> i32;
    202 WdfObjectGetTypedContextWorker(object: Handle, kind: *const ContextType) -> Handle;
    208 WdfObjectDelete(object: Handle);
    212 WdfPdoInitAssignDeviceID(init: Handle, text: *const Text) -> i32;
    213 WdfPdoInitAssignInstanceID(init: Handle, text: *const Text) -> i32;
    214 WdfPdoInitAddHardwareID(init: Handle, text: *const Text) -> i32;
    216 WdfPdoInitAddDeviceText(init: Handle, what: *const Text, place: *const Text, language: u32) -> i32;
    217 WdfPdoInitSetDefaultLocale(init: Handle, language: u32);
    218 WdfPdoInitAssignRawDevice(init: Handle, class: *const Guid) -> i32;
    221 WdfPdoGetParent(device: Handle) -> Handle;
    231 WdfRegistryClose(key: Handle);
    240 WdfRegistryQueryULong(key: Handle, name: *const Text, value: *mut u32) -> i32;
    253 WdfRequestSend(request: Handle, target: Handle, options: *const SendOptions) -> u8;
    254 WdfRequestGetStatus(request: Handle) -> i32;
    260 WdfRequestSetCompletionRoutine(request: Handle, call: Completed, context: Handle);
    263 WdfRequestComplete(request: Handle, status: i32);
    265 WdfRequestCompleteWithInformation(request: Handle, status: i32, count: u64);
    268 WdfRequestRetrieveOutputMemory(request: Handle, memory: *mut Handle) -> i32;
    269 WdfRequestRetrieveInputBuffer(request: Handle, minimum: usize, buffer: *mut *mut u8, size: *mut usize) -> i32;
    270 WdfRequestRetrieveOutputBuffer(request: Handle, minimum: usize, buffer: *mut *mut u8, size: *mut usize) -> i32;
    281 WdfRequestForwardToIoQueue(request: Handle, queue: Handle) -> i32;
    304 WdfCmResourceListGetCount(list: Handle) -> u32;
    305 WdfCmResourceListGetDescriptor(list: Handle, at: u32) -> *const Resource;
    315 WdfSpinLockCreate(attributes: *const Attributes, lock: *mut Handle) -> i32;
    316 WdfSpinLockAcquire(lock: Handle);
    317 WdfSpinLockRelease(lock: Handle);
    318 WdfTimerCreate(config: *const TimerConfig, attributes: *const Attributes, timer: *mut Handle) -> i32;
    319 WdfTimerStart(timer: Handle, due: i64) -> u8;
    321 WdfTimerGetParentObject(timer: Handle) -> Handle;
    322 WdfUsbTargetDeviceCreate(device: Handle, attributes: *const Attributes, target: *mut Handle) -> i32;
    323 WdfUsbTargetDeviceRetrieveInformation(target: Handle, information: *mut UsbInformation) -> i32;
    324 WdfUsbTargetDeviceGetDeviceDescriptor(target: Handle, descriptor: *mut u8);
    325 WdfUsbTargetDeviceRetrieveConfigDescriptor(target: Handle, descriptor: *mut u8, size: *mut u16) -> i32;
    326 WdfUsbTargetDeviceQueryString(target: Handle, request: Handle, options: *const SendOptions, text: *mut u16, count: *mut u16, index: u8, language: u16) -> i32;
    330 WdfUsbTargetDeviceSelectConfig(target: Handle, attributes: *const Attributes, how: *mut SelectConfig) -> i32;
    332 WdfUsbTargetDeviceRetrieveCurrentFrameNumber(target: Handle, number: *mut u32) -> i32;
    333 WdfUsbTargetDeviceSendControlTransferSynchronously(target: Handle, request: Handle, options: *const SendOptions, setup: *const [u8; 8], buffer: *const Memory, count: *mut u32) -> i32;
    335 WdfUsbTargetDeviceIsConnectedSynchronous(target: Handle) -> i32;
    336 WdfUsbTargetDeviceResetPortSynchronously(target: Handle) -> i32;
    337 WdfUsbTargetDeviceCyclePortSynchronously(target: Handle) -> i32;
    339 WdfUsbTargetDeviceSendUrbSynchronously(target: Handle, request: Handle, options: *const SendOptions, urb: *mut u8) -> i32;
    342 WdfUsbTargetPipeIsInEndpoint(pipe: Handle) -> u8;
    346 WdfUsbTargetPipeWriteSynchronously(pipe: Handle, request: Handle, options: *const SendOptions, buffer: *const Memory, count: *mut u32) -> i32;
    348 WdfUsbTargetPipeReadSynchronously(pipe: Handle, request: Handle, options: *const SendOptions, buffer: *const Memory, count: *mut u32) -> i32;
    349 WdfUsbTargetPipeFormatRequestForRead(pipe: Handle, request: Handle, memory: Handle, part: Handle) -> i32;
    350 WdfUsbTargetPipeConfigContinuousReader(pipe: Handle, config: *const ReaderConfig) -> i32;
    351 WdfUsbTargetPipeAbortSynchronously(pipe: Handle, request: Handle, options: *const SendOptions) -> i32;
    353 WdfUsbTargetPipeResetSynchronously(pipe: Handle, request: Handle, options: *const SendOptions) -> i32;
    357 WdfUsbInterfaceGetInterfaceNumber(interface: Handle) -> u8;
    360 WdfUsbInterfaceSelectSetting(interface: Handle, attributes: *const Attributes, how: *const SelectSetting) -> i32;
    364 WdfUsbInterfaceGetNumConfiguredPipes(interface: Handle) -> u8;
    365 WdfUsbInterfaceGetConfiguredPipe(interface: Handle, at: u8, information: *mut PipeInformation) -> Handle;
    379 WdfWorkItemCreate(config: *const WorkConfig, attributes: *const Attributes, item: *mut Handle) -> i32;
    380 WdfWorkItemEnqueue(item: Handle);
    381 WdfWorkItemGetParentObject(item: Handle) -> Handle;
    393 WdfRequestMarkCancelableEx(request: Handle, call: Call) -> i32;
}

pub type Call = unsafe extern "win64" fn(Handle);
pub type Ask = unsafe extern "win64" fn(Handle) -> i32;
pub type WithState = unsafe extern "win64" fn(Handle, u32) -> i32;
pub type ProgramDma = unsafe extern "win64" fn(Handle, Handle, Handle, u32, *const Pieces) -> u8;

/// `WDF_OBJECT_CONTEXT_TYPE_INFO`.
#[repr(C)]
pub struct ContextType {
    pub size: u32,
    pub name: *const u8,
    pub length: usize,
    pub unique: *const Self,
    pub evaluate: usize,
}

// SAFETY: it does not change.
unsafe impl Sync for ContextType {}

/// `WDF_OBJECT_ATTRIBUTES`.
#[repr(C)]
pub struct Attributes {
    pub size: u32,
    pub cleanup: Option<Call>,
    pub destroy: Option<Call>,
    pub level: u32,
    pub scope: u32,
    pub parent: Handle,
    pub context_size: usize,
    pub context: *const ContextType,
}

impl Attributes {
    /// With the level and the scope of its parent.
    pub fn new(parent: Handle, context: *const ContextType) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            cleanup: None,
            destroy: None,
            level: 1,
            scope: 1,
            parent,
            context_size: 0,
            context,
        }
    }
}

/// `WDF_CHILD_LIST_CONFIG`.
#[repr(C)]
pub struct ChildListConfig {
    pub size: u32,
    pub id_size: u32,
    pub address_size: u32,
    pub create: unsafe extern "win64" fn(Handle, Handle, Handle) -> i32,
    pub others: [usize; 9],
}

/// `WDF_CHILD_RETRIEVE_INFO`.
#[repr(C)]
pub struct RetrieveInfo {
    pub size: u32,
    pub id: Handle,
    pub address: Handle,
    pub status: u32,
    pub compare: usize,
}

/// `WDF_DRIVER_CONFIG`.
#[repr(C)]
pub struct DriverConfig {
    pub size: u32,
    pub add: Option<unsafe extern "win64" fn(Handle, Handle) -> i32>,
    pub unload: Option<Call>,
    pub flags: u32,
    pub tag: u32,
}

/// `WDF_PNPPOWER_EVENT_CALLBACKS`, as it is in 1.15.
#[repr(C)]
#[derive(Default)]
pub struct PowerCalls {
    pub size: u32,
    pub enter: Option<WithState>,
    pub enter_after_interrupts: Option<WithState>,
    pub exit: Option<WithState>,
    pub exit_before_interrupts: Option<WithState>,
    pub prepare: Option<unsafe extern "win64" fn(Handle, Handle, Handle) -> i32>,
    pub release: Option<unsafe extern "win64" fn(Handle, Handle) -> i32>,
    pub own_io_cleanup: Option<Call>,
    pub own_io_flush: Option<Call>,
    pub own_io_init: Option<Ask>,
    pub own_io_suspend: Option<Ask>,
    pub own_io_restart: Option<Ask>,
    pub others: [usize; 6],
}

/// `WDF_FILEOBJECT_CONFIG`.
#[repr(C)]
pub struct FileConfig {
    pub size: u32,
    pub create: Option<unsafe extern "win64" fn(Handle, Handle, Handle)>,
    pub close: Option<Call>,
    pub cleanup: Option<Call>,
    pub forwards: u32,
    pub class: u32,
}

/// `WDF_IO_QUEUE_CONFIG`.
#[repr(C)]
pub struct QueueConfig {
    pub size: u32,
    pub dispatch: u32,
    pub is_managed: u32,
    pub allows_empty: u8,
    pub is_default: u8,
    pub any: usize,
    pub read: usize,
    pub write: usize,
    pub control: Option<unsafe extern "win64" fn(Handle, Handle, usize, usize, u32)>,
    pub internal_control: usize,
    pub stop: Option<unsafe extern "win64" fn(Handle, Handle, u32)>,
    pub resume: usize,
    pub cancelled: usize,
    pub limit: u32,
    pub driver: Handle,
}

/// `WDF_INTERRUPT_CONFIG`.
#[repr(C)]
pub struct InterruptConfig {
    pub size: u32,
    pub lock: Handle,
    pub is_shared: u32,
    pub saves_float: u8,
    pub takes_turns: u8,
    pub service: unsafe extern "win64" fn(Handle, u32) -> u8,
    pub dpc: unsafe extern "win64" fn(Handle, Handle),
    pub enable: unsafe extern "win64" fn(Handle, Handle) -> i32,
    pub disable: unsafe extern "win64" fn(Handle, Handle) -> i32,
    pub others: [usize; 6],
}

/// `WDF_INTERRUPT_INFO`.
#[repr(C)]
#[derive(Default)]
pub struct InterruptInfo {
    pub size: u32,
    pub reserved: u64,
    pub processors: u64,
    pub other: u32,
    pub message: u32,
    pub vector: u32,
    pub irql: u8,
    pub mode: u32,
    pub polarity: u32,
    pub is_message: u8,
    pub sharing: u8,
    pub group: u16,
}

/// `WDF_DMA_ENABLER_CONFIG`.
#[repr(C)]
pub struct DmaConfig {
    pub size: u32,
    pub profile: u32,
    pub maximum: usize,
    pub calls: [usize; 6],
    pub others: [u32; 3],
}

/// `WDF_TIMER_CONFIG`.
#[repr(C)]
pub struct TimerConfig {
    pub size: u32,
    pub call: Call,
    pub period: u32,
    pub takes_turns: u8,
    pub tolerable: u32,
    pub is_exact: u64,
}

/// `WDF_WORKITEM_CONFIG`.
#[repr(C)]
pub struct WorkConfig {
    pub size: u32,
    pub call: Call,
    pub takes_turns: u8,
}

pub type Completed = unsafe extern "win64" fn(Handle, Handle, *const Completion, Handle);

/// `WDF_REQUEST_SEND_OPTIONS`.
#[repr(C)]
pub struct SendOptions {
    pub size: u32,
    pub flags: u32,
    pub timeout: i64,
}

/// `WDF_REQUEST_COMPLETION_PARAMS`, of a request of USB.
#[repr(C)]
pub struct Completion {
    pub size: u32,
    pub kind: u32,
    pub status: i32,
    pub information: u64,
    pub usb: *const UsbCompletion,
}

/// `WDF_USB_REQUEST_COMPLETION_PARAMS`, of reading.
#[repr(C)]
pub struct UsbCompletion {
    pub status: u32,
    pub kind: u32,
    pub memory: Handle,
    pub length: usize,
    pub offset: usize,
}

/// `WDF_MEMORY_DESCRIPTOR`, of a buffer.
#[repr(C)]
pub struct Memory {
    pub kind: u32,
    pub buffer: *mut u8,
    pub size: u32,
}

impl Memory {
    pub fn new(buffer: *mut u8, size: usize) -> Self {
        Self {
            kind: 1,
            buffer,
            size: size as u32,
        }
    }
}

/// `WDF_USB_DEVICE_INFORMATION`.
#[repr(C)]
#[derive(Default)]
pub struct UsbInformation {
    pub size: u32,
    pub version: [u32; 2],
    pub able: u32,
    pub traits: u32,
}

/// `WDF_USB_DEVICE_SELECT_CONFIG_PARAMS`, of only one interface.
#[repr(C)]
pub struct SelectConfig {
    pub size: u32,
    pub kind: u32,
    pub pipes: u8,
    pub interface: Handle,
    pub other: u64,
}

/// `WDF_USB_INTERFACE_SELECT_SETTING_PARAMS`.
#[repr(C)]
pub struct SelectSetting {
    pub size: u32,
    pub kind: u32,
    pub setting: u64,
}

/// `WDF_USB_PIPE_INFORMATION`.
#[repr(C)]
#[derive(Default)]
pub struct PipeInformation {
    pub size: u32,
    pub packet: u32,
    pub address: u8,
    pub interval: u8,
    pub setting: u8,
    pub kind: u32,
    pub maximum: u32,
}

/// `WDF_USB_CONTINUOUS_READER_CONFIG`.
#[repr(C)]
pub struct ReaderConfig {
    pub size: u32,
    pub length: usize,
    pub head: usize,
    pub tail: usize,
    pub count: u8,
    pub attributes: *const Attributes,
    pub read: unsafe extern "win64" fn(Handle, Handle, usize, Handle),
    pub context: Handle,
    pub failed: Option<unsafe extern "win64" fn(Handle, i32, u32) -> u8>,
}

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Resource {
    pub kind: u8,
    pub sharing: u8,
    pub flags: u16,
    pub first: u64,
    pub second: u64,
}

/// `SCATTER_GATHER_LIST`, and one of its pieces.
#[repr(C)]
pub struct Pieces {
    pub count: u32,
    pub reserved: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Piece {
    pub place: u64,
    pub size: u32,
    pub reserved: u64,
}
