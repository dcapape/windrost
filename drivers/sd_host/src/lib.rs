//! `sd_host.sys`: the readers of SD cards that are as the SD Association says. The card becomes a drive, as a
//! USB stick does. It is not in the kernel: it is downloaded when there is one, from `windrost-drivers`.
//!
//! It is as the drivers of Windows are (WDM), but only works in windrost, which is who makes the drive.

#![no_std]

#[path = "../../../ejemplos/edu_driver/src/bus.rs"]
#[allow(dead_code, reason = "it is shared with those of the tests")]
mod bus;
mod host;
#[path = "../../../ejemplos/test_driver/src/ntoskrnl.rs"]
#[allow(
    dead_code,
    unused_macros,
    reason = "it is shared with those of the tests"
)]
mod ntoskrnl;

use bus::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};
use host::{Card, Common, Failure, Host};
use ntoskrnl::*;

const UNSUCCESSFUL: i32 = 0xC000_0001_u32 as i32;
const NO_SUCH_DEVICE: i32 = 0xC000_000E_u32 as i32;
const IO_DEVICE_ERROR: i32 = 0xC000_0185_u32 as i32;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn IoGetDmaAdapter(
        device: *mut Device,
        description: *const Description,
        registers: *mut u32,
    ) -> *mut Adapter;
    // Only windrost has these.
    fn WindrostAttachDisk(offer: *const Offer, id: *mut u64) -> i32;
    fn WindrostLetGoDisk(id: u64) -> i32;
    fn WindrostDetachDisk(id: u64);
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

/// What is said of a disk to windrost (`kernel/src/driver/disks.rs`).
#[repr(C)]
struct Offer {
    size: u32,
    flags: u32,
    sectors: u64,
    context: *mut Own,
    transfer: unsafe extern "win64" fn(*mut Own, u64, u32, *mut u8, u32) -> i32,
    flush: unsafe extern "win64" fn(*mut Own) -> i32,
}

const REMOVABLE: u32 = 1;
const ONLY_READ: u32 = 2;

/// The extension of the device.
struct Own {
    /// That of the bus, and the one below.
    bus: *mut Device,
    below: *mut Device,
    registers: *mut u8,
    size: usize,
    adapter: *mut Adapter,
    common: Common,
    host: Option<Host>,
    /// The card that is a disk now. It only changes while it is not.
    card: Option<Card>,
    /// How windrost knows it, or zero.
    disk: u64,
    /// The thread that looks at whether there is one.
    thread: u64,
    wake: Event,
    is_ending: AtomicBool,
    /// The card has to be started again.
    is_again: AtomicBool,
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

// What windrost asks for, one thing at a time.

unsafe extern "win64" fn transfer(
    own: *mut Own,
    sector: u64,
    count: u32,
    place: *mut u8,
    is_write: u32,
) -> i32 {
    let (host, card) = unsafe { (&(*own).host, &(*own).card) };
    let (Some(host), Some(card)) = (host, card) else {
        return NO_SUCH_DEVICE;
    };
    let count = count as usize;
    let end = sector.checked_add(count as u64);
    if count == 0 || count * host::SECTOR > host::MOST || end.is_none_or(|end| end > card.sectors) {
        return INVALID_PARAMETER;
    }
    let result = unsafe {
        match is_write {
            0 => host.read_sectors(card, sector, count, place),
            _ => host.write_sectors(card, sector, count, place),
        }
    };
    match result {
        Ok(()) => SUCCESS,
        Err(Failure::Gone) => NO_SUCH_DEVICE,
        Err(error) => {
            let (kind, bits) = explain(error);
            unsafe { DbgPrint(c"sd_host: error %u (%x) in a card\n".as_ptr(), kind, bits) };
            IO_DEVICE_ERROR
        }
    }
}

/// Each writing waits until the card has it.
unsafe extern "win64" fn flush(_: *mut Own) -> i32 {
    SUCCESS
}

fn explain(error: Failure) -> (u32, u32) {
    match error {
        Failure::Silent => (1, 0),
        Failure::Wrong(bits) => (2, bits),
        Failure::Gone => (3, 0),
        Failure::Strange => (4, 0),
    }
}

// Whoever looks at whether there is a card.

unsafe extern "win64" fn look_after(own: *mut c_void) {
    const EVERY: i64 = -5_000_000;
    let own = own.cast::<Own>();
    // One that cannot be used is left alone until it is taken out.
    let mut is_bad = false;
    unsafe {
        while !(*own).is_ending.load(SeqCst) {
            let Some(host) = &(*own).host else { break };
            let is_again = (*own).is_again.swap(false, SeqCst);
            if (*own).disk != 0 && (is_again || host.has_left()) {
                WindrostDetachDisk(core::mem::take(&mut (*own).disk));
                (*own).card = None;
                host.stop();
            }
            if !host.has_card() {
                is_bad = false;
            } else if (*own).disk == 0 && !is_bad && host.is_stable() {
                is_bad = !offer(own, host);
            }
            KeWaitForSingleObject((&raw mut (*own).wake).cast(), 0, 0, 0, &EVERY);
        }
        PsTerminateSystemThread(SUCCESS);
    }
}

/// Starts the card that there is, and makes a disk of it.
unsafe fn offer(own: *mut Own, host: &Host) -> bool {
    const TIMES: usize = 3;
    let mut result = Err(Failure::Gone);
    for _ in 0..TIMES {
        result = host.open();
        if result.is_ok() || !host.has_card() {
            break;
        }
    }
    unsafe {
        let card = match result {
            Ok(card) => card,
            Err(error) => {
                let (kind, bits) = explain(error);
                let text = c"sd_host: a card that cannot be used: error %u (%x)\n";
                DbgPrint(text.as_ptr(), kind, bits);
                host.stop();
                return false;
            }
        };
        let megabytes = (card.sectors / 2048) as u32;
        DbgPrint(c"sd_host: a card of %u MB\n".as_ptr(), megabytes);
        (*own).card = Some(card);
        let offer = Offer {
            size: size_of::<Offer>() as u32,
            flags: REMOVABLE | if card.can_write { 0 } else { ONLY_READ },
            sectors: card.sectors,
            context: own,
            transfer,
            flush,
        };
        WindrostAttachDisk(&offer, &raw mut (*own).disk) >= 0
    }
}

// Starting and stopping.

/// In which of its places the controller says that its registers are.
unsafe fn place_of_registers(own: &Own) -> usize {
    /// `GUID_BUS_INTERFACE_STANDARD`.
    static STANDARD: Guid = [
        0x80, 0x82, 0x6B, 0x49, 0x25, 0x6F, 0xD0, 0x11, 0xBE, 0xAF, 0x08, 0x00, 0x2B, 0xE2, 0x09,
        0x2F,
    ];
    const SLOTS: u32 = 0x40;
    type Read = unsafe extern "win64" fn(u64, u32, *mut u8, u32, u32) -> u32;
    type Leave = unsafe extern "win64" fn(u64);
    unsafe {
        // Size and version, context, the two that count, and the four of the bus.
        let mut interface = [0u64; 8];
        if !query_interface(own.below, &STANDARD, &mut interface) {
            return 0;
        }
        let mut slots = 0;
        let read: Read = core::mem::transmute(interface[7]);
        read(interface[1], 0, &mut slots, SLOTS, 1);
        let leave: Leave = core::mem::transmute(interface[3]);
        leave(interface[1]);
        usize::from(slots & 7)
    }
}

unsafe fn start(device: *mut Device, list: *const u32) -> i32 {
    /// What the specification gives to each reader.
    const REGISTERS: usize = 0x100;
    unsafe {
        let own = own(device);
        let resources = Given::all(list);
        let places = || resources.iter().filter(|one| one.kind == Given::MEMORY);
        let chosen = places().nth(place_of_registers(own)).or(places().next());
        let Some(memory) = chosen.copied() else {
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
            maximum: Common::SIZE as u32,
            ..Description::default()
        };
        let mut registers = 0;
        own.adapter = IoGetDmaAdapter(own.bus, &description, &mut registers);
        if own.registers.is_null() || own.adapter.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let allocate = (*(*own.adapter).operations).allocate;
        let size = Common::SIZE as u32;
        own.common.data = allocate(own.adapter, size, &mut own.common.place, 1);
        if own.common.data.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let host = Host::new(own.registers, own.common);
        let (version, abilities) = host.about();
        let text = c"sd_host: a reader of the version %u, with %08x\n";
        DbgPrint(text.as_ptr(), version, abilities);
        // There is nobody there.
        if abilities == u32::MAX {
            return DEVICE_NOT_READY;
        }
        own.host = Some(host);
        KeInitializeEvent(&mut own.wake, 1, 0);
        own.is_ending.store(false, SeqCst);
        let mut handle = 0;
        let context = (&raw mut *own).cast();
        let status = PsCreateSystemThread(
            &mut handle,
            0x1F_FFFF,
            null_mut(),
            0,
            null_mut(),
            look_after,
            context,
        );
        if status >= 0 {
            own.thread = handle;
        }
        status
    }
}

/// Also what has been left halfway.
unsafe fn stop(own: &mut Own) {
    unsafe {
        if own.thread != 0 {
            own.is_ending.store(true, SeqCst);
            KeSetEvent(&mut own.wake, 0, 0);
            let mut thread = null_mut();
            let handle = core::mem::take(&mut own.thread);
            if ObReferenceObjectByHandle(handle, 0, 0, 0, &mut thread, null_mut()) >= 0 {
                KeWaitForSingleObject(thread, 0, 0, 0, null());
                ObfDereferenceObject(thread as u64);
            }
            ZwClose(handle);
        }
        if own.disk != 0 {
            WindrostDetachDisk(core::mem::take(&mut own.disk));
        }
        own.card = None;
        if let Some(host) = own.host.take() {
            host.stop();
        }
        if !own.adapter.is_null() {
            let operations = &*(*own.adapter).operations;
            if !own.common.data.is_null() {
                let Common { data, place } = own.common;
                (operations.free)(own.adapter, Common::SIZE as u32, place, data, 1);
                own.common.data = null_mut();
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
    const QUERIES: u8 = 1;
    const REMOVES: u8 = 2;
    const CANCELS: u8 = 3;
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
            QUERIES => {
                // Something in the card is open.
                if WindrostLetGoDisk(own.disk) < 0 {
                    return finish(irp, UNSUCCESSFUL, 0);
                }
                (*irp).status = SUCCESS;
                pass(own.below, irp)
            }
            CANCELS => {
                own.is_again.store(true, SeqCst);
                (*irp).status = SUCCESS;
                pass(own.below, irp)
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
            common: Common {
                data: null_mut(),
                place: 0,
            },
            host: None,
            card: None,
            disk: 0,
            thread: 0,
            wake: Event([0; 3]),
            is_ending: AtomicBool::new(false),
            is_again: AtomicBool::new(false),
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
