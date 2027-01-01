//! Debuggers: a debug object gets what happens in a program, which stays stopped until it is told
//! how to go on.

use crate::fs::{self, OpenOptions};
use crate::memory::user::HIGHEST;
use crate::names::Extra;
use crate::object::{HandleTable, Object};
use crate::pe::Image;
use crate::process::{Process, UserThread};
use crate::scheduler;
use crate::sync::{Mutex, SpinLock};
use crate::wait::{Event, Waitable};
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{ClientId, ExceptionRecord, Peb, StateChange, Status, Teb, answer, object as kind};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

/// `STATUS_DEBUGGER_INACTIVE`: what programs end with when their debugger goes.
const DEBUGGER_GONE: Status = Status(0xC000_0354);
const ALREADY_DEBUGGED: Status = Status(0xC000_0048);
pub const NOT_DEBUGGED: Status = Status(0xC000_0353);

/// What handles have. When the last one is closed, the debugger has gone.
pub struct DebugObject(pub Arc<Debugger>);

impl DebugObject {
    pub fn new(ends_with_it: bool) -> Arc<Self> {
        let object = Arc::new(Self(Debugger::new(ends_with_it)));
        *object.0.object.lock() = Arc::downgrade(&object);
        object
    }
}

impl Extra for DebugObject {
    fn type_name(&self) -> &'static str {
        "DebugObject"
    }

    fn kind(&self) -> u32 {
        kind::DEBUG
    }

    fn rights(&self) -> Option<[u32; 5]> {
        Some([0x2_0001, 0x2_0002, 0x12_0000, 0x1F_000F, 0])
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(Waitable::Event(self.0.ready.clone()))
    }
}

impl Drop for DebugObject {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub struct Debugger {
    state: Mutex<State>,
    /// It is on while there is something to collect.
    ready: Arc<Event>,
    ends_with_it: AtomicBool,
    /// What handles have, while there are any.
    object: SpinLock<Weak<DebugObject>>,
}

struct State {
    events: VecDeque<Pending>,
    debugged: Vec<Arc<Process>>,
    is_closed: bool,
}

struct Pending {
    process: Arc<Process>,
    thread: Arc<UserThread>,
    what: What,
    reply: Arc<Reply>,
    is_given: bool,
}

/// What the debugger says, or zero while it says nothing.
struct Reply(AtomicU32);

impl Reply {
    fn key(&self) -> usize {
        &raw const self.0 as usize
    }

    fn give(&self, status: Status) {
        self.0.store(status.0, SeqCst);
        scheduler::wake(self.key());
    }
}

#[derive(Clone)]
pub enum What {
    NewProcess,
    NewThread,
    ThreadEnds(Status),
    ProcessEnds(Status),
    Exception(ExceptionRecord, bool),
    /// Where it is, where the pointer to its name is and its path.
    NewImage(u64, u64, Option<String>),
    ImageLeaves(u64),
}

impl Debugger {
    pub fn new(ends_with_it: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                events: VecDeque::new(),
                debugged: Vec::new(),
                is_closed: false,
            }),
            ready: Arc::new(Event::new(true, false)),
            ends_with_it: AtomicBool::new(ends_with_it),
            object: SpinLock::new(Weak::new()),
        })
    }

    pub fn object(&self) -> Option<Arc<DebugObject>> {
        self.object.lock().upgrade()
    }

    pub fn waitable(&self) -> Waitable {
        Waitable::Event(self.ready.clone())
    }

    pub fn set_ends_with_it(&self, ends_with_it: bool) {
        self.ends_with_it.store(ends_with_it, SeqCst);
    }

    /// The program does not go on until this is answered.
    fn queue(&self, thread: &Arc<UserThread>, what: What) -> Option<Arc<Reply>> {
        let process = &thread.process;
        let mut state = self.state.lock();
        // Someone may have taken the debugger away in the meantime.
        if !state.debugged.iter().any(|one| Arc::ptr_eq(one, process)) {
            return None;
        }
        let reply = Arc::new(Reply(AtomicU32::new(0)));
        process.hold_for_debugger();
        state.events.push_back(Pending {
            process: process.clone(),
            thread: thread.clone(),
            what,
            reply: reply.clone(),
            is_given: false,
        });
        self.update(&state);
        Some(reply)
    }

    fn update(&self, state: &State) {
        self.ready.set(state.next().is_some());
    }

    /// The next thing that has happened, if there is any that can be collected.
    pub fn take(&self) -> Option<(Arc<UserThread>, What)> {
        let mut state = self.state.lock();
        let at = state.next()?;
        let event = &mut state.events[at];
        event.is_given = true;
        let taken = (event.thread.clone(), event.what.clone());
        self.update(&state);
        Some(taken)
    }

    pub fn answer(&self, who: ClientId, status: Status) -> Result<(), Status> {
        let known = [
            answer::HANDLED,
            answer::CONTINUE,
            answer::LATER,
            answer::END_THREAD,
            answer::END_PROCESS,
            answer::NOT_HANDLED,
        ];
        if !known.contains(&status) {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut state = self.state.lock();
        let is_it = |one: &Pending| {
            one.is_given && one.process.id == who.process && one.thread.id == who.thread
        };
        let at = state.events.iter().position(is_it);
        let at = at.ok_or(Status::INVALID_PARAMETER)?;
        if status == answer::LATER {
            // The others go first.
            if let Some(mut event) = state.events.remove(at) {
                event.is_given = false;
                state.events.push_back(event);
            }
            self.update(&state);
            return Ok(());
        }
        let Some(event) = state.events.remove(at) else {
            return Err(Status::INVALID_PARAMETER);
        };
        if let What::ProcessEnds(_) = event.what {
            state.forget(&event.process);
        }
        self.update(&state);
        drop(state);
        match status {
            answer::END_PROCESS => event.process.finish(status),
            answer::END_THREAD => {
                event.thread.doom(status);
                scheduler::interrupt_if(&event.process, |one| one.id == event.thread.id);
            }
            _ => {}
        }
        event.finish(status);
        Ok(())
    }

    /// It starts getting what happens in that program: first, what it already has.
    pub fn attach(self: &Arc<Self>, process: &Arc<Process>) -> Result<(), Status> {
        process.hold_for_debugger();
        let result = self.start(process, false, || {
            for thread in scheduler::threads_of(process) {
                announce(&thread);
            }
        });
        process.leave_hold();
        result
    }

    /// Associates them, and then does something before anyone can take the debugger away.
    pub fn start(
        self: &Arc<Self>,
        process: &Arc<Process>,
        only_this: bool,
        then: impl FnOnce(),
    ) -> Result<(), Status> {
        {
            let mut state = self.state.lock();
            if state.is_closed {
                return Err(DEBUGGER_GONE);
            }
            if process.is_finished() {
                return Err(Status::PROCESS_IS_TERMINATING);
            }
            if !process.set_debugger(self, only_this) {
                return Err(ALREADY_DEBUGGED);
            }
            state.debugged.push(process.clone());
        }
        mark(process, true);
        then();
        Ok(())
    }

    pub fn leave(&self, process: &Arc<Process>) -> Result<(), Status> {
        let mut state = self.state.lock();
        if !state.debugged.iter().any(|one| Arc::ptr_eq(one, process)) {
            return Err(NOT_DEBUGGED);
        }
        state.forget(process);
        let (gone, left): (VecDeque<Pending>, _) = core::mem::take(&mut state.events)
            .into_iter()
            .partition(|one| Arc::ptr_eq(&one.process, process));
        state.events = left;
        self.update(&state);
        drop(state);
        mark(process, false);
        process.is_announced.store(false, SeqCst);
        for thread in scheduler::threads_of(process) {
            thread.is_announced.store(false, SeqCst);
        }
        for event in gone {
            event.finish(answer::NOT_HANDLED);
        }
        Ok(())
    }

    fn close(&self) {
        let debugged = {
            let mut state = self.state.lock();
            state.is_closed = true;
            state.debugged.clone()
        };
        for process in debugged {
            if self.ends_with_it.load(SeqCst) {
                process.finish(DEBUGGER_GONE);
            }
            let _ = self.leave(&process);
        }
    }

    /// Takes away something that nobody has collected yet.
    fn withdraw(&self, reply: &Arc<Reply>) {
        let mut state = self.state.lock();
        let is_it = |one: &Pending| !one.is_given && Arc::ptr_eq(&one.reply, reply);
        let at = state.events.iter().position(is_it);
        if let Some(event) = at.and_then(|at| state.events.remove(at)) {
            self.update(&state);
            drop(state);
            event.finish(answer::NOT_HANDLED);
        }
    }
}

impl State {
    /// Of each program, one thing at a time.
    fn next(&self) -> Option<usize> {
        let is_busy = |process: &Arc<Process>| {
            let mut given = self.events.iter().filter(|one| one.is_given);
            given.any(|one| Arc::ptr_eq(&one.process, process))
        };
        let can_go = |one: &Pending| !one.is_given && !is_busy(&one.process);
        self.events.iter().position(can_go)
    }

    fn forget(&mut self, process: &Arc<Process>) {
        self.debugged.retain(|one| !Arc::ptr_eq(one, process));
        process.forget_debugger();
    }
}

impl Pending {
    fn finish(self, status: Status) {
        self.reply.give(status);
        self.process.leave_hold();
    }
}

/// `PEB.BeingDebugged`.
fn mark(process: &Process, is_debugged: bool) {
    const PLACE: u64 = 2;
    if process.peb != 0 && !process.has_ended() {
        let space = process.space.lock();
        let _ = space.write_value(process.peb + PLACE, &(is_debugged as u8));
    }
}

/// Tells the debugger of the current program what has happened, if it has one, and waits for its
/// answer. A thread that has to end does not wait, unless it is telling precisely that.
fn report(thread: &Arc<UserThread>, what: What) -> Option<Status> {
    let debugger = thread.process.debugger()?;
    let is_end = matches!(what, What::ThreadEnds(_) | What::ProcessEnds(_));
    let reply = debugger.queue(thread, what)?;
    let must_wait = || reply.0.load(SeqCst) == 0 && (is_end || !thread.is_doomed());
    while must_wait() {
        scheduler::block_while(reply.key(), must_wait);
    }
    let status = Status(reply.0.load(SeqCst));
    if status == Status::SUCCESS {
        debugger.withdraw(&reply);
        return None;
    }
    Some(status)
}

/// Whether the debugger has taken care of the exception.
pub fn exception(thread: &Arc<UserThread>, record: &ExceptionRecord, is_first: bool) -> bool {
    let status = report(thread, What::Exception(*record, is_first));
    if status.is_some() {
        thread.park();
    }
    matches!(status, Some(answer::HANDLED | answer::CONTINUE))
}

pub fn image_mapped(thread: &Arc<UserThread>, base: u64, image: &Image) {
    if thread.process.debugger().is_some() {
        let name = thread.teb + Teb::ARBITRARY;
        report(thread, What::NewImage(base, name, image.path()));
    }
}

pub fn image_leaves(thread: &Arc<UserThread>, base: u64) {
    report(thread, What::ImageLeaves(base));
}

/// The thread is about to end, or the program if it is the last one.
pub fn thread_ends(thread: &Arc<UserThread>, is_last: bool) {
    let status = match thread.process.is_finished() {
        true => thread.process.exit_status(),
        false => thread.exit_status(),
    };
    if thread.is_announced.load(SeqCst) {
        report(
            thread,
            match is_last {
                true => What::ProcessEnds(status),
                false => What::ThreadEnds(status),
            },
        );
    }
}

/// Tells the debugger, if there is one, about a thread it does not know. The first one brings the
/// program and its DLLs with it.
pub fn announce(thread: &Arc<UserThread>) {
    let process = &thread.process;
    let Some(debugger) = process.debugger() else {
        return;
    };
    if thread.is_announced.swap(true, SeqCst) {
        return;
    }
    if process.is_announced.swap(true, SeqCst) {
        debugger.queue(thread, What::NewThread);
        return;
    }
    debugger.queue(thread, What::NewProcess);
    let program = program_of(process);
    let images = process.space.lock().images();
    for (base, image) in images {
        if base != program {
            debugger.queue(thread, What::NewImage(base, 0, image.path()));
        }
    }
}

/// Where the program is, which its environment block says.
fn program_of(process: &Process) -> u64 {
    // SAFETY: it is a structure of integers and pointers.
    let peb: Result<Peb, _> = unsafe { process.space.lock().read_value(process.peb) };
    peb.map_or(0, |peb| peb.image_base)
}

/// What the debugger gets, with its handles.
pub fn describe(
    handles: &Mutex<HandleTable>,
    thread: &Arc<UserThread>,
    what: What,
) -> Result<StateChange, Status> {
    let process = &thread.process;
    let mut change = StateChange {
        who: ClientId {
            process: process.id,
            thread: thread.id,
        },
        ..StateChange::default()
    };
    let give = |object| handles.lock().insert(object, false);
    let file = |path: &str| {
        let opened = fs::open(&alloc::format!(r"\??\{path}"), &OpenOptions::to_run());
        opened.map_or(Ok(0), |(file, _)| give(Object::File(Arc::new(file))))
    };
    let data = &mut change.data;
    change.state = match what {
        What::NewProcess => {
            data[0] = give(Object::Process(process.clone()))?;
            data[1] = give(Object::Thread(thread.clone()))?;
            data[3] = file(&process.path)?;
            data[4] = program_of(process);
            data[7] = thread.start;
            StateChange::NEW_PROCESS
        }
        What::NewThread => {
            data[0] = give(Object::Thread(thread.clone()))?;
            data[2] = thread.start;
            StateChange::NEW_THREAD
        }
        What::ThreadEnds(status) => {
            data[0] = status.0 as u64;
            StateChange::THREAD_ENDS
        }
        What::ProcessEnds(status) => {
            data[0] = status.0 as u64;
            StateChange::PROCESS_ENDS
        }
        What::Exception(record, is_first) => {
            // SAFETY: it is a structure of integers, without padding.
            let words: [u64; size_of::<ExceptionRecord>() / 8] =
                unsafe { core::mem::transmute(record) };
            data[..words.len()].copy_from_slice(&words);
            data[words.len()] = is_first as u64;
            match Status(record.code) {
                Status::BREAKPOINT => StateChange::BREAKPOINT,
                Status::SINGLE_STEP => StateChange::STEP,
                _ => StateChange::EXCEPTION,
            }
        }
        What::NewImage(base, name, path) => {
            data[0] = path.map_or(Ok(0), |path| file(&path))?;
            data[1] = base;
            data[3] = name;
            StateChange::NEW_IMAGE
        }
        What::ImageLeaves(base) => {
            data[0] = base;
            StateChange::IMAGE_LEAVES
        }
    };
    Ok(change)
}

/// The debug registers of a thread: the four addresses, and the sixth and the seventh.
pub fn clean_registers(mut wanted: [u64; 6]) -> [u64; 6] {
    // Of the program, and only with what a program can ask for.
    for address in &mut wanted[..4] {
        if *address >= HIGHEST {
            *address = 0;
        }
    }
    const STATUS: u64 = 0xE00F;
    const CONTROL: u64 = 0xFFFF_0155;
    wanted[4] &= STATUS;
    wanted[5] &= CONTROL;
    wanted
}

/// Puts an exception of the program in the hands of its debugger for the last time.
pub fn last_chance(record: &ExceptionRecord) -> bool {
    let thread = scheduler::current_thread().expect("un hilo de usuario");
    exception(&thread, record, false)
}
