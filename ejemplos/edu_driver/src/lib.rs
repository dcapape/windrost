//! The driver of a device of PCI, for `edu.rs`: the `edu` of QEMU, which is made to learn with. It
//! has registers, interrupts and memory that it copies on its own (DMA), and it is documented in
//! `docs/specs/edu.rst` of QEMU. The driver is as those of WDM are, and only uses what Microsoft
//! documents.

#![no_std]

mod bus;
#[path = "../../test_driver/src/ntoskrnl.rs"]
#[allow(dead_code, reason = "it is shared with the other one")]
mod ntoskrnl;

use bus::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use ntoskrnl::*;

/// The orders. The two low bits say how the memory is given.
mod order {
    const fn code(number: u32, method: u32) -> u32 {
        0x22 << 16 | number << 2 | method
    }
    /// What it says that it is, how many times it has interrupted (and in the second byte, whether it
    /// does with messages), its maker according to the bus, the setting of its key, and its hardware
    /// IDs.
    pub const INFORMATION: u32 = code(0x800, 0);
    /// It is calculated by the device, which interrupts when it ends.
    pub const FACTORIAL: u32 = code(0x801, 0);
    /// Goes to the memory of the device and comes back.
    pub const COPY: u32 = code(0x802, 0);
    /// The same, one half at a time and straight from the memory of the program.
    pub const SEND: u32 = code(0x803, 1);
    pub const FETCH: u32 = code(0x804, 2);
}

/// What it uses besides `test_driver`.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn IoGetDeviceProperty(
        device: *mut Device,
        property: u32,
        size: u32,
        target: *mut c_void,
        needed: *mut u32,
    ) -> i32;
    fn IoOpenDeviceRegistryKey(
        device: *mut Device,
        which: u32,
        access: u32,
        handle: *mut u64,
    ) -> i32;
    fn IoConnectInterruptEx(parameters: *mut Connect) -> i32;
    fn IoDisconnectInterruptEx(parameters: *mut Disconnect);
    fn KeSynchronizeExecution(
        interrupt: u64,
        routine: unsafe extern "win64" fn(*mut Own) -> u8,
        context: *mut Own,
    ) -> u8;
    fn IoGetDmaAdapter(
        device: *mut Device,
        description: *const Description,
        registers: *mut u32,
    ) -> *mut Adapter;
    fn KeLowerIrql(irql: u8);
    fn KeRaiseIrqlToDpcLevel() -> u8;
}

/// `{8C2B1E5A-6D0F-4C37-9E42-5A7710C3E0D1}`.
static INTERFACE: Guid = [
    0x5A, 0x1E, 0x2B, 0x8C, 0x0F, 0x6D, 0x37, 0x4C, 0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1,
];

/// `IO_CONNECT_INTERRUPT_PARAMETERS`, of the version that has everything.
#[repr(C)]
struct Connect {
    version: u32,
    device: *mut Device,
    result: *mut u64,
    service: unsafe extern "win64" fn(u64, *mut Own) -> u8,
    context: *mut Own,
    lock: *mut u64,
    synchronize_level: u8,
    saves_float: u8,
    is_shared: u8,
    vector: u32,
    level: u8,
    mode: u32,
    affinity: u64,
}

#[repr(C)]
struct Disconnect {
    version: u32,
    interrupt: u64,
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

type Scattered = unsafe extern "win64" fn(*mut Device, *mut Irp, *mut Pieces, *mut Transfer);

/// `DMA_OPERATIONS`.
#[repr(C)]
struct Operations {
    size: u32,
    put: unsafe extern "win64" fn(*mut Adapter),
    allocate: unsafe extern "win64" fn(*mut Adapter, u32, *mut u64, u8) -> *mut u8,
    free: unsafe extern "win64" fn(*mut Adapter, u32, u64, *mut u8, u8),
    others: [u64; 7],
    scatter: unsafe extern "win64" fn(
        *mut Adapter,
        *mut Device,
        *mut Mdl,
        *mut u8,
        u32,
        Scattered,
        *mut Transfer,
        u8,
    ) -> i32,
    gather: unsafe extern "win64" fn(*mut Adapter, *mut Pieces, u8),
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Piece {
    place: u64,
    size: u32,
    reserved: u64,
}

#[repr(C)]
struct Pieces {
    count: u32,
    reserved: u64,
}

struct Transfer {
    event: Event,
    pieces: *mut Pieces,
}

mod register {
    pub const IDENTITY: usize = 0x00;
    pub const FACTORIAL: usize = 0x08;
    pub const STATUS: usize = 0x20;
    pub const PENDING: usize = 0x24;
    pub const ACKNOWLEDGE: usize = 0x64;
    pub const SOURCE: usize = 0x80;
    pub const TARGET: usize = 0x88;
    pub const COUNT: usize = 0x90;
    pub const COMMAND: usize = 0x98;
}
/// `STATUS`: it interrupts when it has the factorial.
const INTERRUPTS: u32 = 0x80;
/// `COMMAND`.
const START: u64 = 1;
const TO_MEMORY: u64 = 2;
const TELL: u64 = 4;
/// Where the device has its memory, and how much it is.
const MEMORY: u64 = 0x40000;
const MEMORY_SIZE: u32 = 4096;

/// The extension of the device.
struct Own {
    /// That of the bus, and the one below.
    bus: *mut Device,
    below: *mut Device,
    registers: *mut u8,
    size: usize,
    interrupt: u64,
    interface: UnicodeString,
    adapter: *mut Adapter,
    common: *mut u8,
    common_place: u64,
    /// Whether it writes it (MSI), instead of pulling from its line.
    is_message: bool,
    interrupts: u32,
    pending: AtomicU32,
    dpc: Dpc,
    /// The one of `FACTORIAL`.
    waiting: AtomicU64,
    copied: Event,
    /// Only one uses the memory of the device.
    mutex: FastMutex,
}

impl Own {
    unsafe fn read(&self, register: usize) -> u32 {
        unsafe { self.registers.add(register).cast::<u32>().read_volatile() }
    }

    unsafe fn write(&self, register: usize, value: u32) {
        let place = unsafe { self.registers.add(register) };
        unsafe { place.cast::<u32>().write_volatile(value) };
    }

    unsafe fn write_long(&self, register: usize, value: u64) {
        let place = unsafe { self.registers.add(register) };
        unsafe { place.cast::<u64>().write_volatile(value) };
    }

    /// The device copies on its own, between a place of the memory and its own.
    unsafe fn copy(&mut self, place: u64, within: u32, size: u32, is_back: bool) -> i32 {
        const FIVE_SECONDS: i64 = -50_000_000;
        let inside = MEMORY + u64::from(within);
        let (source, target) = if is_back {
            (inside, place)
        } else {
            (place, inside)
        };
        unsafe {
            KeResetEvent(&mut self.copied);
            self.write_long(register::SOURCE, source);
            self.write_long(register::TARGET, target);
            self.write_long(register::COUNT, size.into());
            let direction = if is_back { TO_MEMORY } else { 0 };
            self.write_long(register::COMMAND, START | TELL | direction);
            let event = (&raw mut self.copied).cast();
            KeWaitForSingleObject(event, 0, 0, 0, &FIVE_SECONDS)
        }
    }
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

// The interrupts.

unsafe extern "win64" fn interrupted(_: u64, own: *mut Own) -> u8 {
    unsafe {
        let own = &mut *own;
        let pending = own.read(register::PENDING);
        if pending == 0 {
            return 0;
        }
        own.write(register::ACKNOWLEDGE, pending);
        own.interrupts += 1;
        own.pending.fetch_or(pending, SeqCst);
        KeInsertQueueDpc(&mut own.dpc, 0, 0);
    }
    1
}

unsafe extern "win64" fn deferred(_: *mut Dpc, own: u64, _: u64, _: u64) {
    const OF_COPY: u32 = 0x100;
    unsafe {
        let own = &mut *(own as *mut Own);
        let pending = own.pending.swap(0, SeqCst);
        if pending & OF_COPY != 0 {
            KeSetEvent(&mut own.copied, 0, 0);
        }
        if pending & !OF_COPY != 0 {
            let irp = own.waiting.swap(0, SeqCst) as *mut Irp;
            if !irp.is_null() {
                let result = own.read(register::FACTORIAL);
                (*irp).system_buffer.cast::<u32>().write_unaligned(result);
                finish(irp, SUCCESS, 4);
            }
        }
    }
}

unsafe extern "win64" fn count_interrupts(own: *mut Own) -> u8 {
    unsafe { (*own).interrupts as u8 }
}

// Starting and stopping.

unsafe fn start(device: *mut Device, list: *const u32) -> i32 {
    const WHOLE: u32 = 1;
    unsafe {
        let own = own(device);
        let resources = Given::all(list);
        let of_kind = |kind: u8| resources.iter().find(|one| one.kind == kind).copied();
        let (Some(memory), Some(interrupt)) = (of_kind(Given::MEMORY), of_kind(Given::INTERRUPT))
        else {
            return INSUFFICIENT_RESOURCES;
        };
        own.size = memory.second as u32 as usize;
        own.registers = MmMapIoSpace(memory.first, own.size, 0);
        let description = Description {
            version: 1,
            is_master: 1,
            scatters: 1,
            is_32_bit: 1,
            interface: 5,
            maximum: MEMORY_SIZE,
            ..Description::default()
        };
        let mut registers = 0;
        own.adapter = IoGetDmaAdapter(own.bus, &description, &mut registers);
        if own.registers.is_null() || own.adapter.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let allocate = (*(*own.adapter).operations).allocate;
        own.common = allocate(own.adapter, MEMORY_SIZE, &mut own.common_place, 1);
        if own.common.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let mut connect = Connect {
            version: WHOLE,
            device: own.bus,
            result: &mut own.interrupt,
            service: interrupted,
            context: &raw mut *own,
            lock: null_mut(),
            synchronize_level: interrupt.first as u8,
            saves_float: 0,
            is_shared: u8::from(!interrupt.is_message()),
            vector: (interrupt.first >> 32) as u32,
            level: interrupt.first as u8,
            mode: (interrupt.flags & 1).into(),
            affinity: interrupt.second,
        };
        own.is_message = interrupt.is_message();
        let status = IoConnectInterruptEx(&mut connect);
        if status < 0 {
            return status;
        }
        own.write(register::STATUS, INTERRUPTS);
        IoSetDeviceInterfaceState(&mut own.interface, 1)
    }
}

/// Also what has been left halfway.
unsafe fn stop(own: &mut Own) {
    unsafe {
        IoSetDeviceInterfaceState(&mut own.interface, 0);
        if own.interrupt != 0 {
            own.write(register::STATUS, 0);
            let mut disconnect = Disconnect {
                version: 1,
                interrupt: core::mem::take(&mut own.interrupt),
            };
            IoDisconnectInterruptEx(&mut disconnect);
        }
        KeFlushQueuedDpcs();
        if !own.adapter.is_null() {
            let operations = &*(*own.adapter).operations;
            if !own.common.is_null() {
                (operations.free)(own.adapter, MEMORY_SIZE, own.common_place, own.common, 1);
                own.common = null_mut();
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

// What is asked of it.

/// The maker, which is read with the interface of the bus.
unsafe fn vendor(own: &Own) -> u32 {
    /// `GUID_BUS_INTERFACE_STANDARD`.
    static STANDARD: Guid = [
        0x80, 0x82, 0x6B, 0x49, 0x25, 0x6F, 0xD0, 0x11, 0xBE, 0xAF, 0x08, 0x00, 0x2B, 0xE2, 0x09,
        0x2F,
    ];
    type Read = unsafe extern "win64" fn(u64, u32, *mut u32, u32, u32) -> u32;
    type Leave = unsafe extern "win64" fn(u64);
    unsafe {
        // Size and version, context, the two that count, and the four of the bus.
        let mut interface = [0u64; 8];
        if !query_interface(own.below, &STANDARD, &mut interface) {
            return 0;
        }
        let mut found = 0;
        let read: Read = core::mem::transmute(interface[7]);
        read(interface[1], 0, &mut found, 0, 4);
        let leave: Leave = core::mem::transmute(interface[3]);
        leave(interface[1]);
        found
    }
}

/// `Setting`, which its `.inf` has written in the key of the driver.
unsafe fn setting(own: &Own) -> u32 {
    const OF_DRIVER: u32 = 2;
    const READ: u32 = 0x20019;
    const PARTIAL: u32 = 2;
    unsafe {
        let mut key = 0;
        if IoOpenDeviceRegistryKey(own.bus, OF_DRIVER, READ, &mut key) < 0 {
            return 0;
        }
        let mut name = string(wide!("Setting"));
        let (mut data, mut needed) = ([0u32; 8], 0);
        let target = data.as_mut_ptr().cast();
        let status = ZwQueryValueKey(key, &mut name, PARTIAL, target, 32, &mut needed);
        ZwClose(key);
        if status < 0 { 0 } else { data[3] }
    }
}

unsafe extern "win64" fn scattered(
    _: *mut Device,
    _: *mut Irp,
    pieces: *mut Pieces,
    transfer: *mut Transfer,
) {
    unsafe {
        (*transfer).pieces = pieces;
        KeSetEvent(&raw mut (*transfer).event, 0, 0);
    }
}

/// The memory of the program, one piece after another.
unsafe fn direct(device: *mut Device, irp: *mut Irp, size: u32, is_back: bool) -> i32 {
    unsafe {
        let own = own(device);
        let mdl = (*irp).mdl;
        if mdl.is_null() || size == 0 || size > MEMORY_SIZE {
            return INVALID_PARAMETER;
        }
        let mut transfer = Transfer {
            event: Event([0; 3]),
            pieces: null_mut(),
        };
        KeInitializeEvent(&mut transfer.event, 0, 0);
        let operations = &*(*own.adapter).operations;
        // `MmGetMdlVirtualAddress`.
        let address = (*mdl).start.add((*mdl).byte_offset as usize);
        let to_device = u8::from(!is_back);
        let before = KeRaiseIrqlToDpcLevel();
        let status = (operations.scatter)(
            own.adapter,
            device,
            mdl,
            address,
            size,
            scattered,
            &mut transfer,
            to_device,
        );
        KeLowerIrql(before);
        if status < 0 {
            return status;
        }
        KeWaitForSingleObject((&raw mut transfer.event).cast(), 0, 0, 0, null());
        let count = (*transfer.pieces).count as usize;
        let pieces = core::slice::from_raw_parts(transfer.pieces.add(1).cast::<Piece>(), count);
        ExAcquireFastMutex(&mut own.mutex);
        let (mut within, mut status) = (0, SUCCESS);
        for piece in pieces {
            status = status.max(own.copy(piece.place, within, piece.size, is_back));
            within += piece.size;
        }
        ExReleaseFastMutex(&mut own.mutex);
        let before = KeRaiseIrqlToDpcLevel();
        (operations.gather)(own.adapter, transfer.pieces, to_device);
        KeLowerIrql(before);
        status
    }
}

unsafe extern "win64" fn control(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let own = own(device);
        let parameters = (*(*irp).stack).parameters;
        let (output, input) = (parameters[0] as u32, parameters[1] as u32);
        let buffer = (*irp).system_buffer;
        match parameters[2] as u32 {
            order::INFORMATION if output >= 16 => {
                const HARDWARE: u32 = 1;
                let identity = own.read(register::IDENTITY);
                let interrupts = KeSynchronizeExecution(own.interrupt, count_interrupts, own);
                let interrupts = u32::from(interrupts) | u32::from(own.is_message) << 8;
                let numbers = [identity, interrupts, vendor(own), setting(own)];
                buffer.cast::<[u32; 4]>().write_unaligned(numbers);
                let (target, mut needed) = (buffer.add(16).cast(), 0);
                let status =
                    IoGetDeviceProperty(own.bus, HARDWARE, output - 16, target, &mut needed);
                finish(irp, status, u64::from(needed) + 16)
            }
            order::FACTORIAL if input >= 4 && output >= 4 => {
                const PENDING_RETURNED: u8 = 1;
                let of = buffer.cast::<u32>().read_unaligned();
                (*(*irp).stack).control |= PENDING_RETURNED;
                let none = own.waiting.compare_exchange(0, irp as u64, SeqCst, SeqCst);
                if none.is_err() {
                    finish(irp, DEVICE_BUSY, 0);
                    return PENDING;
                }
                own.write(register::FACTORIAL, of);
                PENDING
            }
            order::COPY if input <= MEMORY_SIZE && output >= input && input != 0 => {
                let (common, place) = (own.common, own.common_place);
                ExAcquireFastMutex(&mut own.mutex);
                common.copy_from_nonoverlapping(buffer, input as usize);
                let mut status = own.copy(place, 0, input, false);
                common.write_bytes(0, input as usize);
                if status == SUCCESS {
                    status = own.copy(place, 0, input, true);
                }
                buffer.copy_from_nonoverlapping(common, input as usize);
                ExReleaseFastMutex(&mut own.mutex);
                match status {
                    SUCCESS => finish(irp, SUCCESS, input.into()),
                    _ => finish(irp, DEVICE_NOT_READY, 0),
                }
            }
            order::SEND | order::FETCH => {
                let is_back = parameters[2] as u32 == order::FETCH;
                match direct(device, irp, output, is_back) {
                    SUCCESS => finish(irp, SUCCESS, output.into()),
                    TIMEOUT => finish(irp, DEVICE_NOT_READY, 0),
                    error => finish(irp, error, 0),
                }
            }
            _ => finish(irp, INVALID_DEVICE_REQUEST, 0),
        }
    }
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
        let own = own(device);
        own.bus = bus;
        ExInitializeFastMutex(&mut own.mutex);
        KeInitializeEvent(&mut own.copied, 1, 0);
        let context = &raw mut *own;
        KeInitializeDpc(&mut own.dpc, deferred, context.cast());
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

unsafe extern "win64" fn unload(_: *mut Driver) {
    unsafe { DbgPrint(c"edu_driver: unloaded\n".as_ptr()) };
}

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
            (14, control),
            (22, power),
            (27, plug_and_play),
        ] {
            (*driver).major[which] = Some(routine);
        }
        (*driver).unload = Some(unload);
        (*((*driver).extension as *mut Extension)).add_device = add_device;
        DbgPrint(c"edu_driver: loaded\n".as_ptr());
    }
    SUCCESS
}
