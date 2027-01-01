//! What a driver needs to talk to its card: its registers, its ports, and the configuration of its bus.

use crate::adapter::Adapter;
use crate::kernel::*;
use crate::layout::*;
use crate::nt::*;
use core::ffi::c_void;
use core::ptr::null_mut;

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMMapIoSpace(
    target: *mut *mut u8,
    _: *mut Adapter,
    place: u64,
    size: u32,
) -> i32 {
    const NOT_CACHED: u32 = 0;
    *target = MmMapIoSpace(place, size as usize, NOT_CACHED);
    match (*target).is_null() {
        true => status::RESOURCES,
        false => SUCCESS,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMUnmapIoSpace(_: *mut Adapter, address: *mut u8, size: u32) {
    MmUnmapIoSpace(address, size as usize);
}

/// Ports do not need to be mapped.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRegisterIoPortRange(
    target: *mut u64,
    _: *mut Adapter,
    first: u32,
    _count: u32,
) -> i32 {
    *target = first.into();
    SUCCESS
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisMDeregisterIoPortRange(_: *mut Adapter, _: u32, _: u32, _: u64) {}

type Access = unsafe extern "win64" fn(u64, u32, *mut c_void, u32, u32) -> u32;

/// `BUS_INTERFACE_STANDARD`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bus {
    size: u16,
    version: u16,
    context: u64,
    refer: u64,
    leave: u64,
    translate: u64,
    adapter: u64,
    set: Option<Access>,
    get: Option<Access>,
}

impl Bus {
    pub const NONE: Self = Self {
        size: 0,
        version: 0,
        context: 0,
        refer: 0,
        leave: 0,
        translate: 0,
        adapter: 0,
        set: None,
        get: None,
    };

    pub unsafe fn ask(below: *mut Device) -> Self {
        /// `GUID_BUS_INTERFACE_STANDARD`.
        static KIND: Guid = [0x496B_8280, 0x11D0_6F25, 0x0008_AFBE, 0x2F09_E22B];
        ask_bus(below, &KIND, Self::NONE)
    }
}

type Change = unsafe extern "win64" fn(u64, u32) -> i32;

/// `PCI_MSIX_TABLE_CONFIG_INTERFACE`, without what Microsoft has reserved.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MessageTable {
    size: u16,
    version: u16,
    context: u64,
    refer: u64,
    leave: u64,
    set: Option<unsafe extern "win64" fn(u64, u32, u32) -> i32>,
    mask: Option<Change>,
    unmask: Option<Change>,
}

impl MessageTable {
    pub const NONE: Self = Self {
        size: 0,
        version: 0,
        context: 0,
        refer: 0,
        leave: 0,
        set: None,
        mask: None,
        unmask: None,
    };

    pub unsafe fn ask(below: *mut Device) -> Self {
        /// `GUID_MSIX_TABLE_CONFIG_INTERFACE`.
        static KIND: Guid = [0x1A6A_460B, 0x455D_194F, 0x4CB8_4BB3, 0x2B71_055B];
        ask_bus(below, &KIND, Self::NONE)
    }
}

/// Asks the bus for an interface (`IRP_MN_QUERY_INTERFACE`), because later it has to work in a DPC. If
/// it does not have it, it returns `none`.
unsafe fn ask_bus<T>(below: *mut Device, kind: &'static Guid, none: T) -> T {
    const QUERY_INTERFACE: u8 = 8;
    let (mut own, mut event) = (none, Event::NEW);
    let mut result = IoStatus::default();
    Event::prepare(&raw mut event);
    let irp = IoBuildSynchronousFsdRequest(
        major::PNP.into(),
        below,
        null_mut(),
        0,
        core::ptr::null(),
        &raw mut event,
        &raw mut result,
    );
    if irp.is_null() {
        return own;
    }
    let next = (*irp).stack.sub(1);
    (*next).minor = QUERY_INTERFACE;
    (*next).parameters = [
        core::ptr::from_ref(kind) as u64,
        size_of::<T>() as u64 | 1 << 16,
        (&raw mut own) as u64,
        0,
    ];
    (*irp).io.status = NOT_SUPPORTED;
    if IofCallDriver(below, irp) == PENDING {
        Event::wait(&raw mut event, None);
    }
    own
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMGetBusData(
    adapter: *mut Adapter,
    space: u32,
    offset: u32,
    target: *mut c_void,
    size: u32,
) -> u32 {
    let bus = (*adapter).interface.get();
    bus.get
        .map_or(0, |get| get(bus.context, space, target, offset, size))
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSetBusData(
    adapter: *mut Adapter,
    space: u32,
    offset: u32,
    source: *mut c_void,
    size: u32,
) -> u32 {
    let bus = (*adapter).interface.get();
    bus.set
        .map_or(0, |set| set(bus.context, space, source, offset, size))
}

/// Changes an entry of the table of messages of the card (MSI-X), from any priority.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMConfigMSIXTableEntry(
    adapter: *mut Adapter,
    change: *const TableChange,
) -> i32 {
    const SET: u32 = 0;
    const MASK: u32 = 1;
    const UNMASK: u32 = 2;
    let (table, change) = ((*adapter).message_table.get(), &*change);
    let (context, entry) = (table.context, change.entry);
    match (change.operation, table.set, table.mask, table.unmask) {
        (SET, Some(set), ..) => set(context, entry, change.message),
        (MASK, _, Some(mask), _) => mask(context, entry),
        (UNMASK, .., Some(unmask)) => unmask(context, entry),
        (SET | MASK | UNMASK, ..) => NOT_SUPPORTED,
        _ => INVALID_PARAMETER,
    }
}

/// What is shared with the virtual machine monitor.
#[unsafe(no_mangle)]
pub extern "win64" fn NdisMReadConfigBlock(_: *mut Adapter, _: u32, _: *mut c_void, _: u32) -> i32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisMWriteConfigBlock(
    _: *mut Adapter,
    _: u32,
    _: *mut c_void,
    _: u32,
) -> i32 {
    NOT_SUPPORTED
}
