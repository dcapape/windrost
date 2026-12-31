//! Reading traces: those of a file, or those of a session while they arrive.

use super::sessions::text_at;
use super::*;
use crate::file::{CloseHandle, CreateFileW};
use crate::overlapped::ReadFile;
use alloc::vec;
use comun::trace::{BlockHeader, ExtraHeader, FileHeader, MAGIC, Record, clock};

/// `EVENT_TRACE_HEADER` and what follows it: how the old functions receive each event.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct OldEvent {
    size: u16,
    field_types: u16,
    kind: u8,
    level: u8,
    version: u16,
    thread: u32,
    process: u32,
    time: i64,
    guid: Guid,
    kernel_time: u32,
    user_time: u32,
    instance: u32,
    parent: u32,
    parent_guid: Guid,
    data: u64,
    data_size: u32,
    processor: u16,
    session: u16,
}

/// `TRACE_LOGFILE_HEADER`
#[derive(Clone, Copy)]
#[repr(C)]
struct LogHeader {
    block_size: u32,
    version: [u8; 4],
    build: u32,
    processors: u32,
    ended: i64,
    tick: u32,
    max_file: u32,
    mode: u32,
    blocks: u32,
    start_blocks: u32,
    pointer_size: u32,
    lost_events: u32,
    speed_mhz: u32,
    name: u64,
    file: u64,
    /// `TIME_ZONE_INFORMATION`
    zone: [u32; 43],
    booted: i64,
    frequency: i64,
    started: i64,
    clock: u32,
    lost_blocks: u32,
}

/// `EVENT_TRACE_LOGFILE`
#[derive(Clone, Copy)]
#[repr(C)]
pub struct LogFile {
    file: u64,
    name: u64,
    time: i64,
    blocks_read: u32,
    /// `ProcessTraceMode`
    mode: u32,
    event: OldEvent,
    header: LogHeader,
    block_callback: Option<extern "system" fn(*mut LogFile) -> u32>,
    block_size: u32,
    filled: u32,
    lost_events: u32,
    callback: u64,
    is_kernel: u32,
    context: u64,
}

const _: () = assert!(size_of::<LogHeader>() == 280 && size_of::<LogFile>() == 448);

/// `EVENT_RECORD`
#[repr(C)]
struct EventRecord {
    header: EventHeader,
    processor: u16,
    session: u16,
    extra_count: u16,
    data_size: u16,
    extras: *const Extra,
    data: *const u8,
    context: u64,
}

/// `EVENT_HEADER_EXTENDED_DATA_ITEM`
#[repr(C)]
struct Extra {
    unused: u16,
    kind: u16,
    /// Whether there are more behind.
    is_followed: u16,
    size: u16,
    at: *const u8,
}

const REAL_TIME: u32 = 0x100;
const RAW_TIME: u32 = 0x1000;
const EVENT_RECORD: u32 = 0x1000_0000;

/// Where the blocks come from.
enum Source {
    /// The file, and the place of each block, in the order in which they were filled.
    File(u64, Vec<u32>),
    /// The handle of the kernel.
    Session(u64),
}

struct Opened {
    source: Source,
    log: LogFile,
    facts: FileHeader,
    /// Those of the session and of the file, each one with its null.
    texts: Vec<u8>,
    block: Vec<u8>,
    /// Where the next event is in it. Zero if it has to be read.
    next: usize,
    has_started: bool,
    has_ended: bool,
}

struct Trace {
    opened: Lock<Option<Opened>>,
    is_closed: AtomicBool,
}

static OPENED: Lock<BTreeMap<u64, Arc<Trace>>> = Lock::new(BTreeMap::new());
/// What the program has given for some classes of old events.
static OF_CLASSES: Lock<BTreeMap<Guid, u64>> = Lock::new(BTreeMap::new());

impl Drop for Opened {
    fn drop(&mut self) {
        match self.source {
            Source::File(handle, _) => drop(CloseHandle(handle)),
            // SAFETY: it is its own.
            Source::Session(handle) => drop(unsafe { NtClose(handle) }),
        }
    }
}

/// A structure at the start of some bytes.
fn read<T: Copy + Default>(bytes: &[u8]) -> Option<T> {
    let bytes = bytes.get(..size_of::<T>())?;
    // SAFETY: it is only used with those of `comun::trace`, which are made of integers.
    Some(unsafe { bytes.as_ptr().cast::<T>().read_unaligned() })
}

fn read_at(file: u64, offset: u64, target: &mut [u8]) -> Result<usize, u32> {
    // `OVERLAPPED`: only where.
    let mut place = [0_u64; 4];
    place[2] = offset;
    let mut count = 0_u32;
    // SAFETY: the file was opened to wait for its operations.
    let is_read = unsafe {
        ReadFile(
            file,
            target.as_mut_ptr(),
            target.len() as u32,
            &mut count,
            (&raw mut place).cast(),
        )
    };
    match is_read {
        0 => match crate::GetLastError() {
            // `ERROR_HANDLE_EOF`
            38 => Ok(0),
            error => Err(error),
        },
        _ => Ok(count as usize),
    }
}

fn open_file(path: &[u16]) -> Result<(Source, FileHeader, Vec<u8>), u32> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_EVERYTHING: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: the path ends in a null.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            SHARE_EVERYTHING,
            core::ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        )
    };
    if handle == u64::MAX {
        return Err(crate::GetLastError());
    }
    let mut source = Source::File(handle, Vec::new());
    let answer = (|| {
        let mut start = vec![0; size_of::<FileHeader>() + 4 * comun::trace::TEXT];
        let count = read_at(handle, 0, &mut start)?;
        let facts: FileHeader = read(&start[..count]).ok_or(error::INVALID_DATA)?;
        // Those of Windows have a format that is not described anywhere.
        if facts.magic != MAGIC {
            return Err(error::NOT_SUPPORTED);
        }
        if facts.block_size < 4096 || facts.block_size > 16 << 20 {
            return Err(error::INVALID_DATA);
        }
        let texts = start.split_off(size_of::<FileHeader>());
        let mut places = Vec::new();
        for place in 1.. {
            let mut header = [0; size_of::<BlockHeader>()];
            let at = u64::from(facts.block_size) * u64::from(place);
            let count = read_at(handle, at, &mut header)?;
            let Some(header) = read::<BlockHeader>(&header[..count]) else {
                break;
            };
            // One made in advance has room that has not been used yet.
            if header.used as usize > size_of::<BlockHeader>() && header.used <= facts.block_size {
                places.push((header.number, place));
            }
        }
        places.sort_unstable();
        Ok((facts, texts, places))
    })();
    match answer {
        Ok((facts, texts, places)) => {
            // From the last one to the first one, to take them from the end.
            let places = places.iter().rev().map(|&(_, place)| place).collect();
            source = Source::File(handle, places);
            Ok((source, facts, texts))
        }
        Err(error) => {
            if let Source::File(handle, _) = source {
                CloseHandle(handle);
            }
            Err(error)
        }
    }
}

fn open_session(name: &[u16]) -> Result<(Source, FileHeader, Vec<u8>), u32> {
    let (mut handle, mut facts) = (0_u64, FileHeader::default());
    // SAFETY: there is room for the answer.
    let status = unsafe {
        let (to, from) = (room_of(&mut handle), name.as_ptr() as u64);
        let facts = room_of(&mut facts);
        NtTrace(
            operation::OPEN_READER,
            to,
            from,
            name.len() as u64,
            facts,
            0,
        )
    };
    if status != Status::SUCCESS {
        return Err(error_of(status));
    }
    facts.name_length = name.len() as u32;
    facts.file_length = 0;
    let texts = name.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    Ok((Source::Session(handle), facts, texts))
}

fn log_header(facts: &FileHeader) -> LogHeader {
    let [major, minor, build] = comun::nt::WINDOWS_VERSION;
    let mut zone = [0; 43];
    // SAFETY: there is room for it.
    unsafe { crate::zone::GetTimeZoneInformation((&raw mut zone).cast()) };
    LogHeader {
        block_size: facts.block_size,
        version: [major as u8, minor as u8, 0, 0],
        build,
        processors: facts.processors,
        ended: facts.ended,
        tick: 156_250,
        max_file: facts.max_file,
        mode: facts.mode,
        blocks: facts.blocks,
        start_blocks: 1,
        pointer_size: 8,
        lost_events: facts.lost_events,
        speed_mhz: 0,
        name: 0,
        file: 0,
        zone,
        booted: facts.booted,
        frequency: facts.frequency,
        started: facts.started,
        clock: facts.clock,
        lost_blocks: facts.lost_blocks,
    }
}

unsafe fn open(log: *mut LogFile, is_wide: bool) -> u64 {
    let Some(log) = (unsafe { log.as_mut() }) else {
        fail(error::INVALID_PARAMETER);
        return u64::MAX;
    };
    let is_live = log.mode & REAL_TIME != 0;
    let name = unsafe { text_at(if is_live { log.name } else { log.file }, is_wide) };
    if name.is_empty() || name.len() > comun::trace::TEXT || log.callback == 0 {
        fail(error::INVALID_PARAMETER);
        return u64::MAX;
    }
    let answer = match is_live {
        true => open_session(&name),
        false => open_file(&name),
    };
    let (source, facts, mut texts) = match answer {
        Ok(answer) => answer,
        Err(error) => {
            fail(error);
            return u64::MAX;
        }
    };
    log.header = log_header(&facts);
    log.block_size = facts.block_size;
    log.is_kernel = (facts.guid == comun::trace::SYSTEM_CONTROL).into();
    log.blocks_read = 0;
    let (name, file) = (
        facts.name_length as usize * 2,
        facts.file_length as usize * 2,
    );
    let end = (name + file).min(texts.len());
    texts.truncate(end);
    let file = texts.split_off(name.min(end));
    texts.extend([0, 0]);
    texts.extend(file);
    texts.extend([0, 0]);
    let opened = Opened {
        source,
        log: *log,
        facts,
        texts,
        block: Vec::new(),
        next: 0,
        has_started: false,
        has_ended: false,
    };
    let number = ALL.lock().number();
    let trace = Trace {
        opened: Lock::new(Some(opened)),
        is_closed: AtomicBool::new(false),
    };
    OPENED.lock().insert(number, Arc::new(trace));
    number
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTraceW(log: *mut LogFile) -> u64 {
    unsafe { open(log, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenTraceA(log: *mut LogFile) -> u64 {
    unsafe { open(log, false) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseTrace(handle: u64) -> u32 {
    const CLOSE_PENDING: u32 = 7007;
    let Some(trace) = OPENED.lock().remove(&handle) else {
        return error::INVALID_HANDLE;
    };
    trace.is_closed.store(true, SeqCst);
    // Whoever is reading it has taken it. It closes when that ends.
    match trace.opened.lock().is_some() {
        true => 0,
        false => CLOSE_PENDING,
    }
}

/// Why it stops being read.
enum Stop {
    /// The function of the blocks does not want more.
    Cancelled,
    Error(u32),
}

impl Opened {
    /// Reads the next block. False if there are no more.
    fn load(&mut self, trace: &Trace) -> Result<bool, u32> {
        self.next = 0;
        if self.has_ended || trace.is_closed.load(SeqCst) {
            return Ok(false);
        }
        let size = self.facts.block_size as usize;
        self.block.resize(size, 0);
        match &mut self.source {
            Source::File(handle, places) => {
                let Some(place) = places.pop() else {
                    self.has_ended = true;
                    return Ok(false);
                };
                read_at(*handle, size as u64 * u64::from(place), &mut self.block)?;
            }
            Source::Session(handle) => loop {
                // From time to time, it is seen whether it has been closed.
                let wait = -2_000_000_i64;
                // SAFETY: there is as much room as it is told.
                let status = unsafe {
                    let (to, until) = (self.block.as_mut_ptr() as u64, address(&wait));
                    NtTrace(operation::READ, *handle, to, size as u64, until, 0)
                };
                match status {
                    Status::SUCCESS => break,
                    Status::TIMEOUT if !trace.is_closed.load(SeqCst) => {}
                    Status::TIMEOUT | Status::NO_MORE_ENTRIES => {
                        self.has_ended = true;
                        return Ok(false);
                    }
                    other => return Err(error_of(other)),
                }
            },
        }
        self.next = size_of::<BlockHeader>();
        Ok(true)
    }

    fn block_header(&self) -> BlockHeader {
        read(&self.block).unwrap_or_default()
    }

    /// When the next event was, in the time of the system. Reads blocks until there is one.
    fn peek(&mut self, trace: &Trace) -> Result<Option<i64>, Stop> {
        loop {
            if self.next != 0 {
                let used = self.block_header().used as usize;
                if self.next + size_of::<Record>() + size_of::<EventHeader>() <= used {
                    let rest = &self.block[self.next + size_of::<Record>()..];
                    let header: EventHeader = read(rest).unwrap_or_default();
                    return Ok(Some(self.time_of(header.time)));
                }
                self.finish_block()?;
            }
            if !self.load(trace).map_err(Stop::Error)? {
                return Ok(None);
            }
        }
    }

    /// Tells the program that a block has been read.
    fn finish_block(&mut self) -> Result<(), Stop> {
        let header = self.block_header();
        self.next = 0;
        self.log.blocks_read += 1;
        self.log.filled = header.used;
        self.log.lost_events = header.lost_events;
        let Some(callback) = self.log.block_callback else {
            return Ok(());
        };
        match callback(&mut self.log) {
            0 => Err(Stop::Cancelled),
            _ => Ok(()),
        }
    }

    fn time_of(&self, time: i64) -> i64 {
        match self.facts.clock {
            clock::SYSTEM_TIME => time,
            // Both count in the same units.
            _ => self.facts.started + (time - self.facts.counter),
        }
    }

    /// Gives the program the event that `peek` has found, if it is one of those it wants.
    fn deliver(&mut self, is_wanted: bool) -> Result<(), Stop> {
        let wrong = || Stop::Error(error::INVALID_DATA);
        let block = core::mem::take(&mut self.block);
        let answer = (|| {
            let used = block.get(self.next..).ok_or_else(wrong)?;
            let record: Record = read(used).ok_or_else(wrong)?;
            let event = used.get(..record.size as usize).ok_or_else(wrong)?;
            if (record.size as usize) < size_of::<Record>() + size_of::<EventHeader>() {
                return Err(wrong());
            }
            let mut header: EventHeader = read(&event[size_of::<Record>()..]).ok_or_else(wrong)?;
            if self.log.mode & RAW_TIME == 0 {
                header.time = self.time_of(header.time);
            }
            let mut at = size_of::<Record>() + size_of::<EventHeader>();
            let mut extras = Vec::new();
            for index in 1..=record.extras {
                let extra: ExtraHeader =
                    read(event.get(at..).ok_or_else(wrong)?).ok_or_else(wrong)?;
                at += size_of::<ExtraHeader>();
                let data = event.get(at..at + extra.size as usize).ok_or_else(wrong)?;
                extras.push(Extra {
                    unused: 0,
                    kind: extra.kind,
                    is_followed: (index != record.extras).into(),
                    size: extra.size,
                    at: data.as_ptr(),
                });
                at += data.len().next_multiple_of(8);
            }
            let data = event
                .get(at..at + record.data_size as usize)
                .ok_or_else(wrong)?;
            self.next += record.size as usize;
            Ok((header, record.processor, extras, data))
        })();
        let result = match answer {
            Ok((header, processor, extras, data)) => {
                if is_wanted {
                    self.call(&header, processor, &extras, data);
                }
                Ok(())
            }
            Err(stop) => Err(stop),
        };
        self.block = block;
        result
    }

    fn call(&mut self, header: &EventHeader, processor: u16, extras: &[Extra], data: &[u8]) {
        self.log.time = header.time;
        let session = self.facts.session as u16;
        if self.log.mode & EVENT_RECORD != 0 {
            let mut record = EventRecord {
                header: *header,
                processor,
                session,
                extra_count: extras.len() as u16,
                data_size: data.len() as u16,
                extras: extras.as_ptr(),
                data: data.as_ptr(),
                context: self.log.context,
            };
            // SAFETY: it is the function that the program has given for this.
            let callback: extern "system" fn(*mut EventRecord) =
                unsafe { core::mem::transmute(self.log.callback) };
            callback(&mut record);
            return;
        }
        let mut event = OldEvent {
            size: (48 + data.len()) as u16,
            kind: header.opcode,
            level: header.level,
            version: header.version.into(),
            thread: header.thread,
            process: header.process,
            time: header.time,
            guid: header.provider,
            kernel_time: header.kernel_time,
            user_time: header.user_time,
            data: data.as_ptr() as u64,
            data_size: data.len() as u32,
            processor,
            session,
            ..OldEvent::default()
        };
        if let Some(instance) = extras.iter().find(|one| one.kind == INSTANCE) {
            // SAFETY: this is how `TraceEventInstance` writes it, and it has been checked that it
            // is inside.
            let data = unsafe { core::slice::from_raw_parts(instance.at, instance.size.into()) };
            if let Some([number, parent]) = read::<[u32; 2]>(data) {
                (event.instance, event.parent) = (number, parent);
            }
            event.parent_guid = data.get(8..).and_then(read).unwrap_or_default();
        }
        self.log.event = event;
        let of_class = OF_CLASSES.lock().get(&event.guid).copied();
        for callback in [Some(self.log.callback), of_class].into_iter().flatten() {
            // SAFETY: the same.
            let callback: extern "system" fn(*mut OldEvent) =
                unsafe { core::mem::transmute(callback) };
            callback(&mut event);
        }
    }

    /// The first event says what the trace is like.
    fn start(&mut self) {
        /// `EventTraceGuid`: 68fdd900-4a3e-11d1-84f4-0000f80464e3.
        const EVENT_TRACE: Guid = [
            0x00, 0xD9, 0xFD, 0x68, 0x3E, 0x4A, 0xD1, 0x11, 0x84, 0xF4, 0x00, 0x00, 0xF8, 0x04,
            0x64, 0xE3,
        ];
        if core::mem::replace(&mut self.has_started, true) {
            return;
        }
        let own = &self.log.header;
        // SAFETY: only its bytes are read, and it has no gaps.
        let own = unsafe {
            core::slice::from_raw_parts((&raw const *own).cast::<u8>(), size_of::<LogHeader>())
        };
        let data = [own, &self.texts].concat();
        let header = EventHeader {
            size: size_of::<EventHeader>() as u16,
            flags: header_flag::CLASSIC | header_flag::IS_64_BIT,
            time: self.facts.started,
            provider: EVENT_TRACE,
            version: 2,
            ..EventHeader::default()
        };
        self.call(&header, 0, &[], &data);
    }
}

/// Reads several at once, in the order in which things happened.
fn process(traces: &[Arc<Trace>], all: &mut [Opened], from: i64, to: i64) -> Result<(), Stop> {
    all.iter_mut().for_each(Opened::start);
    loop {
        let mut first: Option<(i64, usize)> = None;
        for (index, (one, trace)) in all.iter_mut().zip(traces).enumerate() {
            if let Some(time) = one.peek(trace)? {
                first = match first {
                    Some(first) if first.0 <= time => Some(first),
                    _ => Some((time, index)),
                };
            }
        }
        let Some((time, index)) = first else {
            return Ok(());
        };
        if traces[index].is_closed.load(SeqCst) {
            return Ok(());
        }
        all[index].deliver((from..=to).contains(&time))?;
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessTrace(
    handles: *const u64,
    count: u32,
    from: *const i64,
    to: *const i64,
) -> u32 {
    const MOST: u32 = 64;
    const BAD_PATHNAME: u32 = 161;
    const BUSY: u32 = 170;
    const CANCELLED: u32 = 1223;
    if handles.is_null() || count == 0 || count > MOST {
        return error::BAD_LENGTH;
    }
    // SAFETY: the caller guarantees it.
    let (handles, from, to) = unsafe {
        (
            core::slice::from_raw_parts(handles, count as usize),
            from.as_ref().copied().unwrap_or(i64::MIN),
            to.as_ref().copied().unwrap_or(i64::MAX),
        )
    };
    if from > to {
        return error::INVALID_PARAMETER;
    }
    let traces: Option<Vec<_>> = {
        let opened = OPENED.lock();
        let found = handles.iter().map(|handle| opened.get(handle).cloned());
        found.collect()
    };
    let Some(traces) = traces else {
        return error::INVALID_HANDLE;
    };
    let mut all = Vec::new();
    let give_back = |all: Vec<Opened>| {
        for (trace, one) in traces.iter().zip(all) {
            // If it has been closed meanwhile, it closes here.
            if !trace.is_closed.load(SeqCst) {
                *trace.opened.lock() = Some(one);
            }
        }
    };
    for trace in &traces {
        let Some(one) = trace.opened.lock().take() else {
            // Another thread is reading it, or it is twice.
            give_back(all);
            return BUSY;
        };
        all.push(one);
    }
    let is_live = |one: &Opened| matches!(one.source, Source::Session(_));
    let result = match all.len() > 1 && all.iter().any(is_live) {
        // Only one can be read while it arrives, and on its own.
        true => Err(Stop::Error(BAD_PATHNAME)),
        false => process(&traces, &mut all, from, to),
    };
    give_back(all);
    match result {
        Ok(()) => 0,
        Err(Stop::Cancelled) => CANCELLED,
        Err(Stop::Error(error)) => error,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetTraceCallback(class: *const Guid, callback: u64) -> u32 {
    let Some(class) = (unsafe { class.as_ref() }).filter(|_| callback != 0) else {
        return error::INVALID_PARAMETER;
    };
    OF_CLASSES.lock().insert(*class, callback);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveTraceCallback(class: *const Guid) -> u32 {
    let Some(class) = (unsafe { class.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    match OF_CLASSES.lock().remove(class) {
        Some(_) => 0,
        None => error::INVALID_PARAMETER,
    }
}
