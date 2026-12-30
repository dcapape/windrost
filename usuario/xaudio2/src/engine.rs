//! The engine: a thread that, a hundred times per second, asks the program what comes next, mixes
//! the voices and takes the result to the kernel.
//!
//! The program is always called with the voices unlocked, so that it can change them.

use crate::convert::Frame;
use crate::graph::{FRAMES, Graph, Kind};
use crate::object::method;
use crate::source::Event;
use crate::stream::{self, Stream};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{Relaxed, SeqCst},
};

/// Passes that are queued in the kernel, which adds its own 40 ms. When the position of the card
/// jumps, it takes up to that much at once: with less here, there would be gaps.
const QUEUED: usize = 4;
/// What is queued before starting. The kernel takes its 40 ms at once, and what is left has to be the
/// usual amount: with less, there would be a gap if this thread is not very quick the first time.
const AT_START: usize = 2 * QUEUED;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetCurrentThreadId() -> u32;
    fn QueryPerformanceCounter(target: *mut i64) -> i32;
    fn SetEvent(event: u64) -> i32;
    fn SetThreadPriority(thread: u64, priority: i32) -> i32;
    fn Sleep(milliseconds: u32);
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

/// Who is being called, if it is not a voice.
const ENGINE: u64 = u64::MAX;

pub struct Engine {
    pub graph: Lock<Graph>,
    stream: Lock<Option<Arc<Stream>>>,
    /// Wakes the thread. The kernel also sets it.
    wake: u64,
    thread: AtomicU64,
    thread_id: AtomicU32,
    is_over: AtomicBool,
    /// The voice whose functions are being called, or `ENGINE`.
    calling: AtomicU64,
    /// What it has taken since the last time it was asked: of time, the least and the most.
    pub spent: Lock<Spent>,
}

#[derive(Default)]
pub struct Spent {
    pub total: u64,
    pub least: u32,
    pub most: u32,
    pub since: i64,
}

pub fn counter() -> i64 {
    let mut now = 0;
    // SAFETY: the answer goes to a variable of ours.
    unsafe { QueryPerformanceCounter(&mut now) };
    now
}

impl Engine {
    pub fn new() -> Option<Arc<Self>> {
        const TIME_CRITICAL: i32 = 15;
        // SAFETY: the handles are ours, and the thread keeps its reference.
        unsafe {
            let wake = CreateEventW(0, 0, 0, 0);
            if wake == 0 {
                return None;
            }
            let engine = Arc::new(Self {
                graph: Lock::default(),
                stream: Lock::new(None),
                wake,
                thread: AtomicU64::new(0),
                thread_id: AtomicU32::new(0),
                is_over: AtomicBool::new(false),
                calling: AtomicU64::new(0),
                spent: Lock::new(Spent {
                    since: counter(),
                    ..Spent::default()
                }),
            });
            let argument = Arc::into_raw(engine.clone());
            let mut id = 0;
            let thread = CreateThread(0, 0, serve, argument as u64, 0, &mut id);
            if thread == 0 {
                drop(Arc::from_raw(argument));
                return None;
            }
            SetThreadPriority(thread, TIME_CRITICAL);
            engine.graph.lock().is_running = true;
            engine.thread.store(thread, Relaxed);
            engine.thread_id.store(id, SeqCst);
            Some(engine)
        }
    }

    /// Opens the way to the kernel. Returns whether there is a card.
    pub fn open(&self) -> bool {
        let mut stream = self.stream.lock();
        if stream.is_none() && stream::card().is_present != 0 {
            *stream = Stream::open((AT_START * FRAMES) as u32).map(Arc::new);
            if let Some(stream) = &*stream {
                stream.set_event(self.wake);
            }
        }
        let is_open = stream.is_some();
        drop(stream);
        self.wake();
        is_open
    }

    pub fn close(&self) {
        *self.stream.lock() = None;
    }

    pub fn wake(&self) {
        // SAFETY: the event lives for as long as the engine.
        unsafe { SetEvent(self.wake) };
    }

    /// Frames that are still to be heard.
    pub fn waiting(&self) -> u32 {
        const KERNEL: u32 = 1920;
        let stream = self.stream.lock().clone();
        stream.map_or(0, |stream| stream.information().queued + KERNEL)
    }

    fn is_own_thread(&self) -> bool {
        // SAFETY: it only reads.
        unsafe { GetCurrentThreadId() == self.thread_id.load(SeqCst) }
    }

    /// Waits for the functions of that voice to return, if they are being called.
    pub fn wait_for(&self, voice: u64) {
        while !self.is_own_thread() && self.calling.load(SeqCst) == voice {
            // SAFETY: it has no pointers.
            unsafe { Sleep(1) };
        }
    }

    pub fn wait_for_engine(&self) {
        self.wait_for(ENGINE);
    }

    /// Ends the thread. Nothing more will be called.
    pub fn end(&self) {
        self.is_over.store(true, SeqCst);
        self.wake();
        let thread = self.thread.swap(0, SeqCst);
        // SAFETY: the handle is ours.
        unsafe {
            if !self.is_own_thread() {
                WaitForSingleObject(thread, u32::MAX);
            }
            CloseHandle(thread);
        }
        self.close();
    }

    fn call_engine(&self, function: usize) {
        let callbacks = {
            let graph = self.graph.lock();
            self.calling.store(ENGINE, SeqCst);
            graph.callbacks.clone()
        };
        for callback in callbacks {
            // SAFETY: the program guarantees them until it takes them away.
            unsafe { method::<unsafe extern "system" fn(u64)>(callback, function)(callback) };
        }
        self.calling.store(0, SeqCst);
    }

    /// Tells the program what has happened with a voice.
    fn tell(&self, callback: u64, events: &[Event]) {
        type With = unsafe extern "system" fn(u64, u64);
        for event in events {
            let (function, context) = match *event {
                Event::StreamEnd => (2, 0),
                Event::Start(context) => (3, context),
                Event::End(context) => (4, context),
                Event::LoopEnd(context) => (5, context),
            };
            // SAFETY: the program guarantees it until it destroys the voice. The one without a
            // context ignores what is left over.
            unsafe { method::<With>(callback, function)(callback, context) };
        }
    }

    /// Prepares what a source has to send in this pass, with the program giving it more if it runs
    /// out.
    fn feed(&self, id: u64) {
        type Before = unsafe extern "system" fn(u64, u32);
        type After = unsafe extern "system" fn(u64);
        let mut events = Vec::new();
        let start = {
            let mut graph = self.graph.lock();
            let Some(voice) = graph.voices.get_mut(&id) else {
                return;
            };
            let (frames, rate) = (voice.frames(), voice.rate);
            let Some(source) = voice.source() else {
                return;
            };
            source.tell_flushed(&mut events);
            if !source.is_playing && events.is_empty() {
                return;
            }
            if source.callback != 0 {
                self.calling.store(id, SeqCst);
            }
            let missing = source.missing(frames, rate);
            (source.callback, source.is_playing.then_some(missing))
        };
        let (callback, missing) = start;
        if callback != 0 {
            self.tell(callback, &events);
            if let Some(missing) = missing {
                // SAFETY: as in `tell`.
                unsafe { method::<Before>(callback, 0)(callback, missing) };
            }
        }
        if missing.is_some() {
            loop {
                events.clear();
                let is_ready = {
                    let mut graph = self.graph.lock();
                    let Some(voice) = graph.voices.get_mut(&id) else {
                        break;
                    };
                    let (frames, rate) = (voice.frames(), voice.rate);
                    let mut block = core::mem::take(&mut voice.block);
                    let is_ready = voice
                        .source()
                        .is_none_or(|source| source.render(&mut block, frames, rate, &mut events));
                    voice.block = block;
                    is_ready
                };
                if callback != 0 {
                    self.tell(callback, &events);
                }
                if is_ready {
                    break;
                }
            }
            if callback != 0 {
                // SAFETY: as in `tell`.
                unsafe { method::<After>(callback, 1)(callback) };
            }
        }
        self.calling.store(0, SeqCst);
    }

    fn pass(&self, stream: &Stream, frames: &mut Vec<Frame>) {
        let start = counter();
        self.call_engine(0);
        let sources: Vec<u64> = {
            let graph = self.graph.lock();
            let sources = graph.voices.iter();
            sources
                .filter(|(_, voice)| matches!(voice.kind, Kind::Source(_)))
                .map(|(&id, _)| id)
                .collect()
        };
        for id in sources {
            self.feed(id);
        }
        self.graph.lock().mix(frames);
        stream.write(frames);
        self.call_engine(1);
        let time = (counter() - start) as u32;
        let mut spent = self.spent.lock();
        spent.least = match spent.total {
            0 => time,
            _ => spent.least.min(time),
        };
        spent.most = spent.most.max(time);
        spent.total += time as u64;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: nobody else has it any more.
        unsafe { CloseHandle(self.wake) };
    }
}

unsafe extern "system" fn serve(engine: u64) -> u32 {
    // SAFETY: `engine` gives this thread its reference.
    let engine = unsafe { Arc::from_raw(engine as *const Engine) };
    let mut frames = Vec::new();
    let mut is_running = false;
    while !engine.is_over.load(SeqCst) {
        // SAFETY: the event lives for as long as the engine.
        unsafe { WaitForSingleObject(engine.wake, u32::MAX) };
        let Some(stream) = engine.stream.lock().clone() else {
            is_running = false;
            continue;
        };
        loop {
            let is_wanted = {
                let graph = engine.graph.lock();
                graph.is_running && graph.master.is_some() && !engine.is_over.load(SeqCst)
            };
            if !is_wanted {
                if is_running {
                    stream.stop();
                    is_running = false;
                }
                break;
            }
            let wanted = if is_running { QUEUED } else { AT_START };
            if stream.information().queued as usize + FRAMES > wanted * FRAMES {
                break;
            }
            engine.pass(&stream, &mut frames);
        }
        if !is_running && stream.information().queued > 0 {
            let graph = engine.graph.lock();
            if graph.is_running && graph.master.is_some() {
                stream.start();
                is_running = true;
            }
        }
    }
    0
}
