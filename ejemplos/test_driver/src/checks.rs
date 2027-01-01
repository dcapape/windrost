//! What the driver finds out about the kernel on its own, in the thread of whoever asks for it.

use crate::ntoskrnl::*;
use crate::wide;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

const MS: i64 = -10_000;
const KERNEL_MODE: u8 = 0;
const POOL_TAG: u32 = u32::from_le_bytes(*b"tset");

/// The first eight bytes are how many are wrong and how many there are; after them, a text with
/// those that are.
struct Report<'a> {
    output: &'a mut [u8],
    used: usize,
    wrong: u32,
    count: u32,
}

impl Report<'_> {
    fn check(&mut self, what: &core::ffi::CStr, found: i64, expected: i64) {
        self.count += 1;
        if found == expected {
            return;
        }
        self.wrong += 1;
        let left = &mut self.output[self.used..];
        // SAFETY: the size is that of the block, and the arguments, those of the text.
        let written = unsafe {
            _snprintf(
                left.as_mut_ptr(),
                left.len(),
                c"%s: %lld and not %lld\n".as_ptr(),
                what.as_ptr(),
                found,
                expected,
            )
        };
        self.used += usize::try_from(written).unwrap_or(0);
    }
}

pub fn run(output: &mut [u8]) -> usize {
    let mut report = Report {
        output,
        used: 8,
        wrong: 0,
        count: 0,
    };
    // SAFETY: each one uses its own variables, which last until it ends.
    unsafe {
        texts(&mut report);
        memory(&mut report);
        waits(&mut report);
        later(&mut report);
        threads(&mut report);
        files(&mut report);
        registry(&mut report);
        requests(&mut report);
    }
    let Report {
        output,
        used,
        wrong,
        count,
    } = report;
    output[..4].copy_from_slice(&wrong.to_le_bytes());
    output[4..8].copy_from_slice(&count.to_le_bytes());
    used
}

unsafe fn texts(report: &mut Report) {
    unsafe {
        let mut room = [0u16; 16];
        let mut target = UnicodeString {
            length: 0,
            maximum: 32,
            buffer: room.as_mut_ptr(),
        };
        let status = RtlAppendUnicodeToString(&mut target, wide!("One").as_ptr());
        report.check(c"append", status.into(), 0);
        RtlAppendUnicodeToString(&mut target, wide!("two").as_ptr());
        let expected = string(wide!("ONETWO"));
        let same = RtlCompareUnicodeString(&target, &expected, 1);
        report.check(c"compare without case", same.into(), 0);
        let same = RtlCompareUnicodeString(&target, &expected, 0);
        report.check(c"compare with case", (same > 0).into(), 1);
        let status = RtlAppendUnicodeToString(&mut target, wide!("too long for it").as_ptr());
        let too_small = 0xC000_0023_u32 as i32;
        report.check(c"append too much", status.into(), too_small.into());

        let mut value = 0;
        let number = string(wide!("  -0x1F rest"));
        let status = RtlUnicodeStringToInteger(&number, 0, &mut value);
        report.check(c"to integer", status.into(), 0);
        report.check(c"the integer", (value as i32).into(), -0x1F);

        let mut text = [0u8; 80];
        let count = _snprintf(
            text.as_mut_ptr(),
            text.len(),
            c"[%5d|%-5u|%05x|%p|%.2s|%wZ|%I64x|%c|%%]".as_ptr(),
            -42i64,
            7i64,
            0xAFi64,
            0x1234u64,
            c"abcdef".as_ptr(),
            &raw const expected,
            0x1_0000_0000i64,
            b'z' as u64,
        );
        let expected = b"[  -42|7    |000af|0000000000001234|ab|ONETWO|100000000|z|%]";
        report.check(c"format size", count.into(), expected.len() as i64);
        let is_same = text.starts_with(expected);
        report.check(c"format", is_same.into(), 1);
    }
}

unsafe fn memory(report: &mut Report) {
    const SIZE: usize = 10_000;
    unsafe {
        let block = ExAllocatePoolWithTag(0x200, SIZE, POOL_TAG);
        report.check(c"pool", block.is_null().into(), 0);
        report.check(c"pool page", (block as u64 % 4096) as i64, 0);
        block.write_bytes(0x5A, SIZE);
        let mdl = IoAllocateMdl(block.add(100), 5000, 0, 0, null_mut());
        MmBuildMdlForNonPagedPool(mdl);
        report.check(c"mdl offset", (*mdl).byte_offset.into(), 100);
        report.check(c"mdl count", (*mdl).byte_count.into(), 5000);
        let mapped = MmMapLockedPagesSpecifyCache(mdl, 0, 1, 0, 0, 0x10);
        *mapped = 1;
        report.check(c"mdl mapped", (*block.add(100)).into(), 1);
        IoFreeMdl(mdl);
        report.check(c"valid", MmIsAddressValid(block.cast()).into(), 1);
        report.check(c"not valid", MmIsAddressValid(null()).into(), 0);
        ExFreePoolWithTag(block, POOL_TAG);

        let mut name = string(wide!("KeSetEvent"));
        let found = MmGetSystemRoutineAddress(&mut name);
        report.check(c"routine", (found != 0).into(), 1);
        let mut name = string(wide!("KeDoesNotExist"));
        let found = MmGetSystemRoutineAddress(&mut name);
        report.check(c"missing routine", found as i64, 0);
    }
}

unsafe fn wait(object: *mut c_void, ms: i64) -> i64 {
    let limit = ms * MS;
    unsafe { KeWaitForSingleObject(object, 0, KERNEL_MODE, 0, &limit) }.into()
}

unsafe fn waits(report: &mut Report) {
    unsafe {
        let mut event = Event([0; 3]);
        let at = (&raw mut event).cast::<c_void>();
        KeInitializeEvent(&mut event, 0, 0);
        report.check(c"event not set", wait(at, 0), TIMEOUT.into());
        report.check(c"set", KeSetEvent(&mut event, 0, 0).into(), 0);
        report.check(c"set again", KeSetEvent(&mut event, 0, 0).into(), 1);
        report.check(c"event", wait(at, 0), 0);
        report.check(c"event stays", wait(at, 0), 0);
        report.check(c"reset", KeResetEvent(&mut event).into(), 1);
        KeInitializeEvent(&mut event, 1, 1);
        report.check(c"event for one", wait(at, 0), 0);
        report.check(c"it is taken", KeReadStateEvent(&mut event).into(), 0);

        let mut semaphore = Semaphore([0; 4]);
        let other = (&raw mut semaphore).cast::<c_void>();
        KeInitializeSemaphore(&mut semaphore, 1, 3);
        report.check(c"semaphore", wait(other, 0), 0);
        report.check(c"empty semaphore", wait(other, 0), TIMEOUT.into());
        let before = KeReleaseSemaphore(&mut semaphore, 0, 2, 0);
        report.check(c"release", before.into(), 0);
        let both = [at, other];
        let (now, soon) = (0, 20 * MS);
        let any = KeWaitForMultipleObjects(2, both.as_ptr(), 1, 0, 0, 0, &now, null_mut());
        report.check(c"any", any.into(), 1);
        let all = KeWaitForMultipleObjects(2, both.as_ptr(), 0, 0, 0, 0, &soon, null_mut());
        report.check(c"all", all.into(), TIMEOUT.into());
        KeSetEvent(&mut event, 0, 0);
        let all = KeWaitForMultipleObjects(2, both.as_ptr(), 0, 0, 0, 0, &soon, null_mut());
        report.check(c"all of them", all.into(), 0);

        let mut mutex = Mutex([0; 7]);
        let own = (&raw mut mutex).cast::<c_void>();
        KeInitializeMutex(&mut mutex, 0);
        report.check(c"mutex", wait(own, 0), 0);
        report.check(c"mutex again", wait(own, 0), 0);
        KeReleaseMutex(&mut mutex, 0);
        KeReleaseMutex(&mut mutex, 0);
        report.check(c"free mutex", wait(own, 0), 0);
        KeReleaseMutex(&mut mutex, 0);

        let mut resource = Resource([0; 13]);
        ExInitializeResourceLite(&mut resource);
        KeEnterCriticalRegion();
        let shared = ExAcquireResourceSharedLite(&mut resource, 1);
        report.check(c"shared", shared.into(), 1);
        let shared = ExAcquireResourceSharedLite(&mut resource, 1);
        report.check(c"shared twice", shared.into(), 1);
        ExReleaseResourceLite(&mut resource);
        ExReleaseResourceLite(&mut resource);
        let own = ExAcquireResourceExclusiveLite(&mut resource, 0);
        report.check(c"exclusive", own.into(), 1);
        ExReleaseResourceLite(&mut resource);
        KeLeaveCriticalRegion();
        ExDeleteResourceLite(&mut resource);

        let start = KeQueryInterruptTime();
        let interval = 50 * MS;
        KeDelayExecutionThread(KERNEL_MODE, 0, &interval);
        let passed = KeQueryInterruptTime() - start;
        report.check(c"delay", (passed >= 450_000).into(), 1);
        // The same clock, without calling: `KUSER_SHARED_DATA`.
        let shared = (0xFFFF_F780_0000_0008_u64 as *const u64).read_volatile();
        let behind = KeQueryInterruptTime().wrapping_sub(shared);
        report.check(c"shared clock", (behind < 10_000_000).into(), 1);
    }
}

static IRQL: AtomicU32 = AtomicU32::new(99);
static RUNS: AtomicU32 = AtomicU32::new(0);

unsafe extern "win64" fn deferred(_: *mut Dpc, context: u64, one: u64, two: u64) {
    unsafe {
        IRQL.store(KeGetCurrentIrql().into(), SeqCst);
        RUNS.fetch_add((one + two) as u32, SeqCst);
        KeSetEvent(context as *mut Event, 0, 0);
    }
}

unsafe extern "win64" fn repeated(_: *mut Dpc, _: u64, _: u64, _: u64) {
    RUNS.fetch_add(1, SeqCst);
}

/// It goes back to the queue until a timer stops it, or five seconds later.
unsafe extern "win64" fn insistent(dpc: *mut Dpc, until: u64, _: u64, _: u64) {
    unsafe {
        if RUNS.load(SeqCst) != 0 {
            return;
        }
        if KeQueryInterruptTime() < until {
            KeInsertQueueDpc(dpc, 0, 0);
        } else {
            RUNS.store(99, SeqCst);
        }
    }
}

unsafe extern "win64" fn worked(context: *mut c_void) {
    unsafe {
        IRQL.store(KeGetCurrentIrql().into(), SeqCst);
        KeSetEvent(context.cast(), 0, 0);
    }
}

unsafe extern "win64" fn device_worked(device: *mut Device, context: *mut c_void) {
    let is_own = device as u64 == crate::DEVICE.load(SeqCst);
    RUNS.store(is_own.into(), SeqCst);
    unsafe { KeSetEvent(context.cast(), 0, 0) };
}

unsafe fn later(report: &mut Report) {
    unsafe {
        let mut event = Event([0; 3]);
        let at = (&raw mut event).cast::<c_void>();
        KeInitializeEvent(&mut event, 1, 0);
        let mut dpc = Dpc([0; 8]);
        KeInitializeDpc(&mut dpc, deferred, at);
        RUNS.store(0, SeqCst);
        let is_new = KeInsertQueueDpc(&mut dpc, 3, 4);
        report.check(c"dpc", is_new.into(), 1);
        report.check(c"dpc runs", wait(at, 2000), 0);
        report.check(c"dpc irql", IRQL.load(SeqCst).into(), 2);
        report.check(c"dpc arguments", RUNS.load(SeqCst).into(), 7);

        let mut timer = Timer([0; 8]);
        let on = (&raw mut timer).cast::<c_void>();
        KeInitializeTimer(&mut timer);
        KeSetTimer(&mut timer, 30 * MS, null_mut());
        report.check(c"timer early", wait(on, 0), TIMEOUT.into());
        report.check(c"timer", wait(on, 2000), 0);
        KeInitializeDpc(&mut dpc, repeated, null_mut());
        RUNS.store(0, SeqCst);
        KeSetTimerEx(&mut timer, 10 * MS, 20, &mut dpc);
        let interval = 200 * MS;
        KeDelayExecutionThread(KERNEL_MODE, 0, &interval);
        report.check(c"cancel", KeCancelTimer(&mut timer).into(), 1);
        KeFlushQueuedDpcs();
        let runs = RUNS.load(SeqCst);
        report.check(c"repeated", (4..=12).contains(&runs).into(), 1);
        KeDelayExecutionThread(KERNEL_MODE, 0, &interval);
        report.check(c"cancelled", RUNS.load(SeqCst).into(), runs.into());

        // One that never leaves the queue does not stop the timers.
        let mut stubborn = Dpc([0; 8]);
        let until = KeQueryInterruptTime() + 50_000_000;
        KeInitializeDpc(&mut stubborn, insistent, until as *mut c_void);
        RUNS.store(0, SeqCst);
        KeSetTimer(&mut timer, 50 * MS, &mut dpc);
        KeInsertQueueDpc(&mut stubborn, 0, 0);
        while RUNS.load(SeqCst) == 0 {
            KeDelayExecutionThread(KERNEL_MODE, 0, &(10 * MS));
        }
        KeCancelTimer(&mut timer);
        KeFlushQueuedDpcs();
        report.check(c"timer among dpcs", RUNS.load(SeqCst).into(), 1);

        let mut item = WorkItem {
            link: ListEntry::NEW,
            routine: Some(worked),
            parameter: at,
        };
        ExQueueWorkItem(&mut item, 1);
        report.check(c"work", wait(at, 2000), 0);
        report.check(c"work irql", IRQL.load(SeqCst).into(), 0);
        let device = crate::DEVICE.load(SeqCst) as *mut Device;
        let work = IoAllocateWorkItem(device);
        IoQueueWorkItem(work, device_worked, 1, at);
        report.check(c"device work", wait(at, 2000), 0);
        report.check(c"its device", RUNS.load(SeqCst).into(), 1);
        IoFreeWorkItem(work);
    }
}

static TOTAL: AtomicU64 = AtomicU64::new(0);
static LOCK: crate::Global<u64> = crate::Global::new(0);
static PLAIN: crate::Global<u64> = crate::Global::new(0);
const LOOPS: u64 = 20_000;

unsafe extern "win64" fn counter(context: *mut c_void) {
    unsafe {
        let mut fraction = context as u64 as f64;
        for _ in 0..LOOPS {
            let irql = KeAcquireSpinLockRaiseToDpc(LOCK.get());
            *PLAIN.get() += 1;
            KeReleaseSpinLock(LOCK.get(), irql);
            fraction += 0.5;
        }
        // The registers of each thread are its own.
        TOTAL.fetch_add(fraction as u64, SeqCst);
        TOTAL.fetch_add(PsGetCurrentProcessId() << 32, SeqCst);
        PsTerminateSystemThread(7);
    }
}

unsafe fn threads(report: &mut Report) {
    const COUNT: usize = 4;
    const SYSTEM: u64 = 4;
    unsafe {
        TOTAL.store(0, SeqCst);
        *PLAIN.get() = 0;
        let mut objects = [null_mut(); COUNT];
        for (index, object) in objects.iter_mut().enumerate() {
            let mut handle = 0;
            let (none, context) = (null_mut(), index as *mut c_void);
            let status =
                PsCreateSystemThread(&mut handle, 0, none, 0, null_mut(), counter, context);
            report.check(c"thread", status.into(), 0);
            let status = ObReferenceObjectByHandle(handle, 0, 0, 0, object, null_mut());
            report.check(c"thread object", status.into(), 0);
            ZwClose(handle);
        }
        for object in objects {
            report.check(c"thread ends", wait(object, 10_000), 0);
            ObfDereferenceObject(object as u64);
        }
        report.check(c"lock", *PLAIN.get() as i64, (LOOPS * COUNT as u64) as i64);
        let total = TOTAL.load(SeqCst);
        let expected = LOOPS / 2 * COUNT as u64 + 6;
        report.check(c"fractions", (total as u32).into(), expected as i64);
        report.check(
            c"system process",
            (total >> 32) as i64,
            (SYSTEM * COUNT as u64) as i64,
        );
    }
}

unsafe fn files(report: &mut Report) {
    const ALL: u32 = 0x0010_0000 | 0xC000_0000;
    const OVERWRITE_IF: u32 = 5;
    const SYNCHRONOUS_FILE: u32 = 0x60;
    unsafe {
        let mut name = string(wide!(r"\??\C:\Temp\test_driver.txt"));
        let mut attributes = Attributes::new(&mut name);
        let mut io = IoStatus::default();
        let mut handle = 0;
        let status = ZwCreateFile(
            &mut handle,
            ALL,
            &mut attributes,
            &mut io,
            null(),
            0x80,
            0,
            OVERWRITE_IF,
            SYNCHRONOUS_FILE,
            null_mut(),
            0,
        );
        report.check(c"create file", status.into(), 0);
        let text = b"from the driver";
        let size = text.len() as u32;
        let data = text.as_ptr().cast();
        let status = ZwWriteFile(handle, 0, 0, 0, &mut io, data, size, null(), null());
        report.check(c"write file", status.into(), 0);
        report.check(c"written", io.information as i64, size.into());
        let (mut back, start) = ([0u8; 32], 5);
        let data = back.as_mut_ptr().cast();
        let status = ZwReadFile(handle, 0, 0, 0, &mut io, data, 32, &start, null());
        report.check(c"read file", status.into(), 0);
        let is_same = back[..io.information as usize] == text[5..];
        report.check(c"what is read", is_same.into(), 1);
        ZwClose(handle);
        report.check(c"delete file", ZwDeleteFile(&mut attributes).into(), 0);
        let status = ZwCreateFile(
            &mut handle,
            ALL,
            &mut attributes,
            &mut io,
            null(),
            0,
            0,
            1,
            SYNCHRONOUS_FILE,
            null_mut(),
            0,
        );
        let missing = 0xC000_0034_u32 as i32;
        report.check(c"deleted file", status.into(), missing.into());
    }
}

unsafe fn registry(report: &mut Report) {
    const ALL: u32 = 0xF_003F;
    const DWORD: u32 = 4;
    const PARTIAL: u32 = 2;
    unsafe {
        let mut name = string(wide!(r"\Registry\Machine\Software\WindrostTestDriver"));
        let mut attributes = Attributes::new(&mut name);
        let (mut handle, mut disposition) = (0, 0);
        let status = ZwCreateKey(
            &mut handle,
            ALL,
            &mut attributes,
            0,
            null_mut(),
            0,
            &mut disposition,
        );
        report.check(c"create key", status.into(), 0);
        report.check(c"new key", disposition.into(), 1);
        let mut value = string(wide!("Number"));
        let number = 0x1234_5678u32;
        let data = (&raw const number).cast();
        let status = ZwSetValueKey(handle, &mut value, 0, DWORD, data, 4);
        report.check(c"set value", status.into(), 0);
        let (mut found, mut needed) = ([0u32; 4], 0);
        let target = found.as_mut_ptr().cast();
        let status = ZwQueryValueKey(handle, &mut value, PARTIAL, target, 16, &mut needed);
        report.check(c"query value", status.into(), 0);
        report.check(c"value size", needed.into(), 16);
        report.check(c"value kind", found[1].into(), DWORD.into());
        report.check(c"value", found[3].into(), number.into());
        let status = ZwQueryValueKey(handle, &mut value, PARTIAL, target, 4, &mut needed);
        let too_small = 0xC000_0023_u32 as i32;
        report.check(c"value without room", status.into(), too_small.into());
        report.check(c"delete key", ZwDeleteKey(handle).into(), 0);
        ZwClose(handle);
    }
}

/// Asks its own device, as another driver would.
unsafe fn requests(report: &mut Report) {
    unsafe {
        let mut name = string(wide!(r"\Device\WindrostTest"));
        let (mut file, mut device) = (0, null_mut());
        let status = IoGetDeviceObjectPointer(&mut name, 1, &mut file, &mut device);
        report.check(c"device pointer", status.into(), 0);
        report.check(c"device", device as i64, crate::DEVICE.load(SeqCst) as i64);
        // One that ends at once, and one that has to be waited for.
        for (code, input, size) in [
            (crate::order::REVERSE, u32::from_le_bytes(*b"abcd"), 4),
            (crate::order::DELAY, 30, 0),
        ] {
            let mut event = Event([0; 3]);
            KeInitializeEvent(&mut event, 0, 0);
            let (mut output, mut io) = (0u32, IoStatus::default());
            let irp = IoBuildDeviceIoControlRequest(
                code,
                device,
                (&raw const input).cast(),
                4,
                (&raw mut output).cast(),
                size,
                0,
                &mut event,
                &mut io,
            );
            let mut status = IofCallDriver(device, irp);
            if status == PENDING {
                wait((&raw mut event).cast(), 5000);
                status = io.status;
            }
            report.check(c"request", status.into(), 0);
            if size > 0 {
                let expected = u32::from_le_bytes(*b"dcba");
                report.check(c"answer", output.into(), expected.into());
            } else {
                report.check(c"irql of the end", io.information as i64, 2);
            }
        }
        ObfDereferenceObject(file);
    }
    // A program that gives an address that is not good does not stop the system.
    // SAFETY: that is what is tested.
    let status = unsafe { copy_guarded(null_mut(), 0x1000 as *const u8, 16) };
    report.check(c"bad address", status.into(), ACCESS_VIOLATION.into());
    // SAFETY: the same, with one of the kernel.
    let status = unsafe { copy_guarded(null_mut(), (&raw const LOCK).cast(), 16) };
    report.check(
        c"address of the kernel",
        status.into(),
        ACCESS_VIOLATION.into(),
    );
    // Locking the pages of an own block.
    // SAFETY: they are valid until the end.
    unsafe {
        let block = ExAllocatePoolWithTag(0x200, 64, POOL_TAG);
        let mdl = IoAllocateMdl(block, 64, 0, 0, null_mut());
        MmProbeAndLockPages(mdl, KERNEL_MODE, 1);
        report.check(c"locked", ((*mdl).flags & 2).into(), 2);
        MmUnlockPages(mdl);
        report.check(c"unlocked", ((*mdl).flags & 2).into(), 0);
        IoFreeMdl(mdl);
        ExFreePoolWithTag(block, POOL_TAG);
    }
}
