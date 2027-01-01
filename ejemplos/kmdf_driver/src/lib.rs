//! A driver made with KMDF, for `framework.rs`: what most of those of today are made with. It drives
//! the same device as `edu_driver`, the `edu` of QEMU, and is asked for the same. It only uses what
//! the headers that Microsoft publishes say.

#![no_std]

mod card;
mod children;
#[allow(dead_code, reason = "`usb_framework_driver` uses the rest")]
mod wdf;

use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use wdf::*;

/// The orders. The two low bits say how the memory is given.
mod order {
    const fn code(number: u32, method: u32) -> u32 {
        0x22 << 16 | number << 2 | method
    }
    // The same as those of `edu_driver`.
    pub const INFORMATION: u32 = code(0x800, 0);
    pub const FACTORIAL: u32 = code(0x801, 0);
    pub const COPY: u32 = code(0x802, 0);
    pub const SEND: u32 = code(0x803, 1);
    pub const FETCH: u32 = code(0x804, 2);
    /// Does not end until it is cancelled.
    pub const WAIT: u32 = code(0x805, 0);
    /// Turns the text around, after a time and from a thread.
    pub const LATER: u32 = code(0x806, 0);
    /// How many times each thing has happened: `Counts`.
    pub const COUNTS: u32 = code(0x807, 0);
    // Those of the card, which has several interrupts.
    pub const RAISE: u32 = code(0x808, 0);
    pub const REPORT: u32 = code(0x809, 0);
    // Those of the devices that there are in this one: their number is what it is given.
    pub const ADD: u32 = code(0x80A, 0);
    pub const REMOVE: u32 = code(0x80B, 0);
    /// How many there are, and the sum of their numbers.
    pub const CHILDREN: u32 = code(0x80C, 0);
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
const MEMORY_SIZE: usize = 4096;

const SUCCESS: i32 = 0;
const NOT_SUPPORTED: i32 = 0xC000_00BB_u32 as i32;
const CANCELLED: i32 = 0xC000_0120_u32 as i32;
const INVALID_PARAMETER: i32 = 0xC000_000D_u32 as i32;
const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010_u32 as i32;
const INSUFFICIENT_RESOURCES: i32 = 0xC000_009A_u32 as i32;

/// That of `edu_driver`.
static INTERFACE: Guid = (
    0x8C2B_1E5A,
    0x6D0F,
    0x4C37,
    [0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1],
);
/// `GUID_BUS_INTERFACE_STANDARD`.
static STANDARD: Guid = (
    0x496B_8280,
    0x6F25,
    0x11D0,
    [0xBE, 0xAF, 0x08, 0x00, 0x2B, 0xE2, 0x09, 0x2F],
);

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn DbgPrint(format: *const u8, ...) -> i32;
    fn MmMapIoSpace(place: u64, size: usize, cache: u32) -> *mut u8;
    fn MmUnmapIoSpace(address: *mut u8, size: usize);
    fn KeBugCheckEx(code: u32, one: u64, two: u64, three: u64, four: u64);
    fn KeGetCurrentIrql() -> u8;
}

// Those that the compiler puts on its own. They are also of the kernel, and not of a C library.
#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn memcpy(target: *mut c_void, source: *const c_void, size: usize) -> *mut c_void;
    fn memset(target: *mut c_void, byte: i32, size: usize) -> *mut c_void;
}

type Copy = unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> *mut c_void;
type Fill = unsafe extern "C" fn(*mut c_void, i32, usize) -> *mut c_void;
/// So that they are taken from there.
#[used]
static USED: (Copy, Fill) = (memcpy, memset);

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2");

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, 0, 0, 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

/// What the program reads.
#[repr(C)]
struct Counts {
    prepared: AtomicU32,
    entered: AtomicU32,
    left: AtomicU32,
    opened: AtomicU32,
    closed: AtomicU32,
    /// The times that something has come where it should not have.
    wrong: AtomicU32,
}

/// What is being copied.
#[derive(Clone, Copy)]
enum Job {
    None,
    /// Through the memory in a row: out, and back.
    Around {
        request: Handle,
        size: usize,
        is_back: bool,
    },
    /// The memory of the program, one piece after another.
    Pieces {
        list: *const Pieces,
        next: u32,
        within: u64,
        is_back: bool,
    },
}

/// The context of the device.
struct Own {
    registers: *mut u8,
    size: usize,
    interrupt: Handle,
    /// Those that wait for the factorial.
    waiting: Handle,
    /// One at a time: only one uses the memory of the device.
    copies: Handle,
    /// Of whoever uses `job`.
    lock: Handle,
    job: Job,
    transaction: Handle,
    common: *mut u8,
    common_place: u64,
    interrupts: u32,
    pending: u32,
    counts: Counts,
    /// Whether it is the card, and not `edu`.
    is_card: bool,
    card: card::Report,
}

static OWN: ContextType = ContextType {
    size: size_of::<ContextType>() as u32,
    name: c"Own".as_ptr().cast(),
    length: size_of::<Own>(),
    unique: &OWN,
    evaluate: 0,
};

/// The context of `LATER`'s timer.
static LATER: ContextType = ContextType {
    size: size_of::<ContextType>() as u32,
    name: c"Later".as_ptr().cast(),
    length: size_of::<Handle>(),
    unique: &LATER,
    evaluate: 0,
};

unsafe fn own<'a>(device: Handle) -> &'a mut Own {
    unsafe { &mut *WdfObjectGetTypedContextWorker(device, &OWN).cast::<Own>() }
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

    /// The device copies on its own, and interrupts when it ends.
    unsafe fn copy(&self, place: u64, within: u64, size: u64, is_back: bool) {
        let inside = MEMORY + within;
        let (source, target) = if is_back {
            (inside, place)
        } else {
            (place, inside)
        };
        unsafe {
            self.write_long(register::SOURCE, source);
            self.write_long(register::TARGET, target);
            self.write_long(register::COUNT, size);
            let direction = if is_back { TO_MEMORY } else { 0 };
            self.write_long(register::COMMAND, START | TELL | direction);
        }
    }
}

// The interrupts.

unsafe extern "win64" fn interrupted(interrupt: Handle, _: u32) -> u8 {
    unsafe {
        let own = own(WdfInterruptGetDevice(interrupt));
        let pending = own.read(register::PENDING);
        if pending == 0 {
            return 0;
        }
        own.write(register::ACKNOWLEDGE, pending);
        own.interrupts += 1;
        own.pending |= pending;
        WdfInterruptQueueDpcForIsr(interrupt);
    }
    1
}

unsafe extern "win64" fn deferred(interrupt: Handle, device: Handle) {
    const OF_COPY: u32 = 0x100;
    unsafe {
        let own = own(device);
        WdfInterruptAcquireLock(interrupt);
        let pending = core::mem::take(&mut own.pending);
        WdfInterruptReleaseLock(interrupt);
        if pending & OF_COPY != 0 {
            copied(own);
        }
        let mut request = null_mut();
        if pending & !OF_COPY == 0 || WdfIoQueueRetrieveNextRequest(own.waiting, &mut request) < 0 {
            return;
        }
        let mut buffer = null_mut();
        let status = WdfRequestRetrieveOutputBuffer(request, 4, &mut buffer, null_mut());
        if status < 0 {
            WdfRequestComplete(request, status);
            return;
        }
        buffer
            .cast::<u32>()
            .write_unaligned(own.read(register::FACTORIAL));
        WdfRequestCompleteWithInformation(request, SUCCESS, 4);
    }
}

unsafe extern "win64" fn enable(_: Handle, device: Handle) -> i32 {
    unsafe { own(device).write(register::STATUS, INTERRUPTS) };
    SUCCESS
}

unsafe extern "win64" fn disable(_: Handle, device: Handle) -> i32 {
    unsafe { own(device).write(register::STATUS, 0) };
    SUCCESS
}

// What is copied.

/// What was being copied has been.
unsafe fn copied(own: &mut Own) {
    unsafe {
        WdfSpinLockAcquire(own.lock);
        let job = own.job;
        match job {
            Job::None => _ = own.counts.wrong.fetch_add(1, SeqCst),
            Job::Around {
                request,
                size,
                is_back: false,
            } => {
                own.common.write_bytes(0, size);
                own.job = Job::Around {
                    request,
                    size,
                    is_back: true,
                };
                own.copy(own.common_place, 0, size as u64, true);
            }
            Job::Around { .. } => own.job = Job::None,
            Job::Pieces { list, next, .. } if next < (*list).count => next_piece(own),
            Job::Pieces { .. } => own.job = Job::None,
        }
        let has_ended = matches!(own.job, Job::None);
        WdfSpinLockRelease(own.lock);
        if !has_ended {
            return;
        }
        match job {
            Job::None => {}
            Job::Around { request, size, .. } => {
                // It is what it has read: the memory of the request is that of its output.
                let mut memory = null_mut();
                let mut status = WdfRequestRetrieveOutputMemory(request, &mut memory);
                if status >= 0 {
                    status = WdfMemoryCopyFromBuffer(memory, 0, own.common, size);
                }
                let count = if status >= 0 { size as u64 } else { 0 };
                WdfRequestCompleteWithInformation(request, status, count);
            }
            Job::Pieces { .. } => {
                let mut status = SUCCESS;
                // Otherwise, it has already called `program` for what is left.
                if WdfDmaTransactionDmaCompleted(own.transaction, &mut status) != 0 {
                    let request = WdfDmaTransactionGetRequest(own.transaction);
                    let count = WdfDmaTransactionGetBytesTransferred(own.transaction);
                    WdfDmaTransactionRelease(own.transaction);
                    WdfRequestCompleteWithInformation(request, status, count as u64);
                }
            }
        }
    }
}

/// With `lock`.
unsafe fn next_piece(own: &mut Own) {
    unsafe {
        let Job::Pieces {
            list,
            next,
            within,
            is_back,
        } = &mut own.job
        else {
            return;
        };
        let piece = *list.add(1).cast::<Piece>().add(*next as usize);
        let (start, is_back) = (*within, *is_back);
        *next += 1;
        *within += u64::from(piece.size);
        own.copy(piece.place, start, piece.size.into(), is_back);
    }
}

unsafe extern "win64" fn program(
    _: Handle,
    device: Handle,
    _: Handle,
    direction: u32,
    list: *const Pieces,
) -> u8 {
    unsafe {
        let own = own(device);
        if KeGetCurrentIrql() != 2 {
            own.counts.wrong.fetch_add(1, SeqCst);
        }
        WdfSpinLockAcquire(own.lock);
        own.job = Job::Pieces {
            list,
            next: 0,
            within: 0,
            is_back: direction == 0,
        };
        next_piece(own);
        WdfSpinLockRelease(own.lock);
    }
    1
}

/// The queue of what is copied.
unsafe extern "win64" fn copy(
    queue: Handle,
    request: Handle,
    output: usize,
    input: usize,
    code: u32,
) {
    unsafe {
        let own = own(WdfIoQueueGetDevice(queue));
        let status = match code {
            order::COPY if input <= MEMORY_SIZE && output >= input => {
                let mut buffer = null_mut();
                let status = WdfRequestRetrieveInputBuffer(request, 1, &mut buffer, null_mut());
                if status >= 0 {
                    own.common.copy_from_nonoverlapping(buffer, input);
                    WdfSpinLockAcquire(own.lock);
                    own.job = Job::Around {
                        request,
                        size: input,
                        is_back: false,
                    };
                    own.copy(own.common_place, 0, input as u64, false);
                    WdfSpinLockRelease(own.lock);
                }
                status
            }
            order::SEND | order::FETCH if output <= MEMORY_SIZE => {
                let direction = u32::from(code == order::SEND);
                let transaction = own.transaction;
                let mut status = WdfDmaTransactionInitializeUsingRequest(
                    transaction,
                    request,
                    program,
                    direction,
                );
                if status >= 0 {
                    status = WdfDmaTransactionExecute(transaction, null_mut());
                    if status < 0 {
                        WdfDmaTransactionRelease(transaction);
                    }
                }
                status
            }
            _ => INVALID_PARAMETER,
        };
        if status < 0 {
            WdfRequestComplete(request, status);
        }
    }
}

// Starting and stopping.

unsafe extern "win64" fn prepare(device: Handle, _: Handle, resources: Handle) -> i32 {
    const MEMORY_KIND: u8 = 3;
    unsafe {
        let own = own(device);
        own.counts.prepared.fetch_add(1, SeqCst);
        for at in 0..WdfCmResourceListGetCount(resources) {
            let one = *WdfCmResourceListGetDescriptor(resources, at);
            if one.kind == MEMORY_KIND && own.registers.is_null() {
                own.size = one.second as u32 as usize;
                own.registers = MmMapIoSpace(one.first, own.size, 0);
            }
        }
        if own.registers.is_null() {
            INSUFFICIENT_RESOURCES
        } else {
            SUCCESS
        }
    }
}

unsafe extern "win64" fn release(device: Handle, _: Handle) -> i32 {
    unsafe {
        let own = own(device);
        if !own.registers.is_null() {
            MmUnmapIoSpace(own.registers, own.size);
            own.registers = null_mut();
        }
    }
    SUCCESS
}

unsafe extern "win64" fn enter(device: Handle, _: u32) -> i32 {
    unsafe {
        let own = own(device);
        own.counts.entered.fetch_add(1, SeqCst);
        if own.is_card {
            card::enter(own);
            return SUCCESS;
        }
        // Prepared, and identified by its registers.
        if own.read(register::IDENTITY) & 0xFF == 0xED {
            SUCCESS
        } else {
            NOT_SUPPORTED
        }
    }
}

unsafe extern "win64" fn leave(device: Handle, _: u32) -> i32 {
    unsafe { own(device).counts.left.fetch_add(1, SeqCst) };
    SUCCESS
}

// The programs that open it.

unsafe extern "win64" fn opened(device: Handle, request: Handle, file: Handle) {
    unsafe {
        let own = own(device);
        own.counts.opened.fetch_add(1, SeqCst);
        if WdfFileObjectGetDevice(file) != device {
            own.counts.wrong.fetch_add(1, SeqCst);
        }
        WdfRequestComplete(request, SUCCESS);
    }
}

unsafe extern "win64" fn closed(file: Handle) {
    unsafe {
        let own = own(WdfFileObjectGetDevice(file));
        own.counts.closed.fetch_add(1, SeqCst);
    }
}

// What is asked of it.

/// The maker, which is read with the interface of the bus.
unsafe fn vendor(device: Handle) -> u32 {
    type Read = unsafe extern "win64" fn(u64, u32, *mut u32, u32, u32) -> u32;
    type Leave = unsafe extern "win64" fn(u64);
    unsafe {
        // Size and version, context, the two that count, and the four of the bus.
        let mut interface = [0u64; 8];
        let target = interface.as_mut_ptr().cast();
        if WdfFdoQueryForInterface(device, &STANDARD, target, 64, 1, null_mut()) < 0 {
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
unsafe fn setting(device: Handle) -> u32 {
    const OF_DRIVER: u32 = 2;
    const READ: u32 = 0x20019;
    unsafe {
        let mut key = null_mut();
        if WdfDeviceOpenRegistryKey(device, OF_DRIVER, READ, null(), &mut key) < 0 {
            return 0;
        }
        let mut value = 0;
        WdfRegistryQueryULong(key, &text!("Setting"), &mut value);
        WdfRegistryClose(key);
        value
    }
}

unsafe fn information(device: Handle, request: Handle) -> (i32, u64) {
    const HARDWARE: u32 = 1;
    unsafe {
        let own = own(device);
        let (mut buffer, mut size) = (null_mut(), 0);
        let status = WdfRequestRetrieveOutputBuffer(request, 16, &mut buffer, &mut size);
        if status < 0 {
            return (status, 0);
        }
        WdfInterruptAcquireLock(own.interrupt);
        let mut interrupts = own.interrupts & 0xFF;
        WdfInterruptReleaseLock(own.interrupt);
        let mut about = InterruptInfo {
            size: size_of::<InterruptInfo>() as u32,
            ..InterruptInfo::default()
        };
        WdfInterruptGetInfo(own.interrupt, &mut about);
        interrupts |= u32::from(about.is_message) << 8;
        let identity = own.read(register::IDENTITY);
        let numbers = [identity, interrupts, vendor(device), setting(device)];
        buffer.cast::<[u32; 4]>().write_unaligned(numbers);
        let (target, mut needed) = (buffer.add(16).cast(), 0);
        let size = size as u32 - 16;
        let status = WdfDeviceQueryProperty(device, HARDWARE, size, target, &mut needed);
        (status, u64::from(needed) + 16)
    }
}

unsafe extern "win64" fn cancelled(request: Handle) {
    unsafe { WdfRequestComplete(request, CANCELLED) };
}

unsafe extern "win64" fn went_off(timer: Handle) {
    unsafe {
        let device = WdfTimerGetParentObject(timer);
        let request = WdfObjectGetTypedContextWorker(timer, &LATER).cast::<Handle>();
        let config = WorkConfig {
            size: size_of::<WorkConfig>() as u32,
            call: turn,
            takes_turns: 0,
        };
        let mut item = null_mut();
        let status = WdfWorkItemCreate(&config, &Attributes::new(device, &LATER), &mut item);
        if status < 0 {
            WdfRequestComplete(*request, status);
            return;
        }
        let place = WdfObjectGetTypedContextWorker(item, &LATER).cast::<Handle>();
        *place = *request;
        WdfWorkItemEnqueue(item);
        WdfObjectDelete(timer);
    }
}

/// In a thread.
unsafe extern "win64" fn turn(item: Handle) {
    unsafe {
        let request = *WdfObjectGetTypedContextWorker(item, &LATER).cast::<Handle>();
        let own = own(WdfWorkItemGetParentObject(item));
        if KeGetCurrentIrql() != 0 {
            own.counts.wrong.fetch_add(1, SeqCst);
        }
        let (mut input, mut output, mut size) = (null_mut(), null_mut(), 0);
        let mut status = WdfRequestRetrieveInputBuffer(request, 1, &mut input, &mut size);
        if status >= 0 {
            status = WdfRequestRetrieveOutputBuffer(request, size, &mut output, null_mut());
        }
        if status >= 0 {
            // The two are the same memory.
            core::slice::from_raw_parts_mut(output, size).reverse();
        }
        let count = if status >= 0 { size as u64 } else { 0 };
        WdfRequestCompleteWithInformation(request, status, count);
        WdfObjectDelete(item);
    }
}

unsafe fn later(device: Handle, request: Handle) -> i32 {
    /// 20 ms.
    const SOON: i64 = -200_000;
    unsafe {
        let config = TimerConfig {
            size: size_of::<TimerConfig>() as u32,
            call: went_off,
            period: 0,
            takes_turns: 0,
            tolerable: 0,
            is_exact: 0,
        };
        let mut timer = null_mut();
        let status = WdfTimerCreate(&config, &Attributes::new(device, &LATER), &mut timer);
        if status >= 0 {
            *WdfObjectGetTypedContextWorker(timer, &LATER).cast::<Handle>() = request;
            WdfTimerStart(timer, SOON);
        }
        status
    }
}

/// Gives the program what has been counted.
unsafe fn show<T>(request: Handle, counts: &T) -> i32 {
    unsafe {
        let (mut buffer, size) = (null_mut(), size_of::<T>());
        let status = WdfRequestRetrieveOutputBuffer(request, size, &mut buffer, null_mut());
        if status >= 0 {
            buffer.copy_from_nonoverlapping(core::ptr::from_ref(counts).cast(), size);
            WdfRequestCompleteWithInformation(request, SUCCESS, size as u64);
        }
        status
    }
}

unsafe extern "win64" fn control(
    queue: Handle,
    request: Handle,
    _output: usize,
    _input: usize,
    code: u32,
) {
    unsafe {
        let device = WdfIoQueueGetDevice(queue);
        let own = own(device);
        let status = match code {
            order::INFORMATION => {
                let (status, count) = information(device, request);
                WdfRequestCompleteWithInformation(request, status, count);
                return;
            }
            order::FACTORIAL => {
                let mut buffer = null_mut();
                let mut status = WdfRequestRetrieveInputBuffer(request, 4, &mut buffer, null_mut());
                if status >= 0 {
                    let of = buffer.cast::<u32>().read_unaligned();
                    status = WdfRequestForwardToIoQueue(request, own.waiting);
                    if status >= 0 {
                        own.write(register::FACTORIAL, of);
                    }
                }
                status
            }
            order::COPY | order::SEND | order::FETCH => {
                WdfRequestForwardToIoQueue(request, own.copies)
            }
            order::WAIT => WdfRequestMarkCancelableEx(request, cancelled),
            order::LATER => later(device, request),
            order::COUNTS => show(request, &own.counts),
            order::ADD | order::REMOVE if !own.is_card => {
                let mut buffer = null_mut();
                let mut status = WdfRequestRetrieveInputBuffer(request, 4, &mut buffer, null_mut());
                if status >= 0 {
                    let number = buffer.cast::<u32>().read_unaligned();
                    let result = match code {
                        order::ADD => children::add(device, number),
                        _ => children::remove(device, number),
                    };
                    status = show(request, &result);
                }
                status
            }
            order::CHILDREN if !own.is_card => show(request, &children::count(device)),
            order::RAISE if own.is_card => card::raise(own, request),
            order::REPORT if own.is_card => show(request, &own.card),
            _ => INVALID_DEVICE_REQUEST,
        };
        if status < 0 {
            WdfRequestComplete(request, status);
        }
    }
}

// The driver.

const QUEUE: QueueConfig = QueueConfig {
    size: size_of::<QueueConfig>() as u32,
    dispatch: 0,
    is_managed: 2,
    allows_empty: 0,
    is_default: 0,
    any: 0,
    read: 0,
    write: 0,
    control: None,
    internal_control: 0,
    stop: None,
    resume: 0,
    cancelled: 0,
    limit: 0,
    driver: null_mut(),
};
const INTERRUPT: InterruptConfig = InterruptConfig {
    size: size_of::<InterruptConfig>() as u32,
    lock: null_mut(),
    is_shared: 2,
    saves_float: 0,
    takes_turns: 0,
    service: interrupted,
    dpc: deferred,
    enable,
    disable,
    others: [0, 0, 0, 0, 2 << 32, 0],
};
const ONE_AT_A_TIME: u32 = 1;
const ALL_AT_ONCE: u32 = 2;
const BY_HAND: u32 = 3;

/// Everything that a device has. What is made when it fails goes with the device.
unsafe fn furnish(device: Handle) -> i32 {
    const SCATTERS: u32 = 2;
    macro_rules! attempt {
        ($call:expr) => {
            let status = $call;
            if status < 0 {
                return status;
            }
        };
    }
    unsafe {
        let own = own(device);
        let config = QueueConfig {
            dispatch: ALL_AT_ONCE,
            is_default: 1,
            control: Some(control),
            limit: u32::MAX,
            ..QUEUE
        };
        attempt!(WdfIoQueueCreate(device, &config, null(), null_mut()));
        own.is_card = vendor(device) as u16 == INTEL;
        if own.is_card {
            return card::furnish(device);
        }
        // There is always one.
        children::add(device, 0);
        let config = QueueConfig {
            dispatch: ONE_AT_A_TIME,
            control: Some(copy),
            ..QUEUE
        };
        attempt!(WdfIoQueueCreate(device, &config, null(), &mut own.copies));
        let config = QueueConfig {
            dispatch: BY_HAND,
            ..QUEUE
        };
        attempt!(WdfIoQueueCreate(device, &config, null(), &mut own.waiting));
        let attributes = Attributes::new(device, null());
        attempt!(WdfSpinLockCreate(&attributes, &mut own.lock));
        let config = INTERRUPT;
        attempt!(WdfInterruptCreate(
            device,
            &config,
            null(),
            &mut own.interrupt
        ));
        let config = DmaConfig {
            size: size_of::<DmaConfig>() as u32,
            profile: SCATTERS,
            maximum: MEMORY_SIZE,
            calls: [0; 6],
            others: [0; 3],
        };
        let mut enabler = null_mut();
        attempt!(WdfDmaEnablerCreate(device, &config, null(), &mut enabler));
        let mut buffer = null_mut();
        attempt!(WdfCommonBufferCreate(
            enabler,
            MEMORY_SIZE,
            null(),
            &mut buffer
        ));
        own.common = WdfCommonBufferGetAlignedVirtualAddress(buffer);
        own.common_place = WdfCommonBufferGetAlignedLogicalAddress(buffer);
        attempt!(WdfDmaTransactionCreate(
            enabler,
            null(),
            &mut own.transaction
        ));
        WdfDeviceCreateDeviceInterface(device, &INTERFACE, null())
    }
}

const INTEL: u16 = 0x8086;

unsafe extern "win64" fn add_device(_: Handle, mut init: Handle) -> i32 {
    unsafe {
        let calls = PowerCalls {
            size: size_of::<PowerCalls>() as u32,
            enter: Some(enter),
            exit: Some(leave),
            prepare: Some(prepare),
            release: Some(release),
            ..PowerCalls::default()
        };
        WdfDeviceInitSetPnpPowerEventCallbacks(init, &calls);
        let files = FileConfig {
            size: size_of::<FileConfig>() as u32,
            create: Some(opened),
            close: Some(closed),
            cleanup: None,
            forwards: 2,
            class: 4,
        };
        WdfDeviceInitSetFileObjectConfig(init, &files, null());
        children::prepare(init);
        let mut device = null_mut();
        let status = WdfDeviceCreate(&mut init, &Attributes::new(null_mut(), &OWN), &mut device);
        if status < 0 {
            return status;
        }
        own(device).job = Job::None;
        furnish(device)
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
        DbgPrint(c"kmdf_driver: unloaded\n".as_ptr().cast());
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
        let status = bind(driver, key);
        if status < 0 {
            return status;
        }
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
