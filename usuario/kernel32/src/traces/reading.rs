//! Reading traces: those of a file, or those of a session while they arrive.

use super::sessions::text_at;
use super::*;
use crate::file::{CloseHandle, CreateFileW};
use crate::overlapped::ReadFile;
use alloc::vec;
use comun::etl::{self, BlockHeader, Found, INSTANCE_INFO, Live, LogHeader, block_flag};
use comun::trace::clock;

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

const _: () = assert!(size_of::<LogFile>() == 448);

const HEADER: usize = size_of::<BlockHeader>();
const LARGEST_BLOCK: u32 = 16 << 20;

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

/// Where a block is in the file.
#[derive(Clone, Copy)]
struct Place {
    /// When its first event was, in the time of the system.
    time: i64,
    number: i64,
    at: u64,
}

/// Where the blocks come from.
enum Source {
    /// The file, and its blocks, from the last one to the first one.
    File(u64, Vec<Place>),
    /// The handle of the kernel.
    Session(u64),
}

/// One that is being read.
struct Block {
    header: BlockHeader,
    /// Whole, and without compressing.
    bytes: Vec<u8>,
    /// Where the next event is in it, and when it was, in the time of the system.
    next: usize,
    time: i64,
}

struct Opened {
    source: Source,
    log: LogFile,
    facts: Live,
    /// Those of the session and of the file, each one with its null.
    texts: Vec<u8>,
    /// Those that have events at the same time as others. Each processor fills its own.
    blocks: Vec<Block>,
    /// Of a session, whether those of all the processors have arrived.
    is_whole: bool,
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

impl Block {
    /// Those that have not been read yet.
    fn events(&self) -> Option<&[u8]> {
        self.bytes.get(self.next..self.header.used() as usize)
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        match self.source {
            Source::File(handle, _) => drop(CloseHandle(handle)),
            // SAFETY: it is its own.
            Source::Session(handle) => drop(unsafe { NtClose(handle) }),
        }
    }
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

/// With the clock of a trace, in the time of the system.
fn time_in(facts: &Live, time: i64) -> i64 {
    let header = &facts.header;
    let frequency = match header.clock {
        clock::SYSTEM_TIME => return time,
        clock::CYCLES => i64::from(header.speed_mhz) * 1_000_000,
        _ => header.frequency,
    };
    let passed = i128::from(time) - i128::from(facts.counter);
    let units = passed * 10_000_000 / i128::from(frequency.max(1));
    header.started.saturating_add(units as i64)
}

/// When a block was delivered. Some of those that are put together from others already have it in
/// the time of the system.
fn delivered_at(facts: &Live, header: &BlockHeader) -> i64 {
    match header.time >= facts.header.started {
        true => header.time,
        false => time_in(facts, header.time),
    }
}

/// A block of a file, without compressing.
fn read_block(file: u64, at: u64) -> Result<Block, u32> {
    let mut start = [0; HEADER];
    let count = read_at(file, at, &mut start)?;
    let mut header = BlockHeader::read(&start[..count]).ok_or(error::INVALID_DATA)?;
    let mut bytes = vec![0; header.size.min(LARGEST_BLOCK) as usize];
    let count = read_at(file, at, &mut bytes)?;
    bytes.truncate(count);
    if header.flags & block_flag::COMPRESSED != 0 {
        let source = bytes.get(HEADER..).ok_or(error::INVALID_DATA)?;
        let mut whole = vec![0; header.used().clamp(HEADER as u32, LARGEST_BLOCK) as usize];
        let count = etl::expand(source, &mut whole[HEADER..]).ok_or(error::INVALID_DATA)?;
        whole.truncate(HEADER + count);
        bytes = whole;
    }
    // If the file is cut, it has what it has.
    header.filled = header.used().min(bytes.len() as u32);
    Ok(Block {
        header,
        bytes,
        next: HEADER,
        time: i64::MIN,
    })
}

type Start = (Source, Live, Vec<u8>);

fn open_file(path: &[u16]) -> Result<Start, u32> {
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
    match look_at(handle) {
        Ok((places, facts, texts)) => Ok((Source::File(handle, places), facts, texts)),
        Err(error) => {
            CloseHandle(handle);
            Err(error)
        }
    }
}

/// What a file says that it is, and where its blocks are.
fn look_at(file: u64) -> Result<(Vec<Place>, Live, Vec<u8>), u32> {
    /// As much as the header can be, and enough to know when the first event of a block was, even
    /// if it is compressed.
    const FIRST: usize = 64 << 10;
    const START: usize = HEADER + 64;
    let mut bytes = vec![0; FIRST];
    let count = read_at(file, 0, &mut bytes)?;
    let bytes = &bytes[..count];
    let first = BlockHeader::read(bytes).ok_or(error::INVALID_DATA)?;
    let (facts, texts) = Live::read(bytes).ok_or(error::INVALID_DATA)?;
    let block_size = facts.header.block_size;
    if !first.is_valid() || !(1 << 10..=LARGEST_BLOCK).contains(&block_size) {
        return Err(error::INVALID_DATA);
    }
    let mut places = Vec::new();
    let mut at = u64::from(first.size);
    loop {
        let mut start = [0; START];
        let count = read_at(file, at, &mut start)?;
        let Some(header) = BlockHeader::read(&start[..count]) else {
            break;
        };
        // All of them take the same, unless they are compressed or the file has been put together
        // from others. One made in advance has room that has not been used yet.
        if !header.is_valid() {
            if first.size != block_size {
                break;
            }
            at += u64::from(block_size);
            continue;
        }
        if header.flags & block_flag::COMPRESSED != 0 && first.state != etl::XPRESS {
            return Err(error::NOT_SUPPORTED);
        }
        if header.size > LARGEST_BLOCK || header.used() > LARGEST_BLOCK {
            return Err(error::INVALID_DATA);
        }
        if header.used() as usize > HEADER {
            let mut events = [0; 64];
            let end = count.min(header.size as usize);
            let count = match header.flags & block_flag::COMPRESSED {
                0 => {
                    let events = &mut events[..end - HEADER];
                    events.copy_from_slice(&start[HEADER..end]);
                    events.len()
                }
                // What does not fit is only what comes later.
                _ => etl::expand_start(&start[HEADER..end], &mut events),
            };
            let time = match etl::first_time(&events[..count]) {
                Some(time) => time_in(&facts, time),
                None => delivered_at(&facts, &header),
            };
            places.push(Place {
                time,
                number: header.number,
                at,
            });
        }
        at += u64::from(header.size);
    }
    // To take them from the end.
    places.sort_by_key(|place| core::cmp::Reverse((place.time, place.number)));
    Ok((places, facts, texts.to_vec()))
}

fn open_session(name: &[u16]) -> Result<Start, u32> {
    let (mut handle, mut facts) = (0_u64, Live::default());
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
    let units = name.iter().chain(&[0, 0]);
    let texts = units.flat_map(|unit| unit.to_le_bytes()).collect();
    Ok((Source::Session(handle), facts, texts))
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
    let (source, facts, texts) = match answer {
        Ok(answer) => answer,
        Err(error) => {
            fail(error);
            return u64::MAX;
        }
    };
    log.header = facts.header;
    (log.header.name, log.header.file) = (0, 0);
    log.block_size = facts.header.block_size;
    let units = texts
        .chunks_exact(2)
        .map(|two| u16::from_le_bytes([two[0], two[1]]));
    let of_kernel = comun::trace::KERNEL_LOGGER.encode_utf16();
    log.is_kernel = units.take_while(|&unit| unit != 0).eq(of_kernel).into();
    log.blocks_read = 0;
    let opened = Opened {
        source,
        log: *log,
        facts,
        texts,
        blocks: Vec::new(),
        is_whole: false,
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
    /// Reads another block. False if there are no more.
    fn load(&mut self, trace: &Trace) -> Result<bool, u32> {
        if self.has_ended || trace.is_closed.load(SeqCst) {
            return Ok(false);
        }
        let block = match &mut self.source {
            Source::File(handle, places) => {
                let Some(place) = places.pop() else {
                    self.has_ended = true;
                    return Ok(false);
                };
                read_block(*handle, place.at)?
            }
            Source::Session(handle) => loop {
                let mut bytes = vec![0; self.facts.header.block_size as usize];
                // From time to time, it is seen whether it has been closed.
                let wait = -2_000_000_i64;
                // SAFETY: there is as much room as it is told.
                let status = unsafe {
                    let (to, until) = (bytes.as_mut_ptr() as u64, address(&wait));
                    let size = bytes.len() as u64;
                    NtTrace(operation::READ, *handle, to, size, until, 0)
                };
                match status {
                    Status::SUCCESS => {
                        let header = BlockHeader::read(&bytes).ok_or(error::INVALID_DATA)?;
                        self.is_whole = header.flags & block_flag::FLUSH_MARKER != 0;
                        break Block {
                            header,
                            bytes,
                            next: HEADER,
                            time: i64::MIN,
                        };
                    }
                    Status::TIMEOUT if !trace.is_closed.load(SeqCst) => {}
                    Status::TIMEOUT | Status::NO_MORE_ENTRIES => {
                        self.has_ended = true;
                        return Ok(false);
                    }
                    other => return Err(error_of(other)),
                }
            },
        };
        self.blocks.push(block);
        Ok(true)
    }

    /// Whether there can be, in what has not been read yet, something from before that time.
    fn has_before(&self, time: Option<i64>) -> bool {
        match &self.source {
            Source::File(_, places) => places
                .last()
                .is_some_and(|place| time.is_none_or(|time| place.time <= time)),
            Source::Session(_) => !self.is_whole,
        }
    }

    /// When the next event of a block was. False if it has no more.
    fn look(&mut self, index: usize) -> Result<bool, Stop> {
        let facts = self.facts;
        let block = &mut self.blocks[index];
        match block.events().and_then(Found::read) {
            None => Ok(false),
            Some(Err(_)) => Err(Stop::Error(error::INVALID_DATA)),
            Some(Ok(found)) => {
                if found.has_time {
                    block.time = time_in(&facts, found.header.time);
                } else if block.time == i64::MIN {
                    // It is the only thing that is known.
                    block.time = delivered_at(&facts, &block.header);
                }
                Ok(true)
            }
        }
    }

    /// When the next event was, in the time of the system, and the block that has it. Reads until
    /// there is one.
    fn peek(&mut self, trace: &Trace) -> Result<Option<(i64, usize)>, Stop> {
        loop {
            let times = self.blocks.iter().enumerate();
            let first = times.map(|(index, one)| (one.time, index)).min();
            if first.is_some() && !self.has_before(first.map(|one| one.0)) {
                return Ok(first);
            }
            if !self.load(trace).map_err(Stop::Error)? {
                return Ok(first);
            }
            let last = self.blocks.len() - 1;
            if !self.look(last)? {
                self.finish_block(last)?;
            }
        }
    }

    /// Tells the program that a block has been read.
    fn finish_block(&mut self, index: usize) -> Result<(), Stop> {
        let block = self.blocks.remove(index);
        self.log.blocks_read += 1;
        self.log.filled = block.header.used();
        // The processors deliver theirs at once, and the next ones are of another time.
        self.is_whole &= !self.blocks.is_empty();
        self.log.lost_events = self.facts.header.lost_events;
        let Some(callback) = self.log.block_callback else {
            return Ok(());
        };
        match callback(&mut self.log) {
            0 => Err(Stop::Cancelled),
            _ => Ok(()),
        }
    }

    /// Gives the program the event that `peek` has found, if it is one of those it wants.
    fn deliver(&mut self, index: usize, is_wanted: bool) -> Result<(), Stop> {
        let wrong = || Stop::Error(error::INVALID_DATA);
        let block = &mut self.blocks[index];
        let bytes = core::mem::take(&mut block.bytes);
        let (start, end) = (block.next, block.header.used() as usize);
        let found = bytes.get(start..end).and_then(Found::read);
        let found = found.ok_or_else(wrong)?.map_err(|_| wrong())?;
        block.next += found.size;
        let (time, place) = (block.time, (block.header.processor(), block.header.session));
        if is_wanted {
            let mut header = found.header;
            // One that does not say when it was does not say it here either.
            if self.log.mode & RAW_TIME == 0 && found.has_time {
                header.time = time;
            }
            let count = found.extras().count();
            let extras = found.extras().enumerate().map(|(at, (kind, data))| Extra {
                unused: 0,
                kind,
                is_followed: (at + 1 != count).into(),
                size: data.len() as u16,
                at: data.as_ptr(),
            });
            let extras: Vec<_> = extras.collect();
            self.call(&header, place, &extras, found.data);
        }
        self.blocks[index].bytes = bytes;
        if !self.look(index)? {
            self.finish_block(index)?;
        }
        Ok(())
    }

    /// Gives it, with the processor and the session that it is of.
    fn call(
        &mut self,
        header: &EventHeader,
        (processor, session): (u16, u16),
        extras: &[Extra],
        data: &[u8],
    ) {
        self.log.time = header.time;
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
        if let Some(instance) = extras.iter().find(|one| one.kind == INSTANCE_INFO) {
            // SAFETY: it has been checked that it is inside.
            let data = unsafe { core::slice::from_raw_parts(instance.at, instance.size.into()) };
            if let Some((numbers, class)) = data.split_first_chunk::<8>() {
                let [a, b, c, d, rest @ ..] = *numbers;
                event.instance = u32::from_le_bytes([a, b, c, d]);
                event.parent = u32::from_le_bytes(rest);
                event.parent_guid = class.try_into().unwrap_or_default();
            }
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
    fn start(&mut self) -> Result<(), Stop> {
        /// `EventTraceGuid`: 68fdd900-4a3e-11d1-84f4-0000f80464e3.
        const EVENT_TRACE: Guid = [
            0x00, 0xD9, 0xFD, 0x68, 0x3E, 0x4A, 0xD1, 0x11, 0x84, 0xF4, 0x00, 0x00, 0xF8, 0x04,
            0x64, 0xE3,
        ];
        if core::mem::replace(&mut self.has_started, true) {
            return Ok(());
        }
        let own = &self.log.header;
        let data = [etl::bytes_of(own), &self.texts].concat();
        let header = EventHeader {
            size: size_of::<EventHeader>() as u16,
            flags: header_flag::CLASSIC | header_flag::IS_64_BIT,
            time: self.facts.header.started,
            provider: EVENT_TRACE,
            version: 2,
            ..EventHeader::default()
        };
        self.call(&header, (0, 0), &[], &data);
        // Windows writes others behind it, in the same block.
        if let Source::File(file, _) = self.source {
            let mut block = read_block(file, 0).map_err(Stop::Error)?;
            let first = block.events().and_then(Found::read);
            let first = first.and_then(Result::ok).map_or(0, |found| found.size);
            block.next += first;
            self.blocks.push(block);
            if !self.look(0)? {
                self.finish_block(0)?;
            }
        }
        Ok(())
    }
}

/// Reads several at once, in the order in which things happened.
fn process(traces: &[Arc<Trace>], all: &mut [Opened], from: i64, to: i64) -> Result<(), Stop> {
    for one in all.iter_mut() {
        one.start()?;
    }
    loop {
        let mut first: Option<(i64, usize, usize)> = None;
        for (index, (one, trace)) in all.iter_mut().zip(traces).enumerate() {
            if let Some((time, block)) = one.peek(trace)? {
                first = match first {
                    Some(first) if first.0 <= time => Some(first),
                    _ => Some((time, index, block)),
                };
            }
        }
        let Some((time, index, block)) = first else {
            return Ok(());
        };
        if traces[index].is_closed.load(SeqCst) {
            return Ok(());
        }
        all[index].deliver(block, (from..=to).contains(&time))?;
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
