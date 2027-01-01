//! The parts of a file that a program keeps for itself (`NtLockFile`), which the others can neither
//! read nor write until it lets go of them.
//!
//! The rules are those that `LockFileEx` documents: a lock belongs to a process and to one of the
//! times that the file has been opened, and it goes away when that process closes it.

use super::{OpenFile, READ_ACCESS, Result, WRITE_ACCESS, shared};
use crate::pipe::Completion;
use crate::process::Process;
use crate::scheduler;
use crate::sync::Mutex;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Which file it is, however it has been opened.
#[derive(Clone, PartialEq)]
enum Which {
    Here(char, u64),
    /// In the computer, or in another one: the drive and the path.
    Outside(String),
}

/// Whose it is: the process, the time that the file has been opened, and a number that it chooses.
#[derive(Clone, Copy, PartialEq)]
struct Owner {
    process: u64,
    opened: u64,
    key: u32,
}

#[derive(Clone)]
pub struct Lock {
    file: Which,
    owner: Owner,
    start: u64,
    length: u64,
    exclusive: bool,
}

impl Lock {
    fn overlaps(&self, start: u64, length: u64) -> bool {
        // The sums always fit: they are checked when it is made.
        let (end, own_end) = (start.saturating_add(length), self.start + self.length);
        length != 0 && self.length != 0 && start < own_end && self.start < end
    }

    /// Whether this one, which is already there, keeps the other from being given.
    fn stops(&self, new: &Self) -> bool {
        // What is only for reading can be put on top of one's own.
        let may_share = !new.exclusive && (!self.exclusive || self.owner == new.owner);
        self.file == new.file && !may_share && self.overlaps(new.start, new.length)
    }
}

struct Table {
    held: Vec<Lock>,
    /// Those that wait for their turn without stopping the thread.
    waiting: Vec<(Lock, Completion)>,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    held: Vec::new(),
    waiting: Vec::new(),
});

/// How many times it has changed: whoever waits looks at it again.
static CHANGES: AtomicUsize = AtomicUsize::new(0);

/// How many there are. With none, reading and writing do not have to check anything.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Whether there is any lock at all.
pub fn any() -> bool {
    COUNT.load(Ordering::Acquire) != 0
}

fn turn_key() -> usize {
    &raw const CHANGES as usize
}

impl Table {
    fn try_take(&mut self, new: &Lock) -> bool {
        let is_free = !self.held.iter().any(|lock| lock.stops(new));
        if is_free {
            self.held.push(new.clone());
        }
        is_free
    }

    /// Gives what has become free to those that wait, in order, and returns whom to tell.
    fn give(&mut self) -> Vec<Completion> {
        let mut given = Vec::new();
        for (lock, completion) in core::mem::take(&mut self.waiting) {
            match self.try_take(&lock) {
                true => given.push(completion),
                false => self.waiting.push((lock, completion)),
            }
        }
        COUNT.store(self.held.len() + self.waiting.len(), Ordering::Release);
        given
    }
}

/// Changes the table and tells those whose turn has come, once it is no longer busy.
fn change<T>(action: impl FnOnce(&mut Table) -> T) -> T {
    let (result, given) = {
        let mut table = TABLE.lock();
        let result = action(&mut table);
        (result, table.give())
    };
    CHANGES.fetch_add(1, Ordering::AcqRel);
    scheduler::wake(turn_key());
    for completion in given {
        // If the process no longer has its memory there, there is nobody to tell.
        let _ = completion.finish(Status::SUCCESS, 0);
    }
    result
}

/// Takes away what matches, and answers those that were waiting.
fn drop_if(is_it: impl Fn(&Owner) -> bool) {
    if !any() {
        return;
    }
    let left = change(|table| {
        table.held.retain(|lock| !is_it(&lock.owner));
        take_waiting(table, |lock, _| is_it(&lock.owner))
    });
    for completion in left {
        let _ = completion.finish(Status::CANCELLED, 0);
    }
}

fn take_waiting(table: &mut Table, is_it: impl Fn(&Lock, &Completion) -> bool) -> Vec<Completion> {
    let all = core::mem::take(&mut table.waiting).into_iter();
    let (left, stay): (Vec<_>, Vec<_>) = all.partition(|(lock, done)| is_it(lock, done));
    table.waiting = stay;
    left.into_iter().map(|(_, completion)| completion).collect()
}

/// A process has ended.
pub fn forget_process(process: u64) {
    drop_if(|owner| owner.process == process);
}

impl OpenFile {
    fn which(&self) -> Result<Which> {
        Ok(match &self.outside {
            Some(outside) => Which::Outside(shared::key(&outside.drive, &outside.path())),
            None => Which::Here(self.drive(), self.entry()?.location.number()),
        })
    }

    /// Asks for a part of the file. The answer is given only if it is free.
    pub fn new_lock(
        &self,
        process: &Process,
        key: u32,
        (start, length): (u64, u64),
        exclusive: bool,
    ) -> Result<Lock> {
        const INVALID_LOCK_RANGE: Status = Status(0xC000_01A1);
        self.require(READ_ACCESS | WRITE_ACCESS)?;
        if self.entry()?.is_directory() {
            return Err(Status::INVALID_PARAMETER);
        }
        start.checked_add(length).ok_or(INVALID_LOCK_RANGE)?;
        Ok(Lock {
            file: self.which()?,
            owner: Owner {
                process: process.id,
                opened: self.id,
                key,
            },
            start,
            length,
            exclusive,
        })
    }

    pub fn unlock(&self, process: &Process, key: u32, (start, length): (u64, u64)) -> Result {
        let owner = Owner {
            process: process.id,
            opened: self.id,
            key,
        };
        change(|table| {
            let is_it = |lock: &Lock, exclusive| {
                lock.owner == owner
                    && (lock.start, lock.length, lock.exclusive) == (start, length, exclusive)
            };
            // If there is one of each, the exclusive one goes first.
            let mut found = [true, false].into_iter();
            let found = found.find_map(|kind| table.held.iter().position(|l| is_it(l, kind)));
            table.held.remove(found.ok_or(Status::RANGE_NOT_LOCKED)?);
            Ok(())
        })
    }

    /// Whether this process can read or write there now, opened this way.
    pub fn check_locks(
        &self,
        process: &Process,
        key: u32,
        start: u64,
        length: u64,
        writing: bool,
    ) -> Result {
        if !any() {
            return Ok(());
        }
        let file = self.which()?;
        let owner = Owner {
            process: process.id,
            opened: self.id,
            key,
        };
        let stops = |lock: &Lock| {
            // With one that is only for reading nobody writes, not even its owner.
            let is_against = match lock.exclusive {
                true => lock.owner != owner,
                false => writing,
            };
            is_against && lock.file == file && lock.overlaps(start, length)
        };
        match TABLE.lock().held.iter().any(stops) {
            true => Err(Status::FILE_LOCK_CONFLICT),
            false => Ok(()),
        }
    }

    /// The process has closed its last handle to it.
    pub fn drop_locks(&self, process: u64) {
        drop_if(|owner| owner.process == process && owner.opened == self.id);
    }

    /// Gives up those that wait for their turn. With a zero, all of them.
    pub fn cancel_locks(&self, process: &Process, io_status: u64) -> bool {
        if !any() {
            return false;
        }
        let left = change(|table| {
            take_waiting(table, |lock, completion| {
                (lock.owner.process, lock.owner.opened) == (process.id, self.id)
                    && (io_status == 0 || io_status == completion.io_status)
            })
        });
        let any = !left.is_empty();
        for completion in left {
            let _ = completion.finish(Status::CANCELLED, 0);
        }
        any
    }
}

/// Nobody has the file open any more, in any process.
pub(super) fn forget_file(opened: u64) {
    drop_if(|owner| owner.opened == opened);
}

impl Lock {
    /// Takes it if it is free.
    pub fn take(&self) -> bool {
        let taken = TABLE.lock().try_take(self);
        COUNT.fetch_add(taken as usize, Ordering::AcqRel);
        taken
    }

    /// Takes it as soon as it is free. The thread waits unless it has to end.
    pub fn wait(&self, is_doomed: impl Fn() -> bool) -> Result {
        loop {
            let seen = CHANGES.load(Ordering::Acquire);
            let mut table = TABLE.lock();
            if table.try_take(self) {
                COUNT.fetch_add(1, Ordering::AcqRel);
                return Ok(());
            }
            drop(table);
            if is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block_while(turn_key(), || {
                !is_doomed() && CHANGES.load(Ordering::Acquire) == seen
            });
        }
    }

    /// Takes it now or, if it is busy, when its turn comes. Returns the completion if it has been
    /// taken now.
    pub fn take_later(self, completion: Completion) -> Result<Option<Completion>> {
        let mut table = TABLE.lock();
        if table.try_take(&self) {
            COUNT.fetch_add(1, Ordering::AcqRel);
            return Ok(Some(completion));
        }
        completion.start()?;
        table.waiting.push((self, completion));
        COUNT.fetch_add(1, Ordering::AcqRel);
        Ok(None)
    }
}
