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

    /// Asks the bus for it (`IRP_MN_QUERY_INTERFACE`), because later it has to work in a DPC.
    pub unsafe fn ask(below: *mut Device) -> Self {
        const QUERY_INTERFACE: u8 = 8;
        /// `GUID_BUS_INTERFACE_STANDARD`.
        static KIND: Guid = [0x496B_8280, 0x11D0_6F25, 0x0008_AFBE, 0x2F09_E22B];
        let (mut own, mut event) = (Self::NONE, Event::NEW);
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
            (&raw const KIND) as u64,
            size_of::<Self>() as u64 | 1 << 16,
            (&raw mut own) as u64,
            0,
        ];
        (*irp).io.status = NOT_SUPPORTED;
        if IofCallDriver(below, irp) == PENDING {
            Event::wait(&raw mut event, None);
        }
        own
    }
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

/// The messages that the cards write (MSI) are not offered.
#[unsafe(no_mangle)]
pub extern "win64" fn NdisMConfigMSIXTableEntry(_: *mut Adapter, _: *mut c_void) -> i32 {
    NOT_SUPPORTED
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
