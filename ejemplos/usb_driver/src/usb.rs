//! The requests of a USB device (URB), as `usb.h` and `usbioctl.h` describe them, and how they are
//! sent to the bus.

use crate::bus::Guid;
use crate::ntoskrnl::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};

pub const NON_PAGED: u32 = 512;

/// `USB_BUS_INTERFACE_USBDI_GUID`.
pub static OF_BUS: Guid = [
    0x13, 0x6A, 0xA9, 0xB1, 0xE0, 0x3D, 0x74, 0x45, 0x9B, 0x01, 0xC0, 0x8F, 0xEA, 0xB3, 0x18, 0xD6,
];

// `IOCTL_INTERNAL_USB_…`.
pub const SUBMIT_URB: u32 = 0x22_0003;
pub const RESET_PORT: u32 = 0x22_0007;
const PORT_STATUS: u32 = 0x22_0013;
pub const CYCLE_PORT: u32 = 0x22_001F;

#[repr(C)]
#[derive(Default)]
pub struct Head {
    size: u16,
    function: u16,
    pub status: u32,
    device: u64,
    flags: u32,
}

impl Head {
    pub fn new<T>(function: u16) -> Self {
        Self {
            size: size_of::<T>() as u16,
            function,
            ..Self::default()
        }
    }
}

/// `_URB_BULK_OR_INTERRUPT_TRANSFER`, and the start of those of control.
#[repr(C)]
pub struct Transfer {
    pub head: Head,
    pipe: u64,
    flags: u32,
    pub size: u32,
    buffer: *mut u8,
    pub mdl: *mut Mdl,
    link: u64,
    area: [u64; 8],
}

impl Transfer {
    pub fn new(pipe: u64, buffer: *mut u8, size: u32, is_in: bool) -> Self {
        const BULK_OR_INTERRUPT: u16 = 0x09;
        const IN_AND_MAY_BE_SHORT: u32 = 3;
        Self {
            head: Head::new::<Self>(BULK_OR_INTERRUPT),
            pipe,
            flags: if is_in { IN_AND_MAY_BE_SHORT } else { 0 },
            size,
            buffer,
            mdl: null_mut(),
            link: 0,
            area: [0; 8],
        }
    }
}

/// `_URB_CONTROL_VENDOR_OR_CLASS_REQUEST`.
#[repr(C)]
pub struct Vendor {
    pub head: Head,
    rest: Rest,
    reserved: u8,
    request: u8,
    value: u16,
    index: u16,
    other: u16,
}

/// `_URB_CONTROL_DESCRIPTOR_REQUEST`.
#[repr(C)]
struct Descriptor {
    head: Head,
    rest: Rest,
    reserved: u16,
    index: u8,
    kind: u8,
    language: u16,
    other: u16,
}

/// What those of control have in common.
#[repr(C)]
struct Rest {
    reserved: u64,
    flags: u32,
    size: u32,
    buffer: *mut u8,
    mdl: u64,
    link: u64,
    area: [u64; 8],
}

impl Rest {
    fn new(buffer: *mut u8, size: u32, is_in: bool) -> Self {
        Self {
            reserved: 0,
            flags: if is_in { 3 } else { 0 },
            size,
            buffer,
            mdl: 0,
            link: 0,
            area: [0; 8],
        }
    }
}

impl Vendor {
    pub fn new(request: u8, buffer: *mut u8, size: u32, is_in: bool) -> Self {
        const VENDOR_DEVICE: u16 = 0x17;
        Self {
            head: Head::new::<Self>(VENDOR_DEVICE),
            rest: Rest::new(buffer, size, is_in),
            reserved: 0,
            request,
            value: 0x1234,
            index: 0x5678,
            other: 0,
        }
    }
}

/// `_URB_PIPE_REQUEST`.
#[repr(C)]
struct AboutPipe {
    head: Head,
    pipe: u64,
    reserved: u32,
}

/// `_URB_SELECT_INTERFACE`, for two endpoints.
#[repr(C)]
pub struct SelectInterface {
    head: Head,
    configuration: u64,
    pub interface: Interface,
    pipes: [Pipe; 2],
}

impl SelectInterface {
    pub fn new(configuration: u64, number: u8, setting: u8) -> Self {
        const SELECT_INTERFACE: u16 = 1;
        // SAFETY: they only have integers.
        let mut all: Self = unsafe { core::mem::zeroed() };
        all.head = Head::new::<Self>(SELECT_INTERFACE);
        all.configuration = configuration;
        all.interface.size = (size_of::<Interface>() + size_of::<[Pipe; 2]>()) as u16;
        all.interface.number = number;
        all.interface.setting = setting;
        all
    }

    /// How the bus calls one of its endpoints, once it has been chosen.
    pub fn pipe_of(&self, address: u8) -> u64 {
        let found = self.pipes.iter().find(|one| one.address == address);
        found.map_or(0, |one| one.handle)
    }
}

/// `USBD_INTERFACE_INFORMATION`, without its endpoints.
#[repr(C)]
pub struct Interface {
    size: u16,
    number: u8,
    setting: u8,
    class: [u8; 3],
    reserved: u8,
    handle: u64,
    pub count: u32,
}

/// `USBD_PIPE_INFORMATION`.
#[repr(C)]
pub struct Pipe {
    packet: u16,
    pub address: u8,
    interval: u8,
    kind: u32,
    pub handle: u64,
    maximum: u32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<Head>() == 24 && size_of::<Transfer>() == 128);
    assert!(size_of::<Vendor>() == 136 && size_of::<Descriptor>() == 136);
    assert!(size_of::<Interface>() == 24 && size_of::<Pipe>() == 24);
};

/// `USBD_INTERFACE_LIST_ENTRY`.
#[repr(C)]
pub struct Chosen {
    pub descriptor: *const u8,
    pub interface: *mut Interface,
}

#[link(name = "usbd.sys", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    pub fn USBD_CreateConfigurationRequestEx(
        configuration: *const u8,
        list: *mut Chosen,
    ) -> *mut u8;
    pub fn USBD_ParseConfigurationDescriptorEx(
        configuration: *const u8,
        start: *const u8,
        number: i32,
        setting: i32,
        class: i32,
        subclass: i32,
        protocol: i32,
    ) -> *const u8;
    pub fn USBD_ValidateConfigurationDescriptor(
        configuration: *const u8,
        size: u32,
        level: u16,
        offset: *mut *const u8,
        tag: u32,
    ) -> u32;
    pub fn USBD_GetPdoRegistryParameter(
        device: *mut Device,
        target: *mut c_void,
        size: u32,
        name: *const u16,
        name_size: u32,
    ) -> i32;
}

/// Asks the bus for something, and waits until it ends.
unsafe fn ask(below: *mut Device, code: u32, first: u64) -> i32 {
    unsafe {
        let mut event = Event([0; 3]);
        KeInitializeEvent(&mut event, 0, 0);
        let mut status = IoStatus::default();
        let none = null_mut();
        let irp = IoBuildDeviceIoControlRequest(
            code,
            below,
            null(),
            0,
            none,
            0,
            1,
            &mut event,
            &mut status,
        );
        if irp.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let next = (*irp).stack.cast::<u8>().sub(STACK).cast::<Stack>();
        (*next).parameters[0] = first;
        match IofCallDriver(below, irp) {
            PENDING => {
                KeWaitForSingleObject((&raw mut event).cast(), 0, 0, 0, null());
                status.status
            }
            now => now,
        }
    }
}

/// The size of an `IO_STACK_LOCATION`, and where its routine and its context are.
pub const STACK: usize = 72;
pub const ROUTINE: usize = 56;

pub unsafe fn submit(below: *mut Device, urb: *mut u8) -> i32 {
    unsafe { ask(below, SUBMIT_URB, urb as u64) }
}

pub unsafe fn port(below: *mut Device, code: u32) -> i32 {
    unsafe { ask(below, code, 0) }
}

pub unsafe fn port_state(below: *mut Device) -> u32 {
    let mut state = 0u32;
    unsafe { ask(below, PORT_STATUS, &raw mut state as u64) };
    state
}

pub type Completion = unsafe extern "win64" fn(*mut Device, *mut Irp, *mut c_void) -> i32;

/// The request of a program becomes the one that carries the URB.
pub unsafe fn send_with(
    below: *mut Device,
    irp: *mut Irp,
    urb: *mut u8,
    routine: Completion,
    context: *mut c_void,
) -> i32 {
    const INTERNAL_DEVICE_CONTROL: u8 = 15;
    const ALWAYS: u8 = 0xE0;
    unsafe {
        let next = (*irp).stack.cast::<u8>().sub(STACK);
        next.write_bytes(0, STACK);
        next.add(ROUTINE).cast::<Completion>().write(routine);
        next.add(ROUTINE + 8).cast::<*mut c_void>().write(context);
        let next = next.cast::<Stack>();
        (*next).major = INTERNAL_DEVICE_CONTROL;
        (*next).control = ALWAYS;
        (*next).parameters = [urb as u64, 0, SUBMIT_URB.into(), 0];
        IofCallDriver(below, irp)
    }
}

/// A descriptor of the device, and how much of it there is.
pub unsafe fn descriptor(below: *mut Device, kind: u8, buffer: *mut u8, size: u32) -> (i32, u32) {
    const GET_DESCRIPTOR: u16 = 0x0B;
    let mut urb = Descriptor {
        head: Head::new::<Descriptor>(GET_DESCRIPTOR),
        rest: Rest::new(buffer, size, true),
        reserved: 0,
        index: 0,
        kind,
        language: 0,
        other: 0,
    };
    let status = unsafe { submit(below, (&raw mut urb).cast()) };
    (status, urb.rest.size)
}

pub unsafe fn vendor(
    below: *mut Device,
    request: u8,
    buffer: *mut u8,
    size: u32,
    is_in: bool,
) -> (i32, u32) {
    let mut urb = Vendor::new(request, buffer, size, is_in);
    let status = unsafe { submit(below, (&raw mut urb).cast()) };
    (status, urb.rest.size)
}

/// What a class of devices understands, about one of its interfaces.
pub unsafe fn of_class(
    below: *mut Device,
    [request, interface]: [u8; 2],
    value: u16,
    buffer: *mut u8,
    size: u32,
    is_in: bool,
) -> (i32, u32) {
    const CLASS_INTERFACE: u16 = 0x1B;
    let mut urb = Vendor::new(request, buffer, size, is_in);
    urb.head = Head::new::<Vendor>(CLASS_INTERFACE);
    (urb.value, urb.index) = (value, interface.into());
    let status = unsafe { submit(below, (&raw mut urb).cast()) };
    (status, urb.rest.size)
}

pub unsafe fn about_pipe(below: *mut Device, function: u16, pipe: u64) -> i32 {
    let mut urb = AboutPipe {
        head: Head::new::<AboutPipe>(function),
        pipe,
        reserved: 0,
    };
    unsafe { submit(below, (&raw mut urb).cast()) }
}
