//! What is known about the objects, the parts of a file that are kept, and the memory that stays.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn CreateThread(
        security: u64,
        stack: u64,
        start: extern "system" fn(u64) -> u32,
        context: u64,
        flags: u32,
        id: u64,
    ) -> u64;
    fn VirtualAlloc(base: u64, size: u64, kind: u32, protection: u32) -> u64;
    fn VirtualFree(base: u64, size: u64, kind: u32) -> i32;
    fn VirtualLock(base: u64, size: u64) -> i32;
    fn VirtualUnlock(base: u64, size: u64) -> i32;
    fn LockFile(file: u64, start: u32, start_high: u32, length: u32, length_high: u32) -> i32;
    fn UnlockFile(file: u64, start: u32, start_high: u32, length: u32, length_high: u32) -> i32;
    fn GetLastError() -> u32;
    fn WriteFile(file: u64, data: u64, size: u32, written: *mut u32, operation: u64) -> i32;
    fn GetProcessId(process: u64) -> u32;
    fn GetThreadId(thread: u64) -> u32;
}

const MISMATCH: u32 = 0xC000_0004;
const CONFLICT: u32 = 0xC000_0054;
const NOT_GRANTED: u32 = 0xC000_0055;

/// Whether the name (1) or the type (2) of an object is that.
fn is_called(handle: u64, class: u32, name: &str) -> bool {
    let mut data = [0_u64; 60];
    let status = number!(NtQueryObject, handle, class, at(&mut data), 480, 0);
    check!(status, 0);
    // SAFETY: the answer starts with a `UNICODE_STRING` that points inside itself.
    let text = unsafe { &*data.as_ptr().cast::<Str>() };
    status == 0 && text.is(name)
}

pub fn queries() {
    let (mut pair, mut needed) = ([0_u32; 2], 0_u32);
    // SAFETY: the name is only used during the call.
    let event = unsafe { CreateEventW(0, 1, 1, w("NativasEstado").ptr()) };
    let (place, size) = (at(&mut pair), at(&mut needed));
    check!(number!(NtQueryEvent, event, 0, place, 8, size), 0);
    check!((pair, needed), ([0, 1], 8));
    number!(NtResetEvent, event, 0);
    check!(number!(NtQueryEvent, event, 0, place, 8, 0), 0);
    check!(pair, [0, 0]);
    check!(number!(NtQueryEvent, event, 0, place, 4, 0), MISMATCH);
    check!(number!(NtQueryEvent, event, 1, place, 8, 0), 0xC000_0003);
    check!(
        number!(NtQuerySemaphore, event, 0, place, 8, 0),
        0xC000_0024
    );
    check!(number!(NtQueryEvent, 0x7770, 0, place, 8, 0), 0xC000_0008);

    let mut handle = 0_u64;
    number!(NtCreateSemaphore, at(&mut handle), 0x1F_0003, 0, 3, 7);
    check!(number!(NtQuerySemaphore, handle, 0, place, 8, 0), 0);
    check!(pair, [3, 7]);
    number!(NtClose, handle);

    number!(NtCreateMutant, at(&mut handle), 0x1F_0001, 0, 1);
    check!(number!(NtQueryMutant, handle, 0, place, 8, 0), 0);
    check!((pair[0], pair[1] & 0xFFFF), (0, 1));
    // SAFETY: the handle is open.
    unsafe { WaitForSingleObject(handle, 0) };
    number!(NtQueryMutant, handle, 0, place, 8, 0);
    check!(pair[0] as i32, -1);
    let mut who = [0_u64; 2];
    check!(number!(NtQueryMutant, handle, 1, at(&mut who), 16, 0), 0);
    // SAFETY: they have no requirements.
    let own = unsafe { [GetCurrentProcessId() as u64, GetCurrentThreadId() as u64] };
    check!(who, own);
    number!(NtReleaseMutant, handle, 0);
    number!(NtReleaseMutant, handle, 0);
    number!(NtQueryMutant, handle, 0, place, 8, 0);
    check!((pair[0], pair[1] & 0xFFFF), (1, 0));
    number!(NtClose, handle);

    let (mut left, mut due) = ([0_i64; 2], -50_000_000_i64);
    number!(NtCreateTimer, at(&mut handle), 0x1F_0003, 0, 0);
    number!(NtSetTimer, handle, at(&mut due), 0, 0, 0, 0, 0);
    check!(number!(NtQueryTimer, handle, 0, at(&mut left), 16, 0), 0);
    check!((40_000_000..=50_100_000).contains(&left[0]), true);
    check!(left[1] as u8, 0);
    number!(NtClose, handle);

    let (mut size, mut section) = (0x2345_i64, [0_u64; 3]);
    let place = at(&mut size);
    number!(
        NtCreateSection,
        at(&mut handle),
        0xF_001F,
        0,
        place,
        4,
        0x800_0000,
        0
    );
    let place = at(&mut section);
    check!(number!(NtQuerySection, handle, 0, place, 24, 0), 0);
    check!((section[1] as u32, section[2]), (0x800_0000, 0x3000));
    number!(NtClose, handle);

    // What it is, how it is called and who has it.
    check!(
        is_called(event, 1, r"\BaseNamedObjects\NativasEstado"),
        true
    );
    check!(is_called(event, 2, "Event"), true);
    let mut basic = [0_u32; 14];
    let place = at(&mut basic);
    check!(number!(NtQueryObject, event, 0, place, 56, 0), 0);
    check!(basic[..3], [0, 0x1F_0003, 1]);
    let mut same = 0_u64;
    number!(
        NtDuplicateObject,
        -1_i64,
        event,
        -1_i64,
        at(&mut same),
        0x10_0001,
        2,
        0
    );
    number!(NtQueryObject, same, 0, place, 56, 0);
    check!(basic[..3], [2, 0x10_0001, 2]);
    // SAFETY: they are open.
    unsafe {
        CloseHandle(same);
        CloseHandle(event);
    }
    check!(is_called(-1_i64 as u64, 2, "Process"), true);
    check!(number!(NtQueryObject, -1_i64, 9, place, 56, 0), 0xC000_0003);

    walk(own);
}

/// All the processes, and the threads of this one.
fn walk([process, thread]: [u64; 2]) {
    const NO_MORE: u32 = 0x8000_001A;
    const LIMITED: u32 = 0x1000;
    let (mut last, mut next, mut seen, mut before) = (0_u64, 0_u64, 0, 0);
    loop {
        let status = number!(NtGetNextProcess, last, LIMITED, 0, 0, at(&mut next));
        if last != 0 {
            number!(NtClose, last);
        }
        if status != 0 {
            check!(status, NO_MORE);
            break;
        }
        last = next;
        // SAFETY: it has just been opened.
        let id = unsafe { GetProcessId(last) };
        check!(id > before, true);
        before = id;
        seen += (id as u64 == process) as u32;
    }
    check!(seen, 1);
    let own = -1_i64;
    let status = number!(NtGetNextThread, own, 0, 0x800, 0, 0, at(&mut last));
    check!(status, 0);
    // SAFETY: as before.
    check!(unsafe { GetThreadId(last) } as u64 <= thread, true);
    number!(NtClose, last);
}

/// To whom the other thread asks for its part of the file.
static LOCKED: AtomicU64 = AtomicU64::new(0);

extern "system" fn wait_turn(file: u64) -> u32 {
    let (mut io, mut start, mut length) = ([0_u64; 2], 0_i64, 4_i64);
    let (io, start, length) = (at(&mut io), at(&mut start), at(&mut length));
    let status = number!(NtLockFile, file, 0, 0, 0, io, start, length, 0, 0, 1);
    LOCKED.store(1, Relaxed);
    status
}

pub fn kept() {
    let path = w(r"C:\Pruebas\nativas bloqueos.txt");
    // Created, and deleted when it is closed.
    // SAFETY: the name is valid during the calls.
    let open = |new, flags| unsafe { CreateFileW(path.ptr(), 0xC000_0000, 7, 0, new, flags, 0) };
    let (one, two) = (open(2, 0x80), open(3, 0x80));
    let (mut count, text) = (0_u32, *b"0123456789");
    let put =
        |file, count: &mut u32| unsafe { WriteFile(file, text.as_ptr() as u64, 10, count, 0) != 0 };
    check!(put(one, &mut count), true);
    // SAFETY: the handles are open and the pointers are valid during each call.
    unsafe {
        check!(LockFile(one, 0, 0, 4, 0), 1);
        // The part of one is not given to another, not even through the same handle.
        check!((LockFile(two, 2, 0, 4, 0), GetLastError()), (0, 33));
        check!((LockFile(one, 2, 0, 4, 0), GetLastError()), (0, 33));
        check!(LockFile(two, 4, 0, 4, 0), 1);
        let mut data = [0_u8; 10];
        check!(
            ReadFile(two, data.as_mut_ptr(), 4, &mut count, core::ptr::null_mut()),
            0
        );
        check!(GetLastError(), 33);
        check!(put(two, &mut count), false);
        check!(GetLastError(), 33);
        // One reads its own, and what is nobody's.
        let mut place = [0_u64; 4];
        check!(
            ReadFile(one, data.as_mut_ptr(), 4, &mut count, &mut place[0]),
            1
        );
        place[2] = 8;
        check!(
            ReadFile(one, data.as_mut_ptr(), 2, &mut count, &mut place[0]),
            1
        );
        check!(&data[..4], b"8923");
        check!((UnlockFile(two, 0, 0, 4, 0), GetLastError()), (0, 158));
        check!(UnlockFile(two, 4, 0, 4, 0), 1);

        // The other thread waits until it is released.
        LOCKED.store(0, Relaxed);
        let thread = CreateThread(0, 0, wait_turn, two, 0, 0);
        check!(WaitForSingleObject(thread, 100), 0x102);
        check!(LOCKED.load(Relaxed), 0);
        check!(UnlockFile(one, 0, 0, 4, 0), 1);
        check!(WaitForSingleObject(thread, 5000), 0);
        CloseHandle(thread);
    }

    let (mut io, mut start, mut length) = ([0_u64; 2], 0_i64, 4_i64);
    let (io, start) = (at(&mut io), at(&mut start));
    let size = at(&mut length);
    let lock = |file, key, exclusive| {
        number!(
            NtLockFile, file, 0, 0, 0, io, start, size, key, 1, exclusive
        )
    };
    check!(lock(one, 0, 1), NOT_GRANTED);
    check!(number!(NtUnlockFile, two, io, start, size, 0), 0);
    // Several can share it for reading, and then nobody writes.
    check!((lock(one, 0, 0), lock(two, 0, 0)), (0, 0));
    check!(lock(two, 0, 1), NOT_GRANTED);
    let mut zero = 0_i64;
    let write = |file| {
        number!(
            NtWriteFile,
            file,
            0,
            0,
            0,
            io,
            text.as_ptr(),
            2,
            at(&mut zero),
            0
        )
    };
    let mut write = write;
    check!(write(one), CONFLICT);
    // Closing it lets go of what it had.
    // SAFETY: it is open.
    unsafe { CloseHandle(two) };
    check!(number!(NtUnlockFile, one, io, start, size, 0), 0);
    check!((lock(one, 5, 1), write(one)), (0, CONFLICT));
    check!(number!(NtUnlockFile, one, io, start, size, 5), 0);
    check!(write(one), 0);

    // One that waits without stopping anyone, and is told with an event.
    let two = open(3, 0x4000_0080);
    // SAFETY: as before.
    let event = unsafe { CreateEventW(0, 1, 0, core::ptr::null()) };
    let mut later = [0_u64; 2];
    let later_at = at(&mut later);
    let ask = || number!(NtLockFile, two, event, 0, 0, later_at, start, size, 0, 0, 1);
    check!((lock(one, 0, 1), ask()), (0, 0x103));
    let (waits, cancelled) = (unsafe { WaitForSingleObject(event, 0) }, 0xC000_0120);
    check!(waits, 0x102);
    check!(number!(NtCancelIoFileEx, two, 0, io), 0);
    check!(
        unsafe { (later_at as *const u32).read_volatile() },
        cancelled
    );
    check!(ask(), 0x103);
    check!(number!(NtUnlockFile, one, io, start, size, 0), 0);
    check!(unsafe { WaitForSingleObject(event, 1000) }, 0);
    check!(unsafe { (later_at as *const u32).read_volatile() }, 0);
    // SAFETY: they are open.
    unsafe {
        CloseHandle(two);
        CloseHandle(event);
        CloseHandle(one);
        CloseHandle(open(3, 0x400_0000));
    }
}

pub fn pages() {
    const PAGE: u64 = 0x1000;
    // SAFETY: the memory is this test's own.
    unsafe {
        let base = VirtualAlloc(0, 16 * PAGE, 0x20_3000, 4);
        check!(base != 0, true);
        check!((VirtualUnlock(base, PAGE), GetLastError()), (0, 158));
        check!(VirtualLock(base + 2 * PAGE + 5, PAGE), 1);
        check!(VirtualUnlock(base + 2 * PAGE, 2 * PAGE), 1);
        check!(VirtualUnlock(base + 2 * PAGE, PAGE), 0);
        check!(VirtualLock(0x10, PAGE), 0);

        // Which pages have been written to.
        let (mut written, mut count, mut size) = ([0_u64; 8], 8_u64, 0_u32);
        let (list, many, page) = (at(&mut written), at(&mut count), at(&mut size));
        ((base + PAGE) as *mut u8).write_volatile(1);
        ((base + 9 * PAGE + 7) as *mut u8).write_volatile(1);
        (base as *const u8).read_volatile();
        let ask = |flags| {
            number!(
                NtGetWriteWatch,
                -1_i64,
                flags,
                base,
                16 * PAGE,
                list,
                many,
                page
            )
        };
        check!((ask(1), size, count), (0, 4096, 2));
        check!(written[..2], [base + PAGE, base + 9 * PAGE]);
        count = 8;
        check!((ask(0), count), (0, 0));
        // What the kernel writes also counts.
        ((base + PAGE) as *mut u8).write_volatile(2);
        number!(NtQueryPerformanceCounter, base + 4 * PAGE, 0);
        count = 1;
        check!((ask(0), count, written[0]), (0, 1, base + PAGE));
        count = 8;
        check!((ask(0), count, written[1]), (0, 2, base + 4 * PAGE));
        check!(number!(NtResetWriteWatch, -1_i64, base, 16 * PAGE), 0);
        check!((ask(0), count), (0, 0));

        // Reading and writing in separate pages.
        let path = w(r"C:\Pruebas\nativas páginas.bin");
        let file = CreateFileW(path.ptr(), 0xC000_0000, 7, 0, 2, 0x400_0080, 0);
        for page in 0..3 {
            ((base + page * PAGE) as *mut u8).write_bytes(b'a' + page as u8, PAGE as usize);
        }
        let (mut io, mut zero) = ([0_u64; 2], 0_i64);
        let mut from = [base + 2 * PAGE, base, base + PAGE];
        let mut to = [base + 11 * PAGE, base + 13 * PAGE, base + 10 * PAGE];
        let (io_at, zero) = (at(&mut io), at(&mut zero));
        let gather = at(&mut from);
        let length = 3 * PAGE;
        let status = number!(
            NtWriteFileGather,
            file,
            0,
            0,
            0,
            io_at,
            gather,
            length,
            zero,
            0
        );
        check!((status, io[1]), (0, length));
        let scatter = at(&mut to);
        let status = number!(
            NtReadFileScatter,
            file,
            0,
            0,
            0,
            io_at,
            scatter,
            length,
            zero,
            0
        );
        check!((status, io[1]), (0, length));
        let letter = |page: u64| ((base + page * PAGE + 4095) as *const u8).read();
        check!([letter(11), letter(13), letter(10)], *b"cab");
        let status = number!(
            NtReadFileScatter,
            file,
            0,
            0,
            0,
            io_at,
            scatter,
            100,
            zero,
            0
        );
        check!(status, INVALID_PARAMETER);
        CloseHandle(file);
        VirtualFree(base, 0, 0x8000);
    }
}
