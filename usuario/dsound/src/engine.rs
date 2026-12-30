//! The mixer of a program: a thread that adds up its buffers and takes the result to the kernel.
//!
//! What is mixed is heard a while later. To know where each buffer goes, it writes down which of
//! its frames went with which of the kernel's.

use crate::buffer::Buffer;
use crate::convert::{Frame, round};
use crate::space::Listener;
use crate::stream::{self, Stream};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;
use core::sync::atomic::{AtomicI32, AtomicU64, Ordering::Relaxed};

/// What is queued in the kernel, which adds its own 40 ms: another 40.
const QUEUED: u32 = sound::RATE / 25;
/// What is queued before starting. The kernel takes its 40 ms at once, and what is left has to be the
/// usual amount: with less, there would be a gap if this thread is not very quick the first time.
const AT_START: u32 = 2 * QUEUED;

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
    fn GetCurrentProcessId() -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(library: u64, name: *const u8) -> u64;
    fn SetEvent(event: u64) -> i32;
    fn SetThreadPriority(thread: u64, priority: i32) -> i32;
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

pub struct Engine {
    stream: Stream,
    /// Wakes the thread. The kernel also sets it.
    wake: u64,
    playing: Lock<Vec<Arc<Buffer>>>,
    /// Those that have a place, even if they are not playing.
    placed: Lock<Vec<Weak<Buffer>>>,
    /// Frames given to the kernel.
    made: AtomicU64,
    pub listener: Lock<Listener>,
    /// Of the primary buffer, in hundredths of a decibel.
    pub volume: AtomicI32,
    /// The one given in `SetCooperativeLevel`: when another program is in front, the buffers that
    /// do not say otherwise go silent.
    pub window: AtomicU64,
}

static ENGINE: Lock<Option<Arc<Engine>>> = Lock::new(None);

/// The one of this program, which starts the first time.
pub fn engine() -> Option<Arc<Engine>> {
    const TIME_CRITICAL: i32 = 15;
    let mut engine = ENGINE.lock();
    if let Some(engine) = &*engine {
        return Some(engine.clone());
    }
    if stream::card().is_present == 0 {
        return None;
    }
    let stream = Stream::open(AT_START)?;
    // SAFETY: the handles are ours, and the thread keeps its reference.
    unsafe {
        let wake = CreateEventW(0, 0, 0, 0);
        if wake == 0 {
            return None;
        }
        stream.set_event(wake);
        let new = Arc::new(Engine {
            stream,
            wake,
            playing: Lock::new(Vec::new()),
            placed: Lock::new(Vec::new()),
            made: AtomicU64::new(0),
            listener: Lock::new(Listener::default()),
            volume: AtomicI32::new(0),
            window: AtomicU64::new(0),
        });
        let argument = Arc::into_raw(new.clone());
        let thread = CreateThread(0, 0, serve, argument as u64, 0, core::ptr::null_mut());
        if thread == 0 {
            drop(Arc::from_raw(argument));
            CloseHandle(wake);
            return None;
        }
        SetThreadPriority(thread, TIME_CRITICAL);
        CloseHandle(thread);
        *engine = Some(new.clone());
        Some(new)
    }
}

unsafe extern "system" fn serve(engine: u64) -> u32 {
    // SAFETY: `engine` gives this thread its reference.
    let engine = unsafe { Arc::from_raw(engine as *const Engine) };
    let mut is_running = false;
    let mut mix = Vec::new();
    let mut frames: Vec<Frame> = Vec::new();
    loop {
        // SAFETY: the event lives for as long as the engine.
        unsafe { WaitForSingleObject(engine.wake, u32::MAX) };
        let information = engine.stream.information();
        let heard = information.position;
        let playing = {
            let mut playing = engine.playing.lock();
            playing.retain(|buffer| buffer.keeps_playing(heard));
            playing.clone()
        };
        if playing.is_empty() {
            // What was already mixed is still to be heard, or it would sound the next time.
            if is_running && heard >= engine.made.load(Relaxed) {
                engine.stream.stop();
                is_running = false;
            }
            continue;
        }
        let wanted = if is_running { QUEUED } else { AT_START };
        let room = wanted.saturating_sub(information.queued) as usize;
        if room > 0 {
            let made = engine.made.load(Relaxed);
            let is_in_front = is_in_front(engine.window.load(Relaxed));
            let listener = *engine.listener.lock();
            mix.clear();
            mix.resize(room, [0.0; 2]);
            for buffer in &playing {
                buffer.mix(&mut mix, made, &listener, is_in_front);
            }
            let volume = loudness(engine.volume.load(Relaxed));
            frames.clear();
            frames.extend(
                mix.iter()
                    .map(|frame| frame.map(|sample| round(sample * volume))),
            );
            let written = engine.stream.write(&frames);
            engine.made.store(made + written as u64, Relaxed);
        }
        if !is_running {
            engine.stream.start();
            is_running = true;
        }
    }
}

/// Is the one being used a window of this program or of the one that has `window`? Without a window,
/// or with the desktop, it is always heard.
fn is_in_front(window: u64) -> bool {
    type Ask = extern "system" fn() -> u64;
    type Owner = unsafe extern "system" fn(u64, *mut u32) -> u32;
    const USER: [u16; 11] = [
        b'u' as u16,
        b's' as u16,
        b'e' as u16,
        b'r' as u16,
        b'3' as u16,
        b'2' as u16,
        b'.' as u16,
        b'd' as u16,
        b'l' as u16,
        b'l' as u16,
        0,
    ];
    // SAFETY: the names end in a null and the types are those of those functions.
    unsafe {
        let library = GetModuleHandleW(USER.as_ptr());
        let front = GetProcAddress(library, c"GetForegroundWindow".as_ptr().cast());
        let desktop = GetProcAddress(library, c"GetDesktopWindow".as_ptr().cast());
        let owner = GetProcAddress(library, c"GetWindowThreadProcessId".as_ptr().cast());
        if [window, library, front, desktop, owner].contains(&0) {
            return true;
        }
        let front = core::mem::transmute::<u64, Ask>(front)();
        if front == 0 || window == core::mem::transmute::<u64, Ask>(desktop)() {
            return true;
        }
        let process = |window| {
            let mut process = 0;
            core::mem::transmute::<u64, Owner>(owner)(window, &mut process);
            process
        };
        let front = process(front);
        front == GetCurrentProcessId() || front == process(window)
    }
}

/// From hundredths of a decibel to what the sound is multiplied by. The lowest is silence.
pub fn loudness(volume: i32) -> f32 {
    match volume {
        0 => 1.0,
        ..=crate::SILENCE => 0.0,
        volume => libm::powf(10.0, volume as f32 / 2000.0),
    }
}

impl Engine {
    /// The frames of the kernel's that have already been heard.
    pub fn heard(&self) -> u64 {
        self.stream.information().position
    }

    pub fn play(&self, buffer: Arc<Buffer>) {
        let mut playing = self.playing.lock();
        if !playing.iter().any(|one| Arc::ptr_eq(one, &buffer)) {
            playing.push(buffer);
        }
        drop(playing);
        // SAFETY: the event lives for as long as the engine.
        unsafe { SetEvent(self.wake) };
    }

    pub fn add_placed(&self, buffer: &Arc<Buffer>) {
        let mut placed = self.placed.lock();
        placed.retain(|one| one.strong_count() > 0);
        placed.push(Arc::downgrade(buffer));
    }

    /// Puts in use the places that had been left for later.
    pub fn commit(&self) {
        self.listener.lock().commit();
        for buffer in self.placed.lock().iter().filter_map(Weak::upgrade) {
            buffer.place.lock().commit();
        }
    }

    pub fn forget(&self, buffer: &Arc<Buffer>) {
        self.playing.lock().retain(|one| !Arc::ptr_eq(one, buffer));
    }
}

pub fn set_event(event: u64) {
    // SAFETY: at worst, the handle is no longer valid and nothing happens.
    unsafe { SetEvent(event) };
}
