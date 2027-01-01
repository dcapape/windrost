//! The structures of NDIS 6, as the documentation of Microsoft describes them.

use crate::nt::*;
use core::ffi::c_void;

/// Our version, which is that of Windows 10 22H2: 6.83.
pub const VERSION: (u8, u8) = (6, 83);

pub mod status {
    pub const FAILURE: i32 = crate::nt::UNSUCCESSFUL;
    pub const RESOURCES: i32 = crate::nt::INSUFFICIENT_RESOURCES;
    pub const BAD_VERSION: i32 = 0xC001_0004_u32 as i32;
    pub const BAD_CHARACTERISTICS: i32 = 0xC001_0005_u32 as i32;
    pub const LINK_STATE: u32 = 0x4001_0017;
    pub const MEDIA_CONNECT: u32 = 0x4001_000B;
    pub const MEDIA_DISCONNECT: u32 = 0x4001_000C;
}

/// The kinds of `NDIS_OBJECT_HEADER`.
pub mod kind {
    pub const DEFAULT: u8 = 0x80;
    pub const INIT: u8 = 0x81;
    pub const DEVICE: u8 = 0x85;
    pub const DRIVER: u8 = 0x8A;
    pub const PNP: u8 = 0x92;
    pub const PROTOCOL: u8 = 0x95;
    pub const OID: u8 = 0x96;
    pub const REGISTRATION: u8 = 0x9E;
    pub const GENERAL: u8 = 0x9F;
    pub const ADD_DEVICE: u8 = 0xA4;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Header {
    pub kind: u8,
    pub revision: u8,
    pub size: u16,
}

impl Header {
    pub const fn of<T>(kind: u8, revision: u8) -> Self {
        Self {
            kind,
            revision,
            size: size_of::<T>() as u16,
        }
    }
}

/// The part that is there of one that may be of an older version: the rest is zeros.
///
/// # Safety
///
/// `T` can be all zeros.
pub unsafe fn read<T: Copy>(from: *const T) -> T {
    let mut target = core::mem::zeroed::<T>();
    let size = usize::from((*from.cast::<Header>()).size).min(size_of::<T>());
    let place = (&raw mut target).cast::<u8>();
    place.copy_from_nonoverlapping(from.cast(), size);
    target
}

/// A context of the driver, which here is only carried.
pub type Context = *mut c_void;

/// `NDIS_MINIPORT_DRIVER_CHARACTERISTICS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Characteristics {
    pub header: Header,
    pub version: [u8; 2],
    pub driver_version: [u8; 2],
    pub flags: u32,
    pub set_options: Option<unsafe extern "win64" fn(*mut c_void, Context) -> i32>,
    pub initialize: Option<unsafe extern "win64" fn(*mut c_void, Context, *mut Init) -> i32>,
    pub halt: Option<unsafe extern "win64" fn(Context, u32)>,
    pub unload: Option<unsafe extern "win64" fn(*mut Driver)>,
    pub pause: Option<unsafe extern "win64" fn(Context, *mut Pause) -> i32>,
    pub restart: Option<unsafe extern "win64" fn(Context, *mut Restart) -> i32>,
    pub request: Option<unsafe extern "win64" fn(Context, *mut Oid) -> i32>,
    pub send: Option<unsafe extern "win64" fn(Context, *mut List, u32, u32)>,
    pub give_back: Option<unsafe extern "win64" fn(Context, *mut List, u32)>,
    pub cancel_send: Option<unsafe extern "win64" fn(Context, *mut c_void)>,
    pub is_hung: Option<unsafe extern "win64" fn(Context) -> u8>,
    pub reset: Option<unsafe extern "win64" fn(Context, *mut u8) -> i32>,
    pub event: Option<unsafe extern "win64" fn(Context, *mut PnpEvent)>,
    pub shutdown: Option<unsafe extern "win64" fn(Context, u32)>,
    pub cancel_request: Option<unsafe extern "win64" fn(Context, *mut c_void)>,
}

/// `NDIS_MINIPORT_PNP_CHARACTERISTICS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PnpCharacteristics {
    pub header: Header,
    pub add: Option<unsafe extern "win64" fn(*mut c_void, Context) -> i32>,
    pub remove: Option<unsafe extern "win64" fn(Context)>,
    pub filter: Option<unsafe extern "win64" fn(Context, *mut Irp) -> i32>,
    pub start: Option<unsafe extern "win64" fn(Context, *mut Irp) -> i32>,
    pub flags: u32,
}

/// `NDIS_MINIPORT_INIT_PARAMETERS`.
#[repr(C)]
pub struct Init {
    pub header: Header,
    pub flags: u32,
    pub resources: *const u32,
    pub instance: Context,
    pub add_context: Context,
    pub index: u32,
    pub luid: u64,
    pub ports: u64,
    pub pci: u64,
}

/// `NDIS_MINIPORT_ADAPTER_REGISTRATION_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Registration {
    pub header: Header,
    pub context: Context,
    pub flags: u32,
    pub hang_seconds: u32,
    pub bus: u32,
}

/// `NDIS_MINIPORT_ADD_DEVICE_REGISTRATION_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AddAttributes {
    pub header: Header,
    pub context: Context,
    pub flags: u32,
}

/// `NDIS_MINIPORT_ADAPTER_GENERAL_ATTRIBUTES`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct General {
    pub header: Header,
    pub flags: u32,
    pub medium: u32,
    pub physical_medium: u32,
    pub mtu: u32,
    pub speeds: [u64; 4],
    pub connected: u32,
    pub duplex: u32,
    pub lookahead: u32,
    pub power: u64,
    pub options: u32,
    pub filters: u32,
    pub multicast: u32,
    pub address_length: u16,
    pub permanent: [u8; 32],
    pub current: [u8; 32],
    pub scale: u64,
    pub access: u32,
    pub direction: u32,
    pub connection: u32,
    pub kind: u16,
    pub has_connector: u8,
    pub statistics: u32,
    pub pause: u32,
    pub data_room: u32,
    pub context_room: u32,
}

/// `NDIS_MINIPORT_PAUSE_PARAMETERS`.
#[repr(C)]
pub struct Pause {
    pub header: Header,
    pub flags: u32,
    pub reason: u32,
}

/// `NDIS_MINIPORT_RESTART_PARAMETERS`.
#[repr(C)]
pub struct Restart {
    pub header: Header,
    pub attributes: u64,
    pub flags: u32,
}

/// `NET_DEVICE_PNP_EVENT`.
#[repr(C)]
pub struct PnpEvent {
    pub header: Header,
    pub port: u32,
    pub event: u32,
    pub data: *mut c_void,
    pub size: u32,
    pub reserved: [u8; 16],
}

/// `NDIS_OID_REQUEST`, with room for what the following versions add.
#[repr(C)]
pub struct Oid {
    pub header: Header,
    pub kind: u32,
    pub port: u32,
    pub timeout: u32,
    pub id: u64,
    pub handle: *mut c_void,
    pub oid: u32,
    pub buffer: *mut c_void,
    pub length: u32,
    /// Written or read, and then needed.
    pub done: u32,
    pub needed: u32,
    pub others: [u32; 3],
    /// From here on, it is of NDIS and of the driver.
    pub reserved: [u64; 20],
    pub rest: [u64; 24],
}

/// `NDIS_STATUS_INDICATION`.
#[repr(C)]
pub struct Indication {
    pub header: Header,
    pub source: *mut c_void,
    pub port: u32,
    pub code: u32,
    pub flags: u32,
    pub destination: *mut c_void,
    pub id: u64,
    pub buffer: *const c_void,
    pub size: u32,
    pub guid: Guid,
    pub reserved: [u64; 4],
}

/// `NDIS_MINIPORT_INTERRUPT_CHARACTERISTICS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InterruptCharacteristics {
    pub header: Header,
    pub service: Option<unsafe extern "win64" fn(Context, *mut u8, *mut u32) -> u8>,
    pub dpc: Option<unsafe extern "win64" fn(Context, Context, *mut Throttle, *mut c_void)>,
    pub disable: Option<unsafe extern "win64" fn(Context)>,
    pub enable: Option<unsafe extern "win64" fn(Context)>,
    pub wants_messages: u8,
    pub synchronizes_messages: u8,
    pub message_service: Option<unsafe extern "win64" fn(Context, u32, *mut u8, *mut u32) -> u8>,
    pub message_dpc:
        Option<unsafe extern "win64" fn(Context, u32, Context, *mut Throttle, *mut c_void)>,
    pub message_changes: [u64; 2],
    /// What it has been given.
    pub given: u32,
    pub table: u64,
}

/// `NDIS_MSIX_CONFIG_PARAMETERS`.
#[repr(C)]
pub struct TableChange {
    pub header: Header,
    pub operation: u32,
    pub entry: u32,
    pub message: u32,
}

/// `NDIS_RECEIVE_THROTTLE_PARAMETERS`.
#[repr(C)]
pub struct Throttle {
    pub maximum: u32,
    pub is_more: u8,
}

/// `NDIS_SG_DMA_DESCRIPTION`.
#[repr(C)]
pub struct DmaDescription {
    pub header: Header,
    pub flags: u32,
    pub maximum: u32,
    pub process: Option<Scattered>,
    pub shared: Option<unsafe extern "win64" fn(Context, *mut u8, *const u64, u32, Context)>,
    pub list_size: u32,
}

/// `NDIS_CONFIGURATION_OBJECT`.
#[repr(C)]
pub struct ConfigurationObject {
    pub header: Header,
    pub handle: *mut c_void,
    pub flags: u32,
}

/// `NDIS_TIMER_CHARACTERISTICS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TimerCharacteristics {
    pub header: Header,
    pub tag: u32,
    pub routine: Option<unsafe extern "win64" fn(*mut c_void, Context, *mut c_void, *mut c_void)>,
    pub context: Context,
}

/// `NDIS_DEVICE_OBJECT_ATTRIBUTES`.
#[repr(C)]
pub struct DeviceAttributes {
    pub header: Header,
    pub name: *const UnicodeString,
    pub link: *const UnicodeString,
    pub major: *const [Option<Dispatch>; major::COUNT],
    pub extension: u32,
}

/// Up to the name, `NDIS_PROTOCOL_DRIVER_CHARACTERISTICS`.
#[repr(C)]
pub struct Protocol {
    pub header: Header,
    pub version: [u8; 2],
    pub driver_version: [u8; 2],
    pub flags: u32,
    pub name: UnicodeString,
}

/// `NET_BUFFER_LIST_POOL_PARAMETERS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PoolParameters {
    pub header: Header,
    pub protocol: u8,
    pub has_buffer: u8,
    pub context_size: u16,
    pub tag: u32,
    pub data_size: u32,
}

/// `NET_BUFFER_POOL_PARAMETERS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BufferPoolParameters {
    pub header: Header,
    pub tag: u32,
    pub data_size: u32,
}

/// What the lists carry besides the frames: `NetBufferListInfo`. Those that there are now fit.
pub const INFORMATION: usize = 64;

/// `NET_BUFFER_LIST`.
#[repr(C, align(16))]
pub struct List {
    pub next: *mut List,
    pub first: *mut Buffer,
    pub context: *mut ListContext,
    pub parent: *mut List,
    pub pool: *mut c_void,
    pub alignment: u64,
    pub ndis: [u64; 2],
    pub protocol: [u64; 4],
    pub miniport: [u64; 2],
    pub scratch: u64,
    pub source: *mut c_void,
    pub nbl_flags: u32,
    pub children: i32,
    pub flags: u32,
    pub status: i32,
    pub information: [u64; INFORMATION],
}

/// `NET_BUFFER`.
#[repr(C, align(16))]
pub struct Buffer {
    pub next: *mut Buffer,
    pub current: *mut Mdl,
    pub current_offset: u32,
    pub length: u64,
    pub chain: *mut Mdl,
    pub offset: u32,
    pub alignment: u32,
    pub checksum_bias: u16,
    pub reserved: u16,
    pub pool: *mut c_void,
    pub ndis: [u64; 2],
    pub protocol: [u64; 6],
    pub miniport: [u64; 4],
    pub place: u64,
    pub shared: u64,
}

/// `NET_BUFFER_LIST_CONTEXT`, before its data.
#[repr(C, align(16))]
pub struct ListContext {
    pub next: *mut ListContext,
    pub size: u16,
    /// What is left free, which is at the start.
    pub offset: u16,
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Characteristics>() == 136);
    assert!(size_of::<Init>() == 64 && offset_of!(Init, luid) == 40);
    assert!(offset_of!(Registration, bus) == 24);
    assert!(offset_of!(General, speeds) == 24 && offset_of!(General, options) == 80);
    assert!(offset_of!(General, permanent) == 94 && offset_of!(General, current) == 126);
    assert!(offset_of!(General, scale) == 160 && offset_of!(General, has_connector) == 182);
    assert!(offset_of!(Oid, oid) == 32 && offset_of!(Oid, length) == 48);
    assert!(offset_of!(Oid, reserved) == 72);
    assert!(size_of::<Indication>() == 112 && offset_of!(Indication, code) == 20);
    assert!(size_of::<InterruptCharacteristics>() == 96);
    assert!(offset_of!(DmaDescription, list_size) == 32);
    assert!(offset_of!(DeviceAttributes, extension) == 32);
    assert!(offset_of!(Protocol, name) == 16);
    assert!(size_of::<PoolParameters>() == 16);
    assert!(offset_of!(List, ndis) == 48 && offset_of!(List, miniport) == 96);
    assert!(offset_of!(List, source) == 120 && offset_of!(List, information) == 144);
    assert!(offset_of!(Buffer, length) == 24 && offset_of!(Buffer, checksum_bias) == 48);
    assert!(offset_of!(Buffer, miniport) == 128 && offset_of!(Buffer, place) == 160);
    assert!(size_of::<ListContext>() == 16);
};
