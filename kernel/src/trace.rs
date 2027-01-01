//! Traces (ETW): the sessions that collect events, the programs that emit them and those that read
//! them while they arrive. What there is in a file is in `comun::etl`, and what the kernel says of
//! itself, in `system`.

pub mod system;

use crate::arch::processor;
use crate::fs::{self, OpenFile, OpenOptions};
use crate::names::Extra;
use crate::process::{Process, UserThread};
use crate::scheduler::{self, WaitFor};
use crate::sync::Mutex;
use crate::wait::{self, Event, Waitable};
use crate::{security, shared_page, time};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::etl::{self, BlockHeader, Live, LogHeader, New, Zone, block_flag, block_kind, message};
use comun::nt::{Status, file, integrity};
use comun::trace::{
    Enable, EventHeader, Guid, Notice, Settings, State, clock, control, extra, header_flag,
    is_wanted, mode, property,
};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

type Result<T = ()> = core::result::Result<T, Status>;

/// As in Windows.
const MOST_SESSIONS: usize = 64;
/// And of those that receive what the kernel does.
const MOST_SYSTEMS: usize = 8;
/// Of the blocks of a session that wait to be written or read.
const MOST_MEMORY: u32 = 8 << 20;
const BLOCK_SIZES: [u32; 2] = [4 << 10, 1 << 20];
const USUAL_BLOCK: u32 = 64 << 10;
/// Of the name of a session and of that of its file, in the header.
const MOST_IN_HEADER: usize = 512;
/// How often the clock of the system advances in Windows, in units of 100 ns.
const TICK: u32 = 156_250;

/// Who wants the events of a provider, and which ones.
struct Wanted {
    provider: Guid,
    state: State,
    processes: Vec<u32>,
    events: Vec<u16>,
    events_in: bool,
}

struct Session {
    name: String,
    file_name: String,
    settings: Settings,
    wanted: Vec<Wanted>,
    /// Those that are being filled, one for each processor, with room for their header.
    blocks: BTreeMap<u16, Vec<u8>>,
    next: u32,
    /// Whether it has lost events that no block has told yet.
    has_lost: bool,
    /// Of the last message, with `LOCAL_SEQUENCE`.
    sequence: u32,
    /// With `BUFFERING`, the last ones, which are only written if they are asked for.
    waiting: VecDeque<Arc<Vec<u8>>>,
    /// Until someone reads them.
    unread: VecDeque<Arc<Vec<u8>>>,
    readers: Vec<Arc<Queue>>,
    output: Option<Arc<Output>>,
    /// When what there is has to be delivered, even if the block is not full.
    flush_at: u64,
    header: Live,
    /// It receives what the kernel does, and not what the programs say.
    is_system: bool,
    is_closing: bool,
}

/// What a reader has to read.
struct Queue {
    blocks: Mutex<VecDeque<Arc<Vec<u8>>>>,
    has_ended: AtomicBool,
    /// On while there is something to read, or once it has ended.
    event: Arc<Event>,
}

/// The file of a session. Whoever has it open is the only one that writes.
struct Output {
    place: Mutex<Place>,
}

struct Place {
    file: Option<OpenFile>,
    /// How many blocks it has, without that of the header, and the number of the first one.
    blocks: u32,
    first: u32,
    /// With `NEW_FILE`, which one it is.
    which: u32,
}

struct All {
    sessions: BTreeMap<u32, Session>,
    providers: Vec<Weak<Provider>>,
}

static ALL: Mutex<All> = Mutex::new(All {
    sessions: BTreeMap::new(),
    providers: Vec::new(),
});

/// How many times what is listened to has changed. Programs see it in the shared page.
static GENERATION: AtomicU32 = AtomicU32::new(0);
/// How many blocks have been filled, which wakes the thread that writes them.
static FILLED: AtomicU32 = AtomicU32::new(0);
static IS_WRITING: AtomicBool = AtomicBool::new(false);

fn changed() {
    shared_page::set_trace_generation(GENERATION.fetch_add(1, SeqCst) + 1);
}

// --- Sessions ---

/// The header of a block, which it receives when it is delivered.
const HEADER: usize = size_of::<BlockHeader>();

impl Session {
    fn has(&self, mode: u32) -> bool {
        self.settings.mode & mode != 0
    }

    /// Whether what it collects goes to a file as it arrives.
    fn is_written(&self) -> bool {
        self.output.is_some() && !self.has(mode::BUFFERING)
    }

    fn now(&self) -> i64 {
        match self.settings.clock {
            clock::SYSTEM_TIME => time::now(),
            _ => time::uptime(),
        }
    }

    /// Delivers the blocks that are being filled. Fails if there are too many waiting.
    fn deliver(&mut self) -> Result {
        let used: Vec<u16> = self.blocks.keys().copied().collect();
        let most = self.settings.most as usize;
        if self.is_written() && self.waiting.len() + used.len() > most.max(used.len()) {
            return Err(Status::NO_MEMORY);
        }
        for (index, processor) in used.iter().enumerate() {
            let flags = match index + 1 == used.len() {
                true => block_flag::FLUSH_MARKER,
                false => 0,
            };
            self.deliver_one(*processor, flags)?;
        }
        Ok(())
    }

    /// Delivers that of a processor.
    fn deliver_one(&mut self, processor: u16, flags: u16) -> Result {
        let most = self.settings.most as usize;
        if self.is_written() && self.waiting.len() >= most {
            return Err(Status::NO_MEMORY);
        }
        let Some(mut block) = self.blocks.remove(&processor) else {
            return Ok(());
        };
        let has_lost = core::mem::take(&mut self.has_lost);
        let used = block.len() as u32;
        let header = BlockHeader {
            size: self.settings.block_size,
            saved: used,
            current: used,
            time: self.now(),
            number: self.next.into(),
            processor,
            session: self.settings.id as u16,
            state: etl::XPRESS,
            filled: used,
            flags: flags
                | block_flag::PROCESSOR_INDEX
                | if has_lost { block_flag::EVENTS_LOST } else { 0 },
            kind: block_kind::GENERIC,
            ..BlockHeader::default()
        };
        block[..HEADER].copy_from_slice(etl::bytes_of(&header));
        self.next += 1;
        let block = Arc::new(block);
        if self.has(mode::REAL_TIME) {
            let mut lost = 0;
            for reader in &self.readers {
                let mut blocks = reader.blocks.lock();
                if blocks.len() >= most {
                    blocks.pop_front();
                    lost += 1;
                }
                blocks.push_back(block.clone());
                reader.event.set(true);
            }
            if self.readers.is_empty() {
                if self.unread.len() >= most {
                    self.unread.pop_front();
                    lost += 1;
                }
                self.unread.push_back(block.clone());
            }
            self.settings.lost_real_time += lost;
        }
        if self.has(mode::BUFFERING) && self.waiting.len() >= most {
            self.waiting.pop_front();
        }
        if self.has(mode::BUFFERING) || self.output.is_some() {
            self.waiting.push_back(block);
        }
        FILLED.fetch_add(1, SeqCst);
        Ok(())
    }

    /// Keeps an event. Those of the kernel say how with `hook`.
    fn put(&mut self, event: &Emitted, properties: u32, hook: Option<u16>) -> Result {
        let answer = self.try_put(event, properties, hook);
        if answer.is_err() {
            self.settings.lost_events += 1;
            self.has_lost = true;
        }
        answer
    }

    fn try_put(&mut self, event: &Emitted, properties: u32, hook: Option<u16>) -> Result {
        /// Of all the sessions with `GLOBAL_SEQUENCE`.
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let is_kept = |kind: u16| match kind {
            extra::SID => properties & property::SID != 0,
            extra::TERMINAL_SESSION => properties & property::TERMINAL_SESSION != 0,
            extra::STACK => properties & property::STACK != 0,
            _ => true,
        };
        let mut header = event.header;
        if header.time == 0 {
            header.time = self.now();
        }
        let mut sequence = 0;
        if header.flags & header_flag::MESSAGE != 0 && header.property & message::SEQUENCE != 0 {
            if self.has(mode::GLOBAL_SEQUENCE) {
                sequence = SEQUENCE.fetch_add(1, SeqCst) + 1;
            } else if self.has(mode::LOCAL_SEQUENCE) {
                self.sequence += 1;
                sequence = self.sequence;
            } else {
                header.property &= !message::SEQUENCE;
            }
        }
        let extras = event.extras.iter().filter(|(kind, _)| is_kept(*kind));
        let new = New {
            header: &header,
            extras: extras.map(|(kind, data)| (*kind, &data[..])),
            data: event.data,
            hook,
            sequence,
        };
        let size = new.size();
        let room = self.settings.block_size as usize;
        if size > u16::MAX.into() || HEADER + size.next_multiple_of(8) > room {
            return Err(Status::BUFFER_OVERFLOW);
        }
        let processor = match self.has(mode::NO_PER_PROCESSOR) {
            true => 0,
            false => event.processor % processor::count() as u16,
        };
        let is_full = |block: &Vec<u8>| block.len() + size.next_multiple_of(8) > room;
        if self.blocks.get(&processor).is_some_and(is_full) {
            // Whoever reads them while they arrive needs all of them, to put them in order.
            match self.has(mode::REAL_TIME) {
                true => self.deliver()?,
                false => self.deliver_one(processor, 0)?,
            }
        }
        if !self.blocks.contains_key(&processor) {
            let mut block = Vec::new();
            let result = block.try_reserve_exact(room);
            result.map_err(|_| Status::NO_MEMORY)?;
            block.resize(HEADER, 0);
            self.blocks.insert(processor, block);
        }
        if let Some(block) = self.blocks.get_mut(&processor) {
            new.write(|piece| block.extend_from_slice(piece));
            block.resize(block.len().next_multiple_of(8), 0);
        }
        Ok(())
    }

    fn facts(&self) -> Settings {
        let mut facts = self.settings;
        let kept = (self.waiting.len().max(self.unread.len()) + self.blocks.len()) as u32;
        facts.blocks = kept.max(facts.least);
        facts.free_blocks = facts.blocks - kept;
        facts
    }

    /// That of the file, or that of whoever reads it.
    fn file_header(&self, ended: i64) -> Live {
        let facts = &self.settings;
        let header = LogHeader {
            mode: facts.mode,
            ended,
            // It is one of them too.
            blocks: facts.written_blocks + 1,
            lost_events: facts.lost_events,
            lost_blocks: facts.lost_blocks,
            ..self.header.header
        };
        Live {
            header,
            ..self.header
        }
    }

    fn flush_ticks(&self) -> Option<u64> {
        let timer = self.settings.flush_timer as u64;
        match (timer, self.has(mode::MS_FLUSH_TIMER)) {
            // Whoever reads them does not wait for more than a second.
            (0, _) => self.has(mode::REAL_TIME).then_some(1000),
            (timer, true) => Some(timer.max(100)),
            (timer, false) => Some(timer * 1000),
        }
    }

    fn set_next_flush(&mut self) {
        self.flush_at = self.flush_ticks().map_or(u64::MAX, scheduler::deadline);
    }
}

fn is_same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl All {
    fn find(&self, id: u32, name: &str) -> Result<u32> {
        let found = match id {
            0 => self
                .sessions
                .iter()
                .find(|(_, one)| is_same(&one.name, name))
                .map(|(&id, _)| id),
            id => self.sessions.contains_key(&id).then_some(id),
        };
        found.ok_or(Status::WMI_INSTANCE_NOT_FOUND)
    }

    /// What a provider has to say, for all the sessions.
    fn state_of(&self, provider: Guid) -> State {
        let mut all = State::default();
        for (&id, session) in &self.sessions {
            let own = session.wanted.iter().find(|one| one.provider == provider);
            let Some(Wanted { state, .. }) = own else {
                continue;
            };
            if all.is_on == 0 {
                all = State {
                    session: id,
                    ..*state
                };
                continue;
            }
            // Zero is everything.
            all.level = match (all.level, state.level) {
                (0, _) | (_, 0) => 0,
                (a, b) => a.max(b),
            };
            all.any = match (all.any, state.any) {
                (0, _) | (_, 0) => 0,
                (a, b) => a | b,
            };
            all.all &= state.all;
            let ignored = all.properties & state.properties & property::IGNORE_KEYWORD_0;
            all.properties = (all.properties | state.properties) & !property::IGNORE_KEYWORD_0;
            all.properties |= ignored;
        }
        all
    }

    fn providers_of(&self, provider: Guid) -> Vec<Arc<Provider>> {
        let all = self.providers.iter().filter_map(Weak::upgrade);
        all.filter(|one| one.guid == provider).collect()
    }
}

/// Starts one. Its settings receive what is chosen in the end.
pub fn start(settings: &mut Settings, name: String, file_name: String, zone: Zone) -> Result {
    security::require(integrity::HIGH)?;
    let has = |mode: u32| settings.mode & mode != 0;
    if has(mode::PRIVATE | mode::PRIVATE_IN_PROCESS | mode::COMPRESSED) {
        return Err(Status::NOT_SUPPORTED);
    }
    let is_system = system::check(settings, &name)?;
    if is_same(&name, comun::trace::KERNEL_LOGGER) {
        settings.guid = comun::trace::SYSTEM_CONTROL;
    }
    let has_file = !file_name.is_empty();
    let is_limited = has(mode::CIRCULAR | mode::NEW_FILE | mode::PREALLOCATE);
    let is_wrong = name.is_empty()
        || !has_file && !has(mode::REAL_TIME | mode::BUFFERING)
        || has(mode::CIRCULAR) && has(mode::SEQUENTIAL | mode::APPEND | mode::NEW_FILE)
        || has(mode::APPEND) && has(mode::REAL_TIME | mode::NEW_FILE | mode::PREALLOCATE)
        || has(mode::BUFFERING) && has(mode::REAL_TIME)
        || is_limited && settings.max_file == 0
        || has(mode::NEW_FILE) && !file_name.contains("%d");
    if is_wrong {
        return Err(Status::INVALID_PARAMETER);
    }
    settings.block_size = match settings.block_size {
        0 => USUAL_BLOCK,
        size => size
            .clamp(BLOCK_SIZES[0], BLOCK_SIZES[1])
            .next_multiple_of(BLOCK_SIZES[0]),
    };
    let processors = processor::count() as u32;
    settings.least = settings.least.max(2 * processors);
    // All the processors have to be able to deliver theirs at once.
    let limit = (MOST_MEMORY / settings.block_size).max(2 * processors);
    settings.least = settings.least.min(limit);
    settings.most = settings.most.max(settings.least + 20).min(limit);
    if settings.clock != clock::SYSTEM_TIME {
        settings.clock = clock::COUNTER;
    }
    if settings.guid == Guid::default() {
        comun::random::fill(&mut settings.guid);
    }
    settings.started = time::now();
    let [major, minor, build] = comun::nt::WINDOWS_VERSION;
    let mut header = Live {
        header: LogHeader {
            block_size: settings.block_size,
            // The last two are those of the format.
            version: [major as u8, minor as u8, 1, 5],
            build,
            processors,
            tick: TICK,
            max_file: settings.max_file,
            mode: settings.mode,
            start_blocks: 1,
            pointer_size: 8,
            zone,
            booted: time::boot_time(),
            frequency: time::UNITS_PER_SECOND,
            started: settings.started,
            clock: settings.clock,
            ..LogHeader::default()
        },
        counter: match settings.clock {
            clock::SYSTEM_TIME => settings.started,
            _ => time::uptime(),
        },
    };
    // It is looked at again later: opening a file takes a while.
    let is_taken = |all: &All| all.find(0, &name).is_ok();
    if is_taken(&ALL.lock()) {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    let mut first = 0;
    let output = match has_file {
        true => {
            let mut place = Place {
                file: None,
                blocks: 0,
                first: 0,
                which: 1,
            };
            first = place.open(settings, &file_name, &mut header)?;
            Some(Arc::new(Output {
                place: Mutex::new(place),
            }))
        }
        false => None,
    };
    let output_for_header = output.clone();
    {
        let mut all = ALL.lock();
        if is_taken(&all) {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        let mut free = 1..=MOST_SESSIONS as u32;
        let id = free.find(|id| !all.sessions.contains_key(id));
        let systems = all.sessions.values().filter(|one| one.is_system).count();
        if is_system && systems >= MOST_SYSTEMS {
            return Err(Status::INSUFFICIENT_RESOURCES);
        }
        settings.id = id.ok_or(Status::INSUFFICIENT_RESOURCES)?;
        let mut session = Session {
            name,
            file_name,
            settings: *settings,
            wanted: Vec::new(),
            blocks: BTreeMap::new(),
            next: first + 1,
            has_lost: false,
            sequence: 0,
            waiting: VecDeque::new(),
            unread: VecDeque::new(),
            readers: Vec::new(),
            output,
            flush_at: 0,
            header,
            is_system,
            is_closing: false,
        };
        session.set_next_flush();
        all.sessions.insert(settings.id, session);
    }
    if let Some(output) = output_for_header {
        output.place.lock().write_header(settings.id, 0);
    }
    start_writing()?;
    if is_system {
        system::begin(settings.id).inspect_err(|_| {
            _ = stop(settings.id);
        })?;
    }
    Ok(())
}

impl Place {
    /// Opens the file, and gives the number of the block that follows those that it has.
    fn open(&mut self, settings: &Settings, name: &str, header: &mut Live) -> Result<u32> {
        let is_added = settings.mode & mode::APPEND != 0;
        let options = OpenOptions {
            access: file::GENERIC_WRITE | file::GENERIC_READ,
            share: file::SHARE_READ,
            disposition: match is_added {
                true => file::OPEN_IF,
                false => file::OVERWRITE_IF,
            },
            options: file::NON_DIRECTORY_FILE,
            attributes: 0,
        };
        let name = name.replace("%d", &alloc::format!("{}", self.which));
        let (opened, _) = fs::open(&name, &options)?;
        self.blocks = 0;
        self.first = 0;
        let size = opened.entry()?.size;
        if is_added && size != 0 {
            let mut first = alloc::vec![0_u8; settings.block_size as usize];
            let read = opened.read(0, &mut first)?;
            let block = BlockHeader::read(&first[..read]).ok_or(Status::INVALID_PARAMETER)?;
            let old = Live::read(&first[..read]);
            let (old, _) = old.ok_or(Status::INVALID_PARAMETER)?;
            let (before, new) = (&old.header, &header.header);
            // What is added has to be read in the same way.
            if block.size != settings.block_size
                || before.block_size != settings.block_size
                || before.pointer_size != new.pointer_size
                || before.mode & mode::COMPRESSED != 0
                || (before.clock, before.frequency) != (new.clock, new.frequency)
                || before.booted != new.booted && settings.clock == clock::COUNTER
            {
                return Err(Status::INVALID_PARAMETER);
            }
            self.blocks = (size / u64::from(settings.block_size)).saturating_sub(1) as u32;
            header.header.started = old.header.started;
            header.counter = old.counter;
        }
        if settings.mode & mode::PREALLOCATE != 0 {
            opened.set_size(largest_file(settings).unwrap_or(0))?;
        }
        self.file = Some(opened);
        Ok(self.blocks)
    }

    fn write(&mut self, at: u32, block_size: u32, data: &[u8]) -> Result {
        let file = self.file.as_ref().ok_or(Status::NO_SUCH_FILE)?;
        file.write(Some(u64::from(at) * u64::from(block_size)), data)?;
        Ok(())
    }

    /// Writes how the session is going. Without room for it, the file has what it had.
    fn write_header(&mut self, session: u32, ended: i64) {
        let block = {
            let all = ALL.lock();
            let Some(session) = all.sessions.get(&session) else {
                return;
            };
            header_block(session, ended)
        };
        _ = self.write(0, block.len() as u32, &block);
    }

    /// Nothing else is going to be written in it. What was taken in advance is given back.
    fn finish(&mut self, id: u32, settings: &Settings) {
        self.write_header(id, time::now());
        if settings.mode & mode::PREALLOCATE != 0
            && let Some(file) = &self.file
        {
            let blocks = most_blocks(settings).map_or(self.blocks, |most| most.min(self.blocks));
            let size = u64::from(blocks + 1) * u64::from(settings.block_size);
            // If it cannot be, it stays with room that has nothing.
            _ = file.set_size(size);
        }
    }
}

/// How many blocks of events fit in its file, if it has a limit.
fn most_blocks(settings: &Settings) -> Option<u32> {
    let limit = largest_file(settings)?;
    let blocks = limit / u64::from(settings.block_size);
    Some(blocks.saturating_sub(1).max(1) as u32)
}

fn header_block(session: &Session, ended: i64) -> Vec<u8> {
    let size = session.settings.block_size as usize;
    let mut block = Vec::with_capacity(size);
    block.resize(HEADER, 0);
    let mut texts = Vec::new();
    for text in [&session.name, &session.file_name] {
        // Together they always fit in the smallest block.
        let units = text.encode_utf16().take(MOST_IN_HEADER).chain([0]);
        texts.extend(units.flat_map(u16::to_le_bytes));
    }
    etl::write_first(&session.file_header(ended), texts.len(), |piece| {
        block.extend_from_slice(piece);
    });
    block.extend_from_slice(&texts);
    block.resize(block.len().next_multiple_of(8), 0);
    let used = block.len() as u32;
    let header = BlockHeader {
        size: size as u32,
        saved: used,
        current: used,
        session: session.settings.id as u16,
        state: etl::XPRESS,
        filled: used,
        flags: block_flag::FLUSH_MARKER | block_flag::PROCESSOR_INDEX,
        kind: block_kind::HEADER,
        ..BlockHeader::default()
    };
    block[..HEADER].copy_from_slice(etl::bytes_of(&header));
    block.resize(size, etl::FILLER);
    block
}

/// How much its file can take, if it has a limit.
fn largest_file(settings: &Settings) -> Option<u64> {
    let unit = match settings.mode & mode::USE_KBYTES != 0 {
        true => 1 << 10,
        false => 1 << 20,
    };
    (settings.max_file != 0).then(|| u64::from(settings.max_file) * unit)
}

/// Writes the blocks that a session has waiting.
fn write_waiting(id: u32) {
    let output = {
        let all = ALL.lock();
        let output = all.sessions.get(&id).and_then(|one| one.output.clone());
        match output {
            Some(output) => output,
            None => return,
        }
    };
    let mut is_full = false;
    {
        let mut place = output.place.lock();
        loop {
            let (block, settings, name) = {
                let mut all = ALL.lock();
                let Some(session) = all.sessions.get_mut(&id) else {
                    return;
                };
                let Some(block) = session.waiting.pop_front() else {
                    break;
                };
                (block, session.settings, session.file_name.clone())
            };
            let size = settings.block_size;
            let most = most_blocks(&settings);
            let has = |mode: u32| settings.mode & mode != 0;
            let mut at = place.blocks;
            if most.is_some_and(|most| at >= most) {
                if has(mode::CIRCULAR) {
                    at %= most.unwrap_or(1);
                } else if has(mode::NEW_FILE) {
                    place.finish(id, &settings);
                    if !open_next(&mut place, id, &settings, &name) {
                        is_full = true;
                        break;
                    }
                    at = 0;
                } else {
                    is_full = true;
                    break;
                }
            }
            // Whole, so that each one is where it is expected.
            let mut whole = Vec::with_capacity(size as usize);
            whole.extend_from_slice(&block);
            whole.resize(size as usize, etl::FILLER);
            let is_written = place.write(at + 1, size, &whole).is_ok();
            place.blocks += 1;
            if let Some(session) = ALL.lock().sessions.get_mut(&id) {
                match is_written {
                    true => session.settings.written_blocks += 1,
                    false => session.settings.lost_blocks += 1,
                }
            }
        }
    }
    if is_full {
        // As in Windows: there is no more room, and it ends.
        if let Some(session) = ALL.lock().sessions.get_mut(&id) {
            session.waiting.clear();
        }
        _ = stop(id);
    }
}

fn open_next(place: &mut Place, id: u32, settings: &Settings, name: &str) -> bool {
    let mut header = match ALL.lock().sessions.get(&id) {
        Some(session) => session.header,
        None => return false,
    };
    place.which += 1;
    if place.open(settings, name, &mut header).is_err() {
        return false;
    }
    place.write_header(id, 0);
    true
}

/// Delivers what a session has, even if its block is not full, and writes it.
fn flush(id: u32) {
    // If there is no room, there is once what was waiting has been written.
    for _ in 0..2 {
        let (is_delivered, is_written) = {
            let mut all = ALL.lock();
            let Some(session) = all.sessions.get_mut(&id) else {
                return;
            };
            session.set_next_flush();
            (session.deliver().is_ok(), session.is_written())
        };
        if is_written {
            write_waiting(id);
        }
        if is_delivered {
            return;
        }
    }
}

/// The thread that writes the files, and that delivers what has been waiting for too long. It is
/// created the first time.
fn start_writing() -> Result {
    if IS_WRITING.swap(true, SeqCst) {
        scheduler::wake(FILLED.as_ptr() as usize);
        return Ok(());
    }
    let started = scheduler::spawn("trazas", scheduler::NORMAL, || {
        let mut seen = 0;
        loop {
            let next = {
                let all = ALL.lock();
                let times = all.sessions.values().map(|one| one.flush_at);
                times.min().filter(|&next| next != u64::MAX)
            };
            scheduler::block(WaitFor::Key(FILLED.as_ptr() as usize), next, || {
                FILLED.load(SeqCst) == seen && next.is_none_or(|next| scheduler::ticks() < next)
            });
            seen = FILLED.load(SeqCst);
            let now = scheduler::ticks();
            let todo: Vec<(u32, bool)> = {
                let all = ALL.lock();
                let all = all.sessions.iter();
                all.map(|(&id, one)| (id, one.flush_at <= now)).collect()
            };
            for (id, is_late) in todo {
                if is_late {
                    flush(id);
                } else if ALL
                    .lock()
                    .sessions
                    .get(&id)
                    .is_some_and(Session::is_written)
                {
                    write_waiting(id);
                }
            }
        }
    });
    if started.is_err() {
        IS_WRITING.store(false, SeqCst);
        return Err(Status::NO_MEMORY);
    }
    Ok(())
}

/// Ends it, with everything that it had written. Gives how it was.
fn stop(id: u32) -> Result<(Settings, String, String)> {
    if is_system(id) {
        system::end(id);
    }
    if let Some(session) = ALL.lock().sessions.get_mut(&id) {
        // Nothing else enters.
        session
            .wanted
            .iter_mut()
            .for_each(|one| one.state.is_on = 0);
    }
    flush(id);
    let (output, settings) = {
        let all = ALL.lock();
        let session = all.sessions.get(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        (session.output.clone(), session.settings)
    };
    if let Some(output) = output {
        output.place.lock().finish(id, &settings);
    }
    let session = {
        let mut all = ALL.lock();
        let session = all.sessions.remove(&id);
        session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?
    };
    for reader in &session.readers {
        reader.has_ended.store(true, SeqCst);
        reader.event.set(true);
    }
    changed();
    for one in &session.wanted {
        tell(one.provider, 0, None);
    }
    Ok((session.facts(), session.name, session.file_name))
}

fn is_system(id: u32) -> bool {
    let all = ALL.lock();
    all.sessions.get(&id).is_some_and(|one| one.is_system)
}

/// Ends all of them, when the machine is turned off.
pub fn finish() {
    let all: Vec<u32> = ALL.lock().sessions.keys().copied().collect();
    for id in all {
        _ = stop(id);
    }
}

/// Asks something of a session, and gives how it is and its texts.
pub fn control(
    what: u32,
    settings: &Settings,
    name: &str,
    file_name: String,
) -> Result<(Settings, String, String)> {
    security::require(integrity::HIGH)?;
    let id = ALL.lock().find(settings.id, name)?;
    if is_system(id) && what != control::STOP {
        system::collect();
    }
    match what {
        control::QUERY => {}
        control::STOP => return stop(id),
        control::FLUSH => flush_to(id, settings, &file_name)?,
        control::NEXT_FILE => next_file(id)?,
        control::UPDATE => update(id, settings, file_name)?,
        _ => return Err(Status::INVALID_PARAMETER),
    }
    let all = ALL.lock();
    let session = all.sessions.get(&id);
    let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
    Ok((
        session.facts(),
        session.name.clone(),
        session.file_name.clone(),
    ))
}

/// With `BUFFERING`, everything that it keeps goes to that file.
fn flush_to(id: u32, settings: &Settings, file_name: &str) -> Result {
    let (blocks, header, own) = {
        let mut all = ALL.lock();
        let session = all.sessions.get_mut(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        if !session.has(mode::BUFFERING) {
            drop(all);
            flush(id);
            return Ok(());
        }
        if file_name.is_empty() {
            return Err(Status::INVALID_PARAMETER);
        }
        _ = session.deliver();
        let blocks: Vec<_> = session.waiting.iter().cloned().collect();
        let before = core::mem::replace(&mut session.file_name, String::from(file_name));
        let written = core::mem::replace(&mut session.settings.written_blocks, blocks.len() as u32);
        let header = header_block(session, time::now());
        session.file_name = before;
        session.settings.written_blocks = written;
        (blocks, header, session.settings)
    };
    let mut place = Place {
        file: None,
        blocks: 0,
        first: 0,
        which: settings.id,
    };
    let own = Settings { mode: 0, ..own };
    place.open(&own, file_name, &mut Live::default())?;
    place.write(0, own.block_size, &header)?;
    for (index, block) in blocks.iter().enumerate() {
        let mut whole = block.to_vec();
        whole.resize(own.block_size as usize, etl::FILLER);
        place.write(index as u32 + 1, own.block_size, &whole)?;
    }
    Ok(())
}

fn next_file(id: u32) -> Result {
    flush(id);
    let (output, settings, name) = {
        let all = ALL.lock();
        let session = all.sessions.get(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        let output = session
            .output
            .clone()
            .filter(|_| session.has(mode::NEW_FILE));
        let output = output.ok_or(Status::INVALID_PARAMETER)?;
        (output, session.settings, session.file_name.clone())
    };
    let mut place = output.place.lock();
    place.finish(id, &settings);
    match open_next(&mut place, id, &settings, &name) {
        true => Ok(()),
        false => Err(Status::DISK_FULL),
    }
}

/// Only some things can change: the file, how many blocks there can be, how often what there is is
/// delivered, and whether it can be read while it arrives.
fn update(id: u32, new: &Settings, file_name: String) -> Result {
    let is_other = {
        let mut all = ALL.lock();
        let session = all.sessions.get_mut(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        if new.enable_flags != 0 && !session.is_system {
            return Err(Status::INVALID_PARAMETER);
        }
        if new.enable_flags & !comun::trace::source::ALL != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        // It is open, even if it is by the session itself.
        if !file_name.is_empty() && is_same(&file_name, &session.file_name) {
            return Err(Status::SHARING_VIOLATION);
        }
        if session.output.is_some() || new.mode & mode::REAL_TIME != 0 {
            let changed = mode::REAL_TIME;
            session.settings.mode = session.settings.mode & !changed | new.mode & changed;
        }
        if new.most != 0 {
            let processors = processor::count() as u32;
            let limit = (MOST_MEMORY / session.settings.block_size).max(2 * processors);
            session.settings.most = new.most.clamp(session.settings.least, limit);
        }
        if new.flush_timer != 0 {
            session.settings.flush_timer = new.flush_timer;
        }
        session.set_next_flush();
        !file_name.is_empty()
    };
    if new.enable_flags != 0 {
        system::change(id, new.enable_flags)?;
    }
    scheduler::wake(FILLED.as_ptr() as usize);
    if !is_other {
        return Ok(());
    }
    // What there was until now goes to the old one.
    flush(id);
    let (output, settings, mut header) = {
        let all = ALL.lock();
        let session = all.sessions.get(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        (session.output.clone(), session.settings, session.header)
    };
    let mut other = Place {
        file: None,
        blocks: 0,
        first: 0,
        which: 1,
    };
    let settings = Settings {
        mode: settings.mode & !mode::APPEND,
        ..settings
    };
    other.open(&settings, &file_name, &mut header)?;
    if let Some(output) = output {
        let mut place = output.place.lock();
        place.finish(id, &settings);
        *place = other;
        if let Some(session) = ALL.lock().sessions.get_mut(&id) {
            session.file_name = file_name;
        }
        place.write_header(id, 0);
        return Ok(());
    }
    let output = Arc::new(Output {
        place: Mutex::new(other),
    });
    if let Some(session) = ALL.lock().sessions.get_mut(&id) {
        session.file_name = file_name;
        session.output = Some(output.clone());
    }
    output.place.lock().write_header(id, 0);
    Ok(())
}

pub fn list() -> Vec<u32> {
    ALL.lock().sessions.keys().copied().collect()
}

// --- Providers ---

/// What a program has registered. It stops being so when it closes it.
pub struct Provider {
    guid: Guid,
    process: Weak<Process>,
    id: u32,
    routine: u64,
    cookie: u64,
    is_classic: bool,
    notices: Mutex<VecDeque<(Notice, Vec<u8>)>>,
    /// On while it has been told everything.
    told: Arc<Event>,
}

impl Extra for Provider {
    fn type_name(&self) -> &'static str {
        "EtwRegistration"
    }

    fn kind(&self) -> u32 {
        comun::nt::object::TRACE_PROVIDER
    }
}

pub fn register(process: &Arc<Process>, new: &comun::trace::Provider) -> Arc<Provider> {
    let provider = Arc::new(Provider {
        guid: new.guid,
        process: Arc::downgrade(process),
        id: process.id as u32,
        routine: new.routine,
        cookie: new.cookie,
        is_classic: new.is_classic != 0,
        notices: Mutex::new(VecDeque::new()),
        told: Arc::new(Event::new(true, true)),
    });
    let mut all = ALL.lock();
    all.providers.retain(|one| one.strong_count() > 0);
    all.providers.push(Arc::downgrade(&provider));
    let state = all.state_of(new.guid);
    if state.is_on != 0 {
        let notice = Notice {
            state,
            code: 1,
            ..Notice::default()
        };
        provider.add(notice, &[]);
    }
    provider
}

impl Provider {
    pub fn state(&self) -> State {
        ALL.lock().state_of(self.guid)
    }

    /// What it has not been told yet. Asking says that the one before has been dealt with.
    pub fn next_notice(&self) -> Option<(Notice, Vec<u8>)> {
        let mut notices = self.notices.lock();
        let next = notices.pop_front();
        self.told.set(next.is_none());
        next
    }

    fn add(&self, notice: Notice, data: &[u8]) {
        let mut notices = self.notices.lock();
        notices.push_back((notice, data.to_vec()));
        self.told.set(false);
    }

    fn forget(&self) {
        let mut notices = self.notices.lock();
        notices.clear();
        self.told.set(true);
    }
}

/// Tells the programs that have registered a provider that who listens to it has changed.
fn tell(guid: Guid, code: u32, filter: Option<(u32, &[u8])>) {
    const STACK: u64 = 256 << 10;
    let (providers, state) = {
        let all = ALL.lock();
        (all.providers_of(guid), all.state_of(guid))
    };
    for provider in providers {
        // One of the old ones only has a session.
        let code = match code {
            0 if state.is_on != 0 => 1,
            code => code,
        };
        let (filter_type, data) = filter.unwrap_or((0, &[]));
        let notice = Notice {
            state,
            code,
            filter_type,
            filter_size: data.len() as u32,
            unused: 0,
        };
        if provider.routine == 0 {
            continue;
        }
        let Some(process) = provider.process.upgrade().filter(|one| !one.is_finished()) else {
            continue;
        };
        provider.add(notice, data);
        if process
            .create_thread(provider.routine, provider.cookie, STACK, false)
            .is_err()
        {
            // It knows it from the shared page when it is going to emit something.
            provider.forget();
        }
    }
}

/// Waits until the programs that have registered it have dealt with what they have been told.
pub fn wait_told(thread: &Arc<UserThread>, guid: Guid, ms: u32) -> Result {
    let until = (ms != u32::MAX).then(|| scheduler::deadline(ms.into()));
    let providers = ALL.lock().providers_of(guid);
    for provider in providers {
        let events = [Waitable::Event(provider.told.clone())];
        loop {
            // Its process may end without saying anything.
            let is_gone = provider
                .process
                .upgrade()
                .is_none_or(|one| one.is_finished());
            if is_gone {
                break;
            }
            let next = scheduler::deadline(100);
            let next = until.map_or(next, |until| until.min(next));
            match wait::wait(thread, &events, false, false, Some(next)) {
                Status::SUCCESS => break,
                Status::TIMEOUT if until.is_none_or(|until| scheduler::ticks() < until) => {}
                other => return Err(other),
            }
        }
    }
    Ok(())
}

/// Turns a provider on or off for a session.
pub fn enable(
    id: u32,
    new: &Enable,
    processes: Vec<u32>,
    events: Vec<u16>,
    filter: &[u8],
) -> Result {
    const OFF: u32 = 0;
    const CAPTURE_STATE: u32 = 2;
    security::require(integrity::HIGH)?;
    if new.code > CAPTURE_STATE {
        return Err(Status::INVALID_PARAMETER);
    }
    let old = {
        let mut all = ALL.lock();
        let is_classic = |one: &Arc<Provider>| one.is_classic;
        let is_old = new.is_classic != 0 && all.providers_of(new.provider).iter().any(is_classic);
        let session = all.sessions.get_mut(&id);
        let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
        // The events of programs are not for it.
        if session.is_system {
            return Err(Status::ACCESS_DENIED);
        }
        let index = session
            .wanted
            .iter()
            .position(|one| one.provider == new.provider);
        if let Some(index) = index.filter(|_| new.code != CAPTURE_STATE) {
            session.wanted.remove(index);
        }
        if new.code == 1 {
            session.wanted.push(Wanted {
                provider: new.provider,
                state: State {
                    is_on: 1,
                    level: new.level,
                    any: new.any,
                    all: new.all,
                    properties: new.properties,
                    session: id,
                },
                processes,
                events,
                events_in: new.events_in != 0,
            });
        }
        // Only a session can listen to one of the old ones: the last one that asks for it.
        let mut old = Vec::new();
        if is_old && new.code == 1 {
            for (&other, session) in all.sessions.iter_mut().filter(|(other, _)| **other != id) {
                let before = session.wanted.len();
                session.wanted.retain(|one| one.provider != new.provider);
                if session.wanted.len() != before {
                    old.push(other);
                }
            }
        }
        if new.code == OFF && index.is_none() {
            return Ok(());
        }
        old
    };
    drop(old);
    changed();
    let filter = (!filter.is_empty()).then_some((new.filter_type, filter));
    tell(new.provider, new.code, filter);
    Ok(())
}

pub struct Emitted<'a> {
    pub header: EventHeader,
    pub processor: u16,
    pub extras: &'a [(u16, Vec<u8>)],
    pub data: &'a [u8],
}

/// Gives an event to all the sessions that want it.
pub fn write(provider: &Provider, event: &Emitted) -> Result {
    let mut result = Ok(());
    let before = FILLED.load(SeqCst);
    {
        let mut all = ALL.lock();
        for session in all.sessions.values_mut() {
            let own = session.wanted.iter().find(|one| {
                one.provider == provider.guid
                    && is_wanted(&one.state, event.header.level, event.header.keyword)
                    && (one.processes.is_empty() || one.processes.contains(&provider.id))
                    && (one.events.is_empty()
                        || one.events.contains(&event.header.id) == one.events_in)
            });
            let Some(properties) = own.map(|one| one.state.properties) else {
                continue;
            };
            let header = EventHeader {
                provider: provider.guid,
                ..event.header
            };
            let put = session.put(&Emitted { header, ..*event }, properties, None);
            result = result.and(put);
        }
    }
    wake_if_filled(before);
    result
}

/// Gives it to one session, whether or not it has asked for it.
pub fn write_to(id: u32, event: &Emitted) -> Result {
    let before = FILLED.load(SeqCst);
    {
        let mut all = ALL.lock();
        let session = all.sessions.get_mut(&id).ok_or(Status::INVALID_HANDLE)?;
        session.put(event, 0, None)?;
    }
    wake_if_filled(before);
    Ok(())
}

fn wake_if_filled(before: u32) {
    if FILLED.load(SeqCst) != before {
        scheduler::wake(FILLED.as_ptr() as usize);
    }
}

/// `TRACE_GUID_INFO`: each program that has registered it, and for which sessions it is on.
pub fn info_of(guid: Guid) -> Result<Vec<u8>> {
    let all = ALL.lock();
    let providers = all.providers_of(guid);
    let mut enabled = Vec::new();
    let mut count = 0_u32;
    for (&id, session) in &all.sessions {
        for one in session.wanted.iter().filter(|one| one.provider == guid) {
            let State {
                is_on,
                level,
                any,
                all,
                properties,
                ..
            } = one.state;
            count += 1;
            for number in [is_on, level | id << 16, properties, 0] {
                enabled.extend_from_slice(&number.to_le_bytes());
            }
            for number in [any, all] {
                enabled.extend_from_slice(&number.to_le_bytes());
            }
        }
    }
    if providers.is_empty() && count == 0 {
        return Err(Status::WMI_GUID_NOT_FOUND);
    }
    let mut data = Vec::new();
    for number in [providers.len() as u32, 0] {
        data.extend_from_slice(&number.to_le_bytes());
    }
    for (index, provider) in providers.iter().enumerate() {
        const LEGACY: u32 = 1;
        let is_last = index + 1 == providers.len();
        let next = match is_last {
            true => 0,
            false => 16 + enabled.len() as u32,
        };
        let flags = match provider.is_classic {
            true => LEGACY,
            false => 0,
        };
        for number in [next, count, provider.id, flags] {
            data.extend_from_slice(&number.to_le_bytes());
        }
        data.extend_from_slice(&enabled);
    }
    Ok(data)
}

/// All those that are registered or on.
pub fn providers() -> Vec<u8> {
    let all = ALL.lock();
    let registered = all.providers.iter().filter_map(Weak::upgrade);
    let mut guids: Vec<Guid> = registered.map(|one| one.guid).collect();
    let wanted = all.sessions.values().flat_map(|one| &one.wanted);
    guids.extend(wanted.map(|one| one.provider));
    guids.sort_unstable();
    guids.dedup();
    guids.concat()
}

// --- Those that read while they arrive ---

pub struct Reader {
    session: u32,
    queue: Arc<Queue>,
}

impl Extra for Reader {
    fn type_name(&self) -> &'static str {
        "EtwConsumer"
    }

    fn kind(&self) -> u32 {
        comun::nt::object::TRACE_READER
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(session) = ALL.lock().sessions.get_mut(&self.session) {
            session.readers.retain(|one| !Arc::ptr_eq(one, &self.queue));
        }
    }
}

pub fn read(name: &str) -> Result<(Arc<Reader>, Live)> {
    security::require(integrity::HIGH)?;
    let mut all = ALL.lock();
    let id = all.find(0, name)?;
    let session = all.sessions.get_mut(&id);
    let session = session.ok_or(Status::WMI_INSTANCE_NOT_FOUND)?;
    if !session.has(mode::REAL_TIME) {
        return Err(Status::WMI_INSTANCE_NOT_FOUND);
    }
    let queue = Arc::new(Queue {
        event: Arc::new(Event::new(true, !session.unread.is_empty())),
        blocks: Mutex::new(core::mem::take(&mut session.unread)),
        has_ended: AtomicBool::new(false),
    });
    session.readers.push(queue.clone());
    let header = session.file_header(0);
    Ok((Arc::new(Reader { session: id, queue }), header))
}

impl Reader {
    /// Waits for the next block. `None` when the session has ended.
    pub fn next(
        &self,
        thread: &Arc<UserThread>,
        until: Option<u64>,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        loop {
            let has_ended = self.queue.has_ended.load(SeqCst);
            {
                let mut blocks = self.queue.blocks.lock();
                if let Some(block) = blocks.pop_front() {
                    return Ok(Some(block));
                }
                if has_ended {
                    return Ok(None);
                }
                if !self.queue.has_ended.load(SeqCst) {
                    self.queue.event.set(false);
                }
            }
            let events = [Waitable::Event(self.queue.event.clone())];
            match wait::wait(thread, &events, false, false, until) {
                Status::SUCCESS => {}
                other => return Err(other),
            }
        }
    }
}
