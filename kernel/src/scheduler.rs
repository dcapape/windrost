//! Preemptive scheduler. As in NT, there are priorities from 0 to 31: the ready threads of highest
//! priority always run, and equal ones take turns.
//!
//! There is a single thread table for all the processors, with a lock. When a thread becomes ready,
//! a place is found for it: a processor with nothing to do or, failing that, the one running the
//! thread of lowest priority.
//!
//! A thread being declared blocked or finished does not mean that it has already left its stack:
//! while `running` is true, no other processor can take it or free it. And the lock is not released
//! in `switch`, but in `arrived`, when the processor is already on the stack of the next thread.
//!
//! There is no priority inheritance: a thread of intermediate priority can delay a higher one that
//! waits for a `Mutex` of a lower one. So that the delay is only momentary, program threads do not
//! go below normal while they are inside the kernel, and one that has gone too long without its
//! turn is allowed to run for a tick.

use crate::arch::cpu::FpuState;
use crate::arch::interrupts::{self, TrapFrame};
use crate::arch::{apic, cpu, gdt, processor};
use crate::console;
use crate::exception::{self, Given};
use crate::fs;
use crate::memory::{OutOfMemory, paging};
use crate::println;
use crate::process::{self, Process, UserThread};
use crate::shared_page;
use crate::stack::KernelStack;
use crate::sync::SpinLock;
use crate::time;
use crate::trace::system;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{
    ClientId, Context, IDLE_PROCESS, ProcessorPerformanceInformation, SYSTEM_PROCESS, Status,
    SystemThreadInformation,
};
use comun::trace::source;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const TICKS_PER_SECOND: u64 = 100;
pub const NORMAL: u8 = 8;
const HIGHEST: u8 = 31;
const IDLE: u8 = 0;
/// How long the thread of a program can be ready without running, and the priority it is then
/// given: the highest that another one can have.
const PATIENCE_TICKS: u64 = TICKS_PER_SECOND;
const RESCUE: u8 = 15;

const RFLAGS_INTERRUPTS: u64 = 1 << 9 | 1 << 1; // bit 1 is always one

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ThreadId(u64);

#[derive(Clone, Copy)]
pub enum WaitFor {
    /// Something identified by its address, like a `Mutex`.
    Key(usize),
    /// Any of these keys. The list is on the stack of the waiting thread.
    Any(*const [usize]),
    Exit(ThreadId),
}

impl WaitFor {
    fn matches(self, event: Self) -> bool {
        match (self, event) {
            (Self::Key(a), Self::Key(b)) => a == b,
            // SAFETY: the thread is still blocked, so its stack has not changed.
            (Self::Any(keys), Self::Key(key)) => unsafe { (*keys).contains(&key) },
            (Self::Exit(a), Self::Exit(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum State {
    Ready,
    Running,
    /// Until something happens or a tick arrives.
    Blocked {
        on: Option<WaitFor>,
        until: Option<u64>,
    },
    /// Finished; its stack has yet to be freed, which it cannot do itself.
    Dead,
}

struct Thread {
    id: ThreadId,
    name: &'static str,
    priority: u8,
    state: State,
    /// On which processors it can run: one bit for each.
    affinity: u64,
    /// Whether some processor is on its stack, even if it has already blocked.
    running: bool,
    /// The last one on which it has run, which is where its data is most likely still cached.
    processor: usize,
    /// Saved registers. Only valid if the thread is not running.
    frame: *mut TrapFrame,
    /// `None` in the boot thread, which uses the Limine stack.
    stack: Option<KernelStack>,
    /// `None` in kernel threads.
    user: Option<UserState>,
    /// Its x87, SSE and AVX registers, if they are used: all but the kernel's own code does.
    fpu: Option<Box<FpuState>>,
    /// The priority that a driver has raised it to (`cpu::irql`), if it has.
    irql: u8,
    /// What the drivers know it by.
    object: u64,
    /// CPU time spent, if it belongs to the kernel. That of the others is in `UserThread`.
    time: i64,
    /// Times it has started running.
    switches: u32,
    /// Place in the queue: among those of equal priority, the one with the lowest runs.
    position: u64,
    /// Tick since which it has been ready, if it is.
    ready_since: u64,
}

struct UserState {
    thread: Arc<UserThread>,
}

/// Which registers a user thread starts with.
pub struct UserEntry {
    pub rip: u64,
    pub rsp: u64,
    pub rcx: u64,
    pub rdx: u64,
}

// SAFETY: only the scheduler touches the frame and the keys, with its lock.
unsafe impl Send for Thread {}

/// Places of the table, one bit for each. Only `Scheduler::add` makes it longer: putting a thread in
/// and taking it out, which is also done from interrupts, needs no memory.
struct Places(Vec<u64>);

impl Places {
    const fn new() -> Self {
        Self(Vec::new())
    }

    fn insert(&mut self, index: usize) {
        self.0[index / 64] |= 1 << (index % 64);
    }

    fn remove(&mut self, index: usize) {
        self.0[index / 64] &= !(1 << (index % 64));
    }

    /// The first one from there on, included.
    fn next(&self, from: usize) -> Option<usize> {
        let first = self.0.get(from / 64)? & u64::MAX << (from % 64);
        let rest = (from / 64 + 1..self.0.len()).map(|at| (at, self.0[at]));
        let mut words = core::iter::once((from / 64, first)).chain(rest);
        let (at, word) = words.find(|(_, word)| *word != 0)?;
        Some(at * 64 + word.trailing_zeros() as usize)
    }
}

/// In how many groups the blocked threads are divided, depending on what they wait for.
const GROUPS: usize = 64;

fn group_of(key: usize) -> usize {
    // The keys are addresses, almost always aligned. The upper bits of the product depend on all of
    // theirs.
    let mixed = (key as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (mixed >> 58) as usize
}

/// Neither choosing a thread nor waking those that wait for something looks at the ones that are
/// asleep for another reason, which are almost all of them: they are kept apart. The state of a
/// thread is only changed with `set_ready`, `set_blocked` and `set_running`, which keep them so.
struct Scheduler {
    threads: Vec<Option<Thread>>,
    ready: Places,
    /// The blocked ones, by the group of what they wait for. One that waits for several things is in
    /// several groups.
    waiting: [Places; GROUPS],
    /// The blocked ones that wait until a tick, and one no later than the first of those.
    timed: Places,
    first_deadline: u64,
    /// The finished ones that have yet to be freed.
    dead: usize,
    next_id: u64,
    /// The last place given.
    last_position: u64,
    /// The data of each processor. The running ones are the first `count`.
    processors: [Turn; processor::MAX],
    count: usize,
}

/// What a processor is doing.
#[derive(Clone, Copy)]
struct Turn {
    /// Its running thread.
    current: usize,
    /// Priority of the thread it has been asked to serve, if it has not done so yet.
    expected: Option<u8>,
    /// Until when the time has already been charged to someone.
    charged: i64,
    /// What everyone has spent since boot.
    total: ProcessorPerformanceInformation,
}

static SCHEDULER: SpinLock<Scheduler> = SpinLock::new(Scheduler {
    threads: Vec::new(),
    ready: Places::new(),
    waiting: [const { Places::new() }; GROUPS],
    timed: Places::new(),
    first_deadline: u64::MAX,
    dead: 0,
    next_id: 0,
    last_position: 0,
    processors: [Turn {
        current: 0,
        expected: None,
        charged: 0,
        total: ProcessorPerformanceInformation {
            idle_time: 0,
            kernel_time: 0,
            user_time: 0,
            reserved: [0; 2],
            interrupts: 0,
        },
    }; processor::MAX],
    count: 1,
});

static TICKS: AtomicU64 = AtomicU64::new(0);
/// Programs do not use the last processor.
static SPARES_LAST: AtomicBool = AtomicBool::new(false);

/// Keeps programs out of the last processor, unless they ask for that one alone. VirtualBox keeps
/// the clock of the whole machine there, and on top of Hyper-V it cannot interrupt a program that
/// never leaves it: the clock of all of them almost stops until the program calls something.
pub fn spare_last_processor() {
    SPARES_LAST.store(true, Ordering::Relaxed);
}

type Entry = Box<dyn FnOnce() + Send>;

impl Scheduler {
    /// The data of this processor. With the lock held it is not possible to change processor.
    fn turn(&mut self) -> &mut Turn {
        &mut self.processors[processor::index()]
    }

    fn current(&mut self) -> &mut Thread {
        let current = self.turn().current;
        self.threads[current]
            .as_mut()
            .expect("el hilo actual siempre existe")
    }

    /// A place behind everyone.
    fn next_position(&mut self) -> u64 {
        self.last_position += 1;
        self.last_position
    }

    /// The processors that a thread can use.
    fn allowed(&self, thread: &Thread) -> u64 {
        let is_spared = self.count > 1 && SPARES_LAST.load(Ordering::Relaxed);
        if !is_spared || thread.user.is_none() {
            return thread.affinity;
        }
        match thread.affinity & !(1 << (self.count - 1)) {
            0 => thread.affinity,
            others => others,
        }
    }

    /// Finds who should serve a thread that has just become ready. If it must be this processor,
    /// returns `true` and a thread has to be chosen again; if it is another one, notifies it.
    fn place(&mut self, index: usize) -> bool {
        let Some(thread) = &self.threads[index] else {
            return false;
        };
        if thread.running {
            return false; // it has not got to release its own yet
        }
        let (priority, affinity, last) = (thread.level(), self.allowed(thread), thread.processor);
        let this = processor::index();
        // What is running, or going to run, on each one. Among equals, the last one it was on is
        // preferred, and then this one, which does not need to be notified.
        let busy = |index: usize| {
            let turn = &self.processors[index];
            let current = self.threads[turn.current].as_ref();
            let current = current.map_or(IDLE, |thread| thread.priority);
            let level = turn
                .expected
                .map_or(current, |expected| expected.max(current));
            (level, index != last, index != this)
        };
        let allowed = (0..self.count).filter(|index| affinity >> index & 1 != 0);
        let Some(chosen) = allowed.min_by_key(|&index| busy(index)) else {
            return false;
        };
        if busy(chosen).0 >= priority {
            return false; // its turn will come
        }
        self.processors[chosen].expected = Some(priority);
        if chosen == this {
            return true;
        }
        processor::notify(chosen);
        false
    }

    /// Gives the thread a number and puts it in the table. Returns its position.
    fn add(&mut self, mut thread: Thread) -> usize {
        thread.id = ThreadId(self.next_id);
        thread.processor = processor::index();
        thread.position = self.next_position();
        self.next_id += 1;
        let state = thread.state;
        let index = match self.threads.iter().position(Option::is_none) {
            Some(index) => {
                self.threads[index] = Some(thread);
                index
            }
            None => {
                self.threads.push(Some(thread));
                self.threads.len() - 1
            }
        };
        let words = self.threads.len().div_ceil(64);
        for places in [&mut self.ready, &mut self.timed]
            .into_iter()
            .chain(&mut self.waiting)
        {
            places.0.resize(words, 0);
        }
        match state {
            State::Ready => self.ready.insert(index),
            State::Blocked { on, until } => self.set_blocked(index, on, until),
            State::Running | State::Dead => {}
        }
        index
    }

    /// Does something with each group in which a blocked thread is.
    fn for_each_group(&mut self, on: Option<WaitFor>, action: impl Fn(&mut Places)) {
        match on {
            None => {}
            Some(WaitFor::Key(key)) => action(&mut self.waiting[group_of(key)]),
            // SAFETY: the thread is blocked or about to be, so its stack does not change.
            Some(WaitFor::Any(keys)) => unsafe { &*keys }
                .iter()
                .for_each(|&key| action(&mut self.waiting[group_of(key)])),
            Some(WaitFor::Exit(id)) => action(&mut self.waiting[group_of(id.0 as usize)]),
        }
    }

    /// Takes a thread out of where its state has it.
    fn leave_state(&mut self, index: usize) {
        let thread = self.threads[index].as_ref().expect("hay un hilo");
        match thread.state {
            State::Ready => self.ready.remove(index),
            State::Blocked { on, until } => {
                self.for_each_group(on, |group| group.remove(index));
                if until.is_some() {
                    self.timed.remove(index);
                }
            }
            State::Running | State::Dead => {}
        }
    }

    fn set_state(&mut self, index: usize, state: State) {
        self.leave_state(index);
        self.threads[index].as_mut().expect("hay un hilo").state = state;
    }

    fn set_ready(&mut self, index: usize) {
        if system::is_on(source::DISPATCHER)
            && let Some(thread) = &self.threads[index]
            && matches!(thread.state, State::Blocked { .. })
        {
            system::readied(thread.who().thread, self.current().who());
        }
        self.set_state(index, State::Ready);
        self.threads[index]
            .as_mut()
            .expect("hay un hilo")
            .ready_since = ticks();
        self.ready.insert(index);
    }

    fn set_blocked(&mut self, index: usize, on: Option<WaitFor>, until: Option<u64>) {
        self.set_state(index, State::Blocked { on, until });
        self.for_each_group(on, |group| group.insert(index));
        if let Some(until) = until {
            self.timed.insert(index);
            self.first_deadline = self.first_deadline.min(until);
        }
    }

    /// Blocks the current thread, which has yet to yield the CPU.
    fn block_current(&mut self, on: Option<WaitFor>, until: Option<u64>) {
        let current = self.turn().current;
        self.set_blocked(current, on, until);
    }

    /// Makes ready those whose time has come. Returns whether there were any.
    fn wake_expired(&mut self, now: u64) -> bool {
        if now < self.first_deadline {
            return false;
        }
        let mut is_any = false;
        let mut first = u64::MAX;
        let mut at = 0;
        while let Some(index) = self.timed.next(at) {
            at = index + 1;
            let state = self.threads[index].as_ref().map(|thread| thread.state);
            let Some(State::Blocked {
                until: Some(until), ..
            }) = state
            else {
                continue;
            };
            if until <= now {
                self.set_ready(index);
                is_any = true;
            } else {
                first = first.min(until);
            }
        }
        self.first_deadline = first;
        is_any
    }

    /// Adds the thread that is already running on this processor.
    fn adopt(&mut self, name: &'static str, priority: u8, affinity: u64) {
        let index = self.add(Thread {
            running: true,
            ..Thread::new(name, priority, State::Running, affinity)
        });
        let turn = self.turn();
        (turn.current, turn.charged) = (index, time::uptime());
        // SAFETY: the lock is held, which disables them.
        unsafe { processor::current().set_thread_name(name) };
    }

    /// Charges the current thread with the time passed since the last time. It is divided between
    /// the kernel and the program depending on where it was when interrupted.
    fn charge(&mut self, in_user_mode: bool) {
        let now = time::uptime();
        let elapsed = now - core::mem::replace(&mut self.turn().charged, now);
        let thread = self.current();
        let is_idle = thread.priority == IDLE;
        match &thread.user {
            Some(user) => {
                user.thread.usage.add(elapsed, in_user_mode);
                user.thread.process.usage.add(elapsed, in_user_mode);
            }
            None => thread.time += elapsed,
        }
        let total = &mut self.turn().total;
        if in_user_mode {
            total.user_time += elapsed;
        } else {
            total.kernel_time += elapsed;
        }
        if is_idle {
            total.idle_time += elapsed;
        }
        total.interrupts += 1;
    }

    /// Makes ready the blocked threads that the function chooses. Returns whether this processor
    /// must choose a thread again.
    fn wake_if(&mut self, mut choose: impl FnMut(&Thread) -> bool) -> bool {
        let mut preempt = false;
        for index in 0..self.threads.len() {
            if let Some(thread) = &self.threads[index]
                && matches!(thread.state, State::Blocked { .. })
                && choose(thread)
            {
                self.set_ready(index);
                preempt |= self.place(index);
            }
        }
        preempt
    }

    /// The blocked ones that may be waiting for that, from a place on.
    fn next_waiting(&self, event: WaitFor, from: usize) -> Option<usize> {
        let group = match event {
            WaitFor::Key(key) => group_of(key),
            WaitFor::Exit(id) => group_of(id.0 as usize),
            WaitFor::Any(_) => unreachable!("no es algo que pase"),
        };
        let mut from = from;
        loop {
            let index = self.waiting[group].next(from)?;
            let thread = self.threads[index].as_ref();
            if thread.is_some_and(|thread| thread.waits_for(event)) {
                return Some(index);
            }
            from = index + 1;
        }
    }

    /// Like `wake_if`, with those that wait for that.
    fn wake(&mut self, event: WaitFor) -> bool {
        let mut preempt = false;
        let mut from = 0;
        while let Some(index) = self.next_waiting(event, from) {
            self.set_ready(index);
            preempt |= self.place(index);
            from = index + 1;
        }
        preempt
    }

    /// And with only one: that of highest priority and, among equals, the first one.
    /// `None` if there was nobody.
    fn wake_one(&mut self, event: WaitFor) -> Option<bool> {
        let mut best: Option<(usize, u8)> = None;
        let mut from = 0;
        while let Some(index) = self.next_waiting(event, from) {
            let priority = self.threads[index]
                .as_ref()
                .map_or(0, |thread| thread.priority);
            if best.is_none_or(|(_, highest)| priority > highest) {
                best = Some((index, priority));
            }
            from = index + 1;
        }
        let (index, _) = best?;
        self.set_ready(index);
        Some(self.place(index))
    }
}

impl Thread {
    /// Without a number, registers or a stack yet.
    fn new(name: &'static str, priority: u8, state: State, affinity: u64) -> Self {
        Self {
            id: ThreadId(0),
            name,
            priority,
            state,
            affinity,
            running: false,
            processor: 0,
            frame: ptr::null_mut(),
            stack: None,
            user: None,
            fpu: None,
            irql: 0,
            object: 0,
            time: 0,
            switches: 0,
            position: 0,
            ready_since: ticks(),
        }
    }

    /// Whether on continuing it would return to the program. It must not be running.
    /// The numbers it is known by. Those of programs are multiples of four: that way they do not
    /// coincide.
    fn who(&self) -> system::Who {
        let (process, thread) = match &self.user {
            Some(user) => (user.thread.process.id, user.thread.id),
            None if self.priority == IDLE => (IDLE_PROCESS, 0),
            None => (SYSTEM_PROCESS, self.id.0 * 4 + 1),
        };
        system::Who {
            process: process as u32,
            thread: thread as u32,
        }
    }

    fn turned(&self, now: u64) -> system::Turned {
        // `KTHREAD_STATE` and `KWAIT_REASON`.
        const READY: (u8, u8) = (1, 30);
        const RUNNING: (u8, u8) = (2, 0);
        const TERMINATED: (u8, u8) = (4, 22);
        const DELAYED: (u8, u8) = (5, 4);
        const EXECUTIVE: (u8, u8) = (5, 0);
        const SUSPENDED: (u8, u8) = (5, 5);
        const REQUEST: (u8, u8) = (5, 6);
        let (state, reason) = match self.state {
            State::Ready => READY,
            State::Running => RUNNING,
            State::Dead => TERMINATED,
            State::Blocked { on: None, .. } => DELAYED,
            State::Blocked { .. } => match &self.user {
                None => EXECUTIVE,
                Some(user) if user.thread.is_suspended() => SUSPENDED,
                Some(_) => REQUEST,
            },
        };
        system::Turned {
            who: self.who(),
            priority: self.priority,
            state,
            reason,
            is_program: self.user.is_some(),
            processor: self.processor,
            waited: now.saturating_sub(self.ready_since),
        }
    }

    fn is_outside_kernel(&self) -> bool {
        // SAFETY: it is the saved frame of a stopped thread, on its own stack.
        self.user.is_some() && unsafe { (*self.frame).cs } & 3 == 3
    }

    /// Priority with which a place is found for it when ready. It must not be running.
    fn level(&self) -> u8 {
        if self.user.is_none() {
            self.priority
        } else if ticks() - self.ready_since >= PATIENCE_TICKS {
            RESCUE.max(self.priority)
        } else if self.is_outside_kernel() {
            self.priority
        } else {
            NORMAL.max(self.priority)
        }
    }

    fn waits_for(&self, event: WaitFor) -> bool {
        matches!(self.state, State::Blocked { on: Some(on), .. } if on.matches(event))
    }

    /// Whether it belongs to that process and the function also chooses it.
    fn belongs_to(&self, process: &Process, choose: impl Fn(&UserThread) -> bool) -> bool {
        self.user
            .as_ref()
            .is_some_and(|user| ptr::eq(&*user.thread.process, process) && choose(&user.thread))
    }
}

/// Turns the code being executed into the first thread.
pub fn init() -> Result<(), OutOfMemory> {
    SCHEDULER.lock().adopt("inicio", NORMAL, u64::MAX);
    spawn_with("inactivo", IDLE, Box::new(|| idle()), 1)?;
    Ok(())
}

/// Adds the processor that calls it, whose running code will be its idle thread. Afterwards it must
/// go on to `idle`.
pub fn add_processor() {
    let mut scheduler = SCHEDULER.lock();
    let index = processor::index();
    scheduler.adopt("inactivo", IDLE, 1 << index);
    scheduler.count = index + 1;
}

/// What a processor does when there is nothing to do.
pub fn idle() -> ! {
    loop {
        reap();
        wait_for_disk();
        // SAFETY: this thread holds no lock.
        unsafe { cpu::wait_for_interrupt() };
    }
}

/// A small disk request takes less time than a sleeping CPU takes to wake, especially if it is
/// virtual. When there is one under way, and nothing else to do, it is given a moment before going
/// to sleep. The interrupt takes the CPU away from this thread.
fn wait_for_disk() {
    const PATIENCE: i64 = 1000; // 100 µs
    let start = time::uptime();
    while fs::is_busy() && time::uptime() - start < PATIENCE {
        core::hint::spin_loop();
    }
}

/// Creates a thread. If it has higher priority than the current one, it starts immediately.
pub fn spawn(
    name: &'static str,
    priority: u8,
    entry: impl FnOnce() + Send + 'static,
) -> Result<ThreadId, OutOfMemory> {
    assert!(
        (IDLE + 1..=HIGHEST).contains(&priority),
        "prioridad no válida: {priority}"
    );
    spawn_with(name, priority, Box::new(entry), current_affinity())
}

fn spawn_with(
    name: &'static str,
    priority: u8,
    entry: Entry,
    affinity: u64,
) -> Result<ThreadId, OutOfMemory> {
    let stack = KernelStack::new()?;
    let argument = Box::into_raw(Box::new(entry));
    let mut registers = kernel_frame(thread_start as *const () as u64, &stack);
    registers.rdi = argument as u64;
    let thread = Thread::new(name, priority, State::Ready, affinity);
    Ok(start(thread, registers, stack))
}

/// Registers to start a kernel function on an empty stack.
fn kernel_frame(function: u64, stack: &KernelStack) -> TrapFrame {
    TrapFrame {
        rip: function,
        cs: gdt::KERNEL_CODE as u64,
        rflags: RFLAGS_INTERRUPTS,
        // The function expects the stack as a `call` leaves it: aligned to 16 minus 8.
        rsp: stack.top() - 8,
        ss: gdt::KERNEL_DATA as u64,
        ..TrapFrame::default()
    }
}

/// Creates a thread that starts directly in user mode.
pub fn spawn_user(
    thread: Arc<UserThread>,
    entry: UserEntry,
    suspended: bool,
) -> Result<(), OutOfMemory> {
    let stack = KernelStack::new()?;
    let registers = TrapFrame {
        rip: entry.rip,
        cs: gdt::USER_CODE as u64,
        rflags: RFLAGS_INTERRUPTS,
        rsp: entry.rsp,
        ss: gdt::USER_DATA as u64,
        rcx: entry.rcx,
        rdx: entry.rdx,
        ..TrapFrame::default()
    };
    let state = match suspended {
        true => State::Blocked {
            on: Some(WaitFor::Key(thread.suspend_key())),
            until: None,
        },
        false => State::Ready,
    };
    let object = Arc::as_ptr(&thread) as u64;
    let thread = Thread {
        user: Some(UserState { thread }),
        fpu: Some(Box::new(FpuState::new())),
        object,
        ..Thread::new("programa", NORMAL, state, u64::MAX)
    };
    start(thread, registers, stack);
    Ok(())
}

fn start(mut thread: Thread, registers: TrapFrame, stack: KernelStack) -> ThreadId {
    reap();
    let frame = (stack.top() - 256) as *mut TrapFrame;
    // SAFETY: it is the upper part of a newly mapped stack that nobody uses.
    unsafe { frame.write(registers) };
    if thread.object == 0 {
        thread.object = stack.top();
    }
    (thread.frame, thread.stack) = (frame, Some(stack));
    let ready = matches!(thread.state, State::Ready);
    let (id, preempt) = {
        let mut scheduler = SCHEDULER.lock();
        if let Some(user) = &thread.user {
            // With the lock: whoever changes them later will already find this thread in the table.
            thread.affinity = user.thread.process.affinity();
            thread.priority = user.thread.priority();
        }
        let id = ThreadId(scheduler.next_id);
        let index = scheduler.add(thread);
        (id, ready && scheduler.place(index))
    };
    preempt_if(preempt);
    id
}

extern "C" fn thread_start(argument: *mut Entry) -> ! {
    // SAFETY: `spawn_with` gives ownership of the function to this thread.
    let entry = unsafe { Box::from_raw(argument) };
    entry();
    exit()
}

/// Terminates the current thread.
pub fn exit() -> ! {
    {
        let mut scheduler = SCHEDULER.lock();
        let thread = scheduler.current();
        assert!(
            thread.priority != IDLE,
            "el hilo inactivo no puede terminar"
        );
        let id = thread.id;
        let current = scheduler.turn().current;
        scheduler.set_state(current, State::Dead);
        scheduler.dead += 1;
        // There is no need to check whether the CPU has to be yielded: it is yielded right now.
        scheduler.wake(WaitFor::Exit(id));
    }
    interrupts::raise_yield();
    unreachable!("se ha reanudado un hilo terminado");
}

/// Waits for a thread to finish.
pub fn join(id: ThreadId) {
    {
        let mut scheduler = SCHEDULER.lock();
        let mut threads = scheduler.threads.iter().flatten();
        if !threads.any(|t| t.id == id && !matches!(t.state, State::Dead)) {
            return;
        }
        scheduler.block_current(Some(WaitFor::Exit(id)), None);
    }
    interrupts::raise_yield();
}

/// Yields the CPU to another ready thread of the same priority, if any.
pub fn yield_now() {
    interrupts::raise_yield();
}

/// Tick at which at least those milliseconds will have passed.
pub fn deadline(ms: u64) -> u64 {
    // The current tick has already started: one is added so as not to fall short.
    let duration = ms.saturating_mul(TICKS_PER_SECOND).div_ceil(1000);
    ticks().saturating_add(duration + 1)
}

/// Sleeps at least the requested time.
pub fn sleep_ms(ms: u64) {
    SCHEDULER.lock().block_current(None, Some(deadline(ms)));
    interrupts::raise_yield();
}

/// Blocks the thread until a `wake(key)`, unless the condition no longer holds. It may return
/// early: the caller must check it again.
pub fn block_while(key: usize, condition: impl Fn() -> bool) {
    block(WaitFor::Key(key), None, condition);
}

/// Like `block_while`, with any kind of wait and a tick at which to give up.
pub fn block(on: WaitFor, until: Option<u64>, condition: impl Fn() -> bool) {
    {
        let mut scheduler = SCHEDULER.lock();
        assert!(
            !scheduler.threads.is_empty(),
            "interbloqueo antes de que haya hilos"
        );
        // It is checked with the lock held: that way a `wake` in between is not lost.
        if !condition() {
            return;
        }
        scheduler.block_current(Some(on), until);
    }
    interrupts::raise_yield();
}

/// Wakes the threads blocked on `key`.
pub fn wake(key: usize) {
    if console::panicking() {
        return; // the scheduler lock could be held
    }
    let preempt = SCHEDULER.lock().wake(WaitFor::Key(key));
    preempt_if(preempt);
}

/// Wakes only one of the threads blocked on `key`: the one of highest priority.
///
/// Returns whether there was one.
pub fn wake_one(key: usize) -> bool {
    if console::panicking() {
        return false;
    }
    let preempt = SCHEDULER.lock().wake_one(WaitFor::Key(key));
    preempt_if(preempt == Some(true));
    preempt.is_some()
}

/// Wakes the blocked threads of a process so that they see that they must finish. Inside the
/// kernel, what was being waited for is always checked again.
pub fn interrupt(process: &Process) {
    interrupt_if(process, |_| true);
}

/// Like `interrupt`, only with the threads that the function chooses.
pub fn interrupt_if(process: &Process, choose: impl Fn(&UserThread) -> bool) {
    let mut guard = SCHEDULER.lock();
    let scheduler = &mut *guard;
    let this = processor::index();
    let mut elsewhere = 0u64;
    // It is asked about all of them, blocked or not: the function may change them.
    let mut chosen = Vec::new();
    for thread in scheduler.threads.iter().flatten() {
        if thread.belongs_to(process, &choose) {
            chosen.push(thread.id);
            if thread.running && thread.processor != this {
                elsewhere |= 1 << thread.processor;
            }
        }
    }
    let preempt = scheduler.wake_if(|thread| chosen.contains(&thread.id));
    // Those running on another processor may not enter the kernel again on their own: this way they
    // learn right away that they must finish.
    let others = (0..scheduler.count).filter(|index| elsewhere >> index & 1 != 0);
    others.for_each(processor::notify);
    drop(guard);
    preempt_if(preempt);
}

/// Makes a thread that is running on another processor go through the kernel.
pub fn interrupt_running(target: &UserThread) {
    let guard = SCHEDULER.lock();
    let this = processor::index();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = guard.threads.iter().flatten();
    let place = threads
        .find(|thread| thread.belongs_to(&target.process, is_target))
        .filter(|thread| thread.running && thread.processor != this)
        .map(|thread| thread.processor);
    if let Some(place) = place {
        processor::notify(place);
    }
}

fn preempt_if(needed: bool) {
    // With interrupts disabled, this is a critical section: the switch will come with the next
    // tick.
    if needed && cpu::interrupts_enabled() {
        interrupts::raise_yield();
    }
}

/// Ticks since boot.
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Acquire)
}

/// It is called by the timer interrupt. Each processor has its own, but only the first one counts
/// the ticks.
pub fn tick() {
    if processor::index() == 0 {
        let next = ticks() + 1;
        apic::note_tick(next);
        TICKS.store(next, Ordering::Release);
        shared_page::update();
        crate::driver::tick(next);
    }
}

/// Saves the interrupted thread and returns the frame of the one that must continue. It is only
/// called from an interrupt, and `arrived` has to be called when the interrupt ends.
pub fn switch(frame: *mut TrapFrame) -> *mut TrapFrame {
    if cpu::irql() >= cpu::DISPATCH_LEVEL {
        // A driver does not let it be switched. The timer comes again as soon as it does.
        let mut scheduler = SCHEDULER.lock();
        let state = scheduler.current().state;
        drop(scheduler);
        // SAFETY: it is the frame that the interrupt has just saved.
        let trap = unsafe { &*frame };
        assert!(
            matches!(state, State::Running),
            "un controlador espera con el IRQL en {} (IRQL_NOT_LESS_OR_EQUAL): vector {:#x}, \
             rip {:#x}, rflags {:#x}",
            cpu::irql(),
            trap.vector,
            trap.rip,
            trap.rflags
        );
        return frame;
    }
    let now = ticks();
    let mut guard = SCHEDULER.lock();
    let scheduler = &mut *guard;
    // SAFETY: it is the frame that the interrupt has just saved.
    scheduler.charge(unsafe { (*frame).cs } & 3 == 3);
    let position = scheduler.next_position();
    let this = processor::index();
    let before = scheduler.turn().current;
    scheduler.turn().expected = None;
    let current = scheduler.current();
    current.frame = frame;
    current.running = false;
    current.position = position;
    if let Some(fpu) = &mut current.fpu {
        fpu.save();
    }
    current.irql = cpu::irql();
    if matches!(current.state, State::Running) {
        scheduler.set_ready(before);
    }

    // Among those of equal priority, the one that has gone longest without running. Following the
    // table from the current one is not enough: a higher-priority one that woke on every tick would
    // make the same one always run afterwards.
    let expired = scheduler.wake_expired(now);
    let mut best: Option<(usize, u8, u64)> = None;
    let mut from = 0;
    while let Some(index) = scheduler.ready.next(from) {
        from = index + 1;
        let Some(thread) = &scheduler.threads[index] else {
            continue;
        };
        // One that has been told to stop stays where it is if it was going to return to the
        // program. If it is inside the kernel, it stops itself on leaving.
        if !thread.running
            && let Some(user) = &thread.user
            && user.thread.is_held()
            && thread.is_outside_kernel()
        {
            let key = WaitFor::Key(user.thread.suspend_key());
            scheduler.set_blocked(index, Some(key), None);
            continue;
        }
        let eligible = !thread.running && scheduler.allowed(thread) >> this & 1 != 0;
        if !eligible {
            continue;
        }
        let (priority, position) = (thread.level(), thread.position);
        let wins = |(_, p, o)| priority > p || priority == p && position < o;
        if best.is_none_or(wins) {
            best = Some((index, priority, position));
        }
    }

    let (next, ..) = best.expect("el hilo inactivo siempre está listo");
    scheduler.turn().current = next;
    scheduler.set_state(next, State::Running);
    let thread = scheduler.current();
    thread.switches += (next != before) as u32;
    if next != before && system::is_on(source::SWITCH) {
        let new = scheduler.threads[next].as_ref().map(|one| one.turned(now));
        // One that has ended may have been freed by now.
        let old = scheduler.threads[before]
            .as_ref()
            .map(|one| one.turned(now));
        if let (Some(old), Some(new)) = (old, new) {
            system::switched(&old, &new);
        }
    }
    let thread = scheduler.current();
    thread.running = true;
    thread.processor = this;
    if scheduler.count > 1 {
        // The one being left may have a place on another processor, and so may the others whose
        // timeout has expired.
        let mut from = if expired { 0 } else { before };
        while let Some(index) = scheduler.ready.next(from) {
            if !expired && index != before {
                break;
            }
            scheduler.place(index);
            from = index + 1;
        }
    }
    let thread = scheduler.current();
    // Kernel threads always use the kernel root: that way the root of a finished process can be
    // freed from any of them.
    if let Some(user) = &thread.user
        && user.thread.is_doomed()
        && let Some(stack) = &thread.stack
    {
        // A thread that must finish does not return to user mode: it is taken to the exit. If it is
        // inside the kernel it is allowed to finish what it is doing, because it may hold locks.
        // SAFETY: it is the saved frame of a stopped thread, on its own stack.
        let frame = unsafe { &mut *thread.frame };
        if frame.cs & 3 == 3 {
            *frame = kernel_frame(process::exit_thread as *const () as u64, stack);
        }
    }
    if let Some(fpu) = &thread.fpu {
        fpu.restore();
    }
    if thread.irql != cpu::irql() {
        cpu::set_irql(thread.irql);
    }
    let root = match &thread.user {
        Some(user) => {
            cpu::set_user_gs(user.thread.teb);
            user.thread.process.root
        }
        None => paging::kernel_root(),
    };
    // SAFETY: the root is valid, and the stack is that of a thread that is now in user mode or will
    // never go through it.
    unsafe {
        let processor = processor::current();
        processor.set_root(root);
        processor.set_thread_name(thread.name);
        processor.set_thread_object(thread.object);
        if let Some(stack) = &thread.stack {
            processor.set_kernel_stack(stack.top());
        }
    }
    if let Some(user) = &thread.user {
        load_debug_registers(&user.thread);
    }
    let frame = thread.frame;
    // `arrived` releases it: until then this is still the stack of the previous thread.
    core::mem::forget(guard);
    frame
}

/// This processor is already on the stack of the thread it continues with. It is called by the end
/// of every interrupt, whether it has switched threads or not, with interrupts disabled.
pub extern "C" fn arrived() {
    // SAFETY: if this processor holds it, it is because of `switch`, which has forgotten the guard:
    // the other guards last no longer than the function that takes them.
    unsafe { SCHEDULER.release_if_held() };
}

/// Leaves the processor watching what that thread wants, which is almost always nothing.
pub fn load_debug_registers(thread: &UserThread) {
    static ARE_LOADED: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
    let are_loaded = &ARE_LOADED[processor::index()];
    if thread.uses_debug_registers.load(Ordering::Acquire) {
        are_loaded.store(true, Ordering::Relaxed);
        cpu::set_debug_registers(&thread.debug_registers.lock());
    } else if are_loaded.swap(false, Ordering::Relaxed) {
        cpu::set_debug_registers(&[0; 6]);
    }
}

/// Processors on which the current thread can run.
fn current_affinity() -> u64 {
    SCHEDULER.lock().current().affinity
}

/// Limits the processors on which the current thread, and the kernel threads it creates later, can
/// run. Returns the previous ones.
pub fn set_current_affinity(affinity: u64) -> u64 {
    let before = {
        let mut scheduler = SCHEDULER.lock();
        core::mem::replace(&mut scheduler.current().affinity, affinity)
    };
    yield_now();
    before
}

/// Does something on the first processor, as do the threads it creates: for the tests and
/// benchmarks in which they are meant to compete for the CPU.
pub fn on_first_processor<T>(action: impl FnOnce() -> T) -> T {
    let before = set_current_affinity(1);
    let result = action();
    set_current_affinity(before);
    result
}

/// Like `set_current_affinity`, with the threads of a process that the function chooses.
pub fn set_affinity(process: &Process, choose: impl Fn(&UserThread) -> bool, affinity: u64) {
    let mut preempt = false;
    {
        let mut scheduler = SCHEDULER.lock();
        let this = processor::index();
        for index in 0..scheduler.threads.len() {
            let Some(thread) = &mut scheduler.threads[index] else {
                continue;
            };
            if !thread.belongs_to(process, &choose) {
                continue;
            }
            thread.affinity = affinity;
            let (running, state, at) = (thread.running, thread.state, thread.processor);
            let allowed = scheduler.threads[index]
                .as_ref()
                .map_or(affinity, |thread| scheduler.allowed(thread));
            if !running {
                if matches!(state, State::Ready) {
                    preempt |= scheduler.place(index);
                }
            } else if allowed >> at & 1 == 0 {
                // It is where it no longer can be.
                match at {
                    at if at == this => preempt = true,
                    at => processor::notify(at),
                }
            }
        }
    }
    preempt_if(preempt);
}

/// Checks again the priority of the threads of a process that the function chooses.
pub fn update_priority(process: &Process, choose: impl Fn(&UserThread) -> bool) {
    let mut preempt = false;
    {
        let mut scheduler = SCHEDULER.lock();
        let this = processor::index();
        for index in 0..scheduler.threads.len() {
            let Some(thread) = &mut scheduler.threads[index] else {
                continue;
            };
            if !thread.belongs_to(process, &choose) {
                continue;
            }
            if let Some(user) = &thread.user {
                thread.priority = user.thread.priority();
            }
            if !thread.running {
                if matches!(thread.state, State::Ready) {
                    preempt |= scheduler.place(index);
                }
            } else {
                // It may now be another one's turn.
                match thread.processor {
                    at if at == this => preempt = true,
                    at => processor::notify(at),
                }
            }
        }
    }
    preempt_if(preempt);
}

/// The thread of a program with that identifier, if it has not finished.
pub fn find(id: u64) -> Option<Arc<UserThread>> {
    let scheduler = SCHEDULER.lock();
    let users = scheduler
        .threads
        .iter()
        .flatten()
        .filter_map(|t| t.user.as_ref());
    let mut threads = users.map(|user| &user.thread);
    let found = threads.find(|thread| thread.id == id && !thread.has_exited());
    found.cloned()
}

/// The threads of a process that have not finished.
pub fn threads_of(process: &Process) -> Vec<Arc<UserThread>> {
    let scheduler = SCHEDULER.lock();
    let threads = scheduler.threads.iter().flatten();
    let users = threads.filter_map(|thread| thread.user.as_ref());
    users
        .map(|user| &user.thread)
        .filter(|thread| ptr::eq(&*thread.process, process) && !thread.has_exited())
        .cloned()
        .collect()
}

/// The registers with which a thread other than the current one will return to its program. `None`
/// if it is running.
pub fn context(target: &UserThread) -> Result<Option<(Context, FpuState)>, Status> {
    let scheduler = SCHEDULER.lock();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = scheduler.threads.iter().flatten();
    let thread = threads.find(|thread| thread.belongs_to(&target.process, is_target));
    let (Some(thread), false) = (thread, target.has_exited()) else {
        return Err(Status::THREAD_IS_TERMINATING);
    };
    let (Some(fpu), Some(stack), false) = (&thread.fpu, &thread.stack, thread.running) else {
        return Ok(None);
    };
    let frame = match thread.is_outside_kernel() {
        true => thread.frame,
        // On entering the kernel they are always saved at the beginning of its stack.
        false => (stack.top() - size_of::<TrapFrame>() as u64) as *mut TrapFrame,
    };
    // SAFETY: it is stopped, so nobody changes its stack.
    let debug = *target.debug_registers.lock();
    let context = exception::context(unsafe { &*frame }, fpu, debug);
    Ok(Some((context, fpu.as_ref().clone())))
}

/// Changes them. `false` if it is running.
pub fn set_context(target: &UserThread, given: &Given) -> Result<bool, Status> {
    let mut scheduler = SCHEDULER.lock();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = scheduler.threads.iter_mut().flatten();
    let thread = threads.find(|thread| thread.belongs_to(&target.process, is_target));
    let (Some(thread), false) = (thread, target.has_exited()) else {
        return Err(Status::THREAD_IS_TERMINATING);
    };
    if thread.running {
        return Ok(false);
    }
    let is_outside = thread.is_outside_kernel();
    let (Some(fpu), Some(stack)) = (&mut thread.fpu, &thread.stack) else {
        return Ok(false);
    };
    let frame = match is_outside {
        true => thread.frame,
        false => (stack.top() - size_of::<TrapFrame>() as u64) as *mut TrapFrame,
    };
    // SAFETY: it is stopped, and what it has at the start of its stack is only looked at on leaving
    // the kernel, or by who knows that it can change.
    given.apply(unsafe { &mut *frame });
    given.apply_float(fpu);
    if let Some(debug) = given.debug() {
        *target.debug_registers.lock() = debug;
        let is_used = debug[5] & 0xFF != 0;
        target
            .uses_debug_registers
            .store(is_used, Ordering::Release);
    }
    Ok(true)
}

/// Whether the thread is blocked waiting for something with that key.
pub fn is_waiting(id: u64, key: usize) -> bool {
    let scheduler = SCHEDULER.lock();
    let mut threads = scheduler.threads.iter().flatten();
    threads.any(|thread| {
        thread.waits_for(WaitFor::Key(key))
            && thread
                .user
                .as_ref()
                .is_some_and(|user| user.thread.id == id)
    })
}

/// Processors on which a program thread can run.
pub fn affinity(target: &UserThread) -> u64 {
    let scheduler = SCHEDULER.lock();
    let is_target = |thread: &UserThread| ptr::eq(thread, target);
    let mut threads = scheduler.threads.iter().flatten();
    let found = threads.find(|thread| thread.belongs_to(&target.process, is_target));
    found.map_or(target.process.affinity(), |thread| thread.affinity)
}

/// Frees the finished threads.
fn reap() {
    loop {
        let dead = {
            let mut scheduler = SCHEDULER.lock();
            if scheduler.dead == 0 {
                return;
            }
            let is_dead = |t: &Thread| matches!(t.state, State::Dead) && !t.running;
            let mut slots = scheduler.threads.iter_mut();
            let dead = slots
                .find(|slot| slot.as_ref().is_some_and(is_dead))
                .and_then(Option::take);
            scheduler.dead -= dead.is_some() as usize;
            dead
        };
        // The stack is freed here, without the lock by now.
        if dead.is_none() {
            return;
        }
    }
}

/// What each processor has spent its time on since boot.
pub fn processor_usage() -> Vec<ProcessorPerformanceInformation> {
    let scheduler = SCHEDULER.lock();
    let turns = &scheduler.processors[..scheduler.count];
    turns.iter().map(|turn| turn.total).collect()
}

/// All the threads, with the process they belong to. Those of the kernel are divided between
/// `IDLE_PROCESS` and `SYSTEM_PROCESS`.
pub fn threads() -> Vec<SystemThreadInformation> {
    const READY: u32 = 1;
    const RUNNING: u32 = 2;
    const WAITING: u32 = 5;
    const DELAY: u64 = 4;
    const SUSPENDED: u64 = 5;
    const REQUEST: u64 = 6;
    let scheduler = SCHEDULER.lock();
    let alive = scheduler.threads.iter().flatten();
    let alive = alive.filter(|thread| !matches!(thread.state, State::Dead));
    let describe = |thread: &Thread| {
        let (state, wait_reason) = match thread.state {
            State::Ready => (READY, 0),
            State::Blocked { on: None, .. } => (WAITING, DELAY),
            State::Blocked { .. } => match &thread.user {
                Some(user) if user.thread.is_suspended() => (WAITING, SUSPENDED),
                _ => (WAITING, REQUEST),
            },
            _ => (RUNNING, 0),
        };
        let common = SystemThreadInformation {
            priority: thread.priority as i32,
            base_priority: thread.priority as i32,
            switches: thread.switches,
            state,
            wait_reason,
            ..SystemThreadInformation::default()
        };
        let Some(user) = &thread.user else {
            let process = match thread.priority {
                IDLE => IDLE_PROCESS,
                _ => SYSTEM_PROCESS,
            };
            return SystemThreadInformation {
                kernel_time: thread.time,
                created: time::boot_time(),
                // Those of programs are multiples of four: that way they do not coincide.
                id: ClientId {
                    process,
                    thread: thread.id.0 * 4 + 1,
                },
                ..common
            };
        };
        let times = user.thread.usage.times();
        SystemThreadInformation {
            kernel_time: times.kernel,
            user_time: times.user,
            created: times.created,
            start: user.thread.start,
            id: ClientId {
                process: user.thread.process.id,
                thread: user.thread.id,
            },
            ..common
        }
    };
    alive.map(describe).collect()
}

/// Does something that uses the x87, SSE and AVX registers, which is what the code of the drivers
/// does. Those of the program, if there is one, stay as they were.
pub fn with_float<T>(action: impl FnOnce() -> T) -> T {
    let before = start_float();
    let result = action();
    end_float(before);
    result
}

/// The two halves of `with_float`. The second one takes what the first one returns, in the same thread.
pub fn start_float() -> Option<Box<FpuState>> {
    let new = Box::new(FpuState::new());
    let is_first = {
        let mut scheduler = SCHEDULER.lock();
        let thread = scheduler.current();
        let is_first = thread.fpu.is_none();
        if is_first {
            thread.fpu = Some(new.clone());
        }
        is_first
    };
    let before = (!is_first).then(|| Box::new(FpuState::current()));
    new.restore();
    before
}

pub fn end_float(before: Option<Box<FpuState>>) {
    match before {
        Some(before) => before.restore(),
        None => {
            // It is freed without the lock.
            let own = SCHEDULER.lock().current().fpu.take();
            drop(own);
        }
    }
}

/// Whether what is being executed has a thread that can wait.
pub fn can_wait() -> bool {
    cpu::interrupts_enabled() && cpu::irql() < cpu::DISPATCH_LEVEL
}

/// The one that the drivers know the current thread by.
pub fn current_object() -> u64 {
    SCHEDULER.lock().current().object
}

/// Changes it, for the threads that they create.
pub fn set_current_object(object: u64) {
    let mut scheduler = SCHEDULER.lock();
    scheduler.current().object = object;
    // With the lock there is no way to change processor.
    processor::current().set_thread_object(object);
}

/// Priority of the thread that the drivers know by that, and it changes if it is one of those that
/// are not of a program.
pub fn priority_of(object: u64, new: Option<u8>) -> Option<u8> {
    let mut scheduler = SCHEDULER.lock();
    let mut threads = scheduler.threads.iter_mut().flatten();
    let thread = threads.find(|thread| thread.object == object)?;
    let before = thread.priority;
    if let Some(new) = new.filter(|_| thread.user.is_none()) {
        thread.priority = new.clamp(IDLE + 1, HIGHEST);
    }
    Some(before)
}

/// The top and the bottom of the current stack.
pub fn current_stack() -> Option<(u64, u64)> {
    let mut scheduler = SCHEDULER.lock();
    let stack = scheduler.current().stack.as_ref()?;
    Some((stack.bottom(), stack.top()))
}

/// The process and the thread that are running, for the traces.
pub fn who() -> system::Who {
    SCHEDULER.lock().current().who()
}

/// The current thread, if it is a user one.
pub fn current_thread() -> Option<Arc<UserThread>> {
    let mut scheduler = SCHEDULER.lock();
    let user = scheduler.current().user.as_ref()?;
    Some(user.thread.clone())
}

/// Writes what each thread is waiting for, and what its stack has of the kernel. Whoever reads it has
/// to translate the addresses.
pub fn describe() {
    macro_rules! print {
        ($($arg:tt)*) => { console::print(format_args!($($arg)*)) };
    }
    /// How much of each stack is looked at, and how many addresses are written.
    const DEPTH: u64 = 4096;
    const MOST: usize = 40;
    const KERNEL: u64 = 0xFFFF_FFFF_8000_0000;
    let scheduler = SCHEDULER.lock();
    for thread in scheduler.threads.iter().flatten() {
        let program = match &thread.user {
            Some(user) => user.thread.process.name.as_str(),
            None => "",
        };
        print!(
            "Hilo {} {} {program}: IRQL {}, procesador {}, ",
            thread.id.0, thread.name, thread.irql, thread.processor
        );
        match thread.state {
            _ if thread.running => println!("en marcha"),
            State::Ready | State::Running => println!("listo"),
            State::Dead => println!("terminado"),
            State::Blocked { on, until } => match on {
                Some(WaitFor::Key(key)) => println!("espera {key:#x} hasta {until:?}"),
                Some(WaitFor::Any(_)) => println!("espera varios hasta {until:?}"),
                Some(WaitFor::Exit(id)) => println!("espera al hilo {}", id.0),
                None => println!("duerme hasta {until:?}"),
            },
        }
        let Some(stack) = thread.stack.as_ref().filter(|_| !thread.running) else {
            continue;
        };
        // SAFETY: it is stopped, and everything is between its registers and the top of its stack.
        let rip = unsafe { (*thread.frame).rip };
        let start = thread.frame as u64 + size_of::<TrapFrame>() as u64;
        let places = (start..stack.top().min(start + DEPTH)).step_by(8);
        // SAFETY: as above.
        let values = places.map(|place| unsafe { *(place as *const u64) });
        let calls = core::iter::once(rip).chain(values.filter(|&value| value >= KERNEL));
        calls.take(MOST).for_each(|one| print!(" {one:#x}"));
        println!("");
    }
    println!("Tic {}", ticks());
}

/// Name of the current thread, for error messages.
///
/// # Safety
/// With interrupts disabled.
pub unsafe fn current_name() -> &'static str {
    // SAFETY: the caller guarantees it.
    unsafe { processor::current().thread_name() }
}
