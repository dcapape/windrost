//! The heaps, the streams in memory, the vectors that follow a request and the resources.

use super::*;

const GROWABLE: u32 = 2;
const ZEROED: u32 = 8;
const WITH_VALUE: u32 = 0x100;
const FIRST_MARK: u32 = 0x200;
const NO_MORE: u32 = 0x8000_001A;
const MISMATCH: u32 = 0xC000_0004;

/// `RTL_HEAP_WALK_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    data: u64,
    size: u64,
    overhead: u8,
    region: u8,
    flags: u16,
    more: [u64; 3],
}

/// Whether it is healthy, how many blocks are in use and what those take.
fn walk(heap: u64) -> (bool, u32, u64) {
    let mut entry = Entry {
        data: 0,
        size: 0,
        overhead: 0,
        region: 0,
        flags: 0,
        more: [0; 3],
    };
    let (mut count, mut bytes) = (0, 0);
    let end = loop {
        match number!(RtlWalkHeap, heap, at(&mut entry)) {
            0 if entry.flags & 1 != 0 => (count, bytes) = (count + 1, bytes + entry.size),
            0 => {}
            status => break status,
        }
    };
    let is_healthy = yes!(RtlValidateHeap, heap, 0, 0);
    (end == NO_MORE && is_healthy, count, bytes)
}

fn take(heap: u64, flags: u32, size: u64) -> u64 {
    call!(RtlAllocateHeap, heap, flags, size)
}

pub fn heaps() {
    let heap = call!(RtlCreateHeap, GROWABLE, 0, 0, 0, 0, 0);
    check!((heap != 0, walk(heap)), (true, (true, 0, 0)));
    let sizes = [1, 24, 500, 5000, 100_000, 600_000, 2_000_000];
    let blocks = sizes.map(|size| take(heap, ZEROED, size));
    check!(
        blocks.iter().all(|&block| block != 0 && block % 16 == 0),
        true
    );
    let total = sizes.iter().sum::<u64>();
    check!(walk(heap), (true, 7, total));
    check!(
        blocks.map(|block| call!(RtlSizeHeap, heap, 0, block)),
        sizes
    );
    check!(
        blocks.map(|block| yes!(RtlValidateHeap, heap, 0, block)),
        [true; 7]
    );
    check!(yes!(RtlValidateHeap, heap, 0, blocks[2] + 16), false);
    // SAFETY: it has just been asked for, with zeros.
    let is_clean = unsafe { (0..600_000).all(|at| *((blocks[5] + at) as *const u8) == 0) };
    check!(is_clean, true);
    // One of the process is not in it.
    let other = take(call!(RtlGetProcessHeaps, 0, 0) * 0, 0, 40);
    check!(yes!(RtlValidateHeap, heap, 0, other), false);
    check!(yes!(RtlFreeHeap, 0, 0, other), true);

    let mut usage = [0_u64; 16];
    check!(number!(RtlUsageHeap, heap, 0, at(&mut usage)), MISMATCH);
    usage[0] = 128;
    check!(number!(RtlUsageHeap, heap, 0, at(&mut usage)), 0);
    check!((usage[1] >= total, usage[2] >= usage[1]), (true, true));

    // Smaller, without moving.
    let same = call!(RtlReAllocateHeap, heap, 0x10, blocks[3], 3000);
    check!(same == blocks[3], true);
    check!(call!(RtlReAllocateHeap, heap, 0x10, blocks[3], 9000), 0);
    check!(walk(heap), (true, 7, total - 2000));
    for block in blocks {
        check!(yes!(RtlFreeHeap, heap, 0, block), true);
    }
    check!(walk(heap), (true, 0, 0));
    check!(number!(RtlZeroHeap, heap, 0), 0);
    check!(call!(RtlCompactHeap, heap, 0) > 60_000, true);
    check!(walk(heap), (true, 0, 0));

    let mut all = [0_u64; 64];
    let count = number!(RtlGetProcessHeaps, 64, at(&mut all)) as usize;
    check!((count >= 2, all[..count].contains(&heap)), (true, true));
    check!(call!(RtlDestroyHeap, heap), 0);
    let left = number!(RtlGetProcessHeaps, 64, at(&mut all)) as usize;
    check!((left, all[..left].contains(&heap)), (count - 1, false));

    // One that cannot grow.
    let small = call!(RtlCreateHeap, 0, 0, 0x2_0000, 0, 0, 0);
    let mut got = 0;
    while got < 100 && take(small, 0, 0x4000) != 0 {
        got += 1;
    }
    check!((1..=8).contains(&got), true);
    check!(call!(RtlDestroyHeap, small), 0);

    // And one in the memory of the program.
    let mut own = [0_u64; 1024];
    let place = at(&mut own);
    let heap = call!(RtlCreateHeap, GROWABLE, place, 8192, 8192, 0, 0);
    let block = take(heap, 0, 100);
    check!((place..place + 8192).contains(&block), true);
    let mut more = [0_u64; 1024];
    check!(number!(RtlExtendHeap, heap, 0, at(&mut more), 8192), 0);
    check!(
        number!(RtlExtendHeap, heap, 0, at(&mut more), 8),
        INVALID_PARAMETER
    );
    let second = [take(heap, 0, 7000), take(heap, 0, 7000)];
    let limits = at(&mut more)..at(&mut more) + 8192;
    check!(second.iter().any(|block| limits.contains(block)), true);
    check!(walk(heap).0, true);
    check!(call!(RtlDestroyHeap, heap), 0);
}

pub fn notes() {
    let heap = call!(RtlCreateHeap, GROWABLE, 0, 0, 0, 0, 0);
    let with = take(heap, WITH_VALUE | FIRST_MARK, 33);
    let without = take(heap, 0, 33);
    let info = |block: u64| {
        let (mut value, mut marks) = (1_u64, 1_u32);
        let done = yes!(
            RtlGetUserInfoHeap,
            heap,
            0,
            block,
            at(&mut value),
            at(&mut marks)
        );
        (done, value, marks)
    };
    check!(info(with), (true, 0, FIRST_MARK));
    check!(
        yes!(RtlSetUserValueHeap, heap, 0, with, 0x1234_5678_9ABC_u64),
        true
    );
    check!(yes!(RtlSetUserValueHeap, heap, 0, without, 5), false);
    check!(yes!(RtlSetUserFlagsHeap, heap, 0, with, 0x200, 0xC00), true);
    check!(yes!(RtlSetUserFlagsHeap, heap, 0, with, 1, 0), false);
    check!(info(with), (true, 0x1234_5678_9ABC, 0xC00));
    check!(info(without), (true, 0, 0));
    let moved = call!(RtlReAllocateHeap, heap, 0, with, 4000);
    check!(info(moved), (true, 0x1234_5678_9ABC, 0xC00));
    let moved = call!(RtlReAllocateHeap, heap, 0x10, moved, 2000);
    check!(info(moved), (true, 0x1234_5678_9ABC, 0xC00));
    check!(walk(heap), (true, 2, 2033));

    let mut names = [0_u16; 20];
    for (at, unit) in "uno\0dos\0\0".encode_utf16().enumerate() {
        names[at] = unit;
    }
    let mut prefix = [0_u16; 4];
    wide(&mut prefix, "t.");
    let tag = number!(RtlCreateTagHeap, heap, 0, at(&mut prefix), at(&mut names));
    check!(tag, 1 << 18);
    let block = take(heap, tag + (1 << 18), 100);
    let mut count = [0_u32; 4];
    let name = call!(RtlQueryTagHeap, heap, 0, 2, 1, at(&mut count));
    // SAFETY: it has just been given, with a null at the end.
    let name = unsafe { core::slice::from_raw_parts(name as *const u16, 6) };
    check!(name.iter().copied().eq("t.dos\0".encode_utf16()), true);
    check!((count[0], count[1], count[2] >= 100), (1, 0, true));
    call!(RtlFreeHeap, heap, 0, block);
    call!(RtlQueryTagHeap, heap, 0, 2, 0, at(&mut count));
    check!((count[0], count[1]), (0, 1));
    check!(call!(RtlQueryTagHeap, heap, 0, 3, 0, 0), 0);

    let mut kind = 0_u32;
    let mut needed = 0_u64;
    let place = at(&mut kind);
    check!(
        number!(RtlQueryHeapInformation, heap, 0, place, 4, at(&mut needed)),
        0
    );
    check!((kind, needed), (2, 4));
    check!(number!(RtlSetHeapInformation, heap, 0, place, 4), 0);
    check!(number!(RtlSetHeapInformation, 0, 3, 0, 0), 0);
    call!(RtlProtectHeap, heap, 1);
    call!(RtlProtectHeap, heap, 0);
    check!(take(heap, 0, 10) != 0, true);

    check!(yes!(RtlUnlockHeap, heap), false);
    check!(yes!(RtlLockHeap, heap), true);
    check!(yes!(RtlLockHeap, heap), true);
    check!(take(heap, 0, 10) != 0, true);
    check!(yes!(RtlUnlockHeap, heap), true);
    check!(yes!(RtlUnlockHeap, heap), true);
    check!(yes!(RtlUnlockHeap, heap), false);
    check!(call!(RtlDestroyHeap, heap), 0);
}

pub fn vectors() {
    let text = |vector: &[u8; 130]| {
        let end = vector[1..]
            .iter()
            .position(|&letter| letter == 0)
            .unwrap_or(0);
        (end, *vector)
    };
    let ends = |vector: &[u8; 130], with: &str| {
        let (end, all) = text(vector);
        all[1..1 + end].ends_with(with.as_bytes())
    };
    for (version, base) in [(1, 16), (2, 22)] {
        let mut vector = [0_u8; 130];
        let place = at(&mut vector);
        check!(
            number!(RtlInitializeCorrelationVector, place, version, 0),
            0
        );
        check!((text(&vector).0, ends(&vector, ".0")), (base + 2, true));
        check!(number!(RtlValidateCorrelationVector, place), 0);
        for _ in 0..10 {
            check!(number!(RtlIncrementCorrelationVector, place), 0);
        }
        check!(number!(RtlExtendCorrelationVector, place), 0);
        check!(ends(&vector, ".10.0"), true);
        let mut last = 0;
        for _ in 0..100 {
            last = number!(RtlExtendCorrelationVector, place);
        }
        check!((last, ends(&vector, "!")), (BUFFER_OVERFLOW, true));
        check!(number!(RtlValidateCorrelationVector, place), 0);
        vector[1] = b'?';
        check!(
            number!(RtlValidateCorrelationVector, place),
            INVALID_PARAMETER
        );
    }
    // The bits of the identifier, six at a time.
    let mut id = [0xFF_u8; 16];
    let mut vector = [0_u8; 130];
    let place = at(&mut vector);
    check!(
        number!(RtlInitializeCorrelationVector, place, 2, at(&mut id)),
        0
    );
    check!(&vector[1..25] == b"/////////////////////w.0", true);

    // `FMTID_SummaryInformation` and one without a name.
    let mut set = [
        0xE0_u8, 0x85, 0x9F, 0xF2, 0xF9, 0x4F, 0x68, 0x10, 0xAB, 0x91, 8, 0, 0x2B, 0x27, 0xB3, 0xD9,
    ];
    let mut name = [0_u16; 32];
    let length = number!(RtlGuidToPropertySetName, at(&mut set), at(&mut name));
    check!(length, 20);
    check!(
        name[..20]
            .iter()
            .copied()
            .eq("\u{5}SummaryInformation\0".encode_utf16()),
        true
    );
    set[0] = 1;
    let length = number!(RtlGuidToPropertySetName, at(&mut set), at(&mut name));
    let mut back = [0_u8; 16];
    let place = at(&mut back);
    check!(length, 28);
    check!(
        number!(RtlPropertySetNameToGuid, 27, at(&mut name), place),
        0
    );
    check!(back, set);
    name[3] = b'!' as u16;
    check!(
        number!(RtlPropertySetNameToGuid, 27, at(&mut name), place),
        INVALID_PARAMETER
    );

    let pointer = 0x7FF6_1234_5678_u64;
    let hidden = call!(RtlEncodePointer, pointer);
    check!(
        (hidden != pointer, call!(RtlDecodePointer, hidden)),
        (true, pointer)
    );
    let hidden = call!(RtlEncodeSystemPointer, pointer);
    check!(
        (hidden != pointer, call!(RtlDecodeSystemPointer, hidden)),
        (true, pointer)
    );

    let (mut target, mut source) = ([0_u8; 200], [7_u8; 200]);
    let place = at(&mut target);
    check!(
        number!(RtlWriteNonVolatileMemory, 0, place, at(&mut source), 150, 0),
        0
    );
    check!(number!(RtlFillNonVolatileMemory, 0, place, 50, 9, 0), 0);
    check!(
        (target[49], target[50], target[149], target[150]),
        (9, 7, 7, 0)
    );
    check!(number!(RtlFlushNonVolatileMemory, 0, place, 200, 0), 0);
    check!(number!(RtlDrainNonVolatileFlush, 0), 0);
}

static FINISHED: AtomicU32 = AtomicU32::new(0);

extern "system" fn finish(_: u64) {
    FINISHED.fetch_add(1, Relaxed);
}

pub fn streams() {
    let mut data = *b"windrost";
    for (init, process) in [
        ("RtlInitMemoryStream", 0),
        ("RtlInitOutOfProcessMemoryStream", u64::MAX),
    ] {
        FINISHED.store(0, Relaxed);
        let mut stream = [0_u64; 7];
        let place = at(&mut stream);
        call(init, &[place]);
        let start = at(&mut data);
        stream[2] = start;
        stream[3] = start;
        stream[4] = start + 8;
        stream[5] = finish as *const () as u64;
        stream[6] = process;
        // `IStream`
        let mut wanted = [0x0C_u8, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
        let mut same = 0_u64;
        check!(
            number!(
                RtlQueryInterfaceMemoryStream,
                place,
                at(&mut wanted),
                at(&mut same)
            ),
            0
        );
        check!(same, place);
        wanted[0] = 0x0B;
        check!(
            number!(
                RtlQueryInterfaceMemoryStream,
                place,
                at(&mut wanted),
                at(&mut same)
            ),
            0x8000_4002
        );
        let mut read = |size: u32| {
            let (mut target, mut count) = ([0_u8; 8], 0_u32);
            // The function goes in the table, after the three of `IUnknown`.
            // SAFETY: that is how it has been filled in.
            let status = unsafe {
                let table = *(place as *const *const u64);
                let read: extern "system" fn(u64, u64, u32, u64) -> u32 =
                    core::mem::transmute(*table.add(3));
                read(place, at(&mut target), size, at(&mut count))
            };
            (status, count, target)
        };
        check!(read(4), (0, 4, *b"wind\0\0\0\0"));
        check!(read(8), (1, 4, *b"rost\0\0\0\0"));
        let mut now = 0_u64;
        check!(
            number!(RtlSeekMemoryStream, place, -3_i64, 2, at(&mut now)),
            0
        );
        check!((now, read(1).2[0]), (5, b'o'));
        check!(number!(RtlSeekMemoryStream, place, 9, 0, 0), 0x8003_0001);
        check!(
            number!(RtlWriteMemoryStream, place, start, 1, 0),
            0x8003_0005
        );
        check!(number!(RtlReleaseMemoryStream, place), 0);
        check!(FINISHED.load(Relaxed), 1);
    }
}

/// A file as it is once loaded, with the icon 7 in two languages and a type with a name.
fn with_resources(file: &mut [u32; 128]) -> u64 {
    const START: usize = 0x100 / 4;
    const HIGH: u32 = 1 << 31;
    file[0] = 0x5A4D;
    file[0x3C / 4] = 0x40;
    let header = 0x40 / 4;
    file[header] = 0x4550;
    file[header + 1] = 0x8664;
    // The size of the second header, and its mark.
    file[header + 5] = 240;
    file[header + 6] = 0x20B;
    // The size of the image, how many directories it has and that of the resources.
    file[header + 6 + 56 / 4] = 512;
    file[header + 6 + 108 / 4] = 16;
    file[header + 6 + 112 / 4 + 4] = 0x100;
    file[header + 6 + 112 / 4 + 5] = 0x100;
    let mut put = |at: usize, values: &[u32]| {
        file[START + at / 4..START + at / 4 + values.len()].copy_from_slice(values);
    };
    // Each folder has how many names and numbers there are, and then those.
    put(12, &[1 | 1 << 16, HIGH | 0xD0, HIGH | 0x20, 3, HIGH | 0x38]);
    put(0x20 + 12, &[1 << 16, 1, HIGH | 0x50]);
    put(0x38 + 12, &[1 << 16, 7, HIGH | 0x70]);
    put(0x50 + 12, &[1 << 16, 0, 0xB0]);
    put(0x70 + 12, &[2 << 16, 0x409, 0xB0, 0xC0A, 0xC0]);
    put(0xB0, &[0x1E0, 5]);
    put(0xC0, &[0x1E8, 6]);
    // "AB", with its length.
    put(0xD0, &[2 | 0x41 << 16, 0x42]);
    at(file)
}

pub fn resources() {
    let mut file = [0_u32; 128];
    let module = with_resources(&mut file);
    let mut wanted = [3_u64, 7, 0x409];
    let place = at(&mut wanted);
    let mut count = 0_u32;
    check!(
        number!(LdrEnumResources, module, place, 0, at(&mut count), 0),
        MISMATCH
    );
    check!(count, 3);
    let mut found = [[0_u64; 5]; 4];
    count = 4;
    let target = at(&mut found);
    check!(
        number!(LdrEnumResources, module, place, 1, at(&mut count), target),
        0
    );
    check!(count, 2);
    check!(found[0], [3, 7, 0x409, module + 0x1E0, 5]);
    check!(found[1], [3, 7, 0xC0A, module + 0x1E8, 6]);

    let mut search = |parts: [u64; 3], count: u32| {
        wanted = parts;
        let (mut start, mut size) = (0_u64, 0_u64);
        let (mut name, mut length) = ([0_u16; 20], 20_u32);
        let status = number!(
            LdrResSearchResource,
            module,
            at(&mut wanted),
            count,
            0,
            at(&mut start),
            at(&mut size),
            at(&mut name),
            at(&mut length)
        );
        let name = (name[0], name[3], length);
        (status, start.wrapping_sub(module), size, name)
    };
    let english = (b'e' as u16, b'U' as u16, 6);
    let spanish = (b'e' as u16, b'E' as u16, 6);
    check!(search([3, 7, 0], 2), (0, 0x1E0, 5, english));
    check!(search([3, 7, 0xC0A], 3), (0, 0x1E8, 6, spanish));
    let (mut name, mut kind, mut number) = ([0; 8], [0; 8], [0; 8]);
    wide(&mut name, "es-ES");
    wide(&mut kind, "ab");
    wide(&mut number, "#7");
    let (name, kind, number) = (at(&mut name), at(&mut kind), at(&mut number));
    check!(search([3, number, name], 3), (0, 0x1E8, 6, spanish));
    check!(search([kind, 1, 0], 2), (0, 0x1E0, 5, (0, 0, 1)));
    check!(search([4, 7, 0], 2).0, 0xC000_008A);
    check!(search([3, 8, 0], 2).0, 0xC000_008B);
    check!(search([3, 7, 0x407], 3).0, 0xC000_0204);

    // It has no file with the texts in another language.
    let mut texts = 1_u64;
    check!(
        number!(LdrLoadAlternateResourceModule, module, at(&mut texts), 0, 0),
        0xC00B_0001
    );
    check!(
        (texts, yes!(LdrUnloadAlternateResourceModule, module)),
        (0, false)
    );
    check!(yes!(LdrFlushAlternateResourceModules), true);
}

static ASKED: AtomicU32 = AtomicU32::new(0);

extern "system" fn keeps(_: u64, size: u64) -> u8 {
    ASKED.store(size as u32, Relaxed);
    1
}

pub fn locks() {
    let mut section = [0_u64; 5];
    let place = at(&mut section);
    check!(
        number!(
            RtlInitializeCriticalSectionAndSpinCount,
            place,
            0x8000_0FA0_u32
        ),
        0
    );
    check!(number!(RtlSetCriticalSectionSpinCount, place, 7), 0xFA0);
    check!(number!(RtlSetCriticalSectionSpinCount, place, 0), 7);
    check!(number!(RtlpWaitForCriticalSection, place), 0);
    check!(number!(RtlTryEnterCriticalSection, place), 0);
    check!(number!(RtlpUnWaitCriticalSection, place), 0);
    check!(number!(RtlTryEnterCriticalSection, place), 1);
    check!(number!(RtlLeaveCriticalSection, place), 0);

    let callback = keeps as *const () as u64;
    check!(yes!(RtlFlushSecureMemoryCache, place, 40), false);
    check!(number!(RtlRegisterSecureMemoryCacheCallback, callback), 0);
    check!(yes!(RtlFlushSecureMemoryCache, place, 40), true);
    check!(ASKED.load(Relaxed), 40);
    check!(number!(RtlDeregisterSecureMemoryCacheCallback, callback), 0);
    check!(
        number!(RtlDeregisterSecureMemoryCacheCallback, callback),
        INVALID_PARAMETER
    );
}

/// The pages that the program itself hands out.
pub fn physical() {
    const LOCK_MEMORY: u32 = 4;
    const PRIVILEGE_NOT_HELD: u32 = 0xC000_0061;
    const RESERVE: u32 = 0x40_2000;
    const PAGE: u64 = 0x1000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(address: u64, size: u64, kind: u32, protection: u32) -> u64;
        fn VirtualFree(address: u64, size: u64, kind: u32) -> i32;
        fn MapUserPhysicalPagesScatter(places: u64, count: u64, numbers: u64) -> i32;
    }
    let (mut numbers, mut count, mut was) = ([0_u64; 4], 4_u64, 0_u8);
    let (list, count_at, was_at) = (at(&mut numbers), at(&mut count), at(&mut was));
    let own = u64::MAX;
    // Not even an administrator has it, unless someone gives it.
    if number!(RtlAdjustPrivilege, LOCK_MEMORY, 1, 0, was_at) != 0 {
        let status = number!(NtAllocateUserPhysicalPages, own, count_at, list);
        check!(status, PRIVILEGE_NOT_HELD);
        say!("sin permiso para repartir páginas: solo se prueba que no deja");
        return;
    }
    check!(number!(NtAllocateUserPhysicalPages, own, count_at, list), 0);
    check!((count, numbers.contains(&0)), (4, false));
    // SAFETY: the places are those that have just been reserved.
    unsafe {
        let base = VirtualAlloc(0, 8 * PAGE, RESERVE, 4);
        check!(base != 0, true);
        check!(VirtualAlloc(base, PAGE, 0x1000, 4), 0);
        let word = |page: u64| (base + page * PAGE) as *mut u64;
        check!(number!(NtMapUserPhysicalPages, base, 4, list), 0);
        for page in 0..4 {
            check!(word(page).read_volatile(), 0);
            word(page).write_volatile(100 + page);
        }
        // The same ones in another order: what they had goes with them.
        numbers.reverse();
        check!(number!(NtMapUserPhysicalPages, base, 4, list), 0);
        check!(word(0).read_volatile(), 103);
        // It is already in another place.
        check!(
            number!(NtMapUserPhysicalPages, base + 4 * PAGE, 1, list),
            0xC000_0018
        );
        check!(number!(NtMapUserPhysicalPages, base, 4, 0), 0);
        let mut places = [base + 7 * PAGE, base + 5 * PAGE];
        let places = at(&mut places);
        check!(MapUserPhysicalPagesScatter(places, 2, list), 1);
        check!(
            (word(7).read_volatile(), word(5).read_volatile()),
            (103, 102)
        );
        let mut known = [0_u64; 6];
        let known_at = at(&mut known);
        check!(
            number!(
                NtQueryVirtualMemory,
                own,
                base + 6 * PAGE,
                0,
                known_at,
                48,
                0
            ),
            0
        );
        check!(known[4] as u32, 0x2000);
        // What is reserved is removed, and the pages are still there.
        check!(VirtualFree(base, 0, 0x8000), 1);
        let base = VirtualAlloc(0, PAGE, RESERVE, 4);
        check!(number!(NtMapUserPhysicalPages, base, 1, list), 0);
        check!((base as *const u64).read_volatile(), 103);
        check!(number!(NtFreeUserPhysicalPages, own, count_at, list), 0);
        check!(count, 4);
        check!(number!(NtMapUserPhysicalPages, base, 1, list), 0xC000_000D);
        check!(
            number!(NtFreeUserPhysicalPages, own, count_at, list),
            0xC000_000D
        );
        check!(count, 0);
        check!(VirtualFree(base, 0, 0x8000), 1);
    }
    check!(number!(RtlAdjustPrivilege, LOCK_MEMORY, 0, 0, was_at), 0);
}
