//! What the kernel itself does, for the sessions that ask for it ("NT Kernel Logger").
//!
//! It is written down where it happens, even in the scheduler, so it cannot wait for anything: each
//! processor has a piece of memory of its own, with a lock that is only held for a moment. A thread
//! collects what there is in all of them, puts it in order and gives it to the sessions.
//!
//! What each event has inside is in `comun::mof`.

use super::*;
use crate::arch::interrupts::TrapFrame;
use crate::fs::OpenFile;
use crate::memory::{PAGE_SIZE, frames};
use crate::pe::Image;
use crate::process;
use crate::sync::SpinLock;
use comun::mof::class;
use comun::nt::{Peb, ProcessParameters, SYSTEM_PROCESS};
use comun::privilege;
use comun::trace::source;
use core::net::{IpAddr, SocketAddr};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Of each processor. What does not fit until it is collected is lost, and counted.
const ROOM: usize = 1 << 20;
/// Every how many ticks it is collected.
const EVERY: u64 = 2;

/// The kinds of event, besides those that only one place uses.
pub mod kind {
    pub const START: u8 = 1;
    pub const END: u8 = 2;
    /// What there already was when the session starts, and what is left when it ends.
    pub const BEFORE: u8 = 3;
    pub const AFTER: u8 = 4;
    pub const LOAD: u8 = 10;

    pub const SEND: u8 = 10;
    pub const RECEIVE: u8 = 11;
    pub const CONNECT: u8 = 12;
    pub const DISCONNECT: u8 = 13;
    pub const RETRANSMIT: u8 = 14;
    pub const ACCEPT: u8 = 15;
}

/// What all the sessions want together.
static WANTED: AtomicU32 = AtomicU32::new(0);
static IS_COLLECTING: AtomicBool = AtomicBool::new(false);

struct Ring {
    /// Its room is set aside when the first session starts: nothing can be asked for later.
    data: Vec<u8>,
    lost: u32,
}

static RINGS: [SpinLock<Ring>; processor::MAX] = [const {
    SpinLock::new(Ring {
        data: Vec::new(),
        lost: 0,
    })
}; processor::MAX];

struct Collected {
    time: i64,
    processor: u16,
    source: u32,
    /// The only one that receives it, or zero.
    session: u32,
    header: EventHeader,
    data: Vec<u8>,
}

struct Collector {
    /// What had not happened yet when the others were collected.
    later: Vec<Collected>,
    /// What is exchanged for that of each processor.
    spare: Vec<u8>,
}

static COLLECTOR: Mutex<Collector> = Mutex::new(Collector {
    later: Vec::new(),
    spare: Vec::new(),
});

/// Before each event.
#[derive(Clone, Copy)]
#[repr(C)]
struct Noted {
    size: u32,
    source: u32,
    session: u32,
    who: Who,
    class: Guid,
    version: u8,
    kind: u8,
    /// Of the data: the rest is up to a multiple of 8.
    length: u16,
    time: i64,
}

/// Who does it: the process and the thread.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Who {
    pub process: u32,
    pub thread: u32,
}

/// The data of an event.
#[derive(Default)]
struct Data(Vec<u8>);

impl Data {
    fn byte(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    fn short(mut self, value: u16) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn number(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    fn long(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    /// With its null. A very long one is cut, so that it fits in an event.
    fn text(mut self, text: &str) -> Self {
        const LONGEST: usize = 8000;
        let units = text.encode_utf16().take(LONGEST).chain([0]);
        units.for_each(|unit| self.0.extend_from_slice(&unit.to_le_bytes()));
        self
    }

    /// With a byte for each letter.
    fn short_text(mut self, text: &str) -> Self {
        let letters = text.chars().map(|one| u8::try_from(one).unwrap_or(b'?'));
        self.0.extend(letters.chain([0]));
        self
    }

    /// Always that many letters.
    fn fixed_text(mut self, text: &str, count: usize) -> Self {
        let end = self.0.len() + 2 * count;
        let units = text.encode_utf16().take(count - 1);
        units.for_each(|unit| self.0.extend_from_slice(&unit.to_le_bytes()));
        self.0.resize(end, 0);
        self
    }
}

/// A path as the kernel sees it: `\Device\HarddiskVolume1\…`.
fn device_path(path: &str) -> String {
    let path = path.strip_prefix(r"\??\").unwrap_or(path);
    if path.as_bytes().get(1) != Some(&b':') && !path.starts_with(r"\\") {
        return path.into();
    }
    let (device, rest) = fs::device(path);
    device + rest
}

pub fn is_on(any: u32) -> bool {
    WANTED.load(Relaxed) & any != 0
}

/// Writes one down. Neither asks for memory nor waits.
fn note(source: u32, session: u32, (class, version, kind): (Guid, u8, u8), who: Who, data: &[u8]) {
    debug_assert!(data.len() <= u16::MAX as usize);
    let size = (size_of::<Noted>() + data.len()).next_multiple_of(8);
    // If it changes processor before the lock is held, it is only noted in another one.
    let mut ring = RINGS[processor::index()].lock();
    // The last session has ended in the meantime: it is not lost for the next one.
    if ring.data.capacity() == 0 {
        return;
    }
    if ring.data.len() + size > ring.data.capacity() {
        ring.lost += 1;
        return;
    }
    let noted = Noted {
        size: size as u32,
        source,
        session,
        who,
        class,
        version,
        kind,
        length: data.len() as u16,
        // With the lock, so that they are in order.
        time: time::uptime(),
    };
    let end = ring.data.len() + size;
    ring.data.extend_from_slice(etl::bytes_of(&noted));
    ring.data.extend_from_slice(data);
    ring.data.resize(end, 0);
}

fn emit(source: u32, event: (Guid, u8, u8), data: &Data) {
    note(source, 0, event, scheduler::who(), &data.0);
}

// --- Those that want them ---

impl Session {
    /// Those of a session, without what is not one.
    fn sources(&self) -> u32 {
        match self.is_closing || !self.is_system {
            true => 0,
            false => self.settings.enable_flags & !source::NO_CONFIG,
        }
    }
}

/// Whether it is one of those that receive what the kernel does. An error if it cannot be so. In
/// the rest, what they ask of it does not count.
pub fn check(settings: &Settings, name: &str) -> Result<bool> {
    let has_name = is_same(name, comun::trace::KERNEL_LOGGER);
    let has_guid = settings.guid == comun::trace::SYSTEM_CONTROL;
    let is_system = has_name || settings.mode & mode::SYSTEM_LOGGER != 0;
    if has_guid && !has_name {
        return Err(Status::INVALID_PARAMETER);
    }
    if !is_system {
        return Ok(false);
    }
    if settings.enable_flags & source::PROFILE != 0 {
        security::need(privilege::SYSTEM_PROFILE)?;
    }
    match settings.enable_flags & !source::ALL {
        0 => Ok(true),
        _ => Err(Status::NOT_SUPPORTED),
    }
}

/// What is wanted is looked at again. The memory of the processors is there before anything is.
fn refresh() -> Result {
    let wanted = {
        let all = ALL.lock();
        all.sessions
            .values()
            .fold(0, |sum, one| sum | one.sources())
    };
    if wanted != 0 {
        for ring in &RINGS[..processor::count()] {
            if ring.lock().data.capacity() >= ROOM {
                continue;
            }
            let mut data = Vec::new();
            data.try_reserve_exact(ROOM)
                .map_err(|_| Status::INSUFFICIENT_RESOURCES)?;
            let mut ring = ring.lock();
            if ring.data.capacity() < ROOM {
                core::mem::swap(&mut ring.data, &mut data);
                ring.lost = 0;
            }
            drop(ring);
        }
    }
    WANTED.store(wanted, SeqCst);
    scheduler::wake(WANTED.as_ptr() as usize);
    Ok(())
}

/// A session starts to receive, first of all, what there already is.
pub fn begin(id: u32) -> Result {
    start_collecting()?;
    refresh()?;
    let flags = flags_of(id);
    if flags & source::NO_CONFIG == 0 {
        note_machine(id);
    }
    note_all(id, flags, kind::BEFORE);
    collect();
    Ok(())
}

/// It wants others from now on.
pub fn change(id: u32, flags: u32) -> Result {
    let before = {
        let mut all = ALL.lock();
        let session = all.sessions.get_mut(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        core::mem::replace(&mut session.settings.enable_flags, flags)
    };
    refresh()?;
    note_all(id, flags & !before, kind::BEFORE);
    Ok(())
}

/// It ends, with what is left.
pub fn end(id: u32) {
    note_all(id, flags_of(id), kind::AFTER);
    collect();
    if let Some(session) = ALL.lock().sessions.get_mut(&id) {
        session.is_closing = true;
    }
    _ = refresh();
    if WANTED.load(SeqCst) == 0 {
        COLLECTOR.lock().spare = Vec::new();
        for ring in &RINGS {
            let data = core::mem::take(&mut ring.lock().data);
            drop(data);
        }
    }
}

fn flags_of(id: u32) -> u32 {
    let all = ALL.lock();
    let session = all.sessions.get(&id);
    session.map_or(0, |one| one.settings.enable_flags)
}

fn start_collecting() -> Result {
    if IS_COLLECTING.swap(true, SeqCst) {
        return Ok(());
    }
    let started = scheduler::spawn("sucesos", scheduler::NORMAL, || {
        loop {
            scheduler::block_while(WANTED.as_ptr() as usize, || WANTED.load(SeqCst) == 0);
            let next = scheduler::ticks() + EVERY;
            scheduler::block(WaitFor::Key(0), Some(next), || scheduler::ticks() < next);
            collect();
        }
    });
    started.map(drop).map_err(|_| {
        IS_COLLECTING.store(false, SeqCst);
        Status::NO_MEMORY
    })
}

/// Gives the sessions what has been written down until now.
pub fn collect() {
    let mut collector = COLLECTOR.lock();
    let Collector { later, spare } = &mut *collector;
    let until = time::uptime();
    let mut found = core::mem::take(later);
    let mut lost = 0;
    for (index, ring) in RINGS[..processor::count()].iter().enumerate() {
        let size = {
            let mut ring = ring.lock();
            lost += core::mem::take(&mut ring.lost);
            ring.data.len()
        };
        if size == 0 {
            continue;
        }
        if spare.capacity() < ROOM && spare.try_reserve_exact(ROOM).is_err() {
            // It stays there, and if it fills up it is counted.
            continue;
        }
        core::mem::swap(&mut ring.lock().data, spare);
        let mut rest = &spare[..];
        while rest.len() >= size_of::<Noted>() {
            // SAFETY: it was written like this, and it is made of integers.
            let noted = unsafe { rest.as_ptr().cast::<Noted>().read_unaligned() };
            let (event, others) = rest.split_at(noted.size as usize);
            rest = others;
            let is_of_nobody = (noted.who.process, noted.who.thread) == (0, 0);
            let (process, thread) = match is_of_nobody {
                true => (etl::NOBODY, etl::NOBODY),
                false => (noted.who.process, noted.who.thread),
            };
            let header = EventHeader {
                flags: header_flag::CLASSIC | header_flag::IS_64_BIT,
                thread,
                process,
                time: noted.time,
                provider: noted.class,
                version: noted.version,
                opcode: noted.kind,
                ..EventHeader::default()
            };
            found.push(Collected {
                time: noted.time,
                processor: index as u16,
                source: noted.source,
                session: noted.session,
                header,
                data: event[size_of::<Noted>()..][..noted.length.into()].to_vec(),
            });
        }
        spare.clear();
    }
    if found.is_empty() && lost == 0 {
        return;
    }
    found.sort_by_key(|one| one.time);
    *later = found.split_off(found.partition_point(|one| one.time <= until));
    let before = FILLED.load(SeqCst);
    {
        let mut all = ALL.lock();
        for (&id, session) in &mut all.sessions {
            let sources = session.sources();
            if sources == 0 && !session.is_system {
                continue;
            }
            session.settings.lost_events += lost;
            let offset = match session.settings.clock {
                clock::SYSTEM_TIME => time::now() - time::uptime(),
                _ => 0,
            };
            for one in &found {
                if one.session == id || one.session == 0 && one.source & sources != 0 {
                    let mut header = one.header;
                    header.time += offset;
                    let event = Emitted {
                        header,
                        processor: one.processor,
                        extras: &[],
                        data: &one.data,
                    };
                    // Those that do not fit are already counted.
                    let hook = etl::hook_of(&header.provider, header.opcode);
                    _ = session.put(&event, 0, hook);
                }
            }
        }
    }
    wake_if_filled(before);
}

// --- What there already is ---

/// Everything that there is of what is wanted, for a session.
fn note_all(id: u32, flags: u32, kind: u8) {
    if flags & source::PROCESS != 0 {
        let system = Data::default()
            .long(SYSTEM_PROCESS)
            .number(SYSTEM_PROCESS as u32)
            .number(0)
            .number(0)
            .number(Status::PENDING.0)
            .long(0)
            .number(0)
            .number(0)
            .short_text("System")
            .text("")
            .text("")
            .text("");
        let event = (class::PROCESS, 4, kind);
        note(source::PROCESS, id, event, Who::default(), &system.0);
    }
    if flags & source::THREAD != 0 {
        for one in scheduler::threads() {
            if one.id.process != SYSTEM_PROCESS {
                continue;
            }
            let priority = one.base_priority as u8;
            let data = thread_data(one.id.process, one.id.thread, [0; 2], 0, 0, priority);
            let event = (class::THREAD, 3, kind);
            let who = Who {
                process: one.id.process as u32,
                thread: one.id.thread as u32,
            };
            note(source::THREAD, id, event, who, &data.0);
        }
    }
    for process in process::all() {
        if process.has_ended() {
            continue;
        }
        let who = Who {
            process: process.id as u32,
            thread: 0,
        };
        if flags & source::PROCESS != 0 {
            let event = (class::PROCESS, 4, kind);
            let data = process_data(&process);
            note(source::PROCESS, id, event, Who::default(), &data.0);
        }
        if flags & source::THREAD != 0 {
            for thread in scheduler::threads_of(&process) {
                let event = (class::THREAD, 3, kind);
                let who = Who {
                    thread: thread.id as u32,
                    ..who
                };
                note(source::THREAD, id, event, who, &data_of(&thread).0);
            }
        }
        if flags & source::IMAGE_LOAD != 0 {
            let images = process.space.lock().images();
            for (base, image) in images {
                let data = image_data(process.id, base, &image);
                let event = (class::IMAGE, 3, kind);
                note(source::IMAGE_LOAD, id, event, scheduler::who(), &data.0);
            }
        }
        collect();
    }
    if flags & source::DISK_FILE_IO != 0 && kind == kind::AFTER {
        const RUNDOWN: u8 = 36;
        for (file, path) in crate::fs::open_files() {
            let data = Data::default().long(file).text(&device_path(&path));
            let event = (class::FILE_IO, 2, RUNDOWN);
            note(source::DISK_FILE_IO, id, event, Who::default(), &data.0);
        }
    }
}

/// `SystemConfig_CPU`.
fn note_machine(id: u32) {
    const CPU: u8 = 10;
    const GRANULARITY: u32 = 64 << 10;
    const HIGHEST_USER_ADDRESS: u64 = 0x7FFF_FFFE_FFFF;
    let (_, total) = frames::stats();
    let data = Data::default()
        // How fast it goes is not known.
        .number(0)
        .number(processor::count() as u32)
        .number((total as u64 * PAGE_SIZE / (1 << 20)) as u32)
        .number(PAGE_SIZE as u32)
        .number(GRANULARITY)
        .fixed_text(comun::COMPUTER, 256)
        .fixed_text("", 134)
        .long(0)
        .long(HIGHEST_USER_ADDRESS)
        // `PROCESSOR_ARCHITECTURE_AMD64`.
        .short(9)
        // The same as `GetSystemInfo`.
        .short(6)
        .short(0)
        .byte(1)
        .byte(1)
        .number(0);
    note(0, id, (class::CONFIG, 3, CPU), scheduler::who(), &data.0);
}

// --- Processes, threads and programs ---

/// With what it was started, if it can still be read.
fn command_line(process: &Process) -> Option<String> {
    let at = |offset: usize| process.peb + offset as u64;
    let space = process.space.lock();
    // SAFETY: they are integers, and any value is valid.
    let read = |address| unsafe { space.read_value::<u64>(address) }.ok();
    let parameters = read(at(core::mem::offset_of!(Peb, parameters)))?;
    let place = parameters + core::mem::offset_of!(ProcessParameters, command_line) as u64;
    let length = read(place)? as u16;
    let buffer = read(place + 8)?;
    let mut bytes = alloc::vec![0; length as usize];
    space.read(buffer, &mut bytes).ok()?;
    let units = bytes.as_chunks().0.iter().copied().map(u16::from_le_bytes);
    Some(
        char::decode_utf16(units)
            .map(|one| one.unwrap_or('?'))
            .collect(),
    )
}

fn process_data(process: &Process) -> Data {
    let status = match process.has_ended() || process.is_finished() {
        true => process.exit_status(),
        false => Status::PENDING,
    };
    let sid = match process.level() >= integrity::SYSTEM {
        true => comun::access::SYSTEM,
        false => &process.token.account().user,
    };
    let mut data = Data::default()
        .long(process.id)
        .number(process.id as u32)
        .number(process.parent() as u32)
        .number(comun::nt::SESSION)
        .number(status.0)
        .long(process.root)
        // Neither protected nor of 32 bits.
        .number(0)
        // `TOKEN_USER`, which only counts for not being zero, and then the identifier.
        .long(1)
        .long(0);
    data.0.extend_from_slice(sid);
    let line = match process.peb {
        0 => None,
        _ => command_line(process),
    };
    data.short_text(&process.name)
        .text(line.as_deref().unwrap_or(""))
        // The package and the application that it belongs to.
        .text("")
        .text("")
}

fn thread_data(
    process: u64,
    thread: u64,
    [top, bottom]: [u64; 2],
    start: u64,
    teb: u64,
    priority: u8,
) -> Data {
    const USUAL_PAGE_PRIORITY: u8 = 5;
    const USUAL_IO_PRIORITY: u8 = 2;
    Data::default()
        .number(process as u32)
        .number(thread as u32)
        // Where its stack of the kernel is stays here.
        .long(0)
        .long(0)
        .long(top)
        .long(bottom)
        .long((1_u64.unbounded_shl(processor::count() as u32)).wrapping_sub(1))
        .long(start)
        .long(teb)
        .number(0)
        .byte(priority)
        .byte(USUAL_PAGE_PRIORITY)
        .byte(USUAL_IO_PRIORITY)
        .byte(0)
        // Its name, which the program keeps.
        .text("")
}

fn data_of(thread: &UserThread) -> Data {
    let process = &thread.process;
    // The top and the bottom, in its block.
    // SAFETY: they are integers, and any value is valid.
    let stack = unsafe { process.space.lock().read_value(thread.teb + 8) };
    thread_data(
        process.id,
        thread.id,
        stack.unwrap_or_default(),
        thread.start,
        thread.teb,
        thread.priority(),
    )
}

fn image_data(process: u64, base: u64, image: &Image) -> Data {
    let headers = image.headers();
    let number = |at: usize| {
        let bytes = headers.get(at..at + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let start = number(0x3C).unwrap_or(0) as usize;
    let path = image.path().unwrap_or_default();
    Data::default()
        .long(base)
        .long(image.size() as u64)
        .number(process as u32)
        .number(number(start + 24 + 64).unwrap_or(0))
        .number(number(start + 8).unwrap_or(0))
        // `SE_SIGNING_LEVEL_UNCHECKED`, of no type.
        .number(0)
        .long(image.wanted_base())
        .number(0)
        .number(0)
        .number(0)
        .number(0)
        .text(&device_path(&path))
}

/// One starts, or ends.
pub fn process(process: &Process, kind: u8) {
    if is_on(source::IMAGE_LOAD) {
        let images = process.space.lock().images();
        for (base, one) in images {
            let kind = if kind == kind::START {
                kind::LOAD
            } else {
                kind
            };
            image(process.id, base, &one, kind);
        }
    }
    if is_on(source::PROCESS) {
        emit(
            source::PROCESS,
            (class::PROCESS, 4, kind),
            &process_data(process),
        );
    }
}

pub fn thread(thread: &UserThread, kind: u8) {
    if is_on(source::THREAD) {
        emit(source::THREAD, (class::THREAD, 3, kind), &data_of(thread));
    }
}

pub fn image(process: u64, base: u64, image: &Image, kind: u8) {
    if is_on(source::IMAGE_LOAD) {
        let data = image_data(process, base, image);
        emit(source::IMAGE_LOAD, (class::IMAGE, 3, kind), &data);
    }
}

// --- The scheduler, with its lock ---

/// What is left of a thread that stops running, or what is known of the one that continues.
pub struct Turned {
    pub who: Who,
    pub priority: u8,
    /// `KTHREAD_STATE` and `KWAIT_REASON`.
    pub state: u8,
    pub reason: u8,
    pub is_program: bool,
    pub processor: usize,
    /// How many ticks it has been waiting for its turn.
    pub waited: u64,
}

pub fn switched(old: &Turned, new: &Turned) {
    let mut data = [0; 24];
    data[..4].copy_from_slice(&new.who.thread.to_le_bytes());
    data[4..8].copy_from_slice(&old.who.thread.to_le_bytes());
    data[8..16].copy_from_slice(&[
        new.priority,
        old.priority,
        0,
        0,
        old.reason,
        old.is_program.into(),
        old.state,
        old.processor as u8,
    ]);
    data[16..20].copy_from_slice(&(new.waited as u32).to_le_bytes());
    note(
        source::SWITCH,
        0,
        (class::THREAD, 2, 36),
        Who::default(),
        &data,
    );
}

/// It could continue. It is told by whoever is running now.
pub fn readied(thread: u32, by: Who) {
    let mut data = [0; 8];
    data[..4].copy_from_slice(&thread.to_le_bytes());
    note(source::DISPATCHER, 0, (class::THREAD, 2, 50), by, &data);
}

/// Where the processor was when the clock interrupted it.
pub fn sample(frame: &TrapFrame) {
    if !is_on(source::PROFILE) {
        return;
    }
    let who = scheduler::who();
    let mut data = [0; 16];
    data[..8].copy_from_slice(&frame.rip.to_le_bytes());
    data[8..12].copy_from_slice(&who.thread.to_le_bytes());
    data[12] = 1;
    note(source::PROFILE, 0, (class::PERF_INFO, 2, 46), who, &data);
}

// --- Calls and memory ---

/// `place` is where the program called from, which is in the function of `ntdll`. As in Windows, it
/// is not said who calls: that is known from the switches.
pub fn call_starts(place: u64) {
    let data = Data::default().long(place);
    let event = (class::PERF_INFO, 2, 51);
    note(source::SYSTEM_CALL, 0, event, Who::default(), &data.0);
}

pub fn call_ends(status: Status) {
    let data = Data::default().number(status.0);
    let event = (class::PERF_INFO, 2, 52);
    note(source::SYSTEM_CALL, 0, event, Who::default(), &data.0);
}

/// `kind` is one of those of `PageFault_TypeGroup1`.
pub fn fault(kind: u8, address: u64, program: u64) {
    let data = Data::default().long(address).long(program);
    emit(source::PAGE_FAULTS, (class::PAGE_FAULT, 2, kind), &data);
}

pub fn memory(process: u64, base: u64, size: u64, flags: u32, is_given: bool) {
    if !is_on(source::VIRTUAL_ALLOC) {
        return;
    }
    let kind = if is_given { 98 } else { 99 };
    let data = Data::default()
        .long(base)
        .long(size)
        .number(process as u32)
        .number(flags);
    emit(source::VIRTUAL_ALLOC, (class::PAGE_FAULT, 2, kind), &data);
}

// --- The disk ---

/// Each request has its number: that is how the events that speak of it are put together.
pub fn new_request() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

pub fn disk_starts(request: u64, is_write: bool) {
    if is_on(source::DISK_IO_INIT) {
        let data = Data::default()
            .long(request)
            .number(scheduler::who().thread);
        let kind = 12 + u8::from(is_write);
        emit(source::DISK_IO_INIT, (class::DISK_IO, 3, kind), &data);
    }
}

pub fn disk_ends(request: u64, is_write: bool, place: u64, size: usize, spent: i64) {
    if is_on(source::DISK_IO) {
        let data = Data::default()
            .number(0)
            .number(0)
            .number(size as u32)
            .number(0)
            .long(place)
            // At this height it is not known which file it is of.
            .long(0)
            .long(request)
            .long(spent as u64)
            .number(scheduler::who().thread);
        let kind = 10 + u8::from(is_write);
        disk_done((class::DISK_IO, 3, kind), &data);
    }
}

/// Nobody does it: the disk tells it. Which thread had asked for it goes inside.
fn disk_done(event: (Guid, u8, u8), data: &Data) {
    note(source::DISK_IO, 0, event, Who::default(), &data.0);
}

pub fn disk_flush_starts(request: u64) {
    if is_on(source::DISK_IO_INIT) {
        let data = Data::default()
            .long(request)
            .number(scheduler::who().thread);
        emit(source::DISK_IO_INIT, (class::DISK_IO, 3, 15), &data);
    }
}

pub fn disk_flushed(request: u64, spent: i64) {
    if is_on(source::DISK_IO) {
        let data = Data::default()
            .number(0)
            .number(0)
            .long(spent as u64)
            .long(request)
            .number(scheduler::who().thread);
        disk_done((class::DISK_IO, 3, 14), &data);
    }
}

// --- Files ---

const FILES: u32 = source::FILE_IO | source::FILE_IO_INIT | source::DISK_FILE_IO;

pub fn file_opened(path: &str, options: &fs::OpenOptions, opened: &Result<(OpenFile, u64)>) {
    if !is_on(FILES) {
        return;
    }
    let (file, status, information) = match opened {
        Ok((file, information)) => (file.number(), Status::SUCCESS, *information),
        Err(error) => (0, *error, 0),
    };
    let path = &device_path(path);
    let request = new_request();
    if is_on(source::FILE_IO_INIT) {
        let options = Data::default()
            .long(request)
            .long(file)
            .number(scheduler::who().thread)
            .number(options.options & 0xFF_FFFF | options.disposition << 24)
            .number(options.attributes)
            .number(options.share)
            .text(path);
        emit(source::FILE_IO_INIT, (class::FILE_IO, 3, 64), &options);
    }
    if is_on(source::DISK_FILE_IO) && file != 0 {
        let data = Data::default().long(file).text(path);
        let event = (class::FILE_IO, 2, 32);
        note(source::DISK_FILE_IO, 0, event, Who::default(), &data.0);
    }
    file_done(request, information, status);
}

pub fn file_closed(file: u64) {
    const CLEANUP: u8 = 65;
    const CLOSE: u8 = 66;
    if is_on(source::FILE_IO_INIT) {
        for kind in [CLEANUP, CLOSE] {
            file_simple(new_request(), file, kind);
        }
    }
}

/// `FileIo_SimpleOp`.
pub fn file_simple(request: u64, file: u64, kind: u8) {
    let data = file_start(request, file).number(scheduler::who().thread);
    emit(source::FILE_IO_INIT, (class::FILE_IO, 3, kind), &data);
}

fn file_start(request: u64, file: u64) -> Data {
    Data::default().long(request).long(file).long(file)
}

pub fn file_moved(request: u64, file: u64, offset: u64, size: u32, is_write: bool) {
    let data = Data::default()
        .long(offset)
        .long(request)
        .long(file)
        .long(file)
        .number(scheduler::who().thread)
        .number(size)
        .number(0)
        // Windows has something more, which its class does not declare.
        .number(0);
    let kind = 67 + u8::from(is_write);
    emit(source::FILE_IO_INIT, (class::FILE_IO, 3, kind), &data);
}

/// `FileIo_Info`.
pub fn file_asked(request: u64, file: u64, information: u32, kind: u8) {
    let data = file_start(request, file)
        .long(0)
        .number(scheduler::who().thread)
        .number(information);
    emit(source::FILE_IO_INIT, (class::FILE_IO, 3, kind), &data);
}

/// `FileIo_DirEnum`.
pub fn file_listed(request: u64, file: u64, size: u32, information: u32, pattern: &str) {
    let data = file_start(request, file)
        .number(scheduler::who().thread)
        .number(size)
        .number(information)
        .number(0)
        .text(pattern);
    emit(source::FILE_IO_INIT, (class::FILE_IO, 3, 72), &data);
}

pub fn file_done(request: u64, information: u64, status: Status) {
    if is_on(source::FILE_IO) {
        let data = Data::default()
            .long(request)
            .long(information)
            .number(status.0);
        emit(source::FILE_IO, (class::FILE_IO, 3, 76), &data);
    }
}

// --- The network ---

/// A connection, or a socket of datagrams: its number and the process that has it.
#[derive(Clone, Copy)]
pub struct Line {
    pub id: u64,
    pub owner: u64,
    pub local: SocketAddr,
    pub peer: SocketAddr,
}

/// `kind` is that of IPv4.
pub fn network(line: &Line, is_udp: bool, kind: u8, size: usize, sequence: u32) {
    if !is_on(source::NETWORK) {
        return;
    }
    let owner = line.owner as u32;
    let mut data = Data::default().number(owner).number(size as u32);
    for address in [line.peer.ip(), line.local.ip()] {
        match address {
            IpAddr::V4(short) => data.0.extend_from_slice(&short.octets()),
            IpAddr::V6(long) => data.0.extend_from_slice(&long.octets()),
        }
    }
    // As they go through the network.
    for port in [line.peer.port(), line.local.port()] {
        data = data.short(port.to_be());
    }
    data = match (is_udp, kind) {
        (false, kind::CONNECT | kind::ACCEPT) => data
            .short(0)
            .short(0)
            .short(0)
            .short(0)
            .number(0)
            .short(0)
            .short(0),
        (false, kind::SEND) => {
            let now = scheduler::ticks() as u32;
            data.number(now).number(now)
        }
        _ => data,
    };
    let data = data.number(sequence).number(line.id as u32);
    let kind = match line.peer {
        SocketAddr::V4(_) => kind,
        SocketAddr::V6(_) => kind + 16,
    };
    let class = if is_udp { class::UDP_IP } else { class::TCP_IP };
    // The network has a thread of its own. Whose it is goes inside.
    note(
        source::NETWORK,
        0,
        (class, 2, kind),
        Who::default(),
        &data.0,
    );
}

// --- Messages between processes ---

pub fn message(id: u32, is_sent: bool) {
    if is_on(source::ALPC) {
        let kind = if is_sent { 33 } else { 34 };
        let data = Data::default().number(id);
        emit(source::ALPC, (class::ALPC, 2, kind), &data);
    }
}
