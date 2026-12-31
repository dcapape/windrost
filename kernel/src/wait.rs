//! Objects a thread can wait for and the wait itself, as in NT: events, mutexes, semaphores, timers
//! and the end of threads and processes.

use crate::console::Shared;
use crate::process::UserThread;
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};

/// Protects the state of all the objects: waiting for several at once requires seeing them at one
/// same instant.
pub static DISPATCHER: SpinLock<()> = SpinLock::new(());

/// It starts as a `KEVENT`: the drivers that are given a program's event use it as one of theirs
/// (`driver/dispatcher.rs`).
#[repr(C)]
pub struct Event {
    /// 0 if it stays active until someone turns it off; 1 if whoever waits for it turns it off.
    kind: u8,
    absolute: u8,
    size: u8,
    inserted: u8,
    signaled: AtomicI32,
    waiters: [u64; 2],
}

pub struct Mutant {
    /// Identifier of the thread that holds it, or zero.
    owner: AtomicU64,
    recursion: AtomicU32,
    abandoned: AtomicBool,
}

pub struct Semaphore {
    count: AtomicI32,
    maximum: i32,
}

/// Becomes active when its tick arrives. Nobody watches it: whoever waits for it wakes up on its
/// own at that time.
pub struct Timer {
    /// When it becomes active or since when it has been. `NEVER` if it is not set.
    due: AtomicU64,
    /// Every how many ticks it repeats, or zero.
    period: AtomicU64,
    /// Stays active until it is set again; if not, whoever waits for it turns it off.
    manual: bool,
}

const NEVER: u64 = u64::MAX;

/// Something that can be waited for.
#[derive(Clone)]
pub enum Waitable {
    Event(Arc<Event>),
    Mutant(Arc<Mutant>),
    Semaphore(Arc<Semaphore>),
    Timer(Arc<Timer>),
    Thread(Arc<UserThread>),
    Process(Arc<crate::process::Process>),
    ConsoleInput(Shared),
    Messages(Arc<crate::window::Signal>),
    Port(Arc<crate::port::Port>),
    /// The associations of a port are no longer the ones there were.
    PortChange(Arc<crate::port::Port>, usize),
    /// Files: every operation finishes before returning.
    Always,
}

fn key_of<T: ?Sized>(object: &T) -> usize {
    (&raw const *object).cast::<u8>() as usize
}

impl Event {
    pub fn new(manual: bool, signaled: bool) -> Self {
        Self {
            kind: !manual as u8,
            absolute: 0,
            size: (size_of::<Self>() / 4) as u8,
            inserted: 0,
            signaled: AtomicI32::new(signaled as i32),
            waiters: [0; 2],
        }
    }

    /// Whether it turns itself off, and whether it is active.
    pub fn state(&self) -> (bool, bool) {
        (self.kind != 0, self.signaled.load(Relaxed) != 0)
    }

    /// Changes the state and returns the previous one.
    pub fn set(&self, signaled: bool) -> bool {
        let before = {
            let _guard = DISPATCHER.lock();
            self.signaled.swap(signaled as i32, Relaxed) != 0
        };
        if signaled {
            scheduler::wake(key_of(self));
        }
        before
    }
}

impl Mutant {
    pub fn new(owner: Option<&Arc<UserThread>>) -> Arc<Self> {
        let mutant = Arc::new(Self {
            owner: AtomicU64::new(0),
            recursion: AtomicU32::new(0),
            abandoned: AtomicBool::new(false),
        });
        if let Some(thread) = owner {
            mutant.acquire(thread);
        }
        mutant
    }

    fn acquire(self: &Arc<Self>, thread: &Arc<UserThread>) {
        if self.owner.swap(thread.id, Relaxed) == 0 {
            thread.mutants.lock().push(self.clone());
        }
        self.recursion.fetch_add(1, Relaxed);
    }

    /// Releases it once and returns how many times it was held.
    pub fn release(self: &Arc<Self>, thread: &UserThread) -> Result<u32, Status> {
        let before = {
            let _guard = DISPATCHER.lock();
            if self.owner.load(Relaxed) != thread.id {
                return Err(Status::MUTANT_NOT_OWNED);
            }
            let before = self.recursion.fetch_sub(1, Relaxed);
            if before == 1 {
                self.owner.store(0, Relaxed);
                thread.mutants.lock().retain(|m| !Arc::ptr_eq(m, self));
            }
            before
        };
        if before == 1 {
            scheduler::wake(key_of(&**self));
        }
        Ok(before)
    }

    /// The thread that has it or zero, how many times, and whether it was abandoned.
    pub fn state(&self) -> (u64, u32, bool) {
        let _guard = DISPATCHER.lock();
        (
            self.owner.load(Relaxed),
            self.recursion.load(Relaxed),
            self.abandoned.load(Relaxed),
        )
    }

    /// Its owner has ended without releasing it.
    pub fn abandon(&self) {
        {
            let _guard = DISPATCHER.lock();
            self.owner.store(0, Relaxed);
            self.recursion.store(0, Relaxed);
            self.abandoned.store(true, Relaxed);
        }
        scheduler::wake(key_of(self));
    }
}

impl Semaphore {
    pub fn new(count: i32, maximum: i32) -> Result<Self, Status> {
        if maximum <= 0 || !(0..=maximum).contains(&count) {
            return Err(Status::INVALID_PARAMETER);
        }
        Ok(Self {
            count: AtomicI32::new(count),
            maximum,
        })
    }

    /// The counter and its maximum.
    pub fn state(&self) -> (i32, i32) {
        (self.count.load(Relaxed), self.maximum)
    }

    /// Adds to the counter and returns the previous value.
    pub fn release(&self, count: i32) -> Result<i32, Status> {
        let before = {
            let _guard = DISPATCHER.lock();
            let before = self.count.load(Relaxed);
            if count <= 0 || count > self.maximum - before {
                return Err(Status::SEMAPHORE_LIMIT_EXCEEDED);
            }
            self.count.store(before + count, Relaxed);
            before
        };
        scheduler::wake(key_of(self));
        Ok(before)
    }
}

impl Timer {
    pub fn new(manual: bool) -> Self {
        Self {
            due: AtomicU64::new(NEVER),
            period: AtomicU64::new(0),
            manual,
        }
    }

    fn is_signaled(&self) -> bool {
        self.due.load(Relaxed) <= scheduler::ticks()
    }

    /// The ticks left, if it is set, and whether it is active. Once it is, they are negative.
    pub fn state(&self) -> (Option<i64>, bool) {
        let _guard = DISPATCHER.lock();
        let due = Some(self.due.load(Relaxed)).filter(|&due| due != NEVER);
        let left = due.map(|due| due as i64 - scheduler::ticks() as i64);
        (left, self.is_signaled())
    }

    /// Sets it for that tick and, if not zero, every so many. Returns whether it was active.
    pub fn set(&self, due: u64, period: u64) -> bool {
        let before = {
            let _guard = DISPATCHER.lock();
            let before = self.is_signaled();
            self.due.store(due, Relaxed);
            self.period.store(period, Relaxed);
            before
        };
        // Whoever was already waiting for it has another time recorded.
        scheduler::wake(key_of(self));
        before
    }

    /// Cancels it. If it was already active it still is. Returns whether it was.
    pub fn cancel(&self) -> bool {
        let _guard = DISPATCHER.lock();
        let signaled = self.is_signaled();
        if !signaled {
            self.due.store(NEVER, Relaxed);
        }
        self.period.store(0, Relaxed);
        signaled
    }

    /// A wait has ended because of it.
    fn consume(&self) {
        let next = match self.period.load(Relaxed) {
            0 => NEVER,
            period => {
                let late = scheduler::ticks() - self.due.load(Relaxed);
                self.due.load(Relaxed) + (late / period + 1) * period
            }
        };
        self.due.store(next, Relaxed);
    }
}

impl Waitable {
    /// At what time it will become active on its own, if it has yet to.
    fn due(&self) -> Option<u64> {
        match self {
            Self::Timer(timer) => {
                Some(timer.due.load(Relaxed)).filter(|&due| due != NEVER && !timer.is_signaled())
            }
            _ => None,
        }
    }

    /// Whether both are the same object.
    pub fn is_same(&self, other: &Self) -> bool {
        core::mem::discriminant(self) == core::mem::discriminant(other) && self.key() == other.key()
    }

    /// Key used to wake whoever waits for this object.
    fn key(&self) -> usize {
        match self {
            Self::Event(event) => key_of(&**event),
            Self::Mutant(mutant) => key_of(&**mutant),
            Self::Semaphore(semaphore) => key_of(&**semaphore),
            Self::Timer(timer) => key_of(&**timer),
            Self::Thread(thread) => thread.exit_key(),
            Self::Process(process) => process.exit_key(),
            Self::ConsoleInput(console) => console.input.wait_key(),
            Self::Messages(signal) => signal.key(),
            Self::Port(port) | Self::PortChange(port, _) => port.key(),
            Self::Always => 0,
        }
    }

    fn is_signaled(&self, thread: &UserThread) -> bool {
        match self {
            Self::Event(event) => event.signaled.load(Relaxed) != 0,
            Self::Mutant(mutant) => {
                let owner = mutant.owner.load(Relaxed);
                owner == 0 || owner == thread.id
            }
            Self::Semaphore(semaphore) => semaphore.count.load(Relaxed) > 0,
            Self::Timer(timer) => timer.is_signaled(),
            Self::Thread(thread) => thread.has_exited(),
            Self::Process(process) => process.has_ended(),
            Self::ConsoleInput(console) => console.input.has_input(),
            Self::Messages(signal) => signal.is_ready(),
            Self::Port(port) => port.is_ready(),
            Self::PortChange(port, seen) => port.changes() != *seen,
            Self::Always => true,
        }
    }

    /// Effect of a wait ending because of this object. Returns whether it was abandoned.
    fn consume(&self, thread: &Arc<UserThread>) -> bool {
        match self {
            Self::Event(event) if event.kind != 0 => event.signaled.store(0, Relaxed),
            Self::Timer(timer) if !timer.manual => timer.consume(),
            Self::Mutant(mutant) => {
                mutant.acquire(thread);
                return mutant.abandoned.swap(false, Relaxed);
            }
            Self::Semaphore(semaphore) => {
                semaphore.count.fetch_sub(1, Relaxed);
            }
            _ => {}
        }
        false
    }
}

/// How a wait has ended.
pub enum Outcome {
    /// Because of the object in that position, and whether it was abandoned.
    Object(usize, bool),
    Other(Status),
}

/// As `wait_for`, with the result that programs expect.
pub fn wait(
    thread: &Arc<UserThread>,
    objects: &[Waitable],
    all: bool,
    alertable: bool,
    until: Option<u64>,
) -> Status {
    const ABANDONED: u32 = 0x80;
    match wait_for(thread, objects, all, alertable, until) {
        Outcome::Object(index, abandoned) => {
            Status(index as u32 + if abandoned { ABANDONED } else { 0 })
        }
        Outcome::Other(status) => status,
    }
}

/// Waits for one of the objects or for all. `until` is the tick at which it gives up. If it is
/// alertable, it also ends when the thread has pending calls.
pub fn wait_for(
    thread: &Arc<UserThread>,
    objects: &[Waitable],
    all: bool,
    alertable: bool,
    until: Option<u64>,
) -> Outcome {
    let mut keys: Vec<usize> = objects.iter().map(Waitable::key).collect();
    if alertable {
        keys.push(thread.apc_key());
    }
    let interrupted = || alertable && (thread.has_apc() || thread.is_alerted());
    let ready = || {
        let mut signaled = objects.iter().map(|object| object.is_signaled(thread));
        if all {
            signaled.all(|s| s)
        } else {
            signaled.any(|s| s)
        }
    };
    loop {
        {
            let _guard = DISPATCHER.lock();
            // It is looked at only once: another processor can get ahead on what this lock does not
            // protect, such as the keys.
            let index = match all {
                true => ready().then_some(0),
                false => objects.iter().position(|o| o.is_signaled(thread)),
            };
            if let Some(index) = index {
                let taken = if all {
                    objects
                } else {
                    &objects[index..=index]
                };
                let abandoned = taken.iter().fold(false, |any, o| o.consume(thread) | any);
                for object in objects {
                    if let Waitable::Messages(signal) = object {
                        signal.touch();
                    }
                }
                return Outcome::Object(index, abandoned);
            }
        }
        if thread.is_doomed() {
            return Outcome::Other(Status::THREAD_IS_TERMINATING);
        }
        if interrupted() {
            let is_alert = thread.take_alert();
            return Outcome::Other(if is_alert {
                Status::ALERTED
            } else {
                Status::USER_APC
            });
        }
        if until.is_some_and(|until| scheduler::ticks() >= until) {
            return Outcome::Other(Status::TIMEOUT);
        }
        let next_timer = || objects.iter().filter_map(Waitable::due).min();
        let alarm = next_timer();
        let limit = match (until, alarm) {
            (Some(until), Some(alarm)) => Some(until.min(alarm)),
            _ => until.or(alarm),
        };
        scheduler::block(WaitFor::Any(&raw const *keys), limit, || {
            !ready() && !thread.is_doomed() && !interrupted() && next_timer() == alarm
        });
    }
}
