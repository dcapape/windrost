//! What the kernel asks of a program because it does not know how to do it: it waits in a queue
//! until the program takes it, does it and answers.

use crate::process::Process;
use crate::scheduler::{self, WaitFor};
use crate::sync::Mutex;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::redirector::Request;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

type Result<T = ()> = core::result::Result<T, Status>;

/// How long an answer is waited for. The program gives up before.
const PATIENCE_MS: u64 = 90_000;
/// How often it is checked that someone is still going to answer.
const CHECK_MS: u64 = 500;
/// The most that waits to be taken: more means that nobody is taking it.
const MOST_WAITING: usize = 4096;

/// Where whoever asks waits.
struct Slot {
    done: AtomicBool,
    answer: Mutex<Result<Vec<u8>>>,
}

impl Slot {
    fn key(&self) -> usize {
        &raw const *self as usize
    }

    fn give(&self, answer: Result<Vec<u8>>) {
        *self.answer.lock() = answer;
        self.done.store(true, SeqCst);
        scheduler::wake(self.key());
    }
}

struct State {
    /// Whoever answers.
    server: Option<Weak<Process>>,
    last: u64,
    queue: VecDeque<(Request, Vec<u8>)>,
    slots: BTreeMap<u64, Arc<Slot>>,
}

pub struct Helper {
    state: Mutex<State>,
    /// How many there are in the queue, for whoever waits for the next one.
    queued: AtomicUsize,
    /// What is answered when there is nobody to ask.
    missing: Status,
    /// What is done when whoever answers changes or ends.
    forget: fn(),
}

impl State {
    fn is_served(&self) -> bool {
        let server = self.server.as_ref().and_then(Weak::upgrade);
        server.is_some_and(|process| !process.has_ended())
    }
}

impl Helper {
    pub const fn new(missing: Status, forget: fn()) -> Self {
        Self {
            state: Mutex::new(State {
                server: None,
                last: 0,
                queue: VecDeque::new(),
                slots: BTreeMap::new(),
            }),
            queued: AtomicUsize::new(0),
            missing,
            forget,
        }
    }

    fn queue_key(&self) -> usize {
        &raw const self.queued as usize
    }

    /// Nobody is going to answer what was asked for.
    fn clear(&self, state: &mut State) {
        state.server = None;
        state.queue.clear();
        self.queued.store(0, SeqCst);
        for (_, slot) in core::mem::take(&mut state.slots) {
            slot.give(Err(Status::CONNECTION_DISCONNECTED));
        }
    }

    /// Whether there is someone to ask. If it has just ended, what depended on it goes too.
    pub fn is_served(&self) -> bool {
        let mut state = self.state.lock();
        if state.server.is_none() {
            return false;
        }
        let is_served = state.is_served();
        if !is_served {
            self.clear(&mut state);
            drop(state);
            (self.forget)();
        }
        is_served
    }

    /// Whether that process is the one that answers.
    pub fn serves(&self, process: &Arc<Process>) -> bool {
        let state = self.state.lock();
        let server = state.server.as_ref().and_then(Weak::upgrade);
        server.is_some_and(|server| Arc::ptr_eq(&server, process))
    }

    fn put(&self, mut request: Request, data: Vec<u8>, slot: Option<Arc<Slot>>) -> Result<u64> {
        let mut state = self.state.lock();
        if state.queue.len() >= MOST_WAITING {
            return Err(Status::NO_MEMORY);
        }
        (request.number, request.size) = (0, data.len() as u64);
        if let Some(slot) = slot {
            state.last += 1;
            request.number = state.last;
            state.slots.insert(request.number, slot);
        }
        state.queue.push_back((request, data));
        self.queued.fetch_add(1, SeqCst);
        drop(state);
        scheduler::wake_one(self.queue_key());
        Ok(request.number)
    }

    /// Leaves it in the queue. Nobody waits for the answer. Returns whether there was room, and
    /// someone to tell.
    pub fn tell(&self, request: Request, data: Vec<u8>) -> bool {
        self.is_served() && self.put(request, data, None).is_ok()
    }

    pub fn ask(&self, request: Request, data: Vec<u8>) -> Result<Vec<u8>> {
        if !self.is_served() {
            return Err(self.missing);
        }
        let slot = Arc::new(Slot {
            done: AtomicBool::new(false),
            answer: Mutex::new(Err(Status::IO_TIMEOUT)),
        });
        let number = self.put(request, data, Some(slot.clone()))?;
        let deadline = scheduler::deadline(PATIENCE_MS);
        let thread = scheduler::current_thread();
        let is_doomed = || thread.as_ref().is_some_and(|thread| thread.is_doomed());
        while !slot.done.load(SeqCst) {
            let late = scheduler::ticks() >= deadline;
            if late || is_doomed() || !self.is_served() {
                // Whoever answers is told that nobody was waiting, so that it leaves nothing open.
                self.state.lock().slots.remove(&number);
                if slot.done.load(SeqCst) {
                    break;
                }
                return Err(match late {
                    true => Status::IO_TIMEOUT,
                    false => Status::CONNECTION_DISCONNECTED,
                });
            }
            let check = scheduler::deadline(CHECK_MS).min(deadline);
            scheduler::block(WaitFor::Key(slot.key()), Some(check), || {
                !slot.done.load(SeqCst) && !is_doomed()
            });
        }
        core::mem::replace(&mut *slot.answer.lock(), Err(Status::UNSUCCESSFUL))
    }

    /// Gives the next request to whoever answers, once there is one. `take` says whether it has
    /// been able to keep it; if not, it stays the first.
    pub fn next(
        &self,
        process: &Arc<Process>,
        is_doomed: impl Fn() -> bool,
        take: impl FnOnce(&Request, &[u8]) -> Result,
    ) -> Result {
        loop {
            {
                let mut state = self.state.lock();
                let server = state.server.as_ref().and_then(Weak::upgrade);
                match server {
                    Some(server) if Arc::ptr_eq(&server, process) => {}
                    Some(server) if !server.has_ended() => return Err(Status::ACCESS_DENIED),
                    _ => {
                        self.clear(&mut state);
                        state.server = Some(Arc::downgrade(process));
                        drop(state);
                        (self.forget)();
                        continue;
                    }
                }
                if let Some((request, data)) = state.queue.pop_front() {
                    let taken = take(&request, &data);
                    match taken {
                        Ok(()) => _ = self.queued.fetch_sub(1, SeqCst),
                        Err(_) => state.queue.push_front((request, data)),
                    }
                    return taken;
                }
            }
            if is_doomed() {
                return Err(Status::THREAD_IS_TERMINATING);
            }
            scheduler::block(WaitFor::Key(self.queue_key()), None, || {
                self.queued.load(SeqCst) == 0 && !is_doomed()
            });
        }
    }

    pub fn reply(&self, number: u64, status: Status, data: Vec<u8>) -> Result {
        let slot = self.state.lock().slots.remove(&number);
        let slot = slot.ok_or(Status::NOT_FOUND)?;
        slot.give(match status.is_success() {
            true => Ok(data),
            false => Err(status),
        });
        Ok(())
    }
}
