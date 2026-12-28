//! Jobs: groups of processes with common limits. A process can be in several, one inside another,
//! and its children are born in the same ones.

use crate::memory::user::bytes_of;
use crate::port::Port;
use crate::process::Process;
use crate::scheduler::{self, TICKS_PER_SECOND, WaitFor, ticks};
use crate::sync::Mutex;
use crate::wait::Event;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::job::{self, Accounting, Limits};
use comun::nt::{CompletionPacket, IoCounters, Status};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub struct Job {
    /// It is signaled when it ends by its own order or by running over time.
    pub done: Arc<Event>,
    state: Mutex<State>,
    /// Bytes that each process, and all of them together, may commit. Kept apart, to look at them
    /// when requesting memory without taking the lock.
    process_memory: AtomicU64,
    job_memory: AtomicU64,
    /// What they have committed now, and the most they have ever committed.
    committed: AtomicU64,
    peak: AtomicU64,
    peak_process: AtomicU64,
}

#[derive(Default)]
struct State {
    /// The one that contains it. It is decided when its first process is put in.
    parent: Option<Arc<Job>>,
    limits: Limits,
    /// What it does not allow to be done with windows and the clipboard.
    interface: u32,
    /// When the time of the job runs out, there is only a notification.
    only_tells: bool,
    port: Option<(Arc<Port>, u64)>,
    members: Vec<Weak<Process>>,
    /// What was spent by those that have already finished.
    ended: Accounting,
    total: u32,
    terminated: u32,
    /// What had been spent when the time of the job started counting.
    period_start: i64,
    ordered: bool,
    /// What it may use of the CPU, in ten-thousandths of all of them, and what it has left.
    rate: Option<Rate>,
}

struct Rate {
    flags: u32,
    /// As the program gave it.
    value: u32,
    most: u64,
    left: i64,
    used: i64,
    at: u64,
    frozen: bool,
}

/// What is behind a handle. When the last one is closed, the processes may have to be terminated.
pub struct Handle(pub Arc<Job>);

impl Drop for Handle {
    fn drop(&mut self) {
        if self.0.state.lock().limits.flags & job::KILL_ON_CLOSE != 0 {
            self.0.finish(Status::SUCCESS);
        }
    }
}

/// So that a job does not change place while a process is being put into it.
static HIERARCHY: Mutex<()> = Mutex::new(());

/// Those that have something to check every so often, and whether someone is checking it.
static WATCHED: Mutex<(Vec<Weak<Job>>, bool)> = Mutex::new((Vec::new(), false));

const NO_LIMIT: u64 = u64::MAX;

fn add_io(total: &mut IoCounters, more: &IoCounters) {
    total.reads += more.reads;
    total.writes += more.writes;
    total.others += more.others;
    total.read_bytes += more.read_bytes;
    total.write_bytes += more.write_bytes;
    total.other_bytes += more.other_bytes;
}

fn add_usage(total: &mut Accounting, process: &Process) {
    let times = process.usage.times();
    total.user += times.user;
    total.kernel += times.kernel;
    add_io(&mut total.io, &process.io.counters());
}

impl State {
    fn processes(&self) -> Vec<Arc<Process>> {
        self.members.iter().filter_map(Weak::upgrade).collect()
    }

    fn post(&self, message: u32, process: u64) {
        if let Some((port, key)) = &self.port {
            port.post(CompletionPacket {
                key: *key,
                context: process,
                status: 0,
                information: message as u64,
            });
        }
    }

    fn accounting(&self) -> Accounting {
        let mut total = self.ended;
        for process in self.processes() {
            add_usage(&mut total, &process);
        }
        total.period_user = total.user - self.period_start;
        total.period_kernel = total.kernel;
        total.total = self.total;
        total.active = self.members.len() as u32;
        total.terminated = self.terminated;
        total
    }

    fn has(&self, flag: u32) -> bool {
        self.limits.flags & flag != 0
    }
}

impl Job {
    pub fn new() -> Self {
        Self {
            done: Arc::new(Event::new(true, false)),
            state: Mutex::new(State::default()),
            process_memory: AtomicU64::new(NO_LIMIT),
            job_memory: AtomicU64::new(NO_LIMIT),
            committed: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            peak_process: AtomicU64::new(0),
        }
    }

    /// Those that contain it, from the outermost one, and itself.
    fn chain(self: &Arc<Self>) -> Vec<Arc<Self>> {
        let mut chain = Vec::from([self.clone()]);
        loop {
            let parent = chain.last().and_then(|job| job.state.lock().parent.clone());
            match parent {
                Some(parent) => chain.push(parent),
                None => break,
            }
        }
        chain.reverse();
        chain
    }

    /// Terminates all its processes.
    fn finish(&self, status: Status) {
        loop {
            let mut left = self.state.lock().processes();
            // One that was being born may appear after the others.
            left.retain(|process| !process.is_finished());
            if left.is_empty() {
                return;
            }
            for process in left {
                process.ended_by_job.store(true, Relaxed);
                process.finish(status);
            }
        }
    }

    pub fn terminate(&self, status: Status) {
        let is_empty = {
            let mut state = self.state.lock();
            state.ordered = true;
            state.members.is_empty()
        };
        if is_empty {
            self.done.set(true);
        }
        self.finish(status);
    }

    /// Can a process that has committed `committed` bytes commit as many again? If not, it
    /// notifies.
    pub fn allows(&self, process: u64, committed: u64, wanted: u64) -> bool {
        let is_large = committed + wanted > self.process_memory.load(Relaxed);
        let is_full = self.committed.load(Relaxed) + wanted > self.job_memory.load(Relaxed);
        for (exceeded, message) in [
            (is_large, job::MESSAGE_PROCESS_MEMORY),
            (is_full, job::MESSAGE_JOB_MEMORY),
        ] {
            if exceeded {
                self.state.lock().post(message, process);
                return false;
            }
        }
        true
    }

    /// `process` is what the requesting process has committed so far.
    pub fn charge(&self, bytes: u64, process: u64) {
        let committed = self.committed.fetch_add(bytes, Relaxed) + bytes;
        self.peak.fetch_max(committed, Relaxed);
        self.peak_process.fetch_max(process, Relaxed);
    }

    pub fn discharge(&self, bytes: u64) {
        self.committed.fetch_sub(bytes, Relaxed);
    }

    // --- What is queried and changed ---

    /// The answer to `NtQueryInformationJobObject`, and how much would be needed if it does not
    /// fit.
    pub fn query(&self, class: u32, room: usize) -> Result<Vec<u8>, Status> {
        let state = self.state.lock();
        Ok(match class {
            job::ACCOUNTING => {
                let all = state.accounting();
                bytes_of(&all)[..job::ACCOUNTING_SIZE].into()
            }
            job::ACCOUNTING_AND_IO => bytes_of(&state.accounting()).into(),
            job::BASIC_LIMITS | job::EXTENDED_LIMITS => {
                let mut limits = state.limits;
                limits.peak_process = self.peak_process.load(Relaxed);
                limits.peak_job = self.peak.load(Relaxed);
                let size = match class {
                    job::BASIC_LIMITS => job::BASIC_LIMITS_SIZE,
                    _ => size_of::<Limits>(),
                };
                bytes_of(&limits)[..size].into()
            }
            job::PROCESSES => {
                const HEAD: usize = 8;
                let ids: Vec<u64> = state.processes().iter().map(|one| one.id).collect();
                let fitting = (room.saturating_sub(HEAD) / size_of::<u64>()).min(ids.len());
                let head = [ids.len() as u32, fitting as u32];
                let head = head.into_iter().flat_map(u32::to_le_bytes);
                let ids = ids[..fitting].iter().flat_map(|id| id.to_le_bytes());
                head.chain(ids).collect()
            }
            job::INTERFACE => state.interface.to_le_bytes().into(),
            job::END_OF_TIME => (state.only_tells as u32).to_le_bytes().into(),
            job::PROCESSOR_RATE => {
                let rate = state.rate.as_ref();
                let (flags, value) = rate.map_or((0, 0), |rate| (rate.flags, rate.value));
                [flags, value]
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
                    .collect()
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        })
    }

    pub fn set_limits(self: &Arc<Self>, limits: Limits) -> Result<(), Status> {
        if limits.flags & job::AFFINITY != 0 {
            let present = u64::MAX >> (64 - crate::arch::processor::count().min(64));
            if limits.affinity == 0 || limits.affinity & !present != 0 {
                return Err(Status::INVALID_PARAMETER);
            }
        }
        let processes = {
            let mut state = self.state.lock();
            let limit = |flag, bytes| match limits.flags & flag {
                0 => NO_LIMIT,
                _ => bytes,
            };
            let process = limit(job::PROCESS_MEMORY, limits.process_memory);
            self.process_memory.store(process, Relaxed);
            let all = limit(job::JOB_MEMORY, limits.job_memory);
            self.job_memory.store(all, Relaxed);
            if limits.flags & job::JOB_TIME != 0 {
                state.period_start = state.accounting().user;
                self.done.set(false);
            }
            state.limits = limits;
            state.processes()
        };
        for process in processes {
            self.apply(&process);
        }
        if limits.flags & (job::PROCESS_TIME | job::JOB_TIME) != 0 {
            self.watch();
        }
        Ok(())
    }

    /// What changes in a process for being here.
    fn apply(&self, process: &Process) {
        let limits = self.state.lock().limits;
        if limits.flags & job::AFFINITY != 0 {
            process.set_affinity(limits.affinity);
        }
        if limits.flags & job::PRIORITY != 0 {
            process.force_priority_class(limits.priority as u8);
        }
    }

    pub fn set_port(&self, port: Arc<Port>, key: u64) {
        let mut state = self.state.lock();
        state.port = Some((port, key));
        for process in state.processes() {
            state.post(job::MESSAGE_NEW, process.id);
        }
    }

    pub fn set_interface(&self, forbidden: u32) {
        self.state.lock().interface = forbidden;
    }

    pub fn set_end_of_time(&self, only_tells: bool) {
        self.state.lock().only_tells = only_tells;
    }

    /// How much of the CPU it may use. Sharing it out by weights is not possible.
    pub fn set_rate(self: &Arc<Self>, flags: u32, value: u32) -> Result<(), Status> {
        const WHOLE: u32 = 10_000;
        let most = match flags & !job::RATE_TELLS {
            0 => {
                if let Some(old) = self.state.lock().rate.take() {
                    self.freeze(old.frozen, false);
                }
                return Ok(());
            }
            job::RATE_ENABLED => WHOLE,
            flags if flags == job::RATE_ENABLED | job::RATE_HARD => value,
            flags if flags == job::RATE_ENABLED | job::RATE_RANGE => value >> 16,
            flags if flags & job::RATE_WEIGHT != 0 => return Err(Status::NOT_SUPPORTED),
            _ => return Err(Status::INVALID_PARAMETER),
        };
        if !(1..=WHOLE).contains(&most) || value == 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        {
            let mut state = self.state.lock();
            let all = state.accounting();
            let frozen = state.rate.as_ref().is_some_and(|old| old.frozen);
            state.rate = Some(Rate {
                flags,
                value,
                most: most as u64,
                left: 0,
                used: all.user + all.kernel,
                at: ticks(),
                frozen,
            });
        }
        self.watch();
        Ok(())
    }

    fn freeze(&self, before: bool, now: bool) {
        if before != now {
            // Not with the lock: it wakes its threads.
            let processes = self.state.lock().processes();
            processes.iter().for_each(|process| process.freeze(now));
        }
    }

    // --- What is checked every so often ---

    fn watch(self: &Arc<Self>) {
        let mut watched = WATCHED.lock();
        let new = Arc::downgrade(self);
        if !watched.0.iter().any(|one| one.ptr_eq(&new)) {
            watched.0.push(new);
        }
        if !watched.1 {
            watched.1 = scheduler::spawn("trabajos", scheduler::NORMAL + 1, watch_all).is_ok();
        }
    }

    /// Whether it has exceeded something. Returns whether checking must go on.
    fn check(&self) -> bool {
        let mut doomed = Vec::new();
        let mut is_over = false;
        let mut frost = None;
        let goes_on = {
            let mut state = self.state.lock();
            if state.has(job::PROCESS_TIME) {
                let limit = state.limits.process_time;
                for process in state.processes() {
                    if !process.is_finished() && process.usage.times().user > limit {
                        state.post(job::MESSAGE_PROCESS_TIME, process.id);
                        state.terminated += 1;
                        doomed.push(process);
                    }
                }
            }
            if state.has(job::JOB_TIME) && state.accounting().period_user > state.limits.job_time {
                // There is only one notification.
                state.limits.flags &= !job::JOB_TIME;
                state.post(job::MESSAGE_JOB_TIME, 0);
                if !state.only_tells {
                    is_over = true;
                    let running = state.processes();
                    let running = running.into_iter().filter(|one| !one.is_finished());
                    doomed.extend(running);
                    state.terminated += doomed.len() as u32;
                }
            }
            if state.rate.is_some() {
                let all = state.accounting();
                let rate = state.rate.as_mut().expect("se acaba de mirar");
                frost = Some(rate.update(all.user + all.kernel));
            }
            state.rate.is_some() || state.has(job::PROCESS_TIME | job::JOB_TIME)
        };
        for process in doomed {
            process.ended_by_job.store(true, Relaxed);
            process.finish(Status::QUOTA_EXCEEDED);
        }
        if is_over {
            self.done.set(true);
        }
        if let Some((before, now)) = frost {
            self.freeze(before, now);
        }
        goes_on
    }
}

impl Rate {
    /// Deducts what has been spent and adds what is due for the time that has passed. Returns
    /// whether it was stopped and whether it should be.
    fn update(&mut self, used: i64) -> (bool, bool) {
        const UNITS_PER_TICK: u64 = 10_000_000 / TICKS_PER_SECOND;
        const WHOLE: u64 = 10_000;
        /// What it can save up, in ticks.
        const SAVED: u64 = 10;
        let now = ticks();
        let processors = crate::arch::processor::count() as u64;
        let per_tick = (UNITS_PER_TICK * processors * self.most / WHOLE) as i64;
        let earned = per_tick * (now - self.at) as i64;
        self.left = (self.left + earned - (used - self.used)).min(per_tick * SAVED as i64);
        (self.used, self.at) = (used, now);
        let before = self.frozen;
        self.frozen = self.left < 0;
        (before, self.frozen)
    }
}

fn watch_all() {
    loop {
        // Checked without the lock of the list: terminating a process can change it.
        let watched = WATCHED.lock().0.clone();
        let done: Vec<_> = watched
            .into_iter()
            .filter(|job| !job.upgrade().is_some_and(|job| job.check()))
            .collect();
        {
            let mut watched = WATCHED.lock();
            watched.0.retain(|job| {
                let is_done = done.iter().any(|other| other.ptr_eq(job));
                // Ha podido cambiar desde entonces.
                !is_done || job.upgrade().is_some_and(|job| job.needs_watching())
            });
            if watched.0.is_empty() {
                watched.1 = false;
                return;
            }
        }
        let next = ticks() + 2;
        scheduler::block(WaitFor::Key(0), Some(next), || ticks() < next);
    }
}

impl Job {
    fn needs_watching(&self) -> bool {
        let state = self.state.lock();
        state.rate.is_some() || state.has(job::PROCESS_TIME | job::JOB_TIME)
    }
}

// --- The processes ---

/// Puts a process into a job and into the ones that contain it.
pub fn assign(target: &Arc<Job>, process: &Arc<Process>) -> Result<(), Status> {
    let _hierarchy = HIERARCHY.lock();
    if process.is_finished() {
        return Err(Status::ACCESS_DENIED);
    }
    let own = process.jobs.lock().clone();
    if own.iter().any(|one| Arc::ptr_eq(one, target)) {
        return Ok(());
    }
    let mut chain = target.chain();
    let contains = |chain: &[Arc<Job>]| {
        chain.len() >= own.len() && own.iter().zip(chain).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    if !contains(&chain) {
        // Only one that has nothing yet can go inside its own.
        let is_new = chain.len() == 1 && target.state.lock().total == 0;
        let Some(inner) = own.last().filter(|_| is_new) else {
            return Err(Status::ACCESS_DENIED);
        };
        target.state.lock().parent = Some(inner.clone());
        chain = own.iter().cloned().chain([target.clone()]).collect();
    }
    let new = &chain[own.len()..];
    for job in new {
        let state = job.state.lock();
        if state.has(job::ACTIVE) && state.members.len() as u32 >= state.limits.active {
            state.post(job::MESSAGE_ACTIVE_LIMIT, 0);
            return Err(Status::QUOTA_EXCEEDED);
        }
    }
    for job in new {
        let mut state = job.state.lock();
        state.members.push(Arc::downgrade(process));
        state.total += 1;
        state.post(job::MESSAGE_NEW, process.id);
        let is_frozen = state.rate.as_ref().is_some_and(|rate| rate.frozen);
        drop(state);
        if is_frozen {
            process.freeze(true);
        }
    }
    process.space.lock().join(process.id, new);
    process.jobs.lock().extend_from_slice(new);
    new.iter().for_each(|job| job.apply(process));
    Ok(())
}

/// The jobs in which a child is born. `leaves` means that whoever creates it wants to take it out.
pub fn inherited(parent: &Process, leaves: bool) -> Result<Vec<Arc<Job>>, Status> {
    let mut jobs = parent.jobs.lock().clone();
    let is_inside = !jobs.is_empty();
    let count = jobs.len();
    while let Some(inner) = jobs.last() {
        let state = inner.state.lock();
        let free = state.has(job::SILENT_BREAKAWAY) || leaves && state.has(job::BREAKAWAY);
        drop(state);
        if !free {
            break;
        }
        jobs.pop();
    }
    match leaves && is_inside && jobs.len() == count {
        true => Err(Status::ACCESS_DENIED),
        false => Ok(jobs),
    }
}

/// Records it in its jobs when it has no threads left.
pub fn process_ended(process: &Process) {
    let jobs = process.jobs.lock().clone();
    let quiet = process.ended_by_job.load(Relaxed);
    // The severe NT error codes are those of a process that has not ended of its own will.
    let failed = process.exit_status().0 >> 28 == 0xC;
    for job in jobs.iter().rev() {
        let mut state = job.state.lock();
        let count = state.members.len();
        state
            .members
            .retain(|one| !core::ptr::eq(one.as_ptr(), process));
        if state.members.len() == count {
            continue;
        }
        add_usage(&mut state.ended, process);
        if !quiet {
            let message = match failed {
                true => job::MESSAGE_FAILED,
                false => job::MESSAGE_ENDED,
            };
            state.post(message, process.id);
        }
        if state.members.is_empty() {
            state.post(job::MESSAGE_EMPTY, 0);
            if state.ordered {
                job.done.set(true);
            }
        }
    }
}

/// Is it in one that does not let it do that with the windows or the clipboard?
pub fn is_forbidden(process: &Process, what: u32) -> bool {
    let jobs = process.jobs.lock();
    jobs.iter()
        .any(|job| job.state.lock().interface & what != 0)
}

/// Whether it is in that job or, if none is given, in any.
pub fn contains(job: Option<&Arc<Job>>, process: &Process) -> bool {
    let jobs = process.jobs.lock();
    match job {
        Some(job) => jobs.iter().any(|one| Arc::ptr_eq(one, job)),
        None => !jobs.is_empty(),
    }
}

/// The priority class it gets for being in one.
pub fn has_fixed_priority(process: &Process) -> bool {
    let jobs = process.jobs.lock();
    jobs.iter().any(|job| job.state.lock().has(job::PRIORITY))
}
