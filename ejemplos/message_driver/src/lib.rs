//! A driver whose device interrupts with messages (MSI-X), for `edu.rs`: the `igb` of QEMU, which is
//! a network card 82576 of Intel. Of the card it only uses that it writes the message that it is
//! told, as its data sheet documents; the network is left alone.

#![no_std]

#[path = "../../edu_driver/src/bus.rs"]
#[allow(dead_code, reason = "it is shared with the other one")]
mod bus;
#[path = "../../test_driver/src/ntoskrnl.rs"]
#[allow(dead_code, reason = "it is shared with the other ones")]
mod ntoskrnl;

use bus::*;
use core::ptr::null_mut;
use ntoskrnl::*;

/// The orders.
mod order {
    const fn code(number: u32) -> u32 {
        0x22 << 16 | number << 2
    }
    /// `Report`.
    pub const REPORT: u32 = code(0x800);
    /// The card writes the message of an entry of its table.
    pub const RAISE: u32 = code(0x801);
    /// The table is changed: what is done, the entry, and the message.
    pub const CHANGE: u32 = code(0x802);
}

/// The entries that the table of the card has.
const ENTRIES: usize = 10;

/// What the program reads.
#[repr(C)]
#[derive(Clone, Copy)]
struct Report {
    /// The version with which it has been connected: 2 for a line, and 3 for messages.
    version: u32,
    /// How many messages there are, and how many resources.
    count: u32,
    resources: u32,
    /// The times that something was not as it had to be.
    wrong: u32,
    /// Of each message, how many have arrived, and in which processor the last one.
    arrived: [u32; ENTRIES],
    processors: [u32; ENTRIES],
}

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn IoConnectInterruptEx(parameters: *mut Connect) -> i32;
    fn IoDisconnectInterruptEx(parameters: *mut Disconnect);
    fn KeSynchronizeExecution(
        interrupt: u64,
        routine: unsafe extern "win64" fn(*mut Copied) -> u8,
        context: *mut Copied,
    ) -> u8;
    fn KeGetCurrentProcessorNumberEx(target: *mut u32) -> u32;
}

/// `{2B7E4D19-93A5-4E0C-8B61-C4F05A3D7E22}`.
static INTERFACE: Guid = [
    0x19, 0x4D, 0x7E, 0x2B, 0xA5, 0x93, 0x0C, 0x4E, 0x8B, 0x61, 0xC4, 0xF0, 0x5A, 0x3D, 0x7E, 0x22,
];

/// `GUID_MSIX_TABLE_CONFIG_INTERFACE`.
static TABLE: Guid = [
    0x0B, 0x46, 0x6A, 0x1A, 0x4F, 0x19, 0x5D, 0x45, 0xB3, 0x4B, 0xB8, 0x4C, 0x5B, 0x05, 0x71, 0x2B,
];

const MESSAGE: u32 = 3;

/// `IO_CONNECT_INTERRUPT_PARAMETERS`, of the version of the messages.
#[repr(C)]
struct Connect {
    version: u32,
    device: *mut Device,
    result: *mut u64,
    service: unsafe extern "win64" fn(u64, *mut Own, u32) -> u8,
    context: *mut Own,
    lock: *mut u64,
    synchronize_level: u8,
    saves_float: u8,
    fallback: unsafe extern "win64" fn(u64, *mut Own) -> u8,
}

#[repr(C)]
struct Disconnect {
    version: u32,
    connected: u64,
}

/// `IO_INTERRUPT_MESSAGE_INFO`, and one of its entries.
#[repr(C)]
struct Information {
    level: u8,
    count: u32,
    entries: [Entry; 0],
}

#[repr(C)]
struct Entry {
    place: u64,
    processors: u64,
    interrupt: u64,
    data: u32,
    vector: u32,
    level: u8,
    mode: u32,
    polarity: u32,
}

/// `PCI_MSIX_TABLE_CONFIG_INTERFACE`, as it is asked for.
type Interface = [u64; 7];

mod register {
    /// What makes the messages be written, one bit for each.
    pub const RAISE: usize = 0x1520;
    pub const ALLOW: usize = 0x1524;
    pub const FORBID: usize = 0x1528;
    /// Those that are forgotten when they are written.
    pub const AUTOMATIC: usize = 0x152C;
    pub const MODE: usize = 0x1514;
}
/// `MODE`: each cause has its message.
const SEVERAL: u32 = 0x10;
const ALL: u32 = (1 << ENTRIES) - 1;

/// The extension of the device.
struct Own {
    bus: *mut Device,
    below: *mut Device,
    registers: *mut u8,
    size: usize,
    interface: UnicodeString,
    /// The table, or the interrupt of the line.
    connected: u64,
    table: Interface,
    report: Report,
}

impl Own {
    unsafe fn write(&self, register: usize, value: u32) {
        let place = unsafe { self.registers.add(register) };
        unsafe { place.cast::<u32>().write_volatile(value) };
    }

    unsafe fn entry(&self, message: u32) -> &Entry {
        unsafe {
            let entries = &raw const (*(self.connected as *const Information)).entries;
            &*entries.cast::<Entry>().add(message as usize)
        }
    }
}

unsafe fn own<'a>(device: *mut Device) -> &'a mut Own {
    unsafe { &mut *(*device).extension.cast::<Own>() }
}

// The interrupts.

unsafe extern "win64" fn written(interrupt: u64, own: *mut Own, message: u32) -> u8 {
    unsafe {
        let own = &mut *own;
        let level = (*(own.connected as *const Information)).level;
        let is_good = own.entry(message).interrupt == interrupt && KeGetCurrentIrql() == level;
        own.report.wrong += u32::from(!is_good);
        own.report.arrived[message as usize] += 1;
        own.report.processors[message as usize] = KeGetCurrentProcessorNumberEx(null_mut());
    }
    1
}

/// That of the line, which nobody pulls from.
unsafe extern "win64" fn pulled(_: u64, _: *mut Own) -> u8 {
    0
}

struct Copied {
    from: *const Report,
    to: Report,
}

unsafe extern "win64" fn copy(copied: *mut Copied) -> u8 {
    unsafe { (*copied).to = *(*copied).from };
    1
}

/// Without any arriving meanwhile: they all have the same lock.
unsafe fn report(own: &Own) -> Report {
    unsafe {
        let mut copied = Copied {
            from: &own.report,
            to: own.report,
        };
        let interrupt = match own.report.version {
            MESSAGE => own.entry(own.report.count - 1).interrupt,
            _ => own.connected,
        };
        KeSynchronizeExecution(interrupt, copy, &mut copied);
        copied.to
    }
}

// Starting and stopping.

/// Whether the table says the same as the resources.
unsafe fn agree(own: &Own, raw: &[Given], translated: &[Given]) -> bool {
    unsafe {
        let pairs = raw.iter().zip(translated);
        let pairs = pairs.filter(|(raw, _)| raw.is_message());
        raw.len() == translated.len()
            && pairs.zip(0..).all(|((raw, translated), message)| {
                let entry = own.entry(message);
                let (count, first) = (raw.first as u32 >> 16, translated.first);
                translated.is_message()
                    && count == 1
                    && (first >> 32) as u32 == entry.vector
                    && first as u32 == entry.level.into()
                    && { translated.second } == entry.processors
                    && entry.place >> 20 == 0xFEE
                    && entry.data & 0xFF == entry.vector
                    && (entry.mode, entry.polarity) == (1, 1)
            })
    }
}

unsafe fn start(device: *mut Device, lists: [u64; 4]) -> i32 {
    unsafe {
        let own = own(device);
        let [raw, translated] = [0, 1].map(|at| Given::all(lists[at] as *const u32));
        let memory = translated.iter().find(|one| one.kind == Given::MEMORY);
        let Some(&memory) = memory else {
            return INSUFFICIENT_RESOURCES;
        };
        own.size = memory.second as u32 as usize;
        own.registers = MmMapIoSpace(memory.first, own.size, 0);
        if own.registers.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        own.write(register::FORBID, ALL);
        let mut connect = Connect {
            version: MESSAGE,
            device: own.bus,
            result: &mut own.connected,
            service: written,
            context: &raw mut *own,
            lock: null_mut(),
            synchronize_level: 0,
            saves_float: 0,
            fallback: pulled,
        };
        let status = IoConnectInterruptEx(&mut connect);
        if status < 0 {
            return status;
        }
        own.report.version = connect.version;
        let resources = translated.iter().filter(|one| one.is_message());
        own.report.resources = resources.count() as u32;
        if connect.version == MESSAGE {
            own.report.count = (*(own.connected as *const Information)).count;
            let is_good = own.report.count as usize <= ENTRIES && agree(own, raw, translated);
            own.report.wrong += u32::from(!is_good);
            own.write(register::MODE, SEVERAL);
            own.write(register::AUTOMATIC, ALL);
            own.write(register::ALLOW, ALL);
        }
        let has_table = query_interface(own.below, &TABLE, &mut own.table);
        own.report.wrong += u32::from(!has_table);
        IoSetDeviceInterfaceState(&mut own.interface, 1)
    }
}

unsafe fn stop(own: &mut Own) {
    unsafe {
        IoSetDeviceInterfaceState(&mut own.interface, 0);
        if own.connected != 0 {
            own.write(register::FORBID, ALL);
            let mut disconnect = Disconnect {
                version: own.report.version,
                connected: core::mem::take(&mut own.connected),
            };
            IoDisconnectInterruptEx(&mut disconnect);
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
                    status = start(device, (*(*irp).stack).parameters);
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

/// Setting an entry, masking it, or unmasking it.
unsafe fn change(own: &Own, [what, entry, message]: [u32; 3]) -> i32 {
    type Set = unsafe extern "win64" fn(u64, u32, u32) -> i32;
    type Mask = unsafe extern "win64" fn(u64, u32) -> i32;
    unsafe {
        let [_, context, _, _, set, mask, unmask] = own.table;
        match what {
            0 => core::mem::transmute::<u64, Set>(set)(context, entry, message),
            1 => core::mem::transmute::<u64, Mask>(mask)(context, entry),
            2 => core::mem::transmute::<u64, Mask>(unmask)(context, entry),
            _ => INVALID_PARAMETER,
        }
    }
}

unsafe extern "win64" fn control(device: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let own = own(device);
        let parameters = (*(*irp).stack).parameters;
        let (output, input) = (parameters[0] as usize, parameters[1] as u32);
        let buffer = (*irp).system_buffer;
        match parameters[2] as u32 {
            order::REPORT if output >= size_of::<Report>() => {
                buffer.cast::<Report>().write_unaligned(report(own));
                finish(irp, SUCCESS, size_of::<Report>() as u64)
            }
            order::RAISE if input >= 4 => {
                let entry = buffer.cast::<u32>().read_unaligned();
                own.write(register::RAISE, 1 << entry & ALL);
                finish(irp, SUCCESS, 0)
            }
            order::CHANGE if input >= 12 => {
                let status = change(own, buffer.cast::<[u32; 3]>().read_unaligned());
                finish(irp, status, 0)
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
        let none = core::ptr::null();
        let mut status = IoRegisterDeviceInterface(bus, &INTERFACE, none, &mut own.interface);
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
    unsafe { DbgPrint(c"message_driver: unloaded\n".as_ptr()) };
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
        DbgPrint(c"message_driver: loaded\n".as_ptr());
    }
    SUCCESS
}
