//! Mailslots: anyone leaves whole messages there, and only the program that made it reads them.

use crate::names::Extra;
use crate::pipe::Completion;
use crate::port::Link;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::security;
use crate::sync::Mutex;
use crate::wait::{self, Event, Waitable};
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{Status, object as kind};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// `STATUS_FILE_FORCED_CLOSED`: the one who read has gone.
const GONE: Status = Status(0xC000_00B6);
/// What a mailslot can keep if it does not say anything else, and at most.
const USUAL: usize = 64 * 1024;
const MOST: usize = 4 * 1024 * 1024;

static ALL: Mutex<Vec<(String, Weak<Mailslot>)>> = Mutex::new(Vec::new());

pub struct Mailslot {
    /// Only messages up to this size, or any with a zero.
    pub largest: u32,
    capacity: usize,
    state: Mutex<State>,
    /// It is on while there is something to read.
    filled: Arc<Event>,
    is_asynchronous: bool,
    /// It is turned on when each read ends that does not bring its own event.
    done: Arc<Event>,
    pub link: Link,
    /// Whoever made it.
    owner: security::Who,
}

struct State {
    messages: VecDeque<Vec<u8>>,
    readers: VecDeque<Reader>,
    /// How long a read waits, in milliseconds. Without a number, forever.
    patience: Option<u64>,
}

struct Reader {
    completion: Completion,
    buffer: u64,
    size: usize,
    /// Tick at which it gives up.
    until: Option<u64>,
}

/// Tick at which the next one that waits meanwhile gives up.
static NEXT: AtomicU64 = AtomicU64::new(u64::MAX);
static IS_WATCHED: AtomicBool = AtomicBool::new(false);

fn next_key() -> usize {
    &raw const NEXT as usize
}

/// Notes until when one waits. The thread that looks at it is created the first time.
fn watch(until: u64) -> Result<(), Status> {
    NEXT.fetch_min(until, SeqCst);
    if !IS_WATCHED.swap(true, SeqCst) {
        let started = scheduler::spawn("buzones", scheduler::NORMAL, || {
            loop {
                let next = NEXT.load(SeqCst);
                let until = Some(next).filter(|&next| next != u64::MAX);
                scheduler::block(WaitFor::Key(next_key()), until, || {
                    NEXT.load(SeqCst) == next && scheduler::ticks() < next
                });
                if scheduler::ticks() >= NEXT.load(SeqCst) {
                    NEXT.store(u64::MAX, SeqCst);
                    let all: Vec<_> = ALL
                        .lock()
                        .iter()
                        .filter_map(|one| one.1.upgrade())
                        .collect();
                    all.iter().for_each(|slot| slot.give_up());
                }
            }
        });
        if started.is_err() {
            IS_WATCHED.store(false, SeqCst);
            return Err(Status::NO_MEMORY);
        }
    }
    scheduler::wake(next_key());
    Ok(())
}

impl State {
    fn length(&self) -> usize {
        self.messages.iter().map(Vec::len).sum()
    }

    /// The first message, if it fits.
    fn take(&mut self, size: usize) -> Option<Result<Vec<u8>, Status>> {
        if self.messages.front()?.len() > size {
            return Some(Err(Status::BUFFER_TOO_SMALL));
        }
        self.messages.pop_front().map(Ok)
    }
}

impl Reader {
    /// Whoever has gone, or has freed its memory, does not have to be told anything.
    fn finish(self, result: Result<Vec<u8>, Status>) {
        let (status, count) = match result {
            Err(status) => (status, 0),
            Ok(data) => {
                let written = self
                    .completion
                    .process
                    .space
                    .lock()
                    .write(self.buffer, &data);
                (written.err().unwrap_or(Status::SUCCESS), data.len() as u64)
            }
        };
        let _ = self.completion.finish(status, count);
    }
}

impl Mailslot {
    pub fn create(
        name: &str,
        largest: u32,
        capacity: u32,
        patience: Option<u64>,
        is_asynchronous: bool,
    ) -> Result<Arc<Self>, Status> {
        if name.is_empty() {
            return Err(Status::OBJECT_NAME_INVALID);
        }
        security::outside()?;
        let name = name.to_lowercase();
        let new = Arc::new(Self {
            largest,
            capacity: match capacity {
                0 => USUAL.max(largest as usize),
                capacity => capacity as usize,
            }
            .min(MOST),
            state: Mutex::new(State {
                messages: VecDeque::new(),
                readers: VecDeque::new(),
                patience,
            }),
            filled: Arc::new(Event::new(true, false)),
            is_asynchronous,
            done: Arc::new(Event::new(true, false)),
            link: Link::new(),
            owner: security::who(),
        });
        let mut all = ALL.lock();
        all.retain(|(_, one)| one.strong_count() > 0);
        if all.iter().any(|(other, _)| *other == name) {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        all.push((name, Arc::downgrade(&new)));
        Ok(new)
    }

    pub fn is_asynchronous(&self) -> bool {
        self.is_asynchronous
    }

    pub fn patience(&self) -> Option<u64> {
        self.state.lock().patience
    }

    pub fn set_patience(&self, patience: Option<u64>) {
        self.state.lock().patience = patience;
    }

    /// The size of the next message and how many there are.
    pub fn waiting(&self) -> (Option<usize>, usize) {
        let state = self.state.lock();
        (state.messages.front().map(Vec::len), state.messages.len())
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn try_read(&self, size: usize) -> Option<Result<Vec<u8>, Status>> {
        let mut state = self.state.lock();
        let taken = state.take(size);
        if state.messages.is_empty() {
            self.filled.set(false);
        }
        taken
    }

    /// Waits for a message, for as long as it was said.
    pub fn read(&self, thread: &Arc<UserThread>, size: usize) -> Result<Vec<u8>, Status> {
        let until = self.patience().map(|ms| match ms {
            0 => scheduler::ticks(),
            ms => scheduler::deadline(ms),
        });
        loop {
            if let Some(result) = self.try_read(size) {
                return result;
            }
            let filled = [Waitable::Event(self.filled.clone())];
            match wait::wait(thread, &filled, false, false, until) {
                // Another thread may get there first.
                Status::SUCCESS => {}
                Status::TIMEOUT => return Err(Status::IO_TIMEOUT),
                status => return Err(status),
            }
        }
    }

    /// For whoever goes on working meanwhile.
    pub fn start(
        &self,
        mut completion: Completion,
        buffer: u64,
        size: usize,
    ) -> Result<Status, Status> {
        completion.event.get_or_insert_with(|| self.done.clone());
        let mut state = self.state.lock();
        if let Some(result) = state.take(size) {
            if state.messages.is_empty() {
                self.filled.set(false);
            }
            drop(state);
            let data = result?;
            completion.process.space.lock().write(buffer, &data)?;
            return completion.finish_early(Status::SUCCESS, data.len() as u64);
        }
        if state.patience == Some(0) {
            return Err(Status::IO_TIMEOUT);
        }
        completion.start()?;
        let until = state.patience.map(scheduler::deadline);
        state.readers.push_back(Reader {
            completion,
            buffer,
            size,
            until,
        });
        drop(state);
        if let Some(until) = until {
            watch(until)?;
        }
        Ok(Status::PENDING)
    }

    /// Gives up the reads of a process, or a single one. Whether there was any.
    pub fn cancel(&self, process: u64, io_status: u64) -> bool {
        let is_it = |one: &Reader| {
            one.completion.process.id == process
                && (io_status == 0 || one.completion.io_status == io_status)
        };
        self.remove(is_it, Status::CANCELLED)
    }

    /// Those that have waited enough. The rest are noted again.
    fn give_up(&self) {
        let now = scheduler::ticks();
        self.remove(
            |one| one.until.is_some_and(|until| until <= now),
            Status::IO_TIMEOUT,
        );
        for reader in &self.state.lock().readers {
            NEXT.fetch_min(reader.until.unwrap_or(u64::MAX), SeqCst);
        }
    }

    fn remove(&self, is_it: impl Fn(&Reader) -> bool, status: Status) -> bool {
        let mut state = self.state.lock();
        let all = core::mem::take(&mut state.readers);
        let (gone, left): (Vec<_>, Vec<_>) = all.into_iter().partition(|one| is_it(one));
        state.readers = left.into();
        drop(state);
        let any = !gone.is_empty();
        for reader in gone {
            reader.finish(Err(status));
        }
        any
    }

    fn write(&self, data: Vec<u8>) -> Result<(), Status> {
        if self.largest != 0 && data.len() > self.largest as usize {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut state = self.state.lock();
        if state.length() + data.len() > self.capacity {
            return Err(Status::INSUFFICIENT_RESOURCES);
        }
        let mut ended = Vec::new();
        state.messages.push_back(data);
        while let Some(size) = state.readers.front().map(|reader| reader.size)
            && let Some(result) = state.take(size)
        {
            ended.extend(state.readers.pop_front().map(|reader| (reader, result)));
        }
        self.filled.set(!state.messages.is_empty());
        drop(state);
        for (reader, result) in ended {
            reader.finish(result);
        }
        Ok(())
    }
}

impl Drop for Mailslot {
    fn drop(&mut self) {
        for reader in core::mem::take(&mut self.state.lock().readers) {
            reader.finish(Err(Status::CANCELLED));
        }
    }
}

impl Extra for Mailslot {
    fn type_name(&self) -> &'static str {
        "File"
    }

    fn kind(&self) -> u32 {
        kind::MAILSLOT
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(match self.is_asynchronous {
            true => Waitable::Event(self.done.clone()),
            false => Waitable::Always,
        })
    }
}

/// What the ones who write have open.
pub struct Sender {
    slot: Weak<Mailslot>,
}

impl Sender {
    pub fn open(name: &str) -> Result<Self, Status> {
        security::outside()?;
        let name = name.to_lowercase();
        let all = ALL.lock();
        let found = all.iter().find(|(other, _)| *other == name);
        let slot = found.and_then(|(_, slot)| slot.upgrade());
        drop(all);
        let slot = slot.ok_or(Status::OBJECT_NAME_NOT_FOUND)?;
        // As with pipes: nobody writes to someone who is trusted more, nor to another user.
        if slot.owner.is_hidden_from(&security::who()) {
            return Err(Status::ACCESS_DENIED);
        }
        security::require(slot.owner.level.min(comun::nt::integrity::MEDIUM))?;
        Ok(Self {
            slot: Arc::downgrade(&slot),
        })
    }

    pub fn write(&self, data: Vec<u8>) -> Result<(), Status> {
        self.slot.upgrade().ok_or(GONE)?.write(data)
    }
}

impl Extra for Sender {
    fn type_name(&self) -> &'static str {
        "File"
    }

    fn kind(&self) -> u32 {
        kind::MAILSLOT_SENDER
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(Waitable::Always)
    }
}

/// The name in a path. Empty if it is the folder of all of them.
pub fn name(path: &str) -> Option<&str> {
    [r"\??\mailslot\", r"\Device\Mailslot\"]
        .into_iter()
        .find_map(|start| {
            let head = path.get(..start.len())?;
            head.eq_ignore_ascii_case(start)
                .then(|| &path[start.len()..])
        })
}
