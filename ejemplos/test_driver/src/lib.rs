//! A driver, for `drivers.rs`: a device that does what the program asks of it, so that everything
//! that the kernel offers to the drivers is used at least once. It only uses what Microsoft
//! documents for software drivers.
//!
//! Its settings are in the `Parameters` key of its service: `Greeting`, a text that it returns;
//! `Fail`, so that it does not start; and `Stay`, so that it cannot be stopped.

#![no_std]

mod checks;
mod ntoskrnl;

use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use ntoskrnl::*;

/// The orders. The two low bits say how the memory is given.
mod order {
    const fn code(number: u32, method: u32, access: u32) -> u32 {
        0x22 << 16 | access << 14 | number << 2 | method
    }
    /// The same, upside down.
    pub const REVERSE: u32 = code(0x800, 0, 0);
    /// Adds the input, a number, to each byte of the output.
    pub const ADD: u32 = code(0x801, 1, 0);
    pub const FILL: u32 = code(0x801, 2, 0);
    /// The address of the program: copies the input to the output.
    pub const COPY: u32 = code(0x802, 3, 0);
    /// It stays there until it is cancelled or `RELEASE` arrives.
    pub const WAIT: u32 = code(0x803, 0, 0);
    pub const RELEASE: u32 = code(0x804, 0, 0);
    /// It ends after those milliseconds.
    pub const DELAY: u32 = code(0x805, 0, 0);
    /// What the driver finds out on its own: how many are wrong, and a text about them.
    pub const CHECK: u32 = code(0x806, 0, 0);
    pub const GREETING: u32 = code(0x807, 0, 0);
    /// Needs to be able to write.
    pub const PROTECTED: u32 = code(0x808, 0, 2);
    /// A text, how long it was, and a warning that there is more.
    pub const WARN: u32 = code(0x809, 0, 0);
    /// How many files are open and how many have been cleaned up.
    pub const COUNTS: u32 = code(0x80A, 0, 0);
}

const MOST: usize = 256;

/// What is only touched with its lock, or while there is one thread.
pub struct Global<T>(core::cell::UnsafeCell<T>);

// SAFETY: see above.
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(value: T) -> Self {
        Self(core::cell::UnsafeCell::new(value))
    }

    pub fn get(&self) -> *mut T {
        self.0.get()
    }
}

static DEVICE: AtomicU64 = AtomicU64::new(0);
static OPEN: AtomicU32 = AtomicU32::new(0);
static CLEANED: AtomicU32 = AtomicU32::new(0);

/// What has been written in the device.
static WRITTEN: Global<([u8; MOST], usize)> = Global::new(([0; MOST], 0));
static MUTEX: Global<FastMutex> = Global::new(FastMutex::NEW);

static GREETING: Global<([u16; 64], usize)> = Global::new(([0; 64], 0));

/// Those of `WAIT`.
static WAITING: Global<ListEntry> = Global::new(ListEntry::NEW);
static WAITING_LOCK: Global<u64> = Global::new(0);
static QUEUE: Global<Csq> = Global::new(Csq([0; 8]));

/// That of `DELAY`: one at a time.
static DELAYED: AtomicU64 = AtomicU64::new(0);
static TIMER: Global<Timer> = Global::new(Timer([0; 8]));
static DPC: Global<Dpc> = Global::new(Dpc([0; 8]));

// `core` comes compiled with unwinding and names it, but here nothing is unwound.
core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, 0, 0, 0, 0) };
    loop {}
}

unsafe fn finish(irp: *mut Irp, status: i32, information: u64) -> i32 {
    unsafe {
        (*irp).status = status;
        (*irp).information = information;
        IofCompleteRequest(irp, 0);
    }
    status
}

unsafe extern "win64" fn open_or_close(_: *mut Device, irp: *mut Irp) -> i32 {
    match unsafe { (*(*irp).stack).major } {
        0 => _ = OPEN.fetch_add(1, SeqCst),
        2 => _ = OPEN.fetch_sub(1, SeqCst),
        _ => _ = CLEANED.fetch_add(1, SeqCst),
    }
    unsafe { finish(irp, SUCCESS, 0) }
}

unsafe extern "win64" fn write(_: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let size = ((*(*irp).stack).parameters[0] as u32 as usize).min(MOST);
        ExAcquireFastMutex(MUTEX.get());
        let written = &mut *WRITTEN.get();
        if size > 0 {
            let source = core::slice::from_raw_parts((*irp).system_buffer, size);
            written.0[..size].copy_from_slice(source);
        }
        written.1 = size;
        ExReleaseFastMutex(MUTEX.get());
        finish(irp, SUCCESS, size as u64)
    }
}

/// From the place that is asked for on.
unsafe extern "win64" fn read(_: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let parameters = (*(*irp).stack).parameters;
        let (size, start) = (parameters[0] as u32 as usize, parameters[2] as usize);
        ExAcquireFastMutex(MUTEX.get());
        let written = &*WRITTEN.get();
        let left = written.0[..written.1].get(start..).unwrap_or_default();
        let left = &left[..left.len().min(size)];
        let count = left.len();
        if count > 0 {
            (*irp)
                .system_buffer
                .copy_from_nonoverlapping(left.as_ptr(), count);
        }
        ExReleaseFastMutex(MUTEX.get());
        match count {
            0 if size > 0 => finish(irp, END_OF_FILE, 0),
            _ => finish(irp, SUCCESS, count as u64),
        }
    }
}

unsafe extern "win64" fn control(_: *mut Device, irp: *mut Irp) -> i32 {
    unsafe {
        let [room, size, code, input, ..] = (*(*irp).stack).parameters;
        let (room, size) = (room as u32 as usize, size as u32 as usize);
        let buffer = (*irp).system_buffer;
        match code as u32 {
            order::REVERSE => {
                let count = size.min(room);
                if size > 0 {
                    core::slice::from_raw_parts_mut(buffer, size).reverse();
                }
                finish(irp, SUCCESS, count as u64)
            }
            order::ADD | order::FILL => {
                let mdl = (*irp).mdl;
                if size == 0 || mdl.is_null() {
                    return finish(irp, INVALID_PARAMETER, 0);
                }
                let target = match (*mdl).flags & 5 {
                    0 => MmMapLockedPagesSpecifyCache(mdl, 0, 1, 0, 0, 0x10),
                    _ => (*mdl).mapped,
                };
                if target.is_null() || (*mdl).byte_count as usize != room {
                    return finish(irp, INSUFFICIENT_RESOURCES, 0);
                }
                let add = *buffer;
                let mut sum = 0u64;
                for byte in core::slice::from_raw_parts_mut(target, room) {
                    sum += *byte as u64;
                    *byte = byte.wrapping_add(add);
                }
                // With the first one, what matters is what it has read.
                let is_read = code as u32 == order::ADD;
                finish(irp, SUCCESS, if is_read { sum } else { room as u64 })
            }
            order::COPY => {
                let count = size.min(room);
                let source = input as *const u8;
                let status = copy_guarded((*irp).user_buffer, source, count);
                finish(
                    irp,
                    status,
                    if status == SUCCESS { count as u64 } else { 0 },
                )
            }
            order::WAIT => {
                IoCsqInsertIrp(QUEUE.get(), irp, null_mut());
                PENDING
            }
            order::RELEASE => {
                let mut count = 0u64;
                loop {
                    let waiting = IoCsqRemoveNextIrp(QUEUE.get(), null_mut());
                    if waiting.is_null() {
                        break;
                    }
                    count += 1;
                    let has_room = (*(*waiting).stack).parameters[0] as u32 >= 8;
                    if has_room {
                        (*waiting)
                            .system_buffer
                            .cast::<u64>()
                            .write_unaligned(count);
                    }
                    finish(waiting, SUCCESS, if has_room { 8 } else { 0 });
                }
                finish(irp, SUCCESS, count)
            }
            order::DELAY if size >= 4 => {
                let delay = buffer.cast::<u32>().read_unaligned();
                let new = irp as u64;
                if DELAYED.compare_exchange(0, new, SeqCst, SeqCst).is_err() {
                    return finish(irp, DEVICE_BUSY, 0);
                }
                (*(*irp).stack).control |= 1;
                KeSetTimer(TIMER.get(), delay as i64 * -10_000, DPC.get());
                PENDING
            }
            order::CHECK if room >= 8 => {
                // It takes a while, and uses the stack: it has to be in the thread of whoever asks.
                let output = core::slice::from_raw_parts_mut(buffer, room);
                let used = checks::run(output);
                finish(irp, SUCCESS, used as u64)
            }
            order::GREETING => {
                let (text, length) = &*GREETING.get();
                let count = (length * 2).min(room);
                buffer.copy_from_nonoverlapping(text.as_ptr().cast(), count);
                finish(irp, SUCCESS, count as u64)
            }
            order::PROTECTED => finish(irp, SUCCESS, 0),
            order::WARN if room >= 4 => {
                buffer.copy_from_nonoverlapping(b"more".as_ptr(), 4);
                finish(irp, BUFFER_OVERFLOW, 4)
            }
            order::COUNTS if room >= 8 => {
                let counts = [OPEN.load(SeqCst), CLEANED.load(SeqCst)];
                buffer.cast::<[u32; 2]>().write_unaligned(counts);
                finish(irp, SUCCESS, 8)
            }
            _ => finish(irp, INVALID_DEVICE_REQUEST, 0),
        }
    }
}

unsafe extern "win64" fn delay_ended(_: *mut Dpc, _: u64, _: u64, _: u64) {
    let irp = DELAYED.swap(0, SeqCst) as *mut Irp;
    if !irp.is_null() {
        // SAFETY: nobody else has it.
        unsafe { finish(irp, SUCCESS, KeGetCurrentIrql() as u64) };
    }
}

// The queue of those that wait.

unsafe extern "win64" fn queue_insert(_: *mut Csq, irp: *mut Irp) {
    unsafe {
        let head = WAITING.get();
        let entry = &raw mut (*irp).link;
        let last = (*head).previous;
        *entry = ListEntry {
            next: head,
            previous: last,
        };
        (*last).next = entry;
        (*head).previous = entry;
    }
}

unsafe extern "win64" fn queue_remove(_: *mut Csq, irp: *mut Irp) {
    unsafe {
        let ListEntry { next, previous } = (*irp).link;
        (*previous).next = next;
        (*next).previous = previous;
    }
}

unsafe extern "win64" fn queue_peek(_: *mut Csq, irp: *mut Irp, _: *mut c_void) -> *mut Irp {
    unsafe {
        let head = WAITING.get();
        let next = match irp.is_null() {
            true => (*head).next,
            false => (*irp).link.next,
        };
        if next == head {
            return null_mut();
        }
        next.byte_sub(core::mem::offset_of!(Irp, link)).cast()
    }
}

unsafe extern "win64" fn queue_acquire(_: *mut Csq, irql: *mut u8) {
    unsafe { *irql = KeAcquireSpinLockRaiseToDpc(WAITING_LOCK.get()) };
}

unsafe extern "win64" fn queue_release(_: *mut Csq, irql: u8) {
    unsafe { KeReleaseSpinLock(WAITING_LOCK.get(), irql) };
}

unsafe extern "win64" fn queue_cancelled(_: *mut Csq, irp: *mut Irp) {
    unsafe { finish(irp, CANCELLED, 0) };
}

/// Reads its settings. `RtlQueryRegistryValues` leaves each one in its place.
unsafe fn read_settings(path: *const UnicodeString) -> (u32, u32) {
    let (mut fail, mut stay) = (0u32, 0u32);
    unsafe {
        let (text, length) = &mut *GREETING.get();
        let mut greeting = UnicodeString {
            length: 0,
            maximum: size_of_val(text) as u16,
            buffer: text.as_mut_ptr(),
        };
        let direct = |name: &'static [u16], target: *mut c_void| Query {
            routine: null(),
            flags: 0x20,
            name: name.as_ptr(),
            context: target,
            default_type: 0,
            default_data: null(),
            default_size: 0,
        };
        let table = [
            Query {
                flags: 1,
                ..direct(wide!("Parameters"), null_mut())
            },
            direct(wide!("Greeting"), (&raw mut greeting).cast()),
            direct(wide!("Fail"), (&raw mut fail).cast()),
            direct(wide!("Stay"), (&raw mut stay).cast()),
            Query {
                flags: 0,
                name: null(),
                ..direct(&[0], null_mut())
            },
        ];
        RtlQueryRegistryValues(0, (*path).buffer, table.as_ptr(), null_mut(), null_mut());
        *length = greeting.length as usize / 2;
    }
    (fail, stay)
}

unsafe extern "win64" fn unload(driver: *mut Driver) {
    unsafe {
        KeCancelTimer(TIMER.get());
        KeFlushQueuedDpcs();
        let mut link = string(wide!(r"\DosDevices\WindrostTest"));
        IoDeleteSymbolicLink(&mut link);
        IoDeleteDevice((*driver).device);
        DbgPrint(c"test_driver: unloaded\n".as_ptr());
    }
}

/// Where it starts.
///
/// # Safety
///
/// Only the kernel calls it, once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(driver: *mut Driver, path: *const UnicodeString) -> i32 {
    unsafe {
        let (fail, stay) = read_settings(path);
        if fail != 0 {
            return DEVICE_NOT_READY;
        }
        ExInitializeFastMutex(MUTEX.get());
        let head = WAITING.get();
        ((*head).next, (*head).previous) = (head, head);
        IoCsqInitialize(
            QUEUE.get(),
            queue_insert,
            queue_remove,
            queue_peek,
            queue_acquire,
            queue_release,
            queue_cancelled,
        );
        KeInitializeTimer(TIMER.get());
        KeInitializeDpc(DPC.get(), delay_ended, null_mut());

        let mut name = string(wide!(r"\Device\WindrostTest"));
        let mut device = null_mut();
        let status = IoCreateDevice(driver, 16, &mut name, 0x22, 0, 0, &mut device);
        if status < 0 {
            return status;
        }
        (*device).flags |= 4;
        DEVICE.store(device as u64, SeqCst);
        let mut link = string(wide!(r"\DosDevices\WindrostTest"));
        let status = IoCreateSymbolicLink(&mut link, &mut name);
        if status < 0 {
            IoDeleteDevice(device);
            return status;
        }
        for (which, routine) in [
            (0, open_or_close as Dispatch),
            (2, open_or_close),
            (18, open_or_close),
            (3, read),
            (4, write),
            (14, control),
        ] {
            (*driver).major[which] = Some(routine);
        }
        if stay == 0 {
            (*driver).unload = Some(unload);
        }
        DbgPrint(
            c"test_driver: loaded as %wZ, with %ws %d %s %#x\n".as_ptr(),
            path,
            wide!("wide").as_ptr(),
            -5i64,
            c"narrow".as_ptr(),
            0xABCDi64,
        );
    }
    SUCCESS
}
