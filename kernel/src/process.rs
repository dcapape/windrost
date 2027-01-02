//! User processes and their threads.

use crate::arch::processor;
use crate::console::{self, Shared};
use crate::debug::{self, Debugger};
use crate::fs::{self, OpenOptions};
use crate::job::{self, Job};
use crate::memory::user::AddressSpace;
use crate::object::HandleTable;
use crate::pe::Image;
use crate::scheduler::{self, UserEntry, WaitFor};
use crate::security::{self, Token};
use crate::shared_page;
use crate::sync::{Mutex, SpinLock};
use crate::time;
use crate::trace::system::{self, kind};
use crate::wait::Mutant;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::ExceptionRecord;
use comun::nt::{
    IoCounters, NewProcess, Peb, ProcessParameters, ProcessTimes, STILL_ACTIVE, Status, Teb,
    UnicodeString, integrity, memory, priority, thread,
};
use core::mem::size_of;
use core::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering,
};

pub struct Process {
    pub id: u64,
    pub name: String,
    /// Full path of the program.
    pub path: String,
    pub usage: CpuUsage,
    pub io: IoUsage,
    /// Page table, for the scheduler, which cannot take a `Mutex`.
    pub root: u64,
    pub space: Mutex<AddressSpace>,
    pub handles: Mutex<HandleTable>,
    pub peb: u64,
    /// Functions of `ntdll` that the kernel enters. Zero if it is not loaded.
    pub entry_points: EntryPoints,
    /// Processes that are notified together of a Ctrl+Break.
    group: u64,
    /// Function that handles the console notifications, or zero.
    control_handler: AtomicU64,
    ignores_control_c: AtomicBool,
    console: Mutex<Option<Shared>>,
    parent: u64,
    /// The number of its session.
    session: AtomicU32,
    /// The computer cannot go on without it.
    is_critical: AtomicBool,
    /// When it is told that the computer is being turned off, and with which options.
    shutdown: AtomicU64,
    /// Processors on which its threads can run.
    affinity: AtomicU64,
    /// Priority class, one of `comun::nt::priority`.
    priority_class: AtomicU8,
    ending: Ending,
    /// One of its threads is waiting for the others to end: no new one may remain.
    closing: AtomicBool,
    /// Threads that have not finished yet.
    live: AtomicU32,
    ended: AtomicBool,
    /// The jobs it is in, starting with the one that contains the others.
    pub jobs: Mutex<Vec<Arc<Job>>>,
    /// It is one of them that has terminated it.
    pub ended_by_job: AtomicBool,
    pub token: Arc<Token>,
    /// Stopped for a moment for spending more CPU than its share.
    frozen: AtomicBool,
    /// Its debugger, and whether it does not care about the programs that this one opens.
    debugger: SpinLock<Option<(Arc<Debugger>, bool)>>,
    /// How many things its debugger still has to answer. Meanwhile it is stopped.
    debug_holds: AtomicU32,
    /// Its debugger knows it.
    pub is_announced: AtomicBool,
    /// The threads it has had, and those that have ended or are about to.
    started: AtomicU32,
    /// Its end has been taken care of.
    is_over: AtomicBool,
    left: AtomicU32,
    /// Where `ntdll` is.
    pub library: u64,
}

/// Whether something must finish, and with which code. They go together: that way nobody sees the
/// first without the second, and the first code to arrive is the one that counts.
struct Ending(AtomicU64);

impl Ending {
    const DECIDED: u64 = 1 << 32;

    const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Returns whether this call has decided it.
    fn decide(&self, status: Status) -> bool {
        let value = Self::DECIDED | status.0 as u64;
        self.0
            .compare_exchange(0, value, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    fn is_decided(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }

    /// Exit code, or `STILL_ACTIVE` if it has not been decided.
    fn status(&self) -> Status {
        match self.0.load(Ordering::Acquire) {
            0 => STILL_ACTIVE,
            value => Status(value as u32),
        }
    }
}

/// CPU time spent, which the scheduler records when switching threads.
pub struct CpuUsage {
    created: i64,
    /// Zero while it is still running.
    exited: AtomicI64,
    kernel: AtomicI64,
    user: AtomicI64,
}

impl CpuUsage {
    fn new() -> Self {
        Self {
            created: time::now(),
            exited: AtomicI64::new(0),
            kernel: AtomicI64::new(0),
            user: AtomicI64::new(0),
        }
    }

    pub fn add(&self, elapsed: i64, in_user_mode: bool) {
        let target = if in_user_mode {
            &self.user
        } else {
            &self.kernel
        };
        target.fetch_add(elapsed, Ordering::Relaxed);
    }

    fn finish(&self) {
        self.exited.store(time::now(), Ordering::Relaxed);
    }

    pub fn times(&self) -> ProcessTimes {
        ProcessTimes {
            created: self.created,
            exited: self.exited.load(Ordering::Relaxed),
            kernel: self.kernel.load(Ordering::Relaxed),
            user: self.user.load(Ordering::Relaxed),
        }
    }
}

/// What it has read and written with `NtReadFile` and `NtWriteFile`.
#[derive(Default)]
pub struct IoUsage {
    reads: AtomicU64,
    writes: AtomicU64,
    read_bytes: AtomicU64,
    write_bytes: AtomicU64,
}

impl IoUsage {
    pub fn add_read(&self, bytes: u64) {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.read_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn add_write(&self, bytes: u64) {
        self.writes.fetch_add(1, Ordering::Relaxed);
        self.write_bytes.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn counters(&self) -> IoCounters {
        IoCounters {
            reads: self.reads.load(Ordering::Relaxed),
            writes: self.writes.load(Ordering::Relaxed),
            read_bytes: self.read_bytes.load(Ordering::Relaxed),
            write_bytes: self.write_bytes.load(Ordering::Relaxed),
            ..IoCounters::default()
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct EntryPoints {
    /// Where any thread other than the first one starts.
    pub thread: u64,
    /// The one that dispatches exceptions.
    pub exception: u64,
    /// The one that calls what has been queued, with the context to go back to.
    pub apc: u64,
}

/// A call that a thread handles when it waits and allows it (`APC`).
#[derive(Clone, Copy)]
pub struct Apc {
    pub routine: u64,
    pub arguments: [u64; 3],
}

/// How many special ones are waiting in the whole system, so that interrupts do not have to look at
/// each thread.
static SPECIAL_APCS: AtomicU32 = AtomicU32::new(0);

pub fn has_special_apcs() -> bool {
    SPECIAL_APCS.load(Ordering::Relaxed) > 0
}

impl Drop for UserThread {
    fn drop(&mut self) {
        while self.take_special_apc().is_some() {}
    }
}

pub struct UserThread {
    pub id: u64,
    pub process: Arc<Process>,
    pub teb: u64,
    /// Function it started with.
    pub start: u64,
    pub usage: CpuUsage,
    /// Memory that is given back when the thread finishes: its stack and its TEB.
    regions: [Option<u64>; 2],
    /// Ports that are told when it ends.
    pub end_ports: SpinLock<Vec<Weak<crate::lpc::Port>>>,
    /// The credentials it has taken, if it does not use those of its process.
    pub token: SpinLock<Option<Arc<Token>>>,
    /// Mutexes it holds.
    pub mutants: SpinLock<Vec<Arc<Mutant>>>,
    apcs: SpinLock<VecDeque<Apc>>,
    apc_count: AtomicU32,
    /// Those that do not wait for the thread to allow it: they go in as soon as it is outside the
    /// kernel.
    special_apcs: SpinLock<VecDeque<Apc>>,
    special_count: AtomicU32,
    /// Times it has been told to stop. It only stops outside the kernel, where it cannot hold
    /// locks.
    suspended: AtomicU32,
    /// How far its priority is from that of its process.
    relative_priority: AtomicI32,
    ending: Ending,
    exited: AtomicBool,
    /// Where a read or a write is waiting, or zero.
    io_key: AtomicUsize,
    /// It has been asked to abandon it.
    io_cancelled: AtomicBool,
    /// Someone wants it to stop waiting, if its wait can be interrupted.
    is_alerted: AtomicBool,
    /// The debugger of its process knows it.
    pub is_announced: AtomicBool,
    /// Its four addresses, what has happened and what is watched.
    pub debug_registers: SpinLock<[u64; 6]>,
    /// The last exception that the processor gave it, to say so if the program ends badly: by then, it is
    /// usually not the one that is known.
    pub last_fault: SpinLock<Option<(ExceptionRecord, [u64; 16])>>,
    pub uses_debug_registers: AtomicBool,
}

/// Process and thread identifiers come from the same series. The first one given is the one after
/// `SYSTEM_PROCESS`.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(2);
    NEXT.fetch_add(1, Ordering::Relaxed) * 4
}

impl Drop for Process {
    fn drop(&mut self) {
        // Without threads, nobody may have ended it.
        if !self.is_over.load(Ordering::Acquire) {
            job::process_ended(self);
        }
    }
}

impl Process {
    pub fn new(name: &str, space: AddressSpace) -> Self {
        let id = next_id();
        Self {
            id,
            name: name.into(),
            path: String::new(),
            usage: CpuUsage::new(),
            io: IoUsage::default(),
            root: space.root(),
            space: Mutex::new(space),
            handles: Mutex::new(HandleTable::with_console(true)),
            peb: 0,
            entry_points: EntryPoints::default(),
            group: id,
            control_handler: AtomicU64::new(0),
            ignores_control_c: AtomicBool::new(false),
            console: Mutex::new(Some(Shared::MAIN)),
            parent: 0,
            session: AtomicU32::new(comun::nt::SESSION),
            is_critical: AtomicBool::new(false),
            shutdown: AtomicU64::new(FIRST_SHUTDOWN),
            affinity: AtomicU64::new(u64::MAX),
            priority_class: AtomicU8::new(priority::NORMAL),
            ending: Ending::new(),
            closing: AtomicBool::new(false),
            live: AtomicU32::new(0),
            ended: AtomicBool::new(false),
            debugger: SpinLock::new(None),
            debug_holds: AtomicU32::new(0),
            is_announced: AtomicBool::new(false),
            started: AtomicU32::new(0),
            is_over: AtomicBool::new(false),
            left: AtomicU32::new(0),
            library: 0,
            jobs: Mutex::new(Vec::new()),
            ended_by_job: AtomicBool::new(false),
            token: Token::new(integrity::HIGH),
            frozen: AtomicBool::new(false),
        }
    }

    /// How much it is trusted, one of `comun::nt::integrity`.
    pub fn level(&self) -> u32 {
        self.token.level()
    }

    /// Whose it is.
    pub fn who(&self) -> security::Who {
        self.token.who()
    }

    pub fn session(&self) -> u32 {
        self.session.load(Ordering::Relaxed)
    }

    /// It is also where the program itself looks for it.
    pub fn set_session(&self, session: u32) -> Result<(), Status> {
        self.session.store(session, Ordering::Relaxed);
        match self.peb {
            0 => Ok(()),
            peb => self.space.lock().write_value(peb + Peb::SESSION, &session),
        }
    }

    pub fn is_critical(&self) -> bool {
        self.is_critical.load(Ordering::Relaxed)
    }

    pub fn set_critical(&self, is_critical: bool) {
        self.is_critical.store(is_critical, Ordering::Relaxed);
    }

    /// The level, where the highest ones go first, and the options.
    pub fn shutdown_order(&self) -> [u32; 2] {
        let both = self.shutdown.load(Ordering::Relaxed);
        [both as u32, (both >> 32) as u32]
    }

    pub fn set_shutdown_order(&self, [level, options]: [u32; 2]) {
        let both = level as u64 | (options as u64) << 32;
        self.shutdown.store(both, Ordering::Relaxed);
    }

    /// Stops all its threads, including those it creates, until it is allowed to go on.
    pub fn freeze(&self, frozen: bool) {
        self.frozen.store(frozen, Ordering::Release);
        scheduler::interrupt(self);
    }

    pub fn debugger(&self) -> Option<Arc<Debugger>> {
        self.debugger.lock().as_ref().map(|(it, _)| it.clone())
    }

    /// The one that the programs it opens have.
    pub fn debugger_of_children(&self) -> Option<Arc<Debugger>> {
        let debugger = self.debugger.lock();
        let (it, only_this) = debugger.as_ref()?;
        (!only_this).then(|| it.clone())
    }

    /// `false` if it already had one.
    pub fn set_debugger(&self, new: &Arc<Debugger>, only_this: bool) -> bool {
        let mut debugger = self.debugger.lock();
        let is_free = debugger.is_none();
        if is_free {
            *debugger = Some((new.clone(), only_this));
        }
        is_free
    }

    pub fn forget_debugger(&self) {
        let old = self.debugger.lock().take();
        drop(old);
    }

    /// Stops it until `leave_hold`, as many times as it is asked for.
    pub fn hold_for_debugger(&self) {
        self.debug_holds.fetch_add(1, Ordering::AcqRel);
        scheduler::interrupt(self);
    }

    pub fn leave_hold(&self) {
        if self.debug_holds.fetch_sub(1, Ordering::AcqRel) == 1 {
            scheduler::interrupt(self);
        }
    }

    /// Resumes the stopped threads, if they have not been stopped more times.
    pub fn resume(&self) {
        scheduler::interrupt_if(self, |thread| thread.release().is_some());
    }

    /// Stops all its threads. They have to be resumed as many times as they are stopped.
    pub fn suspend(&self) {
        scheduler::interrupt_if(self, |thread| thread.hold().is_ok());
    }

    pub fn priority_class(&self) -> u8 {
        self.priority_class.load(Ordering::Relaxed)
    }

    /// Priority of its threads that do not ask for another.
    pub fn base_priority(&self) -> u8 {
        match self.priority_class() {
            priority::IDLE => 4,
            priority::BELOW_NORMAL => 6,
            priority::ABOVE_NORMAL => 10,
            priority::HIGH => 13,
            _ => scheduler::NORMAL,
        }
    }

    /// Changes the priority class. No program can be above the keyboard, so real-time becomes high,
    /// as in Windows without permission for it.
    pub fn set_priority_class(&self, class: u8) -> Result<(), Status> {
        if !(priority::IDLE..=priority::ABOVE_NORMAL).contains(&class) {
            return Err(Status::INVALID_PARAMETER);
        }
        // If a job decides it, it is not changed, and this is not reported, as in Windows.
        if !job::has_fixed_priority(self) {
            self.force_priority_class(class);
        }
        Ok(())
    }

    /// The one set by the job it is in.
    pub fn force_priority_class(&self, class: u8) {
        let class = match class {
            priority::REAL_TIME => priority::HIGH,
            class => class,
        };
        self.priority_class.store(class, Ordering::Relaxed);
        scheduler::update_priority(self, |_| true);
    }

    /// Adds a thread, which will be able to run from that moment on unless it is requested stopped.
    pub fn start(
        self: &Arc<Self>,
        entry: UserEntry,
        id: u64,
        teb: u64,
        regions: [Option<u64>; 2],
        suspended: bool,
    ) -> Result<Arc<UserThread>, Status> {
        let thread = Arc::new(UserThread {
            id,
            process: self.clone(),
            teb,
            start: entry.rcx,
            usage: CpuUsage::new(),
            regions,
            token: SpinLock::new(None),
            mutants: SpinLock::new(Vec::new()),
            end_ports: SpinLock::new(Vec::new()),
            apcs: SpinLock::new(VecDeque::new()),
            apc_count: AtomicU32::new(0),
            special_apcs: SpinLock::new(VecDeque::new()),
            special_count: AtomicU32::new(0),
            suspended: AtomicU32::new(suspended as u32),
            relative_priority: AtomicI32::new(0),
            ending: Ending::new(),
            exited: AtomicBool::new(false),
            io_key: AtomicUsize::new(0),
            io_cancelled: AtomicBool::new(false),
            is_alerted: AtomicBool::new(false),
            is_announced: AtomicBool::new(false),
            debug_registers: SpinLock::new([0; 6]),
            last_fault: SpinLock::new(None),
            uses_debug_registers: AtomicBool::new(false),
        });
        self.live.fetch_add(1, Ordering::Relaxed);
        self.started.fetch_add(1, Ordering::AcqRel);
        // Its debugger must know about it before it does anything.
        self.hold_for_debugger();
        let spawned = scheduler::spawn_user(thread.clone(), entry, suspended);
        if spawned.is_ok() {
            debug::announce(&thread);
        }
        self.leave_hold();
        spawned.map_err(|_| {
            self.live.fetch_sub(1, Ordering::Relaxed);
            self.started.fetch_sub(1, Ordering::AcqRel);
            Status::NO_MEMORY
        })?;
        system::thread(&thread, kind::START);
        // Whoever terminates the process, or its other threads, first records it and then notifies
        // those in the table. This one is already in it: either it has been seen, or it is seen
        // here.
        if self.closing.load(Ordering::Acquire) {
            thread.doom(Status::SUCCESS);
        }
        if thread.is_doomed() {
            scheduler::interrupt_if(self, |other| other.id == id);
        }
        Ok(thread)
    }

    /// Creates another thread with its stack and its TEB.
    pub fn create_thread(
        self: &Arc<Self>,
        start: u64,
        argument: u64,
        stack_size: u64,
        suspended: bool,
    ) -> Result<Arc<UserThread>, Status> {
        let id = next_id();
        let (stack, top, teb) = {
            let mut space = self.space.lock();
            let (stack, top) = space.reserve_stack(stack_size)?;
            let teb = create_teb(&mut space, None, self.id, id, self.peb, (stack, top))
                .inspect_err(|_| {
                    let _ = space.release(stack);
                })?;
            (stack, top, teb)
        };
        let entry = UserEntry {
            rip: self.entry_points.thread,
            rsp: top - ENTRY_FRAME,
            rcx: start,
            rdx: argument,
        };
        self.start(entry, id, teb, [Some(stack), Some(teb)], suspended)
            .inspect_err(|_| {
                let mut space = self.space.lock();
                let _ = space.release(stack);
                let _ = space.release(teb);
            })
    }

    /// Marks the process as finished, closes whatever it had open and notifies its threads, which
    /// end as soon as they leave the kernel.
    pub fn finish(&self, status: Status) {
        if !self.ending.decide(status) {
            return;
        }
        // While its ports are still open.
        for thread in scheduler::threads_of(self) {
            crate::lpc::thread_ended(&thread);
        }
        let open = self.handles.lock().close_all();
        scheduler::interrupt(self);
        drop(open);
        fs::locks::forget_process(self.id);
        // Nobody else will do it if it has never had a thread.
        if self.started.load(Ordering::Acquire) == 0 {
            self.end(status);
        }
    }

    /// What is left to do when it has no threads.
    fn end(&self, status: Status) {
        if self.is_over.swap(true, Ordering::AcqRel) {
            return;
        }
        self.finish(status);
        if self.is_critical() {
            crate::session::critical_ended(self, self.exit_status());
        }
        self.usage.finish();
        job::process_ended(self);
        crate::display::process_ended(self.id);
        system::process(self, kind::END);
        // Frees its memory now, and with it the files of its program and its DLLs.
        self.space.lock().clear();
        self.ended.store(true, Ordering::Release);
        self.detach_console();
        scheduler::wake(self.exit_key());
    }

    /// Terminates all the threads but one, and waits for them to finish.
    pub fn finish_others(&self, survivor: &UserThread, status: Status) {
        self.closing.store(true, Ordering::Release);
        scheduler::interrupt_if(self, |thread| {
            let other = thread.id != survivor.id;
            if other {
                thread.doom(status);
            }
            other
        });
        let waiting = || self.live.load(Ordering::Acquire) > 1 && !survivor.is_doomed();
        while waiting() {
            scheduler::block_while(self.live_key(), waiting);
        }
        // If another thread has done the same at the same time, that one keeps waiting.
        if !survivor.is_doomed() {
            self.closing.store(false, Ordering::Release);
        }
    }

    fn live_key(&self) -> usize {
        &raw const self.live as usize
    }

    pub fn is_finished(&self) -> bool {
        self.ending.is_decided()
    }

    /// Processors on which its threads can run: one bit for each.
    pub fn affinity(&self) -> u64 {
        self.affinity.load(Ordering::Relaxed)
    }

    /// Changes those of all its threads and those that new ones will have.
    pub fn set_affinity(&self, affinity: u64) {
        self.affinity.store(affinity, Ordering::Relaxed);
        scheduler::set_affinity(self, |_| true, affinity);
    }

    pub fn parent(&self) -> u64 {
        self.parent
    }

    pub fn set_control_handler(&self, address: u64) {
        self.control_handler.store(address, Ordering::Relaxed);
    }

    pub fn ignore_control_c(&self, ignore: bool) {
        self.ignores_control_c.store(ignore, Ordering::Relaxed);
    }

    /// The console it is attached to.
    pub fn console(&self) -> Option<Shared> {
        self.console.lock().clone()
    }

    /// Attaches it to a console if it has none.
    pub fn attach_console(&self, new: Shared) -> bool {
        let mut console = self.console.lock();
        let free = console.is_none();
        if free {
            *console = Some(new);
        }
        free
    }

    /// Detaches it from its own, and returns it.
    pub fn detach_console(&self) -> Option<Shared> {
        let old = self.console.lock().take();
        if let Some(old) = &old {
            console::process_ended(old);
        }
        old
    }

    /// Have all its threads finished?
    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    pub fn exit_key(&self) -> usize {
        &raw const self.ended as usize
    }

    /// Exit code, or `STILL_ACTIVE` if it is still running.
    pub fn exit_status(&self) -> Status {
        self.ending.status()
    }
}

/// A thread that waits for the end of a read or a write.
pub struct IoWait<'a>(&'a UserThread);

impl IoWait<'_> {
    /// Has it been asked to abandon it?
    pub fn is_cancelled(&self) -> bool {
        self.0.io_cancelled.load(Ordering::Acquire)
    }
}

impl Drop for IoWait<'_> {
    fn drop(&mut self) {
        self.0.io_key.store(0, Ordering::Release);
    }
}

impl UserThread {
    /// The level with which it acts.
    pub fn level(&self) -> u32 {
        let own = self.token.lock().clone();
        own.map_or_else(|| self.process.level(), |token| token.level())
    }

    /// Who it acts for.
    pub fn who(&self) -> security::Who {
        let own = self.token.lock().clone();
        own.as_ref().unwrap_or(&self.process.token).who()
    }

    /// Starts waiting on a key for something that another thread can cancel.
    pub fn wait_io(&self, key: usize) -> IoWait<'_> {
        self.io_cancelled.store(false, Ordering::Release);
        self.io_key.store(key, Ordering::Release);
        IoWait(self)
    }

    /// Makes it abandon the read or write it is waiting on, if any.
    pub fn cancel_io(&self) -> bool {
        let key = self.io_key.load(Ordering::Acquire);
        if key == 0 {
            return false;
        }
        self.io_cancelled.store(true, Ordering::Release);
        scheduler::wake(key);
        true
    }

    /// Must it finish as soon as it leaves the kernel?
    pub fn is_doomed(&self) -> bool {
        self.ending.is_decided() || self.process.is_finished()
    }

    /// Orders it to finish. The caller must wake it if it is not the current one.
    pub fn doom(&self, status: Status) {
        self.ending.decide(status);
    }

    /// Leaves a call for when the thread can handle it.
    pub fn queue_apc(&self, apc: Apc) {
        {
            let mut apcs = self.apcs.lock();
            apcs.push_back(apc);
            self.apc_count.store(apcs.len() as u32, Ordering::Relaxed);
        }
        scheduler::wake(self.apc_key());
    }

    /// Leaves a call that interrupts the program. Waits that allow calls also end.
    pub fn queue_special_apc(&self, apc: Apc) {
        {
            let mut apcs = self.special_apcs.lock();
            apcs.push_back(apc);
            SPECIAL_APCS.fetch_add(1, Ordering::Relaxed);
            self.special_count
                .store(apcs.len() as u32, Ordering::Relaxed);
        }
        scheduler::wake(self.apc_key());
        scheduler::interrupt_running(self);
    }

    pub fn take_special_apc(&self) -> Option<Apc> {
        let mut apcs = self.special_apcs.lock();
        let apc = apcs.pop_front();
        if apc.is_some() {
            SPECIAL_APCS.fetch_sub(1, Ordering::Relaxed);
        }
        self.special_count
            .store(apcs.len() as u32, Ordering::Relaxed);
        apc
    }

    pub fn has_special_apc(&self) -> bool {
        self.special_count.load(Ordering::Relaxed) > 0
    }

    pub fn take_apc(&self) -> Option<Apc> {
        let mut apcs = self.apcs.lock();
        let apc = apcs.pop_front();
        self.apc_count.store(apcs.len() as u32, Ordering::Relaxed);
        apc
    }

    pub fn alert(&self) {
        self.is_alerted.store(true, Ordering::Release);
        scheduler::wake(self.apc_key());
    }

    pub fn is_alerted(&self) -> bool {
        self.is_alerted.load(Ordering::Acquire)
    }

    /// Whether it had been alerted. From then on it is not.
    pub fn take_alert(&self) -> bool {
        self.is_alerted.swap(false, Ordering::AcqRel)
    }

    pub fn has_apc(&self) -> bool {
        self.apc_count.load(Ordering::Relaxed) > 0 || self.has_special_apc()
    }

    pub fn apc_key(&self) -> usize {
        &raw const self.apc_count as usize
    }

    pub fn has_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    pub fn exit_key(&self) -> usize {
        &raw const self.exited as usize
    }

    pub fn suspend_key(&self) -> usize {
        &raw const self.suspended as usize
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::Relaxed) > 0
    }

    /// Whether it must not return to the program until it is resumed.
    pub fn is_held(&self) -> bool {
        let is_frozen = self.process.frozen.load(Ordering::Acquire);
        let is_debugged = self.process.debug_holds.load(Ordering::Acquire) > 0;
        (self.is_suspended() || is_frozen || is_debugged) && !self.is_doomed()
    }

    /// Records that it must stop. Returns how many times it was already stopped.
    fn hold(&self) -> Result<u32, Status> {
        const MAXIMUM: u32 = 127;
        let add = |count: u32| (count < MAXIMUM).then_some(count + 1);
        self.suspended
            .try_update(Ordering::Relaxed, Ordering::Relaxed, add)
            .map_err(|_| Status::SUSPEND_COUNT_EXCEEDED)
    }

    /// The opposite. If it was not stopped, `None`.
    fn release(&self) -> Option<u32> {
        let subtract = |count: u32| count.checked_sub(1);
        self.suspended
            .try_update(Ordering::Relaxed, Ordering::Relaxed, subtract)
            .ok()
    }

    /// Stops it as soon as it leaves the kernel. Returns how many times it was stopped.
    pub fn suspend(&self) -> Result<u32, Status> {
        if self.is_doomed() {
            return Err(Status::THREAD_IS_TERMINATING);
        }
        let before = self.hold()?;
        scheduler::interrupt_if(&self.process, |other| other.id == self.id);
        Ok(before)
    }

    /// Resumes it if it has not been stopped more times. Returns how many times it was.
    pub fn resume(&self) -> u32 {
        let before = self.release().unwrap_or(0);
        scheduler::wake(self.suspend_key());
        before
    }

    /// Waits, being the thread itself and about to return to the program, to be resumed.
    pub fn park(&self) {
        while self.is_held() {
            scheduler::block_while(self.suspend_key(), || self.is_held());
        }
    }

    pub fn relative_priority(&self) -> i32 {
        self.relative_priority.load(Ordering::Relaxed)
    }

    pub fn priority(&self) -> u8 {
        /// The highest of a program that is not real-time.
        const HIGHEST: i32 = 15;
        match self.relative_priority() {
            thread::LOWEST_PRIORITY => 1,
            thread::HIGHEST_PRIORITY => HIGHEST as u8,
            relative => (self.process.base_priority() as i32 + relative).clamp(1, HIGHEST) as u8,
        }
    }

    pub fn set_relative_priority(&self, relative: i32) -> Result<(), Status> {
        let extremes = [thread::LOWEST_PRIORITY, thread::HIGHEST_PRIORITY];
        if !(-2..=2).contains(&relative) && !extremes.contains(&relative) {
            return Err(Status::INVALID_PARAMETER);
        }
        self.relative_priority.store(relative, Ordering::Relaxed);
        scheduler::update_priority(&self.process, |other| other.id == self.id);
        Ok(())
    }

    pub fn exit_status(&self) -> Status {
        self.ending.status()
    }
}

/// All the processes, from the oldest to the newest.
static ALL: Mutex<Vec<Weak<Process>>> = Mutex::new(Vec::new());

/// Running processes.
pub fn all() -> Vec<Arc<Process>> {
    let mut all = ALL.lock();
    all.retain(|process| process.strong_count() > 0);
    let running = all.iter().filter_map(Weak::upgrade);
    running.filter(|process| !process.is_finished()).collect()
}

/// The process with that identifier, even if it has already finished, if someone keeps it.
pub fn find(id: u64) -> Option<Arc<Process>> {
    let all: Vec<_> = ALL.lock().iter().filter_map(Weak::upgrade).collect();
    all.into_iter().find(|process| process.id == id)
}

/// Processes attached to a console.
pub fn on_console(console: &Shared) -> Vec<Arc<Process>> {
    let mut found = all();
    found.retain(|process| process.console().as_ref() == Some(console));
    found
}

/// Notifies the processes of a console, or only a group, of a Ctrl+C. Those that do not handle it
/// finish.
pub fn send_control(console: &Shared, event: u32, group: u64) -> bool {
    const STACK: u64 = 64 << 10;
    let mut processes = on_console(console);
    processes.retain(|process| group == 0 || process.group == group);
    for process in processes.iter().rev() {
        let ignores = process.ignores_control_c.load(Ordering::Relaxed);
        if ignores && event == comun::nt::console::CONTROL_C {
            continue;
        }
        let handled = match process.control_handler.load(Ordering::Relaxed) {
            0 => false,
            handler => process
                .create_thread(handler, event as u64, STACK, false)
                .is_ok(),
        };
        if !handled {
            process.finish(Status::CONTROL_C_EXIT);
        }
    }
    !processes.is_empty()
}

/// Notifies all the programs with a console that the machine is turned off, and gives them a while.
/// Those that do not handle it finish. Those with a higher level (`SetProcessShutdownParameters`) go
/// first, and the others wait for them.
pub fn tell_consoles_of_end(is_all: bool) {
    const STACK: u64 = 64 << 10;
    const PATIENCE_MS: u64 = 5000;
    let mut processes = all();
    processes.retain(|process| process.console().is_some() && !process.is_finished());
    processes.retain(|process| is_all || process.token.ends_with_session());
    let event = match is_all {
        true => comun::nt::console::CONTROL_SHUTDOWN,
        false => comun::nt::console::CONTROL_SIGN_OUT,
    };
    let start = |process: &Arc<Process>| {
        let handler = process.control_handler.load(Ordering::Relaxed);
        (handler != 0)
            .then(|| {
                process
                    .create_thread(handler, event as u64, STACK, false)
                    .ok()
            })
            .flatten()
    };
    let level = |process: &Arc<Process>| process.shutdown_order()[0];
    processes.sort_by_key(|process| core::cmp::Reverse(level(process)));
    let limit = scheduler::deadline(PATIENCE_MS);
    for same in processes.chunk_by(|a, b| level(a) == level(b)) {
        let threads: Vec<_> = same.iter().filter_map(start).collect();
        for thread in threads {
            scheduler::block(WaitFor::Key(thread.exit_key()), Some(limit), || {
                !thread.has_exited()
            });
        }
    }
}

/// Ends all the programs of whoever has signed in, and those that they opened as another user.
pub fn end_session() {
    const PATIENCE_MS: u64 = 10_000;
    let limit = scheduler::deadline(PATIENCE_MS);
    // While some end, others may open more.
    loop {
        let mut processes = all();
        processes.retain(|process| process.token.ends_with_session());
        if processes.is_empty() || scheduler::ticks() >= limit {
            return;
        }
        for process in &processes {
            process.finish(Status::SIGNED_OUT);
        }
        for process in processes {
            scheduler::block(WaitFor::Key(process.exit_key()), Some(limit), || {
                !process.has_ended()
            });
        }
    }
}

/// Terminates the current user thread.
pub fn exit_thread() -> ! {
    {
        let thread = scheduler::current_thread().expect("solo para hilos de usuario");
        let process = &thread.process;
        system::thread(&thread, kind::END);
        let left = process.left.fetch_add(1, Ordering::AcqRel) + 1;
        debug::thread_ends(&thread, left == process.started.load(Ordering::Acquire));
        let mutants = core::mem::take(&mut *thread.mutants.lock());
        mutants.iter().for_each(|mutant| mutant.abandon());
        crate::window::thread_ended(&thread);
        crate::driver::thread_ended(&thread);
        crate::lpc::thread_ended(&thread);
        if process.is_finished() {
            thread.doom(process.exit_status());
        } else {
            let mut space = process.space.lock();
            for region in thread.regions.into_iter().flatten() {
                let _ = space.release(region);
            }
        }
        let last = process.live.fetch_sub(1, Ordering::AcqRel) == 1;
        if last {
            // A process without threads finishes with the code of the last one.
            process.end(thread.exit_status());
        }
        scheduler::wake(process.live_key());
        thread.usage.finish();
        thread.exited.store(true, Ordering::Release);
        scheduler::wake(thread.exit_key());
    }
    scheduler::exit()
}

/// Waits from the kernel for a process to end and returns its exit code.
pub fn wait(process: &Process) -> Status {
    while !process.has_ended() {
        scheduler::block_while(process.exit_key(), || !process.has_ended());
    }
    process.exit_status()
}

const SYSTEM_DLL: &str = r"C:\Windows\System32\ntdll.dll";
/// The Windows one and `HOME`, which `ssh` and other programs born in Unix look for without
/// checking `USERPROFILE`. Without `DXVK_LOG_LEVEL`, each program with Direct3D would leave a file
/// with its messages in the current folder; without the two of `VKD3D`, those with Direct3D 12
/// would write theirs in the console, and leave there a file with their shaders. With
/// `GALLIVM_PERF=nopt`, lavapipe and llvmpipe compile the shaders in half the time, which is what
/// takes longest when opening a program with a window, and in exchange they draw somewhat more
/// slowly. Programs made with GPUI have to be told to put the image in the window directly, because
/// there is no `dcomp.dll`. `PINGET_SOURCE_MODE` prevents Pinget, which here is `winget`, from
/// asking the system's `winget` for its sources: it would call itself endlessly. Near the end of
/// the `PATH` are the commands of what it and Rustyard install, and last, the DLLs that draw: those
/// that `gestor` installs come before them. With `MI_OS_FIRST` (see `FIRST_PROGRAM`), `kernel32`
/// adds what the registry has.
pub const DEFAULT_ENVIRONMENT: &str = "ALLUSERSPROFILE=C:\\ProgramData\0\
    APPDATA=C:\\Users\\usuario\\AppData\\Roaming\0COMPUTERNAME=WINDROST\0\
    ComSpec=C:\\Windows\\System32\\cmd.exe\0\
    DXVK_LOG_LEVEL=none\0\
    GALLIVM_PERF=nopt\0GPUI_DISABLE_DIRECT_COMPOSITION=1\0\
    HOME=C:\\Users\\usuario\0HOMEDRIVE=C:\0HOMEPATH=\\Users\\usuario\0\
    LOCALAPPDATA=C:\\Users\\usuario\\AppData\\Local\0OS=Windows_NT\0\
    PATH=C:\\Windows\\System32;C:\\Windows;C:\\Program Files\\Gestor\\bin;C:\\Pruebas;\
    C:\\Windows\\Unix;\
    C:\\Users\\usuario\\AppData\\Local\\Microsoft\\WinGet\\Links;\
    C:\\Users\\usuario\\AppData\\Local\\rustyard\\bin;C:\\Windows\\Graphics\0\
    MI_OS_FIRST=1\0\
    PATHEXT=.COM;.EXE;.BAT;.CMD\0PINGET_SOURCE_MODE=private\0\
    PROCESSOR_ARCHITECTURE=AMD64\0ProgramData=C:\\ProgramData\0\
    ProgramFiles=C:\\Program Files\0ProgramW6432=C:\\Program Files\0\
    PUBLIC=C:\\Users\\Public\0SystemDrive=C:\0\
    SystemRoot=C:\\Windows\0TEMP=C:\\Temp\0TMP=C:\\Temp\0\
    USERNAME=usuario\0USERPROFILE=C:\\Users\\usuario\0\
    VKD3D_DEBUG=none\0VKD3D_SHADER_CACHE_PATH=0\0\
    windir=C:\\Windows\0\0";
const TEB_OFFSET: u64 = 0x1000;
const TEB_SIZE: u64 = 0x2000;
const PARAMETERS_OFFSET: u64 = 0x3000;
const TEXTS_OFFSET: u64 = 0x4000;
const MAX_PATH_BYTES: u16 = 520;
/// As after a `call`: room for the return address and the 32 bytes of the calling convention.
const ENTRY_FRAME: u64 = 0x28;

fn create_teb(
    space: &mut AddressSpace,
    at: Option<u64>,
    process_id: u64,
    thread_id: u64,
    peb: u64,
    (stack_limit, stack_base): (u64, u64),
) -> Result<u64, Status> {
    let teb = match at {
        Some(address) => address,
        None => {
            let (base, _) = space.reserve_apart(TEB_SIZE)?;
            space
                .commit(base, TEB_SIZE, memory::READ_WRITE)
                .inspect_err(|_| {
                    let _ = space.release(base);
                })?;
            base
        }
    };
    space.write_value(
        teb,
        &Teb {
            exception_list: 0,
            stack_base,
            stack_limit: stack_limit + crate::memory::PAGE_SIZE,
            reserved0: [0, Teb::NO_FIBER, 0],
            self_pointer: teb,
            environment: 0,
            process_id,
            thread_id,
            rpc_handle: 0,
            tls_pointer: 0,
            peb,
            last_error: 0,
        },
    )?;
    Ok(teb)
}

/// What a new process receives from whoever creates it.
pub struct Creation<'a> {
    pub path: &'a str,
    pub command_line: &'a [u16],
    pub directory: &'a str,
    /// Strings ending in a null, and one more at the end.
    pub environment: &'a [u16],
    pub handles: HandleTable,
    pub standard: [u64; 3],
    pub suspended: bool,
    pub parent: Option<&'a Process>,
    /// Those of `NewProcess::flags`.
    pub flags: u64,
    /// The console in which it is opened, if one has been chosen.
    pub console: Option<Shared>,
    /// The jobs in which it is born.
    pub jobs: Vec<Arc<Job>>,
    pub token: Arc<Token>,
    /// And whether it does not care about the programs that this one opens.
    pub debugger: Option<(Arc<Debugger>, bool)>,
    /// The program, if it is not the one on the disk.
    pub image: Option<Arc<Image>>,
    /// The one of these threads that is asking for a copy of its process, and goes on.
    pub asks: Option<u64>,
}

/// Runs an `.exe` on the console and waits for it to finish.
pub fn run(path: &str, arguments: &str, interactive: bool, level: u32) -> Result<Status, Status> {
    let command_line = if arguments.is_empty() {
        alloc::format!("\"{path}\"")
    } else {
        alloc::format!("\"{path}\" {arguments}")
    };
    let command_line: Vec<u16> = command_line.encode_utf16().collect();
    let environment: Vec<u16> = DEFAULT_ENVIRONMENT.encode_utf16().collect();
    let (process, _) = create(Creation {
        path,
        command_line: &command_line,
        directory: r"C:\",
        environment: &environment,
        handles: HandleTable::with_console(interactive),
        standard: crate::object::STANDARD,
        suspended: false,
        parent: None,
        flags: 0,
        console: None,
        jobs: Vec::new(),
        token: Token::new(level),
        debugger: None,
        image: None,
        asks: None,
    })?;
    Ok(wait(&process))
}

/// Those of `keeper::SERVICES` that are open.
static OPEN: [Mutex<Option<Arc<Process>>>; keeper::SERVICES.len()] =
    [const { Mutex::new(None) }; keeper::SERVICES.len()];

/// The place in `keeper::SERVICES` of a program of the system that is going to be opened.
fn place_in_services(new: &Creation) -> Option<usize> {
    let is_of_system = new.token.level() >= integrity::SYSTEM && new.parent.is_some();
    let mut all = keeper::SERVICES.iter();
    all.position(|one| is_of_system && one.1.eq_ignore_ascii_case(new.path))
}

/// Opens one of those in `keeper::SERVICES`, if it is not open and nobody else takes care of it. It
/// inherits nothing from whoever needs it.
pub fn start_service(which: usize) -> Result<(), Status> {
    if crate::session::is_kept(which) {
        // Whoever asks for it tries again until it listens.
        return Ok(());
    }
    let mut open = OPEN[which].lock();
    if open.as_ref().is_some_and(|process| !process.has_ended()) {
        return Ok(());
    }
    let path = keeper::SERVICES[which].1;
    let command_line: Vec<u16> = path.encode_utf16().collect();
    let environment: Vec<u16> = DEFAULT_ENVIRONMENT.encode_utf16().collect();
    let (process, _) = create_any(Creation {
        path,
        command_line: &command_line,
        directory: r"C:\Windows\System32",
        environment: &environment,
        handles: HandleTable::with_console(false),
        standard: crate::object::STANDARD,
        suspended: false,
        parent: None,
        flags: NewProcess::NO_CONSOLE,
        console: None,
        jobs: Vec::new(),
        token: Token::new(integrity::SYSTEM),
        debugger: None,
        image: None,
        asks: None,
    })?;
    // These two ask whoever uses the machine.
    if [keeper::PIPE, keeper::CONSENT].contains(&keeper::SERVICES[which].0) {
        process.set_session(comun::nt::SESSION)?;
    }
    *open = Some(process);
    Ok(())
}

/// What a program says about turning the computer off if it says nothing: as in Windows.
const FIRST_SHUTDOWN: u64 = 0x280;

/// The console of a program of those that use it: that of whoever opens it, if it has one, or a new
/// one in its own window.
fn choose_console(new: &mut Creation) -> Option<Shared> {
    if let Some(console) = new.console.take() {
        new.handles.use_console(&mut new.standard, &console);
        return Some(console);
    }
    let wants_new = new.flags & NewProcess::NEW_CONSOLE != 0;
    let inherited = match new.parent {
        Some(parent) => parent.console(),
        None => Some(Shared::MAIN),
    };
    if let Some(console) = inherited.filter(|_| !wants_new) {
        return Some(console);
    }
    if !crate::desktop::is_ready() {
        return (!wants_new).then_some(Shared::MAIN);
    }
    // One that only talks to the program that opens it needs no window.
    if !wants_new && !new.handles.needs_console(&new.standard) {
        return Some(Shared::MAIN);
    }
    let console = console::create();
    console.set_title(new.path.encode_utf16().collect());
    new.handles.use_console(&mut new.standard, &console);
    Some(console)
}

/// Finishes one with what it has from its creator: its handles, credentials, jobs and debugger.
fn adopt(mut process: Process, new: Creation) -> Result<Arc<Process>, Status> {
    process.handles = Mutex::new(new.handles);
    process.token = new.token;
    let new_group = new.flags & NewProcess::NEW_GROUP != 0;
    // Those of the system stay in the session of whoever opens them. The others are always of whoever
    // uses the machine.
    let session = match process.token.is_of_system() {
        true => new.parent.map_or(0, Process::session),
        false => comun::nt::SESSION,
    };
    process.set_session(session)?;
    if let Some(parent) = new.parent {
        process.parent = parent.id;
        process.affinity = AtomicU64::new(parent.affinity());
        if !new_group {
            process.group = parent.group;
        }
        // What a low-priority program opens must not get in the way either.
        let class = parent.priority_class();
        if matches!(class, priority::IDLE | priority::BELOW_NORMAL) {
            process.priority_class = AtomicU8::new(class);
        }
        let ignores = new_group || parent.ignores_control_c.load(Ordering::Relaxed);
        process.ignores_control_c = AtomicBool::new(ignores);
    }
    let process = Arc::new(process);
    match (new.flags >> NewProcess::PRIORITY) as u8 {
        0 => {}
        class => process.set_priority_class(class)?,
    }
    {
        // A weak reference keeps the memory of an already finished process.
        let mut all = ALL.lock();
        all.retain(|process| process.strong_count() > 0);
        all.push(Arc::downgrade(&process));
    }
    let prepare = || {
        if let Some((debugger, only_this)) = &new.debugger {
            debugger.start(&process, *only_this, || {})?;
        }
        new.jobs
            .iter()
            .try_for_each(|one| job::assign(one, &process))
    };
    // If it never gets to start, it does not stay in any job either.
    prepare().inspect_err(|_| job::process_ended(&process))?;
    system::process(&process, kind::START);
    Ok(process)
}

/// Another process with the same memory as its parent and without threads.
fn copy(new: Creation) -> Result<Arc<Process>, Status> {
    let parent = new.parent.ok_or(Status::INVALID_PARAMETER)?;
    let mut threads = scheduler::threads_of(parent);
    threads.retain(|thread| Some(thread.id) != new.asks);
    // What they were changing would be left halfway in the copy.
    threads.retain(|thread| thread.suspend().is_ok());
    for thread in &threads {
        while matches!(scheduler::context(thread), Ok(None)) {
            scheduler::sleep_ms(1);
        }
    }
    let space = parent.space.lock().duplicate();
    for thread in &threads {
        thread.resume();
    }
    let mut process = Process::new(&parent.name, space?);
    process.path = parent.path.clone();
    process.peb = parent.peb;
    process.entry_points = parent.entry_points;
    process.library = parent.library;
    let console = match new.flags & NewProcess::NO_CONSOLE {
        0 => parent.console(),
        _ => None,
    };
    process.console = Mutex::new(console);
    adopt(process, new)
}

/// If it is one of those in `keeper::SERVICES`, there is only one at a time.
pub fn create(new: Creation) -> Result<(Arc<Process>, Option<Arc<UserThread>>), Status> {
    let Some(which) = place_in_services(&new) else {
        return create_any(new);
    };
    let mut open = OPEN[which].lock();
    if open.as_ref().is_some_and(|process| !process.has_ended()) {
        return Err(Status::OBJECT_NAME_COLLISION);
    }
    let made = create_any(new)?;
    *open = Some(made.0.clone());
    Ok(made)
}

/// As in NT, the kernel only maps the program and `ntdll`; the latter loads the rest.
fn create_any(mut new: Creation) -> Result<(Arc<Process>, Option<Arc<UserThread>>), Status> {
    if new.flags & NewProcess::COPY != 0 {
        return Ok((copy(new)?, None));
    }
    let load = |path: &str| {
        let (file, _) = fs::open(&alloc::format!(r"\??\{path}"), &OpenOptions::to_run())?;
        Image::open(&file)
    };
    let program = match new.image.take() {
        Some(image) => image,
        None => load(new.path)?,
    };
    if !program.can_start() {
        return Err(Status::INVALID_IMAGE_FORMAT);
    }
    let library = load(SYSTEM_DLL)?;
    let start = library.find_export("LdrInitializeThunk")?;
    let thread_start = library.find_export("RtlUserThreadStart")?;
    let exception = library.find_export("KiUserExceptionDispatcher")?;
    let apc = library.find_export("KiUserApcDispatcher")?;
    let stack_size = program.stack_size;
    let subsystem = program.subsystem as u32;

    const GRAPHICAL: u32 = 2;
    let console = if subsystem == GRAPHICAL || new.flags & NewProcess::NO_CONSOLE != 0 {
        None
    } else {
        choose_console(&mut new)
    };

    let mut space = AddressSpace::new(program.scatter)?;
    shared_page::attach(&mut space)?;
    let program = program.map(&mut space)?;
    let library = library.map(&mut space)?;
    let is_empty = new.flags & NewProcess::WITHOUT_THREAD != 0;
    let (stack, stack_top) = match is_empty {
        true => (0, 0),
        false => space.reserve_stack(stack_size)?,
    };

    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let (path, directory) = (units(new.path), units(new.directory));
    let dll_path = units(r"C:\Windows\System32");
    let texts = 2 * (path.len() + new.command_line.len() + new.environment.len() + dll_path.len());
    let size = TEXTS_OFFSET + texts as u64 + MAX_PATH_BYTES as u64 + 64;
    let (peb, size) = space.reserve_apart(size)?;
    space.commit(peb, size, memory::READ_WRITE)?;
    let parameters_at = peb + PARAMETERS_OFFSET;

    let mut next_text = peb + TEXTS_OFFSET;
    let mut add_text = |text: &[u16], reserved: u16| -> Result<UnicodeString, Status> {
        let bytes: Vec<u8> = text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        // The final null is already there: new memory comes zeroed.
        let maximum = (bytes.len() + 2).max(reserved as usize);
        if next_text + maximum as u64 > peb + size {
            return Err(Status::INVALID_PARAMETER);
        }
        space.write(next_text, &bytes)?;
        let string = UnicodeString {
            length: bytes.len() as u16,
            maximum_length: maximum as u16,
            buffer: next_text as *mut u16,
        };
        next_text = (next_text + maximum as u64).next_multiple_of(8);
        Ok(string)
    };
    if new.command_line.len() > 32767 {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut parameters = ProcessParameters {
        maximum_length: size_of::<ProcessParameters>() as u32,
        length: size_of::<ProcessParameters>() as u32,
        flags: 1, // the addresses are already absolute
        debug_flags: 0,
        console: 0,
        console_flags: 0,
        standard_input: new.standard[0],
        standard_output: new.standard[1],
        standard_error: new.standard[2],
        current_directory: add_text(&directory, MAX_PATH_BYTES)?,
        current_directory_handle: 0,
        dll_path: add_text(&dll_path, 0)?,
        image_path: add_text(&path, 0)?,
        command_line: add_text(new.command_line, 0)?,
        environment: core::ptr::null_mut(),
    };
    parameters.environment = add_text(new.environment, 0)?.buffer;
    space.write_value(parameters_at, &parameters)?;
    space.write_value(
        peb,
        &Peb {
            flags: 0,
            mutant: u64::MAX,
            image_base: program.base,
            loader_data: 0,
            parameters: parameters_at as *mut ProcessParameters,
            sub_system_data: 0,
            process_heap: 0,
            process_lock: 0,
        },
    )?;
    space.write_value(peb + Peb::SUBSYSTEM, &subsystem)?;
    space.write_value(peb + Peb::PROCESSORS, &(processor::count() as u32))?;

    let name = new.path.rsplit('\\').next().unwrap_or(new.path);
    let mut process = Process::new(name, space);
    process.path = new.path.into();
    process.peb = peb;
    process.entry_points = EntryPoints {
        thread: library.base + thread_start,
        exception: library.base + exception,
        apc: library.base + apc,
    };
    process.library = library.base;
    process.console = Mutex::new(console);
    let suspended = new.suspended;
    let process = adopt(process, new)?;
    let start_first = || {
        let id = next_id();
        let teb = create_teb(
            &mut process.space.lock(),
            Some(peb + TEB_OFFSET),
            process.id,
            id,
            peb,
            (stack, stack_top),
        )?;
        let entry = UserEntry {
            rip: library.base + start,
            rsp: stack_top - ENTRY_FRAME,
            rcx: program.entry,
            rdx: peb,
        };
        process.start(entry, id, teb, [Some(stack), None], suspended)
    };
    // If it never gets to start, it does not stay in any job either.
    let thread = match is_empty {
        true => Ok(None),
        false => start_first().map(Some),
    };
    let thread = thread.inspect_err(|_| job::process_ended(&process))?;
    Ok((process, thread))
}
