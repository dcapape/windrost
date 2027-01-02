//! Power, the tables of letters, activation contexts and errors that someone has to see.

use super::*;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetThreadExecutionState(state: u32) -> u32;
    fn CreateThread(s: u64, stack: usize, f: u64, a: u64, flags: u32, id: *mut u32) -> u64;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
    fn CreateThreadpool(reserved: u64) -> u64;
    fn CloseThreadpool(pool: u64);
    fn SetThreadpoolThreadMaximum(pool: u64, count: u32);
    fn SetThreadpoolThreadMinimum(pool: u64, count: u32) -> i32;
    fn CreateThreadpoolWork(callback: u64, context: u64, environment: *const [u64; 9]) -> u64;
    fn SubmitThreadpoolWork(work: u64);
    fn WaitForThreadpoolWorkCallbacks(work: u64, cancel: i32);
    fn CloseThreadpoolWork(work: u64);
    fn VirtualAlloc2(
        process: u64,
        address: u64,
        size: u64,
        kind: u32,
        protection: u32,
        parameters: *const [u64; 2],
        count: u32,
    ) -> u64;
    fn MapViewOfFile3(
        section: u64,
        process: u64,
        address: u64,
        offset: u64,
        size: usize,
        kind: u32,
        protection: u32,
        parameters: *const [u64; 2],
        count: u32,
    ) -> u64;
    fn VirtualFree(address: u64, size: usize, kind: u32) -> i32;
    fn CreateFileMappingW(f: u64, s: u64, how: u32, high: u32, low: u32, name: *const u16) -> u64;
    fn UnmapViewOfFile(place: u64) -> i32;
    fn CreateFileW(p: *const u16, a: u32, s: u32, sa: u64, d: u32, f: u32, t: u64) -> u64;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, o: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn SleepEx(ms: u32, alertable: i32) -> u32;
    fn QueueUserAPC2(routine: u64, thread: u64, data: u64, flags: u32) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
    fn CreateActCtxW(request: *const [u64; 7]) -> u64;
    fn ZombifyActCtx(handle: u64) -> i32;
    fn ActivateActCtx(handle: u64, cookie: *mut u64) -> i32;
    fn DeactivateActCtx(flags: u32, cookie: u64) -> i32;
    fn ReleaseActCtx(handle: u64);
}

fn wait(thread: u64) -> u32 {
    let mut code = 0;
    // SAFETY: the handle is that of a thread of ours.
    unsafe {
        check!(WaitForSingleObject(thread, 10_000), 0);
        GetExitCodeThread(thread, &mut code);
        CloseHandle(thread);
    }
    code
}

fn run(function: unsafe extern "system" fn(u64) -> u32) -> u64 {
    // SAFETY: the function is one of ours.
    unsafe { CreateThread(0, 0, function as *const () as u64, 0, 0, ptr::null_mut()) }
}

const CONTINUOUS: u32 = 0x8000_0000;

fn asked() -> u32 {
    let mut state = u32::MAX;
    check!(number!(NtPowerInformation, 16, 0, 0, at(&mut state), 4), 0);
    state
}

unsafe extern "system" fn keep_on(_: u64) -> u32 {
    // SAFETY: it has no requirements.
    let before = unsafe { SetThreadExecutionState(CONTINUOUS | 1) };
    check!(asked(), 3);
    before
}

pub fn power() {
    let mut old = 0_u32;
    let place = at(&mut old);
    check!(number!(NtSetThreadExecutionState, CONTINUOUS | 2, place), 0);
    check!((old, asked()), (CONTINUOUS, 2));
    // Only for a moment.
    check!(number!(NtSetThreadExecutionState, 1, place), 0);
    check!((old, asked()), (CONTINUOUS | 2, 2));
    // What another thread asks for ends with it.
    check!(wait(run(keep_on)), CONTINUOUS);
    check!(asked(), 2);
    check!(number!(NtSetThreadExecutionState, CONTINUOUS, place), 0);
    check!((old, asked()), (CONTINUOUS | 2, 0));
    check!(
        number!(NtSetThreadExecutionState, 0x100, place),
        0xC000_000D
    );

    let mut battery = [0xFF_u8; 32];
    let target = at(&mut battery);
    check!(
        number!(NtPowerInformation, 5, 0, 0, target, 31),
        0xC000_0023
    );
    check!(number!(NtPowerInformation, 5, 0, 0, target, 32), 0);
    check!(battery[..3], [1, 0, 0]);

    let mut current = 0_u32;
    let place = at(&mut current);
    check!(number!(NtSetTimerResolution, 5000, 0, place), 0xC000_0245);
    check!(number!(NtSetTimerResolution, 5000, 1, place), 0);
    check!(number!(NtSetTimerResolution, 5000, 0, place), 0);
    check!(current, 10_000);
}

fn section(kind: u32, page: u32) -> u64 {
    let (mut base, mut size) = (0_u64, 0_u64);
    let (to, size_at) = (at(&mut base), at(&mut size));
    check!(number!(NtGetNlsSectionPtr, kind, page, 0, to, size_at), 0);
    check!(base != 0 && size >= 0x1000, true);
    base
}

pub fn tables() {
    /// The text of each page, and how it is written in it.
    const TEXTS: [(u32, &str, &[u8]); 3] = [
        (1252, "año €", b"a\xF1o \x80"),
        (850, "año", b"a\xA4o"),
        (932, "aあ漢", b"a\x82\xA0\x8A\xBF"),
    ];
    for (page, text, bytes) in TEXTS {
        let file = section(11, page);
        let mut table = [0_u64; 8];
        call!(RtlInitCodePageTable, file, at(&mut table));
        let mut units = [0_u16; 8];
        let (mut written, place) = (0_u32, at(&mut units));
        let (count, from) = (at(&mut written), bytes.as_ptr() as u64);
        let info = at(&mut table);
        let status = number!(
            RtlCustomCPToUnicodeN,
            info,
            place,
            16,
            count,
            from,
            bytes.len()
        );
        check!(status, 0);
        let mut wanted = [0_u16; 8];
        let length = wide(&mut wanted, text).length;
        check!((written, units), (length as u32, wanted));
        let mut back = [0_u8; 8];
        let target = at(&mut back);
        let status = number!(RtlUnicodeToCustomCPN, info, target, 8, count, place, length);
        check!((status, &back[..written as usize]), (0, bytes));
        check!(number!(NtUnmapViewOfSection, u64::MAX, file), 0);
    }
    let file = section(10, 0) as *const u16;
    // SAFETY: each number says where the next one is.
    let change = |table: usize, unit: u16| unsafe {
        let start = file.add(table);
        let list = *start.add((unit >> 8) as usize) as usize;
        let group = *start.add(list + (unit >> 4 & 15) as usize) as usize;
        unit.wrapping_add(*start.add(group + (unit & 15) as usize))
    };
    // SAFETY: it says where the second one is.
    let second = unsafe { *file.add(1) } as usize + 2;
    let unit = |letter: char| letter as u16;
    check!(change(2, unit('ñ')), unit('Ñ'));
    check!(change(2, unit('Ω')), unit('Ω'));
    check!(change(second, unit('Ω')), unit('ω'));
    check!(change(second, unit('Z')), unit('z'));
    let (mut base, mut size) = (0_u64, 0_u64);
    let (to, size) = (at(&mut base), at(&mut size));
    check!(
        number!(NtGetNlsSectionPtr, 11, 12345, 0, to, size),
        0xC000_0034
    );
}

pub fn contexts() {
    let mut units = [0; 60];
    wide(&mut units, r"C:\Pruebas\nativas.exe");
    let request = [56, units.as_ptr() as u64, 0, 0, 0, 0, 0];
    let mut cookie = 0;
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let context = CreateActCtxW(&request);
        check!(context != u64::MAX, true);
        check!(ActivateActCtx(context, &mut cookie), 1);
        check!(DeactivateActCtx(0, cookie), 1);
        check!(ZombifyActCtx(context), 1);
        check!(ActivateActCtx(context, &mut cookie), 0);
        ReleaseActCtx(context);
    }
}

fn from_user32(name: &core::ffi::CStr) -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> u64;
        fn GetProcAddress(module: u64, name: *const u8) -> u64;
    }
    let mut units = [0; 20];
    wide(&mut units, "user32.dll");
    // SAFETY: the names end in a zero.
    unsafe { GetProcAddress(LoadLibraryW(units.as_ptr()), name.as_ptr().cast()) }
}

const TITLE: &str = "Aviso de prueba";

unsafe extern "system" fn ask(_: u64) -> u32 {
    const NOTIFICATION: u32 = 0x5000_0018;
    const YES_NO: u64 = 4;
    let (mut text, mut title) = ([0; 40], [0; 40]);
    let (mut text, mut title) = (wide(&mut text, "¿Sigo?"), wide(&mut title, TITLE));
    let mut parameters = [at(&mut text), at(&mut title), YES_NO];
    let mut chosen = 0_u32;
    let (list, to) = (at(&mut parameters), at(&mut chosen));
    check!(
        number!(NtRaiseHardError, NOTIFICATION, 3, 3, list, 1, to),
        0
    );
    chosen
}

pub fn hard_errors() {
    const FILE_CORRUPT: u32 = 0xC000_0102;
    let mut chosen = 9_u32;
    let to = at(&mut chosen);
    // SAFETY: it has no requirements.
    let before = unsafe { SetErrorMode(1) };
    check!(number!(NtRaiseHardError, FILE_CORRUPT, 0, 0, 0, 1, to), 0);
    check!(chosen, 0);
    // SAFETY: likewise.
    unsafe { SetErrorMode(before) };
    check!(
        number!(NtRaiseHardError, FILE_CORRUPT, 0, 0, 0, 9, to),
        0xC000_000D
    );

    type Find = unsafe extern "system" fn(u64, *const u16) -> u64;
    type Post = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;
    let (find, post) = (from_user32(c"FindWindowW"), from_user32(c"PostMessageW"));
    if find == 0 || post == 0 {
        say!("sin user32.dll: no se prueba la ventana");
        return;
    }
    let thread = run(ask);
    let mut title = [0; 40];
    wide(&mut title, TITLE);
    let mut window = 0;
    for _ in 0..100 {
        // SAFETY: it is that function, and the title ends in a zero.
        window = unsafe { core::mem::transmute::<u64, Find>(find)(0, title.as_ptr()) };
        if window != 0 {
            break;
        }
        // SAFETY: it has no requirements.
        unsafe { Sleep(50) };
    }
    check!(window != 0, true);
    if window == 0 {
        return;
    }
    // It is not of this program, but of `csrss.exe`: nobody below it can answer in the place of whoever
    // is in front of the computer, who is the one that presses a key here.
    const COMMAND: u32 = 0x111;
    const NO: u64 = 7;
    // SAFETY: it is that function.
    let result = unsafe { core::mem::transmute::<u64, Post>(post)(window, COMMAND, NO, 0) };
    check!(result, 0);
    say!("aviso a la vista");
    check!(wait(thread), 8);
}

/// Extended attributes, and the name of the disk.
pub fn extended() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(n: *const u16, a: u32, s: u32, x: u64, d: u32, f: u32, t: u64) -> u64;
        fn DeleteFileW(name: *const u16) -> i32;
        fn SetVolumeLabelW(root: *const u16, label: *const u16) -> i32;
        fn GetVolumeInformationW(
            root: *const u16,
            name: *mut u16,
            room: u32,
            serial: u64,
            most: u64,
            flags: *mut u32,
            system: u64,
            size: u32,
        ) -> i32;
        fn GetLastError() -> u32;
    }
    /// `FILE_FULL_EA_INFORMATION`, one after another.
    fn list(all: &[(&str, &[u8])]) -> Vec<u8> {
        let mut data = Vec::new();
        for (at, (name, value)) in all.iter().enumerate() {
            let length = (9 + name.len() + value.len()).next_multiple_of(4);
            let next = if at + 1 == all.len() {
                0
            } else {
                length as u32
            };
            let end = data.len() + length;
            data.extend(next.to_le_bytes());
            data.extend([0, name.len() as u8]);
            data.extend((value.len() as u16).to_le_bytes());
            data.extend(name.bytes());
            data.push(0);
            data.extend(*value);
            data.resize(end, 0);
        }
        data
    }
    let path = w(r"C:\Pruebas\atributos.txt");
    let mut io = [0_u64; 2];
    // SAFETY: the pointers are valid during each call, and the handle belongs to the program.
    unsafe {
        let file = CreateFileW(path.0.as_ptr(), 0xC001_0000, 7, 0, 2, 0, 0);
        check!(file != u64::MAX, true);
        let mut room = [0_u8; 512];
        let mut query = |space: u32, single: u32, names: &[u8], restart: u32| {
            room = [0; 512];
            let names_at = if names.is_empty() {
                0
            } else {
                names.as_ptr() as u64
            };
            let status = number!(
                NtQueryEaFile,
                file,
                at(&mut io),
                at(&mut room),
                space,
                single,
                names_at,
                names.len() as u32,
                0,
                restart
            );
            (status, io[1] as usize, room)
        };
        check!(query(512, 0, &[], 1).0, 0xC000_0052);
        let big = [7_u8; 1500];
        let set = |all: &[(&str, &[u8])]| {
            let (data, mut io) = (list(all), [0_u64; 2]);
            number!(
                NtSetEaFile,
                file,
                at(&mut io),
                data.as_ptr() as u64,
                data.len() as u32
            )
        };
        check!(set(&[("uno", b"primero"), ("DOS", &[1, 2])]), 0);
        let expected = list(&[("UNO", b"primero"), ("DOS", &[1, 2])]);
        let (status, length, data) = query(512, 0, &[], 1);
        check!((status, length), (0, expected.len() - 2));
        check!(data[..length] == expected[..length], true);
        check!(query(512, 0, &[], 0).0, 0x8000_0012);
        // One at a time.
        check!(query(512, 1, &[], 1).2[8..11] == *b"UNO", true);
        check!(query(512, 1, &[], 0).2[8..11] == *b"DOS", true);
        check!(query(24, 0, &[], 1).0, 0x8000_0005);
        check!(query(4, 0, &[], 1).0, 0xC000_0023);
        // By name, and one that is not there.
        let mut names = vec![12, 0, 0, 0, 3];
        names.extend(b"dos\0\0\0\0\0\0\0\0\x03nop\0");
        let (status, _, data) = query(512, 0, &names, 1);
        check!((status, data[6], data[24 + 6]), (0, 2, 0));
        let (mut size, mut own) = (0_u32, [0_u64; 2]);
        check!(
            number!(
                NtQueryInformationFile,
                file,
                at(&mut own),
                at(&mut size),
                4,
                7
            ),
            0
        );
        check!(size, 4 + (5 + 3 + 7) + (5 + 3 + 2));
        // One that does not fit in the record of the file, and taking them away.
        check!(set(&[("GRANDE", &big), ("UNO", &[])]), 0);
        check!(query(512, 0, &[], 1).2[8..11] == *b"DOS", true);
        check!(set(&[("a:b", b"x")]), 0x8000_0013);
        check!(set(&[("GRANDE", &[]), ("DOS", &[])]), 0);
        check!(query(512, 0, &[], 1).0, 0xC000_0052);
        CloseHandle(file);

        // They can be given when it is created.
        let mut units = [0; 60];
        let mut name = wide(&mut units, r"\??\C:\Pruebas\atributos.txt");
        let mut attributes = [48, 0, at(&mut name), 0x40, 0, 0];
        let data = list(&[("NUEVO", b"si")]);
        let mut create = |disposition: u32, data: &[u8]| {
            let (mut file, mut io) = (0_u64, [0_u64; 2]);
            let status = number!(
                NtCreateFile,
                at(&mut file),
                0x0012_019F,
                at(&mut attributes),
                at(&mut io),
                0,
                0x80,
                7,
                disposition,
                0x60,
                data.as_ptr() as u64,
                data.len() as u32
            );
            check!(status, 0);
            let mut size = 0_u32;
            check!(
                number!(
                    NtQueryInformationFile,
                    file,
                    at(&mut io),
                    at(&mut size),
                    4,
                    7
                ),
                0
            );
            CloseHandle(file);
            size
        };
        check!(create(5, &data), 4 + 5 + 5 + 2);
        check!(create(1, &[]), 4 + 5 + 5 + 2);
        check!(create(5, &[]), 0);
        check!(DeleteFileW(path.0.as_ptr()), 1);

        let root = w(r"C:\");
        let label = || {
            let (mut name, mut flags) = ([0_u16; 40], 0);
            let done = GetVolumeInformationW(
                root.0.as_ptr(),
                name.as_mut_ptr(),
                40,
                0,
                0,
                &mut flags,
                0,
                0,
            );
            check!((done, flags & 0x80_0000), (1, 0x80_0000));
            let length = name.iter().position(|&unit| unit == 0).unwrap_or(0);
            String::from_utf16_lossy(&name[..length])
        };
        let before = label();
        check!(
            SetVolumeLabelW(root.0.as_ptr(), w("Año nuevo").0.as_ptr()),
            1
        );
        check!(label() == "Año nuevo", true);
        check!(
            SetVolumeLabelW(root.0.as_ptr(), w(&"x".repeat(33)).0.as_ptr()),
            0
        );
        check!(GetLastError(), 154);
        check!(SetVolumeLabelW(root.0.as_ptr(), ptr::null()), 1);
        check!(label().is_empty(), true);
        check!(SetVolumeLabelW(root.0.as_ptr(), w(&before).0.as_ptr()), 1);
        check!(label() == before, true);
    }
}

/// Where the time of a loop goes, and texts with the lines of a given width.
pub fn profiles() {
    #[inline(never)]
    fn spin(times: u64) -> u64 {
        (0..times).fold(1, |all, one| core::hint::black_box(all ^ one))
    }
    let mut counts = [0_u32; 4];
    let base = spin as *const () as u64;
    let (mut profile, mut interval) = (0_u64, 0_u32);
    let to = at(&mut counts);
    let mut create = |size: u64, room: u32| {
        let target = at(&mut profile);
        number!(
            NtCreateProfile,
            target,
            u64::MAX,
            base,
            size,
            8,
            to,
            room,
            0,
            u64::MAX
        )
    };
    check!(create(1024, 12), BUFFER_TOO_SMALL);
    check!(create(1024, 16), 0);
    check!(number!(NtSetIntervalProfile, 10_000, 0), 0);
    check!(number!(NtQueryIntervalProfile, 0, at(&mut interval)), 0);
    check!(interval > 0, true);
    check!(number!(NtStopProfile, profile), 0xC000_00B7);
    check!(number!(NtStartProfile, profile), 0);
    check!(number!(NtStartProfile, profile), 0xC000_00B8);
    // SAFETY: it has no requirements.
    unsafe {
        let start = GetTickCount64();
        while GetTickCount64() - start < 400 {
            spin(1_000_000);
        }
    }
    check!(number!(NtStopProfile, profile), 0);
    check!(number!(NtClose, profile), 0);
    // SAFETY: the kernel has written there.
    let counts = unsafe { ptr::read_volatile(&counts) };
    check!(counts[0] >= 5, true);

    let mut text = [0_u16; 64];
    let to = text.as_mut_ptr() as u64;
    let mut needed = 0_u32;
    let mut format = |message: &str, width: u32, is_narrow: u32, arguments: u64| {
        let message = w(message);
        let status = number!(
            RtlFormatMessage,
            message.ptr(),
            width,
            0,
            is_narrow,
            1,
            arguments,
            to,
            128,
            at(&mut needed)
        );
        check!(status, 0);
        // SAFETY: it ends in a null, inside the block.
        let text = unsafe { core::slice::from_raw_parts(to as *const u16, needed as usize / 2) };
        String::from_utf16_lossy(&text[..text.len() - 1])
    };
    check!(
        format("uno dos\r\ntres%ncuatro", 9, 0, 0),
        "uno dos\r\ntres\r\ncuatro"
    );
    check!(format("uno\r\ndos", u32::MAX, 0, 0), "uno dos");
    check!(format("uno\r\ndos", 0, 0, 0), "uno\r\ndos");
    let arguments = [c"ansi".as_ptr() as u64];
    check!(format("es %1", 0, 1, arguments.as_ptr() as u64), "es ansi");
}

static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// It is interrupted while it calculates, and it must not notice.
unsafe extern "system" fn calculates(_: u64) -> u32 {
    let (mut all, mut real) = (0_u64, 1.0_f64);
    let mut times = 0_u64;
    while COUNTS[0].load(Relaxed) < 200 {
        for one in 0..1000_u64 {
            all = all
                .wrapping_mul(31)
                .wrapping_add(core::hint::black_box(one));
            real = core::hint::black_box(real) * 1.5 / 1.5;
        }
        times += 1;
        COUNTS[3].store(times, Relaxed);
    }
    let mut same = 0_u64;
    for one in 0..times * 1000 {
        same = same.wrapping_mul(31).wrapping_add(one % 1000);
    }
    (same == all && (real - 1.0).abs() < 1e-6) as u32
}

/// Calls that do not wait for the thread to be waiting.
pub fn special_calls() {
    unsafe extern "system" fn count(a: u64, b: u64, c: u64) {
        core::hint::black_box([a as f64 * 0.3; 8]);
        if (a, b, c) == (5, 6, 7) {
            COUNTS[0].fetch_add(1, Relaxed);
        }
    }
    unsafe extern "system" fn normal(_: u64) {
        COUNTS[1].fetch_add(1, Relaxed);
    }
    unsafe extern "system" fn with_context(data: *const [u64; 4]) {
        // SAFETY: it is what these calls receive.
        let (value, context) = unsafe { ((*data)[0], (*data)[1] as *const [u64; 32]) };
        // Where its instruction pointer is.
        let rip = unsafe { (*context)[31] };
        COUNTS[2].store(value + (rip != 0) as u64, Relaxed);
    }
    let count = count as *const () as u64;
    let with_context = with_context as *const () as u64;
    const SPECIAL: u32 = 1;
    const WITH_CONTEXT: u32 = 0x1_0000;
    const SELF: u64 = u64::MAX - 1;
    COUNTS.iter().for_each(|one| one.store(0, Relaxed));
    // SAFETY: the functions have the form of those of threads and of queued calls.
    unsafe {
        // To itself, on leaving the kernel, and without the normal ones being called.
        check!(
            number!(NtQueueApcThread, SELF, normal as *const () as u64, 0, 0, 0),
            0
        );
        check!(number!(NtQueueApcThreadEx, SELF, 1, count, 5, 6, 7), 0);
        check!((COUNTS[0].load(Relaxed), COUNTS[1].load(Relaxed)), (1, 0));
        check!(
            QueueUserAPC2(with_context, SELF, 40, SPECIAL | WITH_CONTEXT),
            1
        );
        check!(COUNTS[2].load(Relaxed), 41);
        check!(QueueUserAPC2(with_context, SELF, 50, WITH_CONTEXT), 1);
        check!(COUNTS[2].load(Relaxed), 41);
        check!(SleepEx(0, 1), 0xC0);
        check!((COUNTS[1].load(Relaxed), COUNTS[2].load(Relaxed)), (1, 51));
        check!(QueueUserAPC2(with_context, SELF, 0, 2), 0);

        COUNTS[0].store(0, Relaxed);
        let mut code = 0;
        let thread = CreateThread(0, 0, calculates as *const () as u64, 0, 0, ptr::null_mut());
        for _ in 0..200 {
            check!(number!(NtQueueApcThreadEx, thread, 1, count, 5, 6, 7), 0);
            Sleep(2);
        }
        check!(WaitForSingleObject(thread, 20_000), 0);
        GetExitCodeThread(thread, &mut code);
        check!((code, COUNTS[0].load(Relaxed)), (1, 200));
        CloseHandle(thread);
    }
}

/// The threads of a program that has its own ones.
pub fn private_pools() {
    /// How many are inside at once, the most there have been and how many have ended.
    static INSIDE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    unsafe extern "system" fn job(_: u64, _: u64, _: u64) {
        let now = INSIDE[0].fetch_add(1, Relaxed) + 1;
        INSIDE[1].fetch_max(now, Relaxed);
        // SAFETY: it has no requirements.
        unsafe { Sleep(20) };
        INSIDE[0].fetch_sub(1, Relaxed);
        INSIDE[2].fetch_add(1, Relaxed);
    }
    let run = |most: u32, least: u32| {
        INSIDE.iter().for_each(|one| one.store(0, Relaxed));
        // SAFETY: the function has the form of those of jobs, and everything is closed in order.
        unsafe {
            let pool = CreateThreadpool(0);
            SetThreadpoolThreadMaximum(pool, most);
            check!(SetThreadpoolThreadMinimum(pool, least), 1);
            let mut environment = [0_u64; 9];
            (environment[0], environment[1]) = (1, pool);
            let work = CreateThreadpoolWork(job as *const () as u64, 0, &environment);
            for _ in 0..12 {
                SubmitThreadpoolWork(work);
            }
            // With the pool closed, what has been requested is still done.
            CloseThreadpool(pool);
            WaitForThreadpoolWorkCallbacks(work, 0);
            CloseThreadpoolWork(work);
        }
        check!(INSIDE[2].load(Relaxed), 12);
        INSIDE[1].load(Relaxed)
    };
    check!(run(1, 0), 1);
    check!(run(1, 1), 1);
    check!((2..=3).contains(&run(3, 2)), true);
}

/// Memory between two addresses or with an alignment.
pub fn places() {
    const RESERVE: u32 = 0x2000;
    const BOTH: u32 = 0x3000;
    const RELEASE: u32 = 0x8000;
    const MEGA: u64 = 1 << 20;
    // SAFETY: the pointers are valid, and what is taken is freed.
    unsafe {
        let ask = |requirements: [u64; 3], address: u64, size: u64| {
            let parameter = [1, requirements.as_ptr() as u64];
            VirtualAlloc2(0, address, size, BOTH, 4, &parameter, 1)
        };
        let low = ask([16 * MEGA, 64 * MEGA - 1, 0], 0, 0x3000);
        check!((16 * MEGA..64 * MEGA - 0x2FFF).contains(&low), true);
        (low as *mut u64).write_volatile(5);
        let aligned = ask([0, 0, 64 * MEGA], 0, 0x1000);
        check!((aligned != 0, aligned % (64 * MEGA)), (true, 0));
        // The second one does not fit in the same place.
        let narrow = [low, low + 0xFFFF, 0];
        check!(ask(narrow, 0, 0x1000), 0);
        // Wrong ones.
        check!(ask([0, 0, 0x3000], 0, 0x1000), 0);
        check!(ask([5, 0, 0], 0, 0x1000), 0);
        check!(ask([0, 0, MEGA], 32 * MEGA, 0x1000), 0);
        let node = [2, 0];
        let plain = VirtualAlloc2(0, 0, 0x1000, RESERVE, 4, &node, 1);
        check!(plain != 0, true);

        let section = CreateFileMappingW(u64::MAX, 0, 4, 0, 0x5000, ptr::null());
        let requirements = [0, 0, 16 * MEGA];
        let parameter = [1, requirements.as_ptr() as u64];
        let own = u64::MAX;
        let view = MapViewOfFile3(section, own, 0, 0, 0, 0, 4, &parameter, 1);
        check!((view != 0, view % (16 * MEGA)), (true, 0));
        (view as *mut u8).add(0x4FFF).write_volatile(1);
        check!(UnmapViewOfFile(view), 1);
        CloseHandle(section);
        for one in [low, aligned, plain] {
            check!(VirtualFree(one, 0, RELEASE), 1);
        }
    }

    // How many objects and handles of a type there are.
    let count = |event: u64| {
        let mut data = [0_u32; 64];
        check!(number!(NtQueryObject, event, 2, at(&mut data), 256, 0), 0);
        (data[4], data[5])
    };
    // SAFETY: without a name or permissions.
    unsafe {
        let first = CreateEventW(0, 1, 0, ptr::null());
        let before = count(first);
        let mut second = 0_u64;
        let own = u64::MAX;
        let to = at(&mut second);
        check!(number!(NtDuplicateObject, own, first, own, to, 0, 0, 2), 0);
        let after = count(first);
        check!(before.0 > 0 && before.1 >= before.0, true);
        // Other programs may open and close theirs meanwhile.
        check!(after.1 > before.1, true);
        CloseHandle(first);
        CloseHandle(second);
    }
}

/// What a manifest says of the program.
pub fn manifests() {
    const TEXT: &str = r#"<?xml version="1.0"?>
<!-- <windowsSettings><longPathAware>no</longPathAware></windowsSettings> -->
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" xmlns:a="urn:schemas-microsoft-com:asm.v3"
  xmlns:six="http://schemas.microsoft.com/SMI/2016/WindowsSettings">
  <a:application><a:windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings"> true/pm </dpiAware>
    <six:longPathAware>true</six:longPathAware>
  </a:windowsSettings></a:application>
</assembly>"#;
    const SIX: &str = "http://schemas.microsoft.com/SMI/2016/WindowsSettings";
    const KEY_NOT_FOUND: u32 = 0xC015_0008;
    let path = w(r"C:\ajustes.manifest");
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let file = CreateFileW(path.0.as_ptr(), 0x4000_0000, 0, 0, 2, 0, 0);
        let mut done = 0;
        check!(
            WriteFile(file, TEXT.as_ptr(), TEXT.len() as u32, &mut done, 0),
            1
        );
        CloseHandle(file);
        let context = CreateActCtxW(&[56, path.0.as_ptr() as u64, 0, 0, 0, 0, 0]);
        check!(context != u64::MAX, true);
        let ask = |space: Option<&str>, name: &str, room: u64| {
            let space = space.map(w);
            let space = space.as_ref().map_or(0, |space| space.0.as_ptr() as u64);
            let name = w(name);
            let (mut text, mut needed) = ([0_u16; 32], 0_u64);
            let status = number!(
                RtlQueryActivationContextApplicationSettings,
                0,
                context,
                space,
                name.0.as_ptr() as u64,
                at(&mut text),
                room,
                at(&mut needed)
            );
            let length = text.iter().position(|&unit| unit == 0).unwrap_or(0);
            (status, needed, String::from_utf16_lossy(&text[..length]))
        };
        check!(ask(None, "dpiAware", 32), (0, 8, String::from("true/pm")));
        check!(
            ask(Some(SIX), "longPathAware", 32),
            (0, 5, String::from("true"))
        );
        check!(ask(Some(SIX), "longPathAware", 4).0, BUFFER_TOO_SMALL);
        check!(ask(None, "longPathAware", 32).0, KEY_NOT_FOUND);
        check!(ask(Some(SIX), "dpiAware", 32).0, KEY_NOT_FOUND);
        ReleaseActCtx(context);
        check!(DeleteFileW(path.0.as_ptr()), 1);
    }
}
