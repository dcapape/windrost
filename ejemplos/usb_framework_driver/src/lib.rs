//! A driver of a USB device made with KMDF, for `usb_drivers.rs`: what most of those of today are made
//! with. It drives the same devices as `usb_driver`, and is asked for the same. It only uses what the
//! headers that Microsoft publishes say.

#![no_std]

#[allow(dead_code, reason = "`kmdf_driver` uses the rest")]
#[path = "../../kmdf_driver/src/wdf.rs"]
mod wdf;

use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use wdf::*;

/// The orders. Up to `CYCLE` they are those of `usb_driver`.
mod order {
    const fn code(number: u32) -> u32 {
        0x22 << 16 | number << 2
    }
    pub const ABOUT: u32 = code(0x800);
    pub const ECHO: u32 = code(0x801);
    pub const LISTEN: u32 = code(0x802);
    pub const KEEP: u32 = code(0x803);
    pub const REFUSED: u32 = code(0x804);
    pub const RESTART: u32 = code(0x805);
    pub const RESET: u32 = code(0x806);
    pub const CHOOSE: u32 = code(0x807);
    pub const CYCLE: u32 = code(0x808);
    /// What the device calls itself.
    pub const TEXT: u32 = code(0x809);
    /// As `ECHO`, but what comes back is read by who is always reading.
    pub const ALWAYS: u32 = code(0x80A);
}

const SUCCESS: i32 = 0;
const INVALID_PARAMETER: i32 = 0xC000_000D_u32 as i32;
const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010_u32 as i32;
const DEVICE_NOT_READY: i32 = 0xC000_00A3_u32 as i32;

/// That of `usb_driver`.
static INTERFACE: Guid = (
    0x2F0A_7C31,
    0x4D5E,
    0x4B8B,
    [0xA1, 0xC6, 0x7E, 0x90, 0xD2, 0xB3, 0xF4, 0x15],
);

#[repr(C)]
struct Event([u64; 3]);

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn KeBugCheckEx(code: u32, a: u64, b: u64, c: u64, d: u64);
    fn KeInitializeEvent(event: *mut Event, kind: u32, signaled: u8);
    fn KeResetEvent(event: *mut Event) -> i32;
    fn KeSetEvent(event: *mut Event, increment: i32, wait: u8) -> i32;
    fn KeWaitForSingleObject(
        object: *mut c_void,
        reason: u32,
        mode: u8,
        alertable: u8,
        timeout: *const i64,
    ) -> i32;
}

// What the compiler uses on its own.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn memcpy(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memset(target: *mut c_void, byte: i32, size: usize) -> *mut c_void;
}
type Copier = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void;
type Fill = unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void;
/// So that the linker finds them.
#[used]
static USED: (Copier, Fill) = (memcpy, memset);

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, 0, 0, 0, 0) };
    loop {}
}

/// The context of the device.
#[repr(C)]
struct Own {
    usb: Handle,
    interface: Handle,
    from: Cell<Handle>,
    to: Cell<Handle>,
    endpoints: Cell<u8>,
    always: Always,
}

/// What is being read all the time.
#[repr(C)]
struct Always {
    is_ready: Cell<bool>,
    target: Cell<*mut u8>,
    wanted: Cell<u32>,
    count: AtomicU32,
    wrong: AtomicU32,
    done: core::cell::UnsafeCell<Event>,
}

static OWN: ContextType = ContextType {
    size: size_of::<ContextType>() as u32,
    name: c"Own".as_ptr().cast(),
    length: size_of::<Own>(),
    unique: null(),
    evaluate: 0,
};

unsafe fn own<'a>(device: Handle) -> &'a mut Own {
    unsafe { &mut *WdfObjectGetTypedContextWorker(device, &OWN).cast::<Own>() }
}

macro_rules! attempt {
    ($call:expr) => {
        match $call {
            status if status < 0 => return status,
            status => status,
        }
    };
}

// --- Starting ---

unsafe extern "win64" fn prepare(device: Handle, _raw: Handle, _translated: Handle) -> i32 {
    const SINGLE: u32 = 2;
    unsafe {
        let own = own(device);
        if own.usb.is_null() {
            attempt!(WdfUsbTargetDeviceCreate(device, null(), &mut own.usb));
        }
        let mut how = SelectConfig {
            size: size_of::<SelectConfig>() as u32,
            kind: SINGLE,
            pipes: 0,
            interface: null_mut(),
            other: 0,
        };
        attempt!(WdfUsbTargetDeviceSelectConfig(own.usb, null(), &mut how));
        own.interface = how.interface;
        own.endpoints.set(how.pipes);
        KeInitializeEvent(own.always.done.get(), 1, 0);
        find_pipes(own)
    }
}

unsafe fn find_pipes(own: &Own) -> i32 {
    unsafe {
        own.from.set(null_mut());
        own.to.set(null_mut());
        own.always.is_ready.set(false);
        for at in 0..WdfUsbInterfaceGetNumConfiguredPipes(own.interface) {
            let mut about = PipeInformation {
                size: size_of::<PipeInformation>() as u32,
                ..PipeInformation::default()
            };
            let pipe = WdfUsbInterfaceGetConfiguredPipe(own.interface, at, &mut about);
            // `WdfUsbPipeTypeBulk`.
            if about.kind != 3 || about.packet != 512 {
                continue;
            }
            match WdfUsbTargetPipeIsInEndpoint(pipe) {
                0 => own.to.set(pipe),
                _ => own.from.set(pipe),
            }
        }
        if own.from.get().is_null() || own.to.get().is_null() {
            return DEVICE_NOT_READY;
        }
        SUCCESS
    }
}

// --- What is asked of it ---

/// The answer of `usb_driver`.
#[repr(C)]
struct About {
    device: [u8; 18],
    speed: u8,
    endpoints: u8,
    first_interface: u8,
    interfaces: u8,
    setting: u32,
    counts: u32,
    connected: u32,
}

unsafe fn about(device: Handle, own: &Own, result: &mut About) -> i32 {
    const OF_DEVICE: u32 = 1;
    const READ: u32 = 0x2_0019;
    const IS_FAST: u32 = 4;
    unsafe {
        WdfUsbTargetDeviceGetDeviceDescriptor(own.usb, result.device.as_mut_ptr());
        let mut information = UsbInformation {
            size: size_of::<UsbInformation>() as u32,
            ..UsbInformation::default()
        };
        attempt!(WdfUsbTargetDeviceRetrieveInformation(
            own.usb,
            &mut information
        ));
        result.speed = (information.traits & IS_FAST != 0).into();
        result.endpoints = own.endpoints.get();
        result.first_interface = WdfUsbInterfaceGetInterfaceNumber(own.interface);
        let (mut whole, mut size) = ([0; 256], 0);
        // First how much it is.
        WdfUsbTargetDeviceRetrieveConfigDescriptor(own.usb, null_mut(), &mut size);
        attempt!(WdfUsbTargetDeviceRetrieveConfigDescriptor(
            own.usb,
            whole.as_mut_ptr(),
            &mut size
        ));
        result.interfaces = whole[4];
        let mut key = null_mut();
        attempt!(WdfDeviceOpenRegistryKey(
            device,
            OF_DEVICE,
            READ,
            null(),
            &mut key
        ));
        WdfRegistryQueryULong(key, &text!("Setting"), &mut result.setting);
        WdfRegistryClose(key);
        let mut number = 0;
        attempt!(WdfUsbTargetDeviceRetrieveCurrentFrameNumber(
            own.usb,
            &mut number
        ));
        result.counts = (number != 0).into();
        attempt!(WdfUsbTargetDeviceIsConnectedSynchronous(own.usb));
        // Connected, and enabled.
        result.connected = 3;
        SUCCESS
    }
}

/// Of those that are sent even if the endpoint is stopped, which is when nobody reads all the time.
const ANYWAY: SendOptions = SendOptions {
    size: size_of::<SendOptions>() as u32,
    flags: 4,
    timeout: 0,
};

unsafe fn echo(own: &Own, buffer: *mut u8, size: usize, count: &mut u32) -> i32 {
    const PACKET: usize = 512;
    unsafe {
        let source = Memory::new(buffer, size);
        let mut sent = 0;
        attempt!(WdfUsbTargetPipeWriteSynchronously(
            own.to.get(),
            null_mut(),
            null(),
            &source,
            &mut sent
        ));
        if sent as usize != size {
            return DEVICE_NOT_READY;
        }
        buffer.write_bytes(0, size);
        // Whole packets are read into the buffer, and what is left, into another one.
        let whole = size / PACKET * PACKET;
        let mut read = 0;
        if whole > 0 {
            let target = Memory::new(buffer, whole);
            attempt!(WdfUsbTargetPipeReadSynchronously(
                own.from.get(),
                null_mut(),
                &ANYWAY,
                &target,
                &mut read
            ));
        }
        *count = read;
        if size > whole {
            let mut room = [0u8; PACKET];
            let target = Memory::new(room.as_mut_ptr(), PACKET);
            attempt!(WdfUsbTargetPipeReadSynchronously(
                own.from.get(),
                null_mut(),
                &ANYWAY,
                &target,
                &mut read
            ));
            let left = (size - whole).min(read as usize);
            buffer
                .add(whole)
                .copy_from_nonoverlapping(room.as_ptr(), left);
            *count += read;
        }
        SUCCESS
    }
}

unsafe extern "win64" fn listened(
    request: Handle,
    _target: Handle,
    completion: *const Completion,
    _context: Handle,
) {
    unsafe {
        let usb = &*(*completion).usb;
        let size = if (*completion).status < 0 {
            0
        } else {
            usb.length
        };
        WdfRequestCompleteWithInformation(request, (*completion).status, size as u64);
    }
}

/// The request of the program goes to the endpoint. `true` if it has gone.
unsafe fn listen(own: &Own, request: Handle) -> Result<(), i32> {
    unsafe {
        let pipe = own.from.get();
        let mut memory = null_mut();
        let status = WdfRequestRetrieveOutputMemory(request, &mut memory);
        if status < 0 {
            return Err(status);
        }
        let status = WdfUsbTargetPipeFormatRequestForRead(pipe, request, memory, null_mut());
        if status < 0 {
            return Err(status);
        }
        WdfRequestSetCompletionRoutine(request, listened, null_mut());
        match WdfRequestSend(request, pipe, &ANYWAY) {
            0 => Err(WdfRequestGetStatus(request)),
            _ => Ok(()),
        }
    }
}

/// Something of the maker, for the device.
unsafe fn vendor(own: &Own, request: u8, buffer: *mut u8, size: usize, count: &mut u32) -> i32 {
    const GIVES: u8 = 0x43;
    let way = if request == GIVES { 0xC0 } else { 0x40 };
    let setup = [way, request, 0x34, 0x12, 0x78, 0x56, 0, 0];
    unsafe {
        let memory = Memory::new(buffer, size);
        WdfUsbTargetDeviceSendControlTransferSynchronously(
            own.usb,
            null_mut(),
            null(),
            &setup,
            &memory,
            count,
        )
    }
}

/// With a request that it writes itself. The status of the bus is in the answer.
unsafe fn refused(own: &Own, answer: *mut [u32; 2]) -> i32 {
    const SIZE: usize = 136 / 4;
    const VENDOR_DEVICE: u32 = 0x17;
    const IN_AND_MAY_BE_SHORT: u32 = 3;
    const REQUEST: u32 = 0x77;
    unsafe {
        let mut room = [0u64; 1];
        let mut urb = [0u64; SIZE / 2];
        let words = urb.as_mut_ptr().cast::<u32>();
        *words = 136 | VENDOR_DEVICE << 16;
        *words.add(8) = IN_AND_MAY_BE_SHORT;
        *words.add(9) = 8;
        *words.cast::<u64>().add(5) = room.as_mut_ptr() as u64;
        *words.add(32) = REQUEST << 8;
        let status =
            WdfUsbTargetDeviceSendUrbSynchronously(own.usb, null_mut(), null(), words.cast());
        answer.write_unaligned([status as u32, *words.add(1)]);
        SUCCESS
    }
}

const HEAD: usize = 16;
const TAIL: usize = 8;

/// At any moment, and with a part of what comes.
unsafe extern "win64" fn read(_pipe: Handle, memory: Handle, size: usize, context: Handle) {
    unsafe {
        let own = &*context.cast::<Own>();
        let always = &own.always;
        let mut whole = 0;
        let buffer = WdfMemoryGetBuffer(memory, &mut whole);
        if whole != HEAD + 512 + TAIL {
            always.wrong.fetch_add(1, SeqCst);
        }
        let at = always.count.load(SeqCst) as usize;
        let size = size.min(always.wanted.get() as usize - at);
        always
            .target
            .get()
            .add(at)
            .copy_from_nonoverlapping(buffer.add(HEAD), size);
        if always.count.fetch_add(size as u32, SeqCst) + size as u32 == always.wanted.get() {
            KeSetEvent(always.done.get(), 0, 0);
        }
    }
}

unsafe extern "win64" fn failed(_pipe: Handle, _status: i32, _of_bus: u32) -> u8 {
    1
}

unsafe fn read_always(own: &Own, buffer: *mut u8, size: usize, count: &mut u32) -> i32 {
    const FIVE_SECONDS: i64 = -50_000_000;
    const CANCELS: u32 = 1;
    unsafe {
        let (always, pipe) = (&own.always, own.from.get());
        always.target.set(buffer);
        always.wanted.set(size as u32);
        always.count.store(0, SeqCst);
        KeResetEvent(always.done.get());
        if !always.is_ready.get() {
            let config = ReaderConfig {
                size: size_of::<ReaderConfig>() as u32,
                length: 512,
                head: HEAD,
                tail: TAIL,
                // Only one, so that they come in order.
                count: 1,
                attributes: null(),
                read,
                context: (&raw const *own).cast_mut().cast(),
                failed: Some(failed),
            };
            attempt!(WdfUsbTargetPipeConfigContinuousReader(pipe, &config));
            always.is_ready.set(true);
        }
        let source = Memory::new(buffer, size);
        attempt!(WdfUsbTargetPipeWriteSynchronously(
            own.to.get(),
            null_mut(),
            null(),
            &source,
            null_mut()
        ));
        buffer.write_bytes(0, size);
        attempt!(WdfIoTargetStart(pipe));
        let result = KeWaitForSingleObject(always.done.get().cast(), 0, 0, 0, &FIVE_SECONDS);
        WdfIoTargetStop(pipe, CANCELS);
        *count = always.count.load(SeqCst);
        match result {
            SUCCESS if always.wrong.load(SeqCst) == 0 => SUCCESS,
            _ => DEVICE_NOT_READY,
        }
    }
}

unsafe extern "win64" fn control(
    queue: Handle,
    request: Handle,
    output: usize,
    input: usize,
    code: u32,
) {
    unsafe {
        let device = WdfIoQueueGetDevice(queue);
        let own = own(device);
        if code == order::LISTEN {
            if let Err(error) = listen(own, request) {
                WdfRequestComplete(request, error);
            }
            return;
        }
        let mut buffer = null_mut();
        if output > 0 {
            let status = WdfRequestRetrieveOutputBuffer(request, 1, &mut buffer, null_mut());
            if status < 0 {
                return WdfRequestComplete(request, status);
            }
        }
        let mut count = 0;
        let status = match code {
            order::ABOUT if output >= size_of::<About>() => {
                count = size_of::<About>() as u32;
                let result = &mut *buffer.cast::<About>();
                about(device, own, result)
            }
            order::ECHO if input > 0 && output >= input => echo(own, buffer, input, &mut count),
            order::ALWAYS if input > 0 && output >= input => {
                read_always(own, buffer, input, &mut count)
            }
            order::KEEP if output >= input => match vendor(own, 0x42, buffer, input, &mut count) {
                status if status < 0 => status,
                _ => vendor(own, 0x43, buffer, input, &mut count),
            },
            order::REFUSED if output >= 8 => {
                count = 8;
                refused(own, buffer.cast())
            }
            order::TEXT => {
                let mut units = (output / 2) as u16;
                let (usb, none) = (own.usb, null_mut());
                let text = buffer.cast();
                let status =
                    WdfUsbTargetDeviceQueryString(usb, none, null(), text, &mut units, 2, 0x409);
                count = u32::from(units) * 2;
                status
            }
            order::RESTART => {
                let mut status = SUCCESS;
                for pipe in [own.from.get(), own.to.get()] {
                    let none = null_mut();
                    status = status.min(WdfUsbTargetPipeAbortSynchronously(pipe, none, &ANYWAY));
                    status = status.min(WdfUsbTargetPipeResetSynchronously(pipe, none, &ANYWAY));
                }
                status
            }
            order::RESET => WdfUsbTargetDeviceResetPortSynchronously(own.usb),
            order::CYCLE => WdfUsbTargetDeviceCyclePortSynchronously(own.usb),
            order::CHOOSE => {
                const SETTING: u32 = 0x11;
                let how = SelectSetting {
                    size: size_of::<SelectSetting>() as u32,
                    kind: SETTING,
                    setting: 0,
                };
                match WdfUsbInterfaceSelectSetting(own.interface, null(), &how) {
                    status if status < 0 => status,
                    _ => find_pipes(own),
                }
            }
            order::ECHO | order::KEEP | order::ABOUT | order::REFUSED => INVALID_PARAMETER,
            _ => INVALID_DEVICE_REQUEST,
        };
        WdfRequestCompleteWithInformation(request, status, count.into());
    }
}

// --- The driver ---

unsafe extern "win64" fn add_device(_driver: Handle, mut init: Handle) -> i32 {
    const ALL_AT_ONCE: u32 = 2;
    unsafe {
        let calls = PowerCalls {
            size: size_of::<PowerCalls>() as u32,
            prepare: Some(prepare),
            ..PowerCalls::default()
        };
        WdfDeviceInitSetPnpPowerEventCallbacks(init, &calls);
        let mut device = null_mut();
        attempt!(WdfDeviceCreate(
            &mut init,
            &Attributes::new(null_mut(), &OWN),
            &mut device
        ));
        attempt!(WdfDeviceCreateDeviceInterface(device, &INTERFACE, null()));
        // The device has no name: it is a link to what is below. Each one has the first that is free.
        let links = [
            text!(r"\DosDevices\UsbFramework0"),
            text!(r"\DosDevices\UsbFramework1"),
        ];
        let mut all = links.iter();
        if !all.any(|link| WdfDeviceCreateSymbolicLink(device, link) == SUCCESS) {
            return INVALID_PARAMETER;
        }
        let config = QueueConfig {
            size: size_of::<QueueConfig>() as u32,
            dispatch: ALL_AT_ONCE,
            is_managed: 2,
            allows_empty: 0,
            is_default: 1,
            any: 0,
            read: 0,
            write: 0,
            control: Some(control),
            internal_control: 0,
            stop: None,
            resume: 0,
            cancelled: 0,
            limit: u32::MAX,
            driver: null_mut(),
        };
        WdfIoQueueCreate(device, &config, null(), null_mut())
    }
}

/// `DriverUnload` of the framework: it is called from the own one, as the library of Microsoft does.
static mut THEIRS: Option<Unload> = None;
type Unload = unsafe extern "win64" fn(*mut c_void);

/// The fields of a `DRIVER_OBJECT` up to this one take this much.
const UNLOAD: usize = 0x68;

unsafe extern "win64" fn unload(driver: *mut c_void) {
    unsafe {
        if let Some(theirs) = THEIRS {
            theirs(driver);
        }
        unbind(null());
    }
}

/// Where it starts.
///
/// # Safety
///
/// Only the kernel calls it, once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(driver: *mut c_void, key: *const Text) -> i32 {
    unsafe {
        attempt!(bind(driver, key));
        let config = DriverConfig {
            size: size_of::<DriverConfig>() as u32,
            add: Some(add_device),
            unload: None,
            flags: 0,
            tag: 0,
        };
        let status = WdfDriverCreate(driver, key, null(), &config, null_mut());
        if status < 0 {
            unbind(key);
            return status;
        }
        let place = driver.byte_add(UNLOAD).cast::<Option<Unload>>();
        THEIRS = place.replace(Some(unload));
    }
    SUCCESS
}
