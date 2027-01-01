//! What the kernel does ("NT Kernel Logger"). There may be only one session like this: in a real
//! Windows, only in a virtual machine for this.

use super::super::{CHILD, debugger};
use super::*;
use programas::comun::mof::{self, class, input};
use programas::comun::trace::source;

const FILE: &str = r"C:\Pruebas\nativas.nucleo.etl";
const LOGGER: &str = "NT Kernel Logger";
const SYSTEM_LOGGER: u32 = 0x200_0000;
const UPDATE: u32 = 2;
/// `ERROR_PRIVILEGE_NOT_HELD`
const NOT_HELD: u32 = 1314;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(base: u64, size: u64, kind: u32, protection: u32) -> u64;
    fn VirtualFree(base: u64, size: u64, kind: u32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, with: u64) -> i32;
    fn FlushFileBuffers(file: u64) -> i32;
    fn MoveFileW(from: *const u16, to: *const u16) -> i32;
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut [u64; 64]) -> i32;
    fn WSACleanup() -> i32;
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn bind(socket: u64, address: *const Address, length: i32) -> i32;
    fn listen(socket: u64, most: i32) -> i32;
    fn accept(socket: u64, address: u64, length: u64) -> u64;
    fn connect(socket: u64, address: *const Address, length: i32) -> i32;
    fn getsockname(socket: u64, address: *mut Address, length: *mut i32) -> i32;
    fn send(socket: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn recv(socket: u64, data: *mut u8, size: i32, flags: i32) -> i32;
    fn sendto(s: u64, data: *const u8, size: i32, flags: i32, to: *const u8, length: i32) -> i32;
    fn closesocket(socket: u64) -> i32;
}

/// `sockaddr_in`
#[derive(Clone, Copy)]
#[repr(C)]
struct Address {
    family: u16,
    port: u16,
    ip: [u8; 4],
    zero: u64,
}

/// One that has been read: its class, its kind, who and its data.
struct Seen {
    provider: [u8; 16],
    kind: u8,
    version: u8,
    process: u32,
    thread: u32,
    data: Vec<u8>,
}

struct All(UnsafeCell<Vec<Seen>>);
// SAFETY: only the thread that reads uses it.
unsafe impl Sync for All {}
static ALL: All = All(UnsafeCell::new(Vec::new()));

extern "system" fn keep(record: &Record) {
    // SAFETY: the record says how much there is, and nobody else is using the list.
    unsafe {
        let latest = LATEST.swap(record.time as u64, SeqCst);
        if record.provider != START {
            check!(record.time as u64 >= latest, true);
        }
        let data = core::slice::from_raw_parts(record.data, record.data_size.into()).to_vec();
        (*ALL.0.get()).push(Seen {
            provider: core::mem::transmute::<Guid, [u8; 16]>(record.provider),
            kind: record.opcode,
            version: record.version,
            process: record.process,
            thread: record.thread,
            data,
        });
    }
}

impl Seen {
    /// Where each field is, if everything adds up. There may be something more behind, that the class
    /// does not declare.
    fn fields(&self) -> Option<Vec<(&'static str, &[u8])>> {
        // A later version has the same, and something behind.
        let find = |version| mof::find(&self.provider, version, self.kind);
        let (_, group, _) = (0..=self.version).rev().find_map(find)?;
        let mut rest = &self.data[..];
        let mut found = Vec::new();
        for field in group.fields {
            let size = match field.input {
                input::UNICODE_STRING => {
                    2 * (rest
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .position(|one| *one == [0; 2])?
                        + 1)
                }
                input::ANSI_STRING => rest.iter().position(|one| *one == 0)? + 1,
                input::WBEM_SID if rest.get(..4)? == [0; 4] => 4,
                input::WBEM_SID => 16 + 8 + 4 * usize::from(*rest.get(17)?),
                input::INT8 | input::UINT8 | input::BINARY => field.count.into(),
                input::INT16 | input::UINT16 | input::UNICODE_CHAR => 2 * field.count as usize,
                input::INT32 | input::UINT32 => 4,
                _ => 8,
            };
            let (own, others) = rest.split_at_checked(size)?;
            found.push((field.name, own));
            rest = others;
        }
        Some(found)
    }

    fn number(&self, name: &str) -> u64 {
        let fields = self.fields().unwrap_or_default();
        let mut bytes = [0; 8];
        if let Some((_, own)) = fields.iter().find(|one| one.0 == name) {
            bytes[..own.len().min(8)].copy_from_slice(&own[..own.len().min(8)]);
        }
        u64::from_le_bytes(bytes)
    }

    fn text(&self, name: &str) -> String {
        let fields = self.fields().unwrap_or_default();
        let own = fields
            .iter()
            .find(|one| one.0 == name)
            .map_or(&[][..], |one| one.1);
        let units = own
            .as_chunks::<2>()
            .0
            .iter()
            .map(|one| u16::from_le_bytes(*one));
        char::decode_utf16(units.take_while(|unit| *unit != 0))
            .map(|one| one.unwrap_or('?'))
            .collect()
    }
}

/// Reads all of the file. They stay in the list until the next time.
fn read_all(file: &str) -> &'static [Seen] {
    LATEST.store(0, SeqCst);
    // SAFETY: it is made of integers and pointers, and the list is not being read.
    unsafe {
        (*ALL.0.get()).clear();
        let mut log: Log = core::mem::zeroed();
        let path = w(file);
        log.file = path.ptr();
        log.mode = 0x1000_0000;
        log.callback = keep as *const () as u64;
        let trace = OpenTraceW(&mut log);
        check!(trace != u64::MAX, true);
        let none = core::ptr::null();
        check!(ProcessTrace(&trace, 1, none, none), 0);
        check!(CloseTrace(trace), 0);
        delete(file);
        &*ALL.0.get()
    }
}

fn start(name: &str, flags: u32, mode: u32, file: &str) -> (u32, u64, Session) {
    let mut session = 0;
    let mut settings = Session::new(SEQUENTIAL | mode, file);
    settings.enable = flags;
    // SAFETY: there is room for everything.
    let result = unsafe { StartTraceW(&mut session, w(name).ptr(), &mut settings) };
    (result, session, settings)
}

/// Whether there is one like that, and how many.
fn count(all: &[Seen], provider: [u8; 16], kind: u8, is_it: impl Fn(&Seen) -> bool) -> usize {
    let is_kind = |one: &&Seen| one.provider == provider && one.kind == kind;
    all.iter().filter(is_kind).filter(|one| is_it(one)).count()
}

/// Only its `advapi32` has this function.
pub fn is_windrost() -> bool {
    // SAFETY: the names end in zero.
    unsafe {
        let library = GetModuleHandleW(w("advapi32.dll").ptr());
        GetProcAddress(library, c"MiosRegQueryAuthors".as_ptr().cast()) != 0
    }
}

/// Everything has to be as its class says.
fn check_shapes(all: &[Seen], provider: Option<[u8; 16]>) {
    let mut wrong = Vec::new();
    for one in all {
        // The first one of all has the names behind.
        if one.provider == class::EVENT_TRACE {
            continue;
        }
        // Windows has more kinds than those that are known here.
        let is_known =
            (0..=one.version).any(|version| mof::find(&one.provider, version, one.kind).is_some());
        if !is_windrost() && !is_known {
            continue;
        }
        if one.fields().is_none() && !wrong.contains(&(one.provider, one.kind)) {
            wrong.push((one.provider, one.kind));
        }
        if let Some(provider) = provider {
            check!(one.provider, provider);
        }
    }
    check!(wrong, Vec::new());
}

fn end(mut settings: Session, session: u64) -> u32 {
    check!(settings.control(session, STOP), 0);
    settings.lost_events
}

pub fn sessions() {
    limits();
    programs();
    files();
    memory_and_calls();
    network();
    several();
    without_privilege();
}

/// `SeSystemProfilePrivilege`
fn privilege(is_on: bool) {
    let mut before = 0_u32;
    let status = number!(RtlAdjustPrivilege, 11, is_on as u64, 0, at(&mut before));
    check!(status, 0);
}

/// What cannot be asked for.
fn limits() {
    /// Windows takes a while to let go of it.
    const FILE: &str = r"C:\Pruebas\nativas.limites.etl";
    let own_guid = |guid: Guid, name: &str| {
        let mut session = 0;
        let mut settings = Session::new(SEQUENTIAL, FILE);
        settings.guid = guid;
        // SAFETY: there is room for everything.
        unsafe { StartTraceW(&mut session, w(name).ptr(), &mut settings) }
    };
    // `SystemTraceControlGuid` with another name.
    const CONTROL: Guid = [0x9E81_4AAD, 0x11D2_3204, 0x6000_829A, 0x3969_A808];
    check!(own_guid(CONTROL, "nativas otra"), 87);
    // In windrost, the registry and the interrupts are not noted.
    if is_windrost() {
        check!(start(LOGGER, 0x2_0000, 0, FILE).0, 50);
        check!(start(LOGGER, 0x40, 0, FILE).0, 50);
    }
    check!(start("Circular Kernel Context Logger", 1, 0, FILE).0, 183);
    // To one that is not of the system, what it asks of the kernel does not matter.
    let (result, session, settings) = start("nativas otra", source::PROCESS, 0, FILE);
    check!(result, 0);
    check!(debugger::end_of(&debugger::start("hija", 0)), CHILD);
    check!(end(settings, session), 0);
    check!(count(read_all(FILE), class::PROCESS, 1, |_| true), 0);
}

/// The samples need a privilege. It goes last: in Windows, the next session of the kernel does not
/// start for a while after this.
fn without_privilege() {
    const FILE: &str = r"C:\Pruebas\nativas.muestras.etl";
    privilege(false);
    check!(start(LOGGER, source::PROFILE, 0, FILE).0, NOT_HELD);
    privilege(true);
}

/// Processes, threads, images and what the scheduler does.
fn programs() {
    let mut flags = source::PROCESS
        | source::THREAD
        | source::IMAGE_LOAD
        | source::SWITCH
        | source::DISPATCHER
        | source::PROFILE;
    // For the samples. It is off until someone asks for it.
    privilege(true);
    let mut started = start(LOGGER, flags, 0, FILE);
    // A virtual machine may have no samples to give to Windows.
    if !is_windrost() && started.0 == 50 {
        flags &= !source::PROFILE;
        started = start(LOGGER, flags, 0, FILE);
        // It takes a moment to forget the one that it has just refused.
        for _ in 0..50 {
            if started.0 != 183 {
                break;
            }
            // SAFETY: it takes no pointers.
            unsafe { Sleep(100) };
            started = start(LOGGER, flags, 0, FILE);
        }
    }
    let (result, session, settings) = started;
    check!((result, settings.enable), (0, flags));
    check!(settings.guid[0], 0x9E81_4AAD);
    check!(start(LOGGER, flags, 0, FILE).0, 183);
    // The events of programs are not for it.
    let none = core::ptr::null();
    // SAFETY: the provider is valid.
    let enabled = unsafe { EnableTraceEx2(session, &OWN, 1, 0, 0, 0, 0, none) };
    check!(enabled, 5);
    let child = debugger::start("hija", 0);
    let (child_id, child_thread) = (child.process_id, child.thread_id);
    check!(debugger::end_of(&child), CHILD);
    let mut sum = 0_u64;
    // SAFETY: they take no pointers.
    let (own, thread) = unsafe {
        for _ in 0..10 {
            Sleep(10);
        }
        // Something for the clock to find.
        for value in 0..200_000_000_u64 {
            sum = core::hint::black_box(sum.wrapping_add(value));
        }
        (GetCurrentProcessId(), GetCurrentThreadId())
    };
    check!(end(settings, session), 0);
    let all = read_all(FILE);
    check_shapes(all, None);
    let child = u64::from(child_id);
    let is_child = |one: &Seen| one.number("ProcessId") == child;
    check!(count(all, class::PROCESS, 1, is_child), 1);
    check!(count(all, class::PROCESS, 2, is_child), 1);
    let started = all
        .iter()
        .find(|one| one.provider == class::PROCESS && one.kind == 1 && is_child(one));
    if let Some(started) = started {
        check!(started.number("ParentId"), u64::from(own));
        check!(
            started.text("CommandLine"),
            String::from("nativas.exe hija")
        );
    }
    let is_own = |one: &Seen| one.number("ProcessId") == u64::from(own);
    // What there already was, at both ends.
    check!(count(all, class::PROCESS, 3, is_own), 1);
    check!(count(all, class::PROCESS, 4, is_own), 1);
    let is_system = |one: &Seen| one.number("ProcessId") == 4;
    check!(count(all, class::PROCESS, 3, is_system), 1);
    let is_thread = |one: &Seen| one.number("TThreadId") == u64::from(child_thread);
    check!(count(all, class::THREAD, 1, is_thread), 1);
    check!(count(all, class::THREAD, 2, is_thread), 1);
    let is_ntdll = |one: &Seen| is_child(one) && one.text("FileName").ends_with("ntdll.dll");
    check!(count(all, class::IMAGE, 10, is_ntdll), 1);
    check!(count(all, class::IMAGE, 2, is_ntdll), 1);
    let is_ntdll = |one: &Seen| is_own(one) && one.text("FileName").ends_with("ntdll.dll");
    check!(count(all, class::IMAGE, 3, is_ntdll), 1);
    let own_thread = u64::from(thread);
    let is_back = |one: &Seen| one.number("NewThreadId") == own_thread;
    check!(count(all, class::THREAD, 36, is_back) >= 10, true);
    let is_ready = |one: &Seen| one.number("TThreadId") == own_thread;
    check!(count(all, class::THREAD, 50, is_ready) >= 10, true);
    let is_sample = |one: &Seen| one.number("ThreadId") == own_thread;
    let samples = count(all, class::PERF_INFO, 46, is_sample);
    check!(samples >= 1, flags & source::PROFILE != 0);
    check!(count(all, class::CONFIG, 10, |_| true), 1);
}

/// Whether a text is that path, as the kernel sees it: with the device instead of the drive.
fn is_path(one: &Seen, name: &str, path: &str) -> bool {
    let text = one.text(name);
    text.starts_with(r"\Device\HarddiskVolume") && text.ends_with(&path[2..])
}

fn files() {
    const ONE: &str = r"C:\Pruebas\nativas.uno.tmp";
    const TWO: &str = r"C:\Pruebas\nativas.dos.tmp";
    let flags = source::DISK_IO
        | source::DISK_IO_INIT
        | source::DISK_FILE_IO
        | source::FILE_IO
        | source::FILE_IO_INIT
        | source::NO_CONFIG;
    let (result, session, settings) = start(LOGGER, flags, 0, FILE);
    check!(result, 0);
    let data = [7_u8; 5000];
    let mut read = [0_u8; 5000];
    let mut done = 0;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let file = CreateFileW(w(ONE).ptr(), 0xC000_0000, 7, 0, 2, 0, 0);
        check!(WriteFile(file, data.as_ptr(), 5000, &mut done, 0), 1);
        check!(FlushFileBuffers(file), 1);
        let mut place = [0, 0, 1000_u64, 0];
        check!(
            ReadFile(file, read.as_mut_ptr(), 3000, &mut done, &raw mut place[0]),
            1
        );
        CloseHandle(file);
        check!(MoveFileW(w(ONE).ptr(), w(TWO).ptr()), 1);
        delete(TWO);
        check!(
            CreateFileW(w(ONE).ptr(), 0x8000_0000, 7, 0, 3, 0, 0),
            u64::MAX
        );
    }
    check!(end(settings, session), 0);
    let all = read_all(FILE);
    check_shapes(all, None);
    // SAFETY: it takes no pointers.
    let own = unsafe { GetCurrentProcessId() };
    let is_one = |one: &Seen| one.process == own && is_path(one, "OpenPath", ONE);
    check!(count(all, class::FILE_IO, 64, is_one) >= 3, true);
    let created = all
        .iter()
        .find(|one| one.provider == class::FILE_IO && one.kind == 64 && is_one(one));
    let Some(created) = created else { return };
    let file = created.number("FileObject");
    // What it is called goes with the file, not with who has it open.
    let written = all
        .iter()
        .find(|one| one.kind == 68 && one.number("FileObject") == file);
    let key = written.map_or(0, |one| one.number("FileKey"));
    let of_file = |one: &Seen| one.number("FileObject") == file;
    let is_write = |one: &Seen| of_file(one) && one.number("IoSize") == 5000;
    check!(count(all, class::FILE_IO, 68, is_write), 1);
    let is_read =
        |one: &Seen| of_file(one) && (one.number("Offset"), one.number("IoSize")) == (1000, 3000);
    check!(count(all, class::FILE_IO, 67, is_read), 1);
    // Windows uses the same place again for another one that is opened later.
    for kind in [65, 66, 73] {
        let found = count(all, class::FILE_IO, kind, of_file);
        // There, what was written may keep the file open after its last handle.
        let may_be_later = !is_windrost() && kind == 66;
        check!(
            (
                kind,
                found >= 1 || may_be_later,
                !is_windrost() || found == 1
            ),
            (kind, true, true)
        );
    }
    check!(
        count(all, class::FILE_IO, 71, |one| one.process == own) >= 1,
        true
    );
    // Each request ends, and the last one was not there.
    let irp = created.number("IrpPtr");
    let is_end = |one: &Seen| one.number("IrpPtr") == irp && one.number("NtStatus") == 0;
    let ended = count(all, class::FILE_IO, 76, is_end);
    check!((ended >= 1, !is_windrost() || ended == 1), (true, true));
    let is_absent = |one: &Seen| one.number("NtStatus") == 0xC000_0034;
    check!(count(all, class::FILE_IO, 76, is_absent) >= 1, true);
    let is_name = |one: &Seen| one.number("FileObject") == key && is_path(one, "FileName", ONE);
    check!(count(all, class::FILE_IO, 32, is_name) >= 1, true);
    // The disk: what was written has got there.
    let is_large = |one: &Seen| one.number("TransferSize") >= 4096;
    check!(count(all, class::DISK_IO, 11, is_large) >= 1, true);
    check!(count(all, class::DISK_IO, 14, |_| true) >= 1, true);
    let (starts, ends) = (
        count(all, class::DISK_IO, 13, |_| true),
        count(all, class::DISK_IO, 11, |_| true),
    );
    check!(starts >= ends, true);
}

fn memory_and_calls() {
    const SIZE: u64 = 0x2_0000;
    let flags = source::SYSTEM_CALL | source::PAGE_FAULTS | source::VIRTUAL_ALLOC;
    let (result, session, settings) = start(LOGGER, flags, 0, FILE);
    check!(result, 0);
    // SAFETY: only what has just been asked for is used.
    let (base, own) = unsafe {
        let base = VirtualAlloc(0, SIZE, 0x3000, 4);
        for page in 0..SIZE / 4096 {
            ((base + page * 4096) as *mut u8).write_volatile(1);
        }
        check!(VirtualFree(base, 0, 0x8000), 1);
        (base, GetCurrentProcessId())
    };
    check!(end(settings, session), 0);
    let all = read_all(FILE);
    check_shapes(all, None);
    let is_it = |one: &Seen| {
        one.number("BaseAddress") == base
            && one.number("ProcessId") == u64::from(own)
            && one.number("RegionSize") == SIZE
    };
    check!(count(all, class::PAGE_FAULT, 98, is_it), 1);
    check!(count(all, class::PAGE_FAULT, 99, is_it), 1);
    let is_inside = |one: &Seen| {
        one.process == own && (base..base + SIZE).contains(&one.number("VirtualAddress"))
    };
    // Windows brings several at once.
    let faults = count(all, class::PAGE_FAULT, 11, is_inside);
    let pages = SIZE as usize / 4096;
    check!((1..=pages).contains(&faults), true);
    check!(!is_windrost() || faults == pages, true);
    // It is not said who makes the calls.
    let mine = |one: &Seen| one.process == u32::MAX;
    let starts = count(all, class::PERF_INFO, 51, mine);
    let ends = count(all, class::PERF_INFO, 52, mine);
    // The one that starts it and the one that stops it are cut. In Windows there are many more
    // programs in the middle of one.
    let cut = if is_windrost() { 2 } else { starts / 10 };
    check!(starts >= 3 && starts.abs_diff(ends) <= cut, true);
}

fn network() {
    let (result, session, settings) = start(LOGGER, source::NETWORK, 0, FILE);
    check!(result, 0);
    let mut one = Address {
        family: 2,
        port: 0,
        ip: [127, 0, 0, 1],
        zero: 0,
    };
    let mut length = 16;
    let mut data = [0_u8; 100];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        check!(WSAStartup(0x202, &mut [0; 64]), 0);
        let listener = socket(2, 1, 6);
        check!(bind(listener, &one, 16), 0);
        check!(getsockname(listener, &mut one, &mut length), 0);
        check!(listen(listener, 1), 0);
        let client = socket(2, 1, 6);
        check!(connect(client, &one, 16), 0);
        let server = accept(listener, 0, 0);
        check!(send(client, data.as_ptr(), 77, 0), 77);
        check!(recv(server, data.as_mut_ptr(), 100, 0), 77);
        let [a, b] = [0; 2].map(|_: i32| socket(2, 2, 17));
        let mut other = Address { port: 0, ..one };
        check!(bind(b, &other, 16), 0);
        check!(getsockname(b, &mut other, &mut length), 0);
        check!(
            sendto(a, data.as_ptr(), 33, 0, (&raw const other).cast(), 16),
            33
        );
        check!(recv(b, data.as_mut_ptr(), 100, 0), 33);
        for socket in [client, server, listener, a, b] {
            closesocket(socket);
        }
        WSACleanup();
    }
    check!(end(settings, session), 0);
    let all = read_all(FILE);
    check_shapes(all, None);
    // SAFETY: it takes no pointers.
    let own = unsafe { GetCurrentProcessId() };
    let port = u64::from(one.port);
    let to = |one: &Seen, size: u64| {
        let is_ours = one.number("PID") == u64::from(own) && one.number("size") == size;
        is_ours && [one.number("dport"), one.number("sport")].contains(&port)
    };
    let local = u64::from(u32::from_le_bytes([127, 0, 0, 1]));
    let is_sent = |one: &Seen| to(one, 77) && one.number("daddr") == local;
    check!(count(all, class::TCP_IP, 10, is_sent), 1);
    check!(count(all, class::TCP_IP, 11, is_sent), 1);
    check!(count(all, class::TCP_IP, 12, |one| to(one, 0)), 1);
    check!(count(all, class::TCP_IP, 15, |one| to(one, 0)), 1);
    check!(count(all, class::TCP_IP, 13, |one| to(one, 0)), 2);
    let is_datagram = |one: &Seen| one.number("PID") == u64::from(own) && one.number("size") == 33;
    check!(count(all, class::UDP_IP, 10, is_datagram), 1);
    check!(count(all, class::UDP_IP, 11, is_datagram), 1);
}

/// Another one besides that of the system, that changes what it wants.
fn several() {
    const OTHER: &str = r"C:\Pruebas\nativas.otra.etl";
    let (result, first, settings) = start(LOGGER, source::THREAD | source::NO_CONFIG, 0, FILE);
    check!(result, 0);
    let (result, second, mut other) = start(
        "nativas del sistema",
        source::NO_CONFIG,
        SYSTEM_LOGGER,
        OTHER,
    );
    check!(result, 0);
    check!(debugger::end_of(&debugger::start("hija", 0)), CHILD);
    other.enable = source::PROCESS | source::NO_CONFIG;
    // The file is another one, or none: that one is open.
    check!(other.control(second, UPDATE), 32);
    other.file_at = 0;
    check!(other.control(second, UPDATE), 0);
    let child = debugger::start("hija", 0);
    let id = child.process_id;
    check!(debugger::end_of(&child), CHILD);
    check!(end(other, second), 0);
    check!(end(settings, first), 0);
    let all = read_all(OTHER);
    check_shapes(all, Some(class::PROCESS));
    check!(count(all, class::PROCESS, 1, |_| true) >= 1, true);
    let is_it = |one: &Seen| one.number("ProcessId") == u64::from(id);
    check!(count(all, class::PROCESS, 1, is_it), 1);
    let all = read_all(FILE);
    check_shapes(all, Some(class::THREAD));
    check!(count(all, class::THREAD, 1, is_it) >= 1, true);
    check!(all.iter().any(|one| one.thread != 0), true);
}
