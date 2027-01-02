//! `amd_microphone.sys`: the microphones of the laptops with a processor of AMD that are connected to its audio
//! coprocessor, and not to the sound card. It is not in the kernel: it is downloaded when there is one, from
//! `windrost-drivers`.
//!
//! It is as the drivers of Windows are (WDM), but only works in windrost, which is who records.

#![no_std]

mod acp;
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
mod offer;

use acp::{Bus, Chip, REGISTERS, SIZE};
use bus::*;
use core::ptr::null_mut;
use ntoskrnl::*;
use offer::Recorder;

const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn IoGetDmaAdapter(
        device: *mut Device,
        description: *const Description,
        registers: *mut u32,
    ) -> *mut Adapter;
    fn KeStallExecutionProcessor(microseconds: u32);
}

/// `DEVICE_DESCRIPTION`.
#[repr(C)]
#[derive(Default)]
struct Description {
    version: u32,
    is_master: u8,
    scatters: u8,
    rest: [u8; 2],
    is_32_bit: u8,
    others: [u8; 3],
    bus: u32,
    channel: u32,
    interface: u32,
    width: u32,
    speed: u32,
    maximum: u32,
    port: u32,
}

#[repr(C)]
struct Adapter {
    version: u16,
    size: u16,
    operations: *const Operations,
}

/// `DMA_OPERATIONS`, up to where it is needed.
#[repr(C)]
struct Operations {
    size: u32,
    put: unsafe extern "win64" fn(*mut Adapter),
    allocate: unsafe extern "win64" fn(*mut Adapter, u32, *mut u64, u8) -> *mut u8,
    free: unsafe extern "win64" fn(*mut Adapter, u32, u64, *mut u8, u8),
}

struct Registers(*mut u8);

// SAFETY: they are mapped while the device is started, and `REGISTERS` fit.
unsafe impl Bus for Registers {
    fn read(&self, register: usize) -> u32 {
        unsafe { self.0.add(register).cast::<u32>().read_volatile() }
    }

    fn write(&self, register: usize, value: u32) {
        unsafe { self.0.add(register).cast::<u32>().write_volatile(value) };
    }

    fn wait(&self, microseconds: u32) {
        unsafe { KeStallExecutionProcessor(microseconds) };
    }
}

/// The extension of the device.
struct Own {
    /// That of the bus, and the one below.
    bus: *mut Device,
    below: *mut Device,
    registers: *mut u8,
    size: usize,
    adapter: *mut Adapter,
    /// The memory that the coprocessor goes round, and where it sees it.
    data: *mut u8,
    place: u64,
    recorder: Option<Recorder<Registers>>,
    /// How windrost knows it, or zero.
    microphone: u64,
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

// Starting and stopping.

unsafe fn start(device: *mut Device, list: *const u32) -> i32 {
    unsafe {
        let own = own(device);
        let resources = Given::all(list);
        let memory = resources.iter().find(|one| one.kind == Given::MEMORY);
        let Some(memory) = memory.copied() else {
            return INSUFFICIENT_RESOURCES;
        };
        own.size = memory.second as u32 as usize;
        if own.size < REGISTERS {
            return INSUFFICIENT_RESOURCES;
        }
        own.registers = MmMapIoSpace(memory.first, own.size, 0);
        let description = Description {
            version: 1,
            is_master: 1,
            scatters: 1,
            is_32_bit: 1,
            interface: 5,
            maximum: SIZE as u32,
            ..Description::default()
        };
        let mut registers = 0;
        own.adapter = IoGetDmaAdapter(own.bus, &description, &mut registers);
        if own.registers.is_null() || own.adapter.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let allocate = (*(*own.adapter).operations).allocate;
        own.data = allocate(own.adapter, SIZE as u32, &mut own.place, 1);
        if own.data.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        own.data.write_bytes(0, SIZE);
        let recorder = own.recorder.insert(Recorder {
            chip: Chip::new(Registers(own.registers), own.place),
            data: own.data.cast_const().cast(),
        });
        match recorder.chip.has_microphones() {
            Ok(true) => {}
            Ok(false) => {
                DbgPrint(c"amd_microphone: it has no microphones\n".as_ptr());
                return NOT_SUPPORTED;
            }
            Err(failure) => {
                offer::say(failure);
                return DEVICE_NOT_READY;
            }
        }
        match offer::offer(recorder) {
            Ok(id) => own.microphone = id,
            Err(status) => return status,
        }
        DbgPrint(c"amd_microphone: it is ready\n".as_ptr());
        SUCCESS
    }
}

/// Also what has been left halfway.
unsafe fn stop(own: &mut Own) {
    unsafe {
        if own.microphone != 0 {
            offer::let_go(core::mem::take(&mut own.microphone));
        }
        own.recorder = None;
        if !own.adapter.is_null() {
            let operations = &*(*own.adapter).operations;
            if !own.data.is_null() {
                let data = core::mem::replace(&mut own.data, null_mut());
                (operations.free)(own.adapter, SIZE as u32, own.place, data, 1);
            }
            (operations.put)(own.adapter);
            own.adapter = null_mut();
        }
        if !own.registers.is_null() {
            MmUnmapIoSpace(own.registers, own.size);
            own.registers = null_mut();
        }
    }
}

unsafe extern "win64" fn plug_and_play(device: *mut Device, irp: *mut Irp) -> i32 {
    const STARTS: u8 = 0;
    const REMOVES: u8 = 2;
    unsafe {
        let own = own(device);
        match (*(*irp).stack).minor {
            STARTS => {
                let mut status = forward(own.below, irp);
                if status >= 0 {
                    status = start(device, (*(*irp).stack).parameters[1] as *const u32);
                }
                finish(irp, status, 0)
            }
            REMOVES => {
                stop(own);
                (*irp).status = SUCCESS;
                let below = own.below;
                let status = pass(below, irp);
                IoDetachDevice(below);
                IoDeleteDevice(device);
                status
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

// The driver.

unsafe extern "win64" fn add_device(driver: *mut Driver, bus: *mut Device) -> i32 {
    unsafe {
        let mut device = null_mut();
        let size = size_of::<Own>() as u32;
        let status = IoCreateDevice(driver, size, null_mut(), 0x22, 0x100, 0, &mut device);
        if status < 0 {
            return status;
        }
        let own = (*device).extension.cast::<Own>();
        own.write(Own {
            bus,
            below: null_mut(),
            registers: null_mut(),
            size: 0,
            adapter: null_mut(),
            data: null_mut(),
            place: 0,
            recorder: None,
            microphone: 0,
        });
        (*own).below = IoAttachDeviceToDeviceStack(device, bus);
        if (*own).below.is_null() {
            IoDeleteDevice(device);
            return DEVICE_NOT_READY;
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
        for (which, routine) in [
            (0, open_or_close as Dispatch),
            (2, open_or_close),
            (18, open_or_close),
            (22, power),
            (27, plug_and_play),
        ] {
            (*driver).major[which] = Some(routine);
        }
        (*driver).unload = Some(unload);
        (*((*driver).extension as *mut Extension)).add_device = add_device;
    }
    SUCCESS
}
