//! The driver of a USB device, for `usb_drivers.rs`: one that repeats what it is told, and that only
//! exists in `.github/usb_devices.py`. It is as those of WDM are: it makes its requests (URB) itself,
//! with `usbd.sys`, and only uses what Microsoft documents.

#![no_std]

#[path = "../../edu_driver/src/bus.rs"]
#[allow(dead_code, reason = "it is shared with the other one")]
mod bus;
#[path = "../../test_driver/src/ntoskrnl.rs"]
#[allow(dead_code, reason = "it is shared with the other ones")]
mod ntoskrnl;
#[allow(dead_code, reason = "it is shared with that of the cameras")]
mod usb;

use bus::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use ntoskrnl::*;
use usb::*;

/// The orders. All of them copy what they bring and what they take.
mod order {
    const fn code(number: u32) -> u32 {
        0x22 << 16 | number << 2
    }
    /// `About`.
    pub const ABOUT: u32 = code(0x800);
    /// Goes to the device and comes back.
    pub const ECHO: u32 = code(0x801);
    /// Waits until the device says something. It can be cancelled.
    pub const LISTEN: u32 = code(0x802);
    /// The device keeps it and gives it back, through its control endpoint.
    pub const KEEP: u32 = code(0x803);
    /// The device is asked for something that it refuses. What the request says comes back.
    pub const REFUSED: u32 = code(0x804);
    /// What was pending is given up, and the endpoints start again.
    pub const RESTART: u32 = code(0x805);
    pub const RESET: u32 = code(0x806);
    pub const CHOOSE: u32 = code(0x807);
    /// As if it was unplugged and plugged in again.
    pub const CYCLE: u32 = code(0x808);
}

/// What the program reads.
#[repr(C)]
#[derive(Clone, Copy)]
struct About {
    device: [u8; 18],
    speed: u8,
    endpoints: u8,
    first_interface: u8,
    interfaces: u8,
    /// Of `Device Parameters`.
    setting: u32,
    /// Whether the bus counts the time.
    counts: u32,
    connected: u32,
}

/// `{2F0A7C31-4D5E-4B8B-A1C6-7E90D2B3F415}`.
static INTERFACE: Guid = [
    0x31, 0x7C, 0x0A, 0x2F, 0x5E, 0x4D, 0x8B, 0x4B, 0xA1, 0xC6, 0x7E, 0x90, 0xD2, 0xB3, 0xF4, 0x15,
];

const TAG: u32 = u32::from_le_bytes(*b"wUSB");
const MAXIMUM: u32 = 1 << 20;

/// The extension of the device.
struct Own {
    bus: *mut Device,
    below: *mut Device,
    interface: UnicodeString,
    device: [u8; 18],
    configuration: *mut u8,
    handle: u64,
    number: u8,
    /// Those through which it listens and talks.
    from: u64,
    to: u64,
    endpoints: u8,
    /// Only one uses them at a time.
    mutex: FastMutex,
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

// --- Starting and stopping ---

unsafe fn start(own: &mut Own) -> i32 {
    unsafe {
        let whole = own.device.len() as u32;
        let (status, count) = descriptor(own.below, 1, own.device.as_mut_ptr(), whole);
        if status < 0 || count != whole {
            return status.min(DEVICE_NOT_READY);
        }
        // First how much it is, and then all of it.
        let mut head = [0u8; 9];
        let (status, _) = descriptor(own.below, 2, head.as_mut_ptr(), 9);
        if status < 0 {
            return status;
        }
        let size = u32::from(u16::from_le_bytes([head[2], head[3]]));
        own.configuration = ExAllocatePoolWithTag(NON_PAGED, size as usize, TAG);
        if own.configuration.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let (status, _) = descriptor(own.below, 2, own.configuration, size);
        if status < 0 {
            return status;
        }
        if USBD_ValidateConfigurationDescriptor(own.configuration, size, 1, null_mut(), TAG) != 0 {
            return DEVICE_NOT_READY;
        }
        // That of its own class.
        const ANY: i32 = -1;
        const OF_VENDOR: i32 = 0xFF;
        let all = own.configuration;
        let found = USBD_ParseConfigurationDescriptorEx(all, all, ANY, 0, OF_VENDOR, ANY, ANY);
        if found.is_null() {
            return DEVICE_NOT_READY;
        }
        own.number = *found.add(2);
        let mut list = [
            Chosen {
                descriptor: found,
                interface: null_mut(),
            },
            Chosen {
                descriptor: null(),
                interface: null_mut(),
            },
        ];
        let request = USBD_CreateConfigurationRequestEx(all, list.as_mut_ptr());
        if request.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let status = submit(own.below, request);
        if status >= 0 {
            own.handle = request.add(32).cast::<u64>().read();
            let interface = list[0].interface;
            own.endpoints = (*interface).count as u8;
            own.take_endpoints(interface);
        }
        ExFreePoolWithTag(request, 0);
        if status < 0 {
            return status;
        }
        IoSetDeviceInterfaceState(&mut own.interface, 1)
    }
}

impl Own {
    unsafe fn take_endpoints(&mut self, interface: *const Interface) {
        unsafe {
            let pipes = interface.add(1).cast::<Pipe>();
            for at in 0..(*interface).count as usize {
                let pipe = &*pipes.add(at);
                match pipe.address & 0x80 {
                    0 => self.to = pipe.handle,
                    _ => self.from = pipe.handle,
                }
            }
        }
    }
}

unsafe fn stop(own: &mut Own) {
    unsafe {
        IoSetDeviceInterfaceState(&mut own.interface, 0);
        if !own.configuration.is_null() {
            ExFreePoolWithTag(own.configuration, TAG);
            own.configuration = null_mut();
        }
    }
}

unsafe extern "win64" fn plug_and_play(device: *mut Device, irp: *mut Irp) -> i32 {
    const STARTS: u8 = 0;
    const REMOVES: u8 = 2;
    const SURPRISE: u8 = 0x17;
    unsafe {
        let own = own(device);
        match (*(*irp).stack).minor {
            STARTS => {
                let mut status = forward(own.below, irp);
                if status >= 0 {
                    status = start(own);
                }
                finish(irp, status, 0)
            }
            SURPRISE => {
                IoSetDeviceInterfaceState(&mut own.interface, 0);
                (*irp).status = SUCCESS;
                pass(own.below, irp)
            }
            REMOVES => {
                stop(own);
                (*irp).status = SUCCESS;
                let below = own.below;
                let status = pass(below, irp);
                RtlFreeUnicodeString(&mut own.interface);
                IoDetachDevice(below);
                IoDeleteDevice(device);
                status
            }
            // Querying it, or cancelling: it always can.
            1 | 3 => {
                (*irp).status = SUCCESS;
                pass(own.below, irp)
            }
            _ => pass(own.below, irp),
        }
    }
}

unsafe extern "win64" fn power(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe { pass_power(own(device).below, irp) }
}

unsafe extern "win64" fn open_or_close(_: *mut Device, irp: *mut Irp) -> i32 {
    unsafe { finish(irp, SUCCESS, 0) }
}

// --- What is asked of it ---

unsafe extern "win64" fn listened(_: *mut Device, irp: *mut Irp, urb: *mut c_void) -> i32 {
    const PENDING_RETURNED: u8 = 1;
    unsafe {
        let urb = urb.cast::<Transfer>();
        (*irp).information = if (*irp).status >= 0 {
            (*urb).size.into()
        } else {
            0
        };
        ExFreePoolWithTag(urb.cast(), TAG);
        // `IoMarkIrpPending`.
        if (*irp).modes[1] != 0 {
            (*(*irp).stack).control |= PENDING_RETURNED;
        }
    }
    SUCCESS
}

/// The request of the program goes on down, as the one of the device.
unsafe fn listen(own: &Own, irp: *mut Irp, size: u32) -> i32 {
    unsafe {
        let urb = ExAllocatePoolWithTag(NON_PAGED, size_of::<Transfer>(), TAG).cast::<Transfer>();
        if urb.is_null() {
            return finish(irp, INSUFFICIENT_RESOURCES, 0);
        }
        urb.write(Transfer::new(own.from, (*irp).system_buffer, size, true));
        send_with(own.below, irp, urb.cast(), listened, urb.cast())
    }
}

/// It goes from a buffer, and it comes back to a list of pages.
unsafe fn echo(own: &mut Own, buffer: *mut u8, size: u32) -> (i32, u32) {
    unsafe {
        let mut out = Transfer::new(own.to, buffer, size, false);
        let status = submit(own.below, (&raw mut out).cast());
        if status < 0 || out.size != size {
            return (status.min(DEVICE_NOT_READY), 0);
        }
        buffer.write_bytes(0, size as usize);
        let mdl = IoAllocateMdl(buffer, size, 0, 0, null_mut());
        if mdl.is_null() {
            return (INSUFFICIENT_RESOURCES, 0);
        }
        MmBuildMdlForNonPagedPool(mdl);
        let mut back = Transfer::new(own.from, null_mut(), size, true);
        back.mdl = mdl;
        let status = submit(own.below, (&raw mut back).cast());
        IoFreeMdl(mdl);
        (status, back.size)
    }
}

unsafe fn about(own: &Own) -> About {
    unsafe {
        let mut setting = 0u32;
        let name = wide!("Setting");
        let (target, size) = ((&raw mut setting).cast(), size_of_val(name) as u32);
        USBD_GetPdoRegistryParameter(own.bus, target, 4, name.as_ptr(), size);
        // Size and version, context, the two that count, and the five of the bus.
        let mut interface = [0u64; 9];
        let (mut is_fast, mut time) = (false, 0u32);
        if query_interface(own.below, &OF_BUS, &mut interface) {
            type Time = unsafe extern "win64" fn(u64, *mut u32) -> i32;
            type IsFast = unsafe extern "win64" fn(u64) -> u8;
            type Leave = unsafe extern "win64" fn(u64);
            let context = interface[1];
            core::mem::transmute::<u64, Time>(interface[5])(context, &mut time);
            is_fast = core::mem::transmute::<u64, IsFast>(interface[8])(context) != 0;
            core::mem::transmute::<u64, Leave>(interface[3])(context);
        }
        let all = own.configuration;
        About {
            device: own.device,
            speed: is_fast.into(),
            endpoints: own.endpoints,
            first_interface: own.number,
            interfaces: *all.add(4),
            setting,
            counts: (time != 0).into(),
            connected: port_state(own.below),
        }
    }
}

unsafe extern "win64" fn control(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let own = own(device);
        let parameters = (*(*irp).stack).parameters;
        let (output, input) = (parameters[0] as u32, parameters[1] as u32);
        let buffer = (*irp).system_buffer;
        let code = parameters[2] as u32;
        if code == order::LISTEN && (1..=MAXIMUM).contains(&output) {
            return listen(own, irp, output);
        }
        ExAcquireFastMutex(&mut own.mutex);
        let (status, size) = match code {
            order::ABOUT if output as usize >= size_of::<About>() => {
                buffer.cast::<About>().write_unaligned(about(own));
                (SUCCESS, size_of::<About>() as u32)
            }
            order::ECHO if (1..=MAXIMUM).contains(&input) && output >= input => {
                echo(own, buffer, input)
            }
            order::KEEP if input <= 64 && output >= input => {
                const KEEP: u8 = 0x42;
                const GIVE: u8 = 0x43;
                let (mut status, _) = vendor(own.below, KEEP, buffer, input, false);
                let mut count = 0;
                if status >= 0 {
                    // It says more than what it was given.
                    (status, count) = vendor(own.below, GIVE, buffer, input, true);
                }
                (status, count)
            }
            order::REFUSED if output >= 8 => {
                let mut room = [0u8; 8];
                let mut urb = Vendor::new(0x77, room.as_mut_ptr(), 8, true);
                let status = submit(own.below, (&raw mut urb).cast());
                let answer = [status as u32, urb.head.status];
                buffer.cast::<[u32; 2]>().write_unaligned(answer);
                (SUCCESS, 8)
            }
            order::RESTART => {
                const ABORT: u16 = 0x02;
                const RESET: u16 = 0x1E;
                let mut status = SUCCESS;
                for pipe in [own.from, own.to] {
                    for what in [ABORT, RESET] {
                        status = status.min(about_pipe(own.below, what, pipe));
                    }
                }
                (status, 0)
            }
            order::RESET => (port(own.below, RESET_PORT), 0),
            order::CYCLE => (port(own.below, CYCLE_PORT), 0),
            order::CHOOSE => {
                let mut urb = SelectInterface::new(own.handle, own.number, 0);
                let status = submit(own.below, (&raw mut urb).cast());
                if status >= 0 {
                    own.take_endpoints(&raw const urb.interface);
                }
                (status, 0)
            }
            _ => (INVALID_DEVICE_REQUEST, 0),
        };
        ExReleaseFastMutex(&mut own.mutex);
        finish(irp, status, size.into())
    }
}

// --- The driver ---

unsafe extern "win64" fn add_device(driver: *mut Driver, bus: *mut Device) -> i32 {
    unsafe {
        let mut device = null_mut();
        let size = size_of::<Own>() as u32;
        let status = IoCreateDevice(driver, size, null_mut(), 0x22, 0x100, 0, &mut device);
        if status < 0 {
            return status;
        }
        let own = own(device);
        own.bus = bus;
        ExInitializeFastMutex(&mut own.mutex);
        let mut status = IoRegisterDeviceInterface(bus, &INTERFACE, null(), &mut own.interface);
        if status >= 0 {
            own.below = IoAttachDeviceToDeviceStack(device, bus);
            if own.below.is_null() {
                RtlFreeUnicodeString(&mut own.interface);
                status = DEVICE_NOT_READY;
            }
        }
        if status < 0 {
            IoDeleteDevice(device);
            return status;
        }
        // `DO_BUFFERED_IO`, and `DO_DEVICE_INITIALIZING`.
        (*device).flags = ((*device).flags | 0x4) & !0x80;
    }
    SUCCESS
}

unsafe extern "win64" fn unload(_: *mut Driver) {}

/// Where it starts.
///
/// # Safety
///
/// Only the kernel calls it, once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(driver: *mut Driver, _: *const UnicodeString) -> i32 {
    /// `DRIVER_EXTENSION`, up to what is written in it.
    #[repr(C)]
    struct Extension {
        driver: *mut Driver,
        add_device: unsafe extern "win64" fn(*mut Driver, *mut Device) -> i32,
    }
    unsafe {
        let driver = &mut *driver;
        driver.unload = Some(unload);
        for (major, routine) in [
            (0, open_or_close as Dispatch),
            (2, open_or_close),
            (18, open_or_close),
            (14, control),
            (22, power),
            (27, plug_and_play),
        ] {
            driver.major[major] = Some(routine);
        }
        (*(driver.extension as *mut Extension)).add_device = add_device;
    }
    SUCCESS
}
