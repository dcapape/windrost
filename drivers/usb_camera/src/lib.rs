//! `usb_camera.sys`: the cameras that are as the USB specification says (USB Video Class). It gives the images
//! to whoever asks for them, as they arrive: `mfplat.dll` is who makes of them what the programs expect. It is
//! not in the kernel: it is downloaded when there is a camera, from `windrost-drivers`.

#![no_std]

#[path = "../../../ejemplos/edu_driver/src/bus.rs"]
#[allow(dead_code, reason = "it is shared with those of the tests")]
mod bus;
#[path = "../../../ejemplos/test_driver/src/ntoskrnl.rs"]
#[allow(
    dead_code,
    unused_macros,
    reason = "it is shared with those of the tests"
)]
mod ntoskrnl;
mod shared;
mod stream;
#[path = "../../../ejemplos/usb_driver/src/usb.rs"]
#[allow(dead_code, reason = "it is shared with those of the tests")]
mod usb;
mod uvc;

use bus::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};
use ntoskrnl::*;
use shared::{FORMATS, Format, MJPG, NV12};
use stream::Stream;
use usb::*;
use uvc::Camera;

const TAG: u32 = u32::from_le_bytes(*b"wCAM");
const NO_SUCH_DEVICE: i32 = 0xC000_000E_u32 as i32;
const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;

/// `KSCATEGORY_VIDEO_CAMERA`, as programs look for them.
static INTERFACE: Guid = [
    0x77, 0x37, 0x32, 0xE5, 0x76, 0xF9, 0x5B, 0x4F, 0x9B, 0x55, 0xB9, 0x46, 0x99, 0xC4, 0x6E, 0x44,
];

/// The extension of the device.
struct Own {
    bus: *mut Device,
    below: *mut Device,
    interface: UnicodeString,
    camera: *mut Camera,
    handle: u64,
    stream: *mut Stream,
    /// The file through which it was started.
    owner: u64,
    /// Starting and stopping, one at a time.
    mutex: FastMutex,
    is_gone: AtomicBool,
    /// Those who are asking for something, and one more until it goes away.
    users: AtomicI32,
    is_alone: Event,
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

/// What the kernel says of a file, in the request.
unsafe fn file_of(irp: *mut Irp) -> u64 {
    const FILE: usize = 48;
    unsafe { (*irp).stack.cast::<u8>().add(FILE).cast::<u64>().read() }
}

// --- Starting and stopping ---

unsafe fn start(own: &mut Own) -> i32 {
    unsafe {
        // First how much it is, and then all of it.
        let mut head = [0u8; 9];
        let (status, _) = descriptor(own.below, 2, head.as_mut_ptr(), 9);
        if status < 0 {
            return status;
        }
        let size = u32::from(u16::from_le_bytes([head[2], head[3]]));
        let all = ExAllocatePoolWithTag(NON_PAGED, size as usize, TAG);
        if all.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let (mut status, read) = descriptor(own.below, 2, all, size);
        if status >= 0 && read == size {
            status = own.understand(all, size);
        }
        ExFreePoolWithTag(all, TAG);
        if status < 0 {
            return status;
        }
        let (version, formats) = ((*own.camera).version, (*own.camera).count as u32);
        let text = c"usb_camera: of the version %x, with %u formats\n";
        DbgPrint(text.as_ptr(), u32::from(version), formats);
        match formats {
            // Its formats are not those that the programs know: it is there, and nobody sees it.
            0 => SUCCESS,
            _ => IoSetDeviceInterfaceState(&mut own.interface, 1),
        }
    }
}

impl Own {
    /// Reads what it says of itself, and chooses its configuration: with all its interfaces at rest.
    unsafe fn understand(&mut self, all: *mut u8, size: u32) -> i32 {
        /// How many interfaces there are, and where their number is.
        const COUNT: usize = 4;
        const MOST: usize = 8;
        const ANY: i32 = -1;
        unsafe {
            if USBD_ValidateConfigurationDescriptor(all, size, 1, null_mut(), TAG) != 0 {
                return DEVICE_NOT_READY;
            }
            let data = core::slice::from_raw_parts(all, size as usize);
            if self.camera.is_null() {
                self.camera = ExAllocatePoolWithTag(NON_PAGED, size_of::<Camera>(), TAG).cast();
                if self.camera.is_null() {
                    return INSUFFICIENT_RESOURCES;
                }
            }
            self.camera.write(Camera::read(data));
            let mut list: [Chosen; MOST + 1] = core::array::from_fn(|_| Chosen {
                descriptor: null(),
                interface: null_mut(),
            });
            let mut count = 0;
            // They may not start at zero.
            for number in 0..=255 {
                if count == usize::from(*all.add(COUNT)).min(MOST) {
                    break;
                }
                let found = USBD_ParseConfigurationDescriptorEx(all, all, number, 0, ANY, ANY, ANY);
                if !found.is_null() {
                    list[count].descriptor = found;
                    count += 1;
                }
            }
            let request = USBD_CreateConfigurationRequestEx(all, list.as_mut_ptr());
            if request.is_null() {
                return INSUFFICIENT_RESOURCES;
            }
            let status = submit(self.below, request);
            if status >= 0 {
                self.handle = request.add(32).cast::<u64>().read();
            }
            ExFreePoolWithTag(request, 0);
            status
        }
    }

    /// The camera starts to send images. With the mutex.
    unsafe fn open(&mut self, which: usize) -> i32 {
        const SIZE: usize = 48;
        /// Where each thing is in what is agreed.
        const INTERVAL: usize = 4;
        const LARGEST: usize = 18;
        const LOAD: usize = 22;
        /// An image does not need more, not even without compressing.
        const MOST: usize = 64 << 20;
        unsafe {
            let camera = &*self.camera;
            let (format, name) = (camera.formats[which], camera.names[which]);
            let size = camera.size_of_probe() as u32;
            let mut data = [0u8; SIZE];
            // It is asked to keep the time between images.
            data[0] = 1;
            (data[2], data[3]) = (name.format, name.frame);
            data[INTERVAL..][..4].copy_from_slice(&format.interval.to_le_bytes());
            let interface = camera.interface;
            let below = self.below;
            let say = |what: u16, data: &mut [u8; SIZE]| {
                let request = [uvc::SET_CURRENT, interface];
                of_class(below, request, what, data.as_mut_ptr(), size, false).0
            };
            let mut status = say(uvc::PROBE, &mut data);
            if status >= 0 {
                let request = [uvc::GET_CURRENT, interface];
                let target = data.as_mut_ptr();
                status = of_class(below, request, uvc::PROBE, target, size, true).0;
            }
            if status >= 0 {
                status = say(uvc::COMMIT, &mut data);
            }
            if status < 0 {
                return status;
            }
            let number = |at: usize| {
                u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
            };
            let pixels = format.width as usize * format.height as usize;
            let exact = match format.kind {
                MJPG => None,
                NV12 => Some(pixels * 3 / 2),
                _ => Some(pixels * 2),
            };
            // Some do not say it well.
            let largest = exact.unwrap_or((number(LARGEST) as usize).max(pixels));
            if !(1..=MOST).contains(&largest) {
                return DEVICE_NOT_READY;
            }
            let Some(setting) = camera.setting_for(number(LOAD)) else {
                // It sends them in another way (bulk).
                return NOT_SUPPORTED;
            };
            let mut urb = SelectInterface::new(self.handle, interface, setting.number);
            status = submit(below, (&raw mut urb).cast());
            if status < 0 {
                return status;
            }
            let pipe = urb.pipe_of(setting.endpoint);
            let text = c"usb_camera: %ux%u, in the setting %u\n";
            let way = u32::from(setting.number);
            DbgPrint(text.as_ptr(), format.width, format.height, way);
            self.stream = Stream::start(below, pipe, setting.load, largest, exact);
            if self.stream.is_null() {
                self.rest();
                return INSUFFICIENT_RESOURCES;
            }
            SUCCESS
        }
    }

    unsafe fn rest(&self) {
        unsafe {
            let mut urb = SelectInterface::new(self.handle, (*self.camera).interface, 0);
            submit(self.below, (&raw mut urb).cast());
        }
    }

    /// With the mutex, and nobody reading.
    unsafe fn close(&mut self) {
        let stream = core::mem::replace(&mut self.stream, null_mut());
        self.owner = 0;
        if !stream.is_null() {
            unsafe {
                Stream::stop(stream);
                self.rest();
            }
        }
    }

    /// Whoever is asking for something: meanwhile, it does not go away.
    fn enter(&self) -> bool {
        self.users.fetch_add(1, SeqCst);
        if self.is_gone.load(SeqCst) {
            self.exit();
            return false;
        }
        true
    }

    fn exit(&self) {
        if self.users.fetch_sub(1, SeqCst) == 1 {
            unsafe { KeSetEvent((&raw const self.is_alone).cast_mut(), 0, 0) };
        }
    }

    /// It is going away, or it already has: nobody is left using it.
    unsafe fn part(&mut self) {
        if self.is_gone.swap(true, SeqCst) {
            return;
        }
        unsafe {
            IoSetDeviceInterfaceState(&mut self.interface, 0);
            ExAcquireFastMutex(&mut self.mutex);
            if !self.stream.is_null() {
                Stream::end(self.stream);
            }
            ExReleaseFastMutex(&mut self.mutex);
            self.exit();
            KeWaitForSingleObject((&raw mut self.is_alone).cast(), 0, 0, 0, null());
            ExAcquireFastMutex(&mut self.mutex);
            self.close();
            ExReleaseFastMutex(&mut self.mutex);
        }
    }
}

unsafe extern "win64" fn plug_and_play(device: *mut Device, irp: *mut Irp) -> i32 {
    const STARTS: u8 = 0;
    const QUERIES: u8 = 1;
    const REMOVES: u8 = 2;
    const CANCELS: u8 = 3;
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
                own.part();
                (*irp).status = SUCCESS;
                pass(own.below, irp)
            }
            REMOVES => {
                own.part();
                (*irp).status = SUCCESS;
                let below = own.below;
                let status = pass(below, irp);
                if !own.camera.is_null() {
                    ExFreePoolWithTag(own.camera.cast(), TAG);
                }
                RtlFreeUnicodeString(&mut own.interface);
                IoDetachDevice(below);
                IoDeleteDevice(device);
                status
            }
            QUERIES | CANCELS => {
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

/// The program has closed it: nobody else is going to stop it.
unsafe extern "win64" fn clean_up(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let own = own(device);
        if own.enter() {
            ExAcquireFastMutex(&mut own.mutex);
            if own.owner == file_of(irp) {
                own.close();
            }
            ExReleaseFastMutex(&mut own.mutex);
            own.exit();
        }
        finish(irp, SUCCESS, 0)
    }
}

// --- What is asked of it ---

unsafe extern "win64" fn control(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let own = own(device);
        if !own.enter() {
            return finish(irp, NO_SUCH_DEVICE, 0);
        }
        let parameters = (*(*irp).stack).parameters;
        let (output, input) = (parameters[0] as u32 as usize, parameters[1] as u32);
        let buffer = (*irp).system_buffer;
        let file = file_of(irp);
        ExAcquireFastMutex(&mut own.mutex);
        let is_own = own.owner == file && !own.stream.is_null();
        let (status, size) = match parameters[2] as u32 {
            _ if own.camera.is_null() => (DEVICE_NOT_READY, 0),
            shared::LIST => {
                let camera = &*own.camera;
                let count = camera.count.min(output / size_of::<Format>());
                if count > 0 {
                    buffer
                        .cast::<Format>()
                        .copy_from_nonoverlapping(camera.formats.as_ptr(), count);
                }
                (SUCCESS, count * size_of::<Format>())
            }
            shared::START if input == 4 => {
                let which = buffer.cast::<u32>().read_unaligned() as usize;
                if which >= (*own.camera).count.min(FORMATS) {
                    (INVALID_PARAMETER, 0)
                } else if !own.stream.is_null() {
                    (DEVICE_BUSY, 0)
                } else {
                    let status = own.open(which);
                    if status >= 0 {
                        own.owner = file;
                    }
                    (status, 0)
                }
            }
            shared::STOP if is_own => {
                own.close();
                (SUCCESS, 0)
            }
            // Whoever stops it waits for it, which is at most a second.
            shared::NEXT if is_own => match Stream::next(own.stream, buffer, output) {
                Ok(size) => (SUCCESS, size),
                Err(status) => (status, 0),
            },
            shared::STOP | shared::NEXT => (DEVICE_NOT_READY, 0),
            _ => (INVALID_DEVICE_REQUEST, 0),
        };
        ExReleaseFastMutex(&mut own.mutex);
        own.exit();
        finish(irp, status, size as u64)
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
        let place = (*device).extension.cast::<Own>();
        place.write(Own {
            bus,
            below: null_mut(),
            interface: core::mem::zeroed(),
            camera: null_mut(),
            handle: 0,
            stream: null_mut(),
            owner: 0,
            mutex: FastMutex::NEW,
            is_gone: AtomicBool::new(false),
            users: AtomicI32::new(1),
            is_alone: Event([0; 3]),
        });
        let own = own(device);
        ExInitializeFastMutex(&mut own.mutex);
        KeInitializeEvent(&mut own.is_alone, 0, 0);
        let mut status = IoRegisterDeviceInterface(own.bus, &INTERFACE, null(), &mut own.interface);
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
            (18, clean_up),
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
