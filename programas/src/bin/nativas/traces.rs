//! Traces: a session that listens to this same program, in a file and while they arrive.

use super::*;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

#[path = "kernel_traces.rs"]
pub mod kernel;

type Guid = [u32; 4];

#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartTraceW(session: *mut u64, name: *const u16, properties: *mut Session) -> u32;
    fn ControlTraceW(session: u64, name: *const u16, properties: *mut Session, what: u32) -> u32;
    fn QueryAllTracesW(targets: *const *mut Session, room: u32, count: *mut u32) -> u32;
    fn EnableTraceEx2(
        session: u64,
        provider: *const Guid,
        code: u32,
        level: u8,
        any: u64,
        all: u64,
        timeout: u32,
        parameters: *const [u64; 6],
    ) -> u32;
    fn EnableTrace(on: u32, flags: u32, level: u32, provider: *const Guid, session: u64) -> u32;
    fn OpenTraceW(log: *mut Log) -> u64;
    fn ProcessTrace(all: *const u64, count: u32, from: *const i64, to: *const i64) -> u32;
    fn CloseTrace(trace: u64) -> u32;
    fn EnumerateTraceGuidsEx(
        class: u32,
        given: *const Guid,
        size: u32,
        target: *mut u8,
        room: u32,
        needed: *mut u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn Sleep(ms: u32);
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
}

/// `EVENT_TRACE_PROPERTIES`, with room for the texts.
#[repr(C)]
struct Session {
    size: u32,
    provider: u32,
    context: u64,
    time: i64,
    guid: Guid,
    clock: u32,
    flags: u32,
    block_size: u32,
    least: u32,
    most: u32,
    max_file: u32,
    mode: u32,
    timer: u32,
    enable: u32,
    age: u32,
    blocks: u32,
    free: u32,
    lost_events: u32,
    written: u32,
    lost_blocks: u32,
    lost_real_time: u32,
    thread: u64,
    file_at: u32,
    name_at: u32,
    /// `StartTraceW` always puts it first.
    name: [u16; 60],
    file: [u16; 60],
}

impl Session {
    fn new(mode: u32, file: &str) -> Self {
        // SAFETY: it is made of integers.
        let mut one: Self = unsafe { core::mem::zeroed() };
        one.size = size_of::<Self>() as u32;
        one.flags = 0x2_0000;
        one.clock = 1;
        one.mode = mode;
        one.name_at = core::mem::offset_of!(Self, name) as u32;
        if !file.is_empty() {
            one.file_at = core::mem::offset_of!(Self, file) as u32;
            wide(&mut one.file, file);
        }
        one
    }

    fn control(&mut self, session: u64, what: u32) -> u32 {
        // SAFETY: there is room for everything.
        unsafe { ControlTraceW(session, core::ptr::null(), self, what) }
    }
}

const QUERY: u32 = 0;
const STOP: u32 = 1;
const FLUSH: u32 = 3;
const SEQUENTIAL: u32 = 1;
const CIRCULAR: u32 = 2;
/// The processors share the blocks: otherwise, in a circle, each one loses its own.
const NO_PER_PROCESSOR: u32 = 0x1000_0000;
const REAL_TIME: u32 = 0x100;
const BUFFERING: u32 = 0x400;
const INSTANCE_NOT_FOUND: u32 = 4201;

/// `EVENT_TRACE_LOGFILEW`
#[repr(C)]
struct Log {
    file: *const u16,
    name: *const u16,
    time: i64,
    blocks: u32,
    mode: u32,
    event: [u64; 11],
    header: [u64; 35],
    block_callback: Option<extern "system" fn(*mut Log) -> u32>,
    sizes: [u32; 4],
    callback: u64,
    is_kernel: u32,
    context: u64,
}

/// `EVENT_RECORD`
#[repr(C)]
struct Record {
    size: u16,
    kind: u16,
    flags: u16,
    property: u16,
    thread: u32,
    process: u32,
    time: i64,
    provider: Guid,
    id: u16,
    version: u8,
    channel: u8,
    level: u8,
    opcode: u8,
    task: u16,
    keyword: u64,
    times: u64,
    activity: Guid,
    processor: u16,
    session: u16,
    extra_count: u16,
    data_size: u16,
    extras: *const Extra,
    data: *const u8,
    context: u64,
}

#[repr(C)]
struct Extra {
    unused: u16,
    kind: u16,
    is_followed: u16,
    size: u16,
    at: *const u8,
}

/// What has been read: how many, the sum of the first number of each one, and the last identifier.
static COUNT: AtomicU32 = AtomicU32::new(0);
static SUM: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicU32 = AtomicU32::new(0);
static EXTRAS: AtomicU32 = AtomicU32::new(0);
static LATEST: AtomicU64 = AtomicU64::new(0);

/// `EventTraceGuid`, of the first one.
const START: Guid = [0x68FD_D900, 0x11D1_4A3E, 0x0000_F484, 0xE364_04F8];

extern "system" fn count(record: &Record) {
    if record.provider == START {
        check!(record.data_size >= 280, true);
        return;
    }
    COUNT.fetch_add(1, SeqCst);
    LAST.store(record.id.into(), SeqCst);
    // SAFETY: the record says how much there is.
    unsafe {
        if record.data_size >= 4 {
            SUM.fetch_add(record.data.cast::<u32>().read_unaligned(), SeqCst);
        }
        for index in 0..record.extra_count as usize {
            let extra = &*record.extras.add(index);
            EXTRAS.fetch_or(1 << extra.kind, SeqCst);
            check!(
                extra.is_followed != 0,
                index + 1 != record.extra_count as usize
            );
        }
    }
    // In order, with the time of the system, and with who has emitted them.
    let latest = LATEST.swap(record.time as u64, SeqCst);
    check!(record.time as u64 >= latest, true);
    check!(record.process, unsafe { GetCurrentProcessId() });
    check!(record.context, 55);
}

fn forget() {
    [&COUNT, &SUM, &LAST, &EXTRAS].map(|one| one.store(0, SeqCst));
    LATEST.store(0, SeqCst);
}

fn seen() -> (u32, u32) {
    (COUNT.load(SeqCst), SUM.load(SeqCst))
}

extern "system" fn go_on(log: &mut Log) -> u32 {
    (log.context == 55).into()
}

fn open(file: Option<&str>, name: Option<&str>) -> u64 {
    // SAFETY: it is made of integers and pointers.
    let mut log: Log = unsafe { core::mem::zeroed() };
    let texts = [file, name].map(|text| text.map(w));
    let [file, name] = [0, 1].map(|at| {
        texts[at]
            .as_ref()
            .map_or(core::ptr::null(), |one| one.ptr())
    });
    (log.file, log.name) = (file, name);
    log.mode = 0x1000_0000 | if name.is_null() { 0 } else { REAL_TIME };
    log.callback = count as *const () as u64;
    log.context = 55;
    // SAFETY: both take a pointer to the same.
    log.block_callback =
        Some(unsafe { core::mem::transmute::<extern "system" fn(&mut Log) -> u32, _>(go_on) });
    unsafe { OpenTraceW(&mut log) }
}

fn read(file: &str) -> u32 {
    forget();
    let trace = open(Some(file), None);
    check!(trace != u64::MAX, true);
    let none = core::ptr::null();
    // SAFETY: it is a valid handle.
    unsafe {
        let result = ProcessTrace(&trace, 1, none, none);
        check!(CloseTrace(trace), 0);
        check!(CloseTrace(trace), 6);
        result
    }
}

const OWN: Guid = [0x1111_2222, 0x4444_3333, 0x6666_5555, 0x8888_7777];
const OLD: Guid = [0x1111_2222, 0x4444_3333, 0x6666_5555, 0x9999_7777];

/// What the program has been told: whether it is on, the level, and the words.
static TOLD: AtomicU32 = AtomicU32::new(0);
static WORDS: AtomicU64 = AtomicU64::new(0);

extern "system" fn told(_: u64, is_on: u32, level: u8, any: u64, _: u64, _: u64, context: u64) {
    check!(context, 77);
    WORDS.store(any, SeqCst);
    TOLD.store(is_on << 8 | u32::from(level), SeqCst);
}

fn emit(handle: u64, id: u16, level: u8, keyword: u64, value: u32) -> u32 {
    let (mut value, other) = (value, [7_u8; 3]);
    let mut event = [u64::from(id) | u64::from(level) << 32, keyword];
    let mut pieces = [at(&mut value), 4, other.as_ptr() as u64, 3];
    number!(EtwEventWrite, handle, at(&mut event), 2, at(&mut pieces))
}

fn delete(file: &str) {
    // SAFETY: the name ends in a null.
    unsafe { DeleteFileW(w(file).ptr()) };
}

pub fn traces() {
    const FILE: &str = r"C:\Pruebas\nativas.etl";
    let mut own = OWN;
    let mut handle = 0_u64;
    let told_at = told as *const () as u64;
    let mut register =
        |handle: &mut u64| number!(EtwEventRegister, at(&mut own), told_at, 77, at(handle));
    check!(register(&mut handle), 0);
    check!(TOLD.load(SeqCst), 0);
    check!(emit(handle, 1, 1, 1, 1), 0);
    let mut event = [2_u64 << 32, 4];
    let mut is_on = || yes!(EtwEventEnabled, handle, at(&mut event));
    check!(is_on(), false);

    let mut session = 0_u64;
    let name = w("nativas de prueba");
    let mut settings = Session::new(SEQUENTIAL, FILE);
    // SAFETY: there is room for everything, here and in what follows.
    unsafe {
        let started = StartTraceW(&mut session, name.ptr(), &mut settings);
        if started == 5 {
            // Only administrators can.
            check!(number!(EtwEventUnregister, handle), 0);
            return;
        }
        check!((started, settings.context), (0, session));
        check!(settings.block_size, 64);
        check!(StartTraceW(&mut session, name.ptr(), &mut settings), 183);
        let enable = |code: u32, level: u8, any: u64, parameters: *const [u64; 6]| {
            EnableTraceEx2(session, &OWN, code, level, any, 0, 5000, parameters)
        };
        let none = core::ptr::null();
        check!(enable(1, 3, 6, none), 0);
        check!((TOLD.load(SeqCst), WORDS.load(SeqCst)), (0x103, 6));
        check!(is_on(), true);
        check!(yes!(EtwEventProviderEnabled, handle, 4, 2), false);
        check!(yes!(EtwEventProviderEnabled, handle, 3, 1), false);
        for value in 1..=1000 {
            check!(emit(handle, 9, 3, 2, value), 0);
        }
        // Neither by its level nor by its words.
        check!(emit(handle, 10, 4, 2, 5000), 0);
        check!(emit(handle, 10, 3, 8, 5000), 0);
        // More than fits.
        let mut large = [FILE.as_ptr() as u64, 70_000];
        let mut one = [3_u64 << 32, 2];
        check!(
            number!(EtwEventWrite, handle, at(&mut one), 1, at(&mut large)),
            534
        );
        // Another one that registers it knows it from the start.
        TOLD.store(0, SeqCst);
        let mut second = 0_u64;
        check!(register(&mut second), 0);
        check!(TOLD.load(SeqCst), 0x103);
        check!(number!(EtwEventUnregister, second), 0);
        check!(number!(EtwEventUnregister, second), 6);
        // Who has it.
        let (mut data, mut needed) = ([0_u32; 64], 0);
        let to = (&raw mut data).cast();
        check!(EnumerateTraceGuidsEx(1, &OWN, 16, to, 256, &mut needed), 0);
        check!((needed, data[0], data[3]), (56, 1, 1));
        check!(
            (data[4], data[6], data[7]),
            (GetCurrentProcessId(), 1, 3 | (session as u32) << 16)
        );
        check!(data[10], 6);
        // With more things in each one, and only some of them.
        let mut events = [1_u16, 2, 11, 12];
        let mut filter = [at(&mut events), 8 | 0x8000_0200 << 32];
        let mut parameters = [2 | 7 << 32, 0, 0, 0, at(&mut filter), 1];
        parameters[3] = 0;
        check!(enable(1, 0, 0, &parameters), 0);
        for id in 10..14 {
            check!(emit(handle, id, 5, 1, 10_000), 0);
        }
        check!(enable(0, 0, 0, none), 0);
        check!(TOLD.load(SeqCst), 0);
        check!(is_on(), false);
        check!(emit(handle, 9, 3, 2, 50_000), 0);
        let mut facts = Session::new(0, "");
        check!(facts.control(session, QUERY), 0);
        check!((facts.context, facts.lost_events), (session, 0));
        check!(facts.name[..18], settings.name[..18]);
        let (mut all, mut count) = ([&raw mut facts], 0);
        check!(
            matches!(QueryAllTracesW(all.as_mut_ptr(), 1, &mut count), 0 | 234),
            true
        );
        check!(count >= 1, true);
        check!(facts.control(session, STOP), 0);
        check!(facts.written >= 1, true);
        check!(facts.control(session, QUERY), INSTANCE_NOT_FOUND);
    }
    check!(read(FILE), 0);
    check!(seen(), (1002, 500_500 + 20_000));
    // The user, the session and the calls.
    check!(EXTRAS.load(SeqCst), 1 << 2 | 1 << 3 | 1 << 6);
    delete(FILE);
    live(handle);
    circular(handle);
    memory_only(handle);
    old_ones();
    check!(number!(EtwEventUnregister, handle), 0);
    let mut id = [0_u32; 4];
    check!(number!(NtTraceControl, 12, 0, 0, at(&mut id), 16, 0), 0);
    check!(id != [0; 4], true);
}

extern "system" fn read_live(trace: u64) -> u32 {
    let none = core::ptr::null();
    // SAFETY: it is a valid handle.
    unsafe { ProcessTrace(&trace, 1, none, none) }
}

/// While they arrive.
fn live(handle: u64) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateThread(
            security: u64,
            stack: u64,
            start: extern "system" fn(u64) -> u32,
            argument: u64,
            flags: u32,
            id: u64,
        ) -> u64;
        fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
    }
    let mut session = 0_u64;
    let mut settings = Session::new(REAL_TIME, "");
    forget();
    // SAFETY: there is room for everything.
    unsafe {
        let name = w("nativas en directo");
        check!(StartTraceW(&mut session, name.ptr(), &mut settings), 0);
        let none = core::ptr::null();
        check!(EnableTraceEx2(session, &OWN, 1, 0, 0, 0, 5000, none), 0);
        // What there was before anyone read it is not lost.
        check!(emit(handle, 1, 1, 1, 1), 0);
        let trace = open(None, Some("nativas en directo"));
        check!(trace != u64::MAX, true);
        let thread = CreateThread(0, 0, read_live, trace, 0, 0);
        for value in 2..=100 {
            check!(emit(handle, 1, 1, 1, value), 0);
        }
        // On its own, in a second.
        for _ in 0..500 {
            if seen().0 == 100 {
                break;
            }
            Sleep(10);
        }
        check!(seen(), (100, 5050));
        check!(settings.control(session, STOP), 0);
        check!(WaitForSingleObject(thread, 5000), 0);
        let mut code = 9;
        GetExitCodeThread(thread, &mut code);
        check!(code, 0);
        check!(CloseTrace(trace), 0);
        number!(NtClose, thread);
        check!(open(None, Some("nativas en directo")), u64::MAX);
    }
}

/// The new ones replace the old ones.
fn circular(handle: u64) {
    const FILE: &str = r"C:\Pruebas\nativas.vueltas.etl";
    let mut session = 0_u64;
    let mut settings = Session::new(CIRCULAR | NO_PER_PROCESSOR, FILE);
    settings.max_file = 1;
    unsafe {
        let name = w("nativas en círculo");
        check!(StartTraceW(&mut session, name.ptr(), &mut settings), 0);
        let none = core::ptr::null();
        check!(EnableTraceEx2(session, &OWN, 1, 0, 0, 0, 5000, none), 0);
        let padding = [0_u8; 1000];
        let mut event = [1_u64, 0];
        for mut value in 0..3000_u32 {
            let mut pieces = [at(&mut value), 4, padding.as_ptr() as u64, 1000];
            let written = number!(EtwEventWrite, handle, at(&mut event), 2, at(&mut pieces));
            // If the disk is late, they do not fit.
            if written == 8 {
                Sleep(20);
            }
            LAST.store(value, SeqCst);
        }
        check!(settings.control(session, STOP), 0);
        let mut size = 0_i64;
        let file = CreateFileW(w(FILE).ptr(), 0x8000_0000, 7, 0, 3, 0, 0);
        GetFileSizeEx(file, &mut size);
        number!(NtClose, file);
        check!(size, 1 << 20);
    }
    check!(read(FILE), 0);
    let (count, sum) = seen();
    // The last ones, all in a row.
    let expected: u32 = (3000 - count..3000).sum();
    check!((count > 500, sum), (count < 1000, expected));
    delete(FILE);
}

/// Without a file, until it is asked for.
fn memory_only(handle: u64) {
    const FILE: &str = r"C:\Pruebas\nativas.memoria.etl";
    let mut session = 0_u64;
    let mut settings = Session::new(BUFFERING, "");
    unsafe {
        let name = w("nativas en memoria");
        check!(StartTraceW(&mut session, name.ptr(), &mut settings), 0);
        let none = core::ptr::null();
        check!(EnableTraceEx2(session, &OWN, 1, 0, 0, 0, 5000, none), 0);
        check!(emit(handle, 1, 1, 1, 4), 0);
        check!(emit(handle, 1, 1, 1, 5), 0);
        let mut target = Session::new(0, FILE);
        check!(target.control(session, FLUSH), 0);
        check!(target.control(session, STOP), 0);
    }
    check!(read(FILE), 0);
    check!(seen(), (2, 9));
    delete(FILE);
}

static OLD_SESSION: AtomicU64 = AtomicU64::new(0);

extern "system" fn asked(request: u32, _: u64, _: u64, node: u64) -> u32 {
    let session = match request {
        4 => call!(EtwGetTraceLoggerHandle, node),
        _ => 0,
    };
    OLD_SESSION.store(session, SeqCst);
    0
}

/// The old way, and messages.
fn old_ones() {
    const FILE: &str = r"C:\Pruebas\nativas.antiguas.etl";
    let mut session = 0_u64;
    let mut settings = Session::new(SEQUENTIAL, FILE);
    let (mut own, mut class, mut handle) = (OLD, OWN, 0_u64);
    let mut classes = [at(&mut class), 0];
    let asked = asked as *const () as u64;
    let (own, classes, to) = (at(&mut own), at(&mut classes), at(&mut handle));
    check!(
        number!(EtwRegisterTraceGuidsW, asked, 0, own, 1, classes, 0, 0, to),
        0
    );
    unsafe {
        let name = w("nativas antiguas");
        check!(StartTraceW(&mut session, name.ptr(), &mut settings), 0);
        check!(EnableTrace(1, 0x55, 4, &OLD, session), 0);
        for _ in 0..500 {
            if OLD_SESSION.load(SeqCst) != 0 {
                break;
            }
            Sleep(10);
        }
        let own = OLD_SESSION.load(SeqCst);
        check!(own & 0xFFFF, session);
        check!(number!(EtwGetTraceEnableFlags, own), 0x55);
        check!(call!(EtwGetTraceEnableLevel, own) as u8, 4);
        // `EVENT_TRACE_HEADER`, with a number behind.
        let mut event = [0_u32; 13];
        event[0] = 52;
        event[6..10].copy_from_slice(&OWN);
        event[11] = 0x2_0000;
        event[12] = 40;
        check!(number!(EtwLogTraceEvent, own, at(&mut event)), 0);
        check!(number!(NtTraceEvent, own, 0, 52, at(&mut event)), 0);
        event[11] = 0;
        check!(number!(EtwLogTraceEvent, own, at(&mut event)), 186);
        check!(number!(EtwLogTraceEvent, 0, at(&mut event)), 6);
        let (mut a, mut b, mut who) = (3_u32, 9_u64, OWN);
        let message = number!(
            EtwTraceMessage,
            own,
            // Its class, when it was and who has sent it.
            0x2A,
            at(&mut who),
            21,
            at(&mut a),
            4,
            at(&mut b),
            8,
            0
        );
        check!(message, 0);
        check!(settings.control(session, STOP), 0);
        for _ in 0..500 {
            if OLD_SESSION.load(SeqCst) == 0 {
                break;
            }
            Sleep(10);
        }
        check!(OLD_SESSION.load(SeqCst), 0);
    }
    check!(number!(EtwUnregisterTraceGuids, handle), 0);
    check!(read(FILE), 0);
    check!((seen(), LAST.load(SeqCst)), ((3, 83), 21));
    delete(FILE);
}
