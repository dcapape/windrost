//! Playing sound: `waveOut`. There is one device, the system's mixer, and it can be opened as many
//! times as wanted.
//!
//! Each open device has a thread that takes the program's blocks to the kernel and notifies of
//! those that have already been heard.

use crate::convert::{Converter, Format, Frame};
use crate::stream::{self, Stream};
use crate::text::{give, give_narrow};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const NO_ERROR: u32 = 0;
pub const BAD_DEVICE: u32 = 2;
pub const INVALID_HANDLE: u32 = 5;
pub const NO_MEMORY: u32 = 7;
pub const NOT_SUPPORTED: u32 = 8;
pub const INVALID_FLAG: u32 = 10;
pub const INVALID_PARAMETER: u32 = 11;
pub const BAD_FORMAT: u32 = 32;
pub const STILL_PLAYING: u32 = 33;
pub const UNPREPARED: u32 = 34;

/// `WAVE_MAPPER`: whichever there is.
pub const ANY: u32 = u32::MAX;

const OPENED: u32 = 0x3BB;
const CLOSED: u32 = 0x3BC;
const DONE_WITH: u32 = 0x3BD;

/// What is queued in the kernel at most: 200 ms. The rest waits here.
const QUEUED: u32 = sound::RATE / 5;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn CloseHandle(handle: u64) -> i32;
    pub fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    pub fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetProcAddress(library: u64, name: *const u8) -> u64;
    fn LoadLibraryA(name: *const u8) -> u64;
    pub fn SetEvent(event: u64) -> i32;
    pub fn SetThreadPriority(thread: u64, priority: i32) -> i32;
    fn WaitForMultipleObjects(count: u32, handles: *const u64, all: i32, ms: u32) -> u32;
    pub fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

/// `WAVEHDR`.
#[repr(C)]
pub struct Header {
    pub data: *mut u8,
    pub length: u32,
    pub recorded: AtomicU32,
    user: u64,
    pub flags: AtomicU32,
    loops: u32,
    next: u64,
    reserved: u64,
}

pub const DONE: u32 = 1;
pub const PREPARED: u32 = 2;
const LOOP_STARTS: u32 = 4;
const LOOP_ENDS: u32 = 8;
pub const IN_QUEUE: u32 = 16;

/// How the program wants to find out.
#[derive(Clone, Copy)]
pub enum Notice {
    Nothing,
    Window(u64),
    Thread(u32),
    Call(unsafe extern "system" fn(u64, u32, u64, u64, u64)),
    Event(u64),
}

impl Notice {
    /// What the flags of opening a device say, or nothing if they make no sense.
    ///
    /// # Safety
    ///
    /// If it is a function, it has to be one for as long as the device is open.
    pub unsafe fn read(flags: u32, callback: u64) -> Option<Self> {
        type Call = unsafe extern "system" fn(u64, u32, u64, u64, u64);
        Some(match flags >> 16 & 7 {
            _ if callback == 0 => Self::Nothing,
            0 => Self::Nothing,
            1 => Self::Window(callback),
            2 => Self::Thread(callback as u32),
            // SAFETY: the caller guarantees it.
            3 => Self::Call(unsafe { core::mem::transmute::<u64, Call>(callback) }),
            5 => Self::Event(callback),
            _ => return None,
        })
    }

    /// Without any lock: the program may call back.
    pub fn tell(self, handle: u64, message: u32, instance: u64, block: u64) {
        match self {
            Self::Nothing => {}
            Self::Window(window) => post(c"PostMessageW", window, message, handle, block),
            Self::Thread(id) => post(c"PostThreadMessageW", id as u64, message, handle, block),
            // SAFETY: the program guarantees both for as long as the device is open.
            Self::Call(function) => unsafe { function(handle, message, instance, block, 0) },
            Self::Event(event) => unsafe {
                SetEvent(event);
            },
        }
    }
}

struct Block {
    header: u64,
    /// Frames of the kernel's that had come out when all of it had been taken there.
    end: Option<u64>,
}

struct State {
    converter: Converter,
    blocks: VecDeque<Block>,
    /// Which block is being taken to the kernel, and from which byte on.
    at: usize,
    byte: usize,
    /// The first block of a loop, and how many turns are left.
    turn: Option<(usize, u32)>,
    /// Converted, but not queued yet.
    ready: Vec<Frame>,
    is_paused: bool,
    is_running: bool,
    is_closed: bool,
}

struct Device {
    stream: Stream,
    format: Format,
    notice: Notice,
    instance: u64,
    /// Wakes the thread. The kernel also sets it.
    wake: u64,
    volume: AtomicU32,
    state: Lock<State>,
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: the thread has ended, or never came to exist.
        unsafe { CloseHandle(self.wake) };
    }
}

/// Those that are open. The handle is the address of the device.
static DEVICES: Lock<Vec<Arc<Device>>> = Lock::new(Vec::new());
/// The volume with which the next ones are opened: the left one in the lower half.
static VOLUME: AtomicU32 = AtomicU32::new(u32::MAX);

fn find(handle: u64) -> Option<Arc<Device>> {
    let devices = DEVICES.lock();
    devices
        .iter()
        .find(|device| Arc::as_ptr(device) as u64 == handle)
        .cloned()
}

/// From the 16 bits of each side to the kernel's.
fn volume(both: u32) -> [u32; 2] {
    [both & 0xFFFF, both >> 16].map(|side| match side {
        0xFFFF => sound::FULL,
        side => side,
    })
}

/// A function of `user32`, which is only loaded if it is needed.
fn post(name: &core::ffi::CStr, target: u64, message: u32, handle: u64, block: u64) {
    // SAFETY: both functions have the same form, and the name is one of the two.
    unsafe {
        let library = LoadLibraryA(c"user32.dll".as_ptr().cast());
        let function = GetProcAddress(library, name.as_ptr().cast());
        if function != 0 {
            type Post = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;
            core::mem::transmute::<u64, Post>(function)(target, message, handle, block);
        }
    }
}

impl Device {
    fn handle(&self) -> u64 {
        &raw const *self as u64
    }

    /// Without the lock: the program may call back.
    fn notify(&self, message: u32, block: u64) {
        self.notice
            .tell(self.handle(), message, self.instance, block);
    }

    fn finish(&self, header: u64) {
        // SAFETY: while it is in the queue, the program does not free it.
        let flags = unsafe { &(*(header as *const Header)).flags };
        flags.fetch_and(!IN_QUEUE, Relaxed);
        flags.fetch_or(DONE, Relaxed);
        self.notify(DONE_WITH, header);
    }

    /// Takes to the kernel what fits and returns the blocks that have already been heard.
    fn round(&self) -> Vec<u64> {
        let mut state = self.state.lock();
        let state = &mut *state;
        loop {
            let written = self.stream.write(&state.ready);
            state.ready.drain(..written);
            if !state.ready.is_empty() || !state.convert(self.format) {
                break;
            }
        }
        // Even what is left over from a pause goes on counting.
        let position = self.stream.information().position;
        let mut heard = Vec::new();
        while let Some(block) = state.blocks.front()
            && block.end.is_some_and(|end| end <= position)
            // The blocks of a loop are given back when it ends.
            && state.turn.is_none_or(|(first, _)| first > 0)
        {
            heard.push(block.header);
            state.blocks.pop_front();
            state.at -= 1;
            if let Some((first, _)) = &mut state.turn {
                *first -= 1;
            }
        }
        let should_run = !state.blocks.is_empty() && !state.is_paused;
        if should_run != state.is_running {
            state.is_running = should_run;
            match should_run {
                true => self.stream.start(),
                false => self.stream.stop(),
            }
        }
        heard
    }
}

impl State {
    /// Converts another piece. Returns whether there was any.
    fn convert(&mut self, format: Format) -> bool {
        const PIECE: usize = 4096;
        loop {
            let Some(block) = self.blocks.get_mut(self.at) else {
                return false;
            };
            // SAFETY: while it is in the queue, the program does not free it.
            let header = unsafe { &*(block.header as *const Header) };
            let flags = header.flags.load(Relaxed);
            if self.byte == 0 && flags & LOOP_STARTS != 0 && self.turn.is_none() {
                self.turn = Some((self.at, header.loops.max(1)));
            }
            let length = header.length as usize / format.frame * format.frame;
            let count = (length - self.byte).min(PIECE * format.frame);
            if count > 0 {
                // SAFETY: the program guarantees its data, and `byte + count` does not go past it.
                let bytes =
                    unsafe { core::slice::from_raw_parts(header.data.add(self.byte), count) };
                self.converter.push(bytes, &mut self.ready);
                self.byte += count;
            }
            if self.byte == length {
                block.end = Some(self.converter.made);
                self.byte = 0;
                self.at += 1;
                if flags & LOOP_ENDS != 0
                    && let Some((first, turns)) = self.turn
                {
                    self.turn = (turns > 1).then_some((first, turns - 1));
                    if turns > 1 {
                        self.at = first;
                    }
                }
            }
            if !self.ready.is_empty() {
                return true;
            }
        }
    }
}

unsafe extern "system" fn serve(device: u64) -> u32 {
    // SAFETY: `open` gives this thread its reference.
    let device = unsafe { Arc::from_raw(device as *const Device) };
    loop {
        // SAFETY: the event lives for as long as the device.
        unsafe { WaitForSingleObject(device.wake, u32::MAX) };
        if device.state.lock().is_closed {
            return 0;
        }
        for header in device.round() {
            device.finish(header);
        }
    }
}

fn open(format: Format, notice: Notice, instance: u64) -> Result<Arc<Device>, u32> {
    const TIME_CRITICAL: i32 = 15;
    // SAFETY: the handles are ours.
    unsafe {
        let wake = CreateEventW(0, 0, 0, 0);
        if wake == 0 {
            return Err(NO_MEMORY);
        }
        let Some(stream) = Stream::open(QUEUED) else {
            CloseHandle(wake);
            return Err(NO_MEMORY);
        };
        stream.set_event(wake);
        let volume_now = VOLUME.load(Relaxed);
        stream.set_volume(volume(volume_now));
        let device = Arc::new(Device {
            stream,
            format,
            notice,
            instance,
            wake,
            volume: AtomicU32::new(volume_now),
            state: Lock::new(State {
                converter: Converter::new(format),
                blocks: VecDeque::new(),
                at: 0,
                byte: 0,
                turn: None,
                ready: Vec::new(),
                is_paused: false,
                is_running: false,
                is_closed: false,
            }),
        });
        let argument = Arc::into_raw(device.clone());
        let thread = CreateThread(0, 0, serve, argument as u64, 0, core::ptr::null_mut());
        if thread == 0 {
            drop(Arc::from_raw(argument));
            return Err(NO_MEMORY);
        }
        SetThreadPriority(thread, TIME_CRITICAL);
        CloseHandle(thread);
        DEVICES.lock().push(device.clone());
        Ok(device)
    }
}

fn count() -> u32 {
    stream::card().is_present
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutGetNumDevs() -> u32 {
    count()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutOpen(
    target: *mut u64,
    number: u32,
    format: *const u8,
    callback: u64,
    instance: u64,
    flags: u32,
) -> u32 {
    const ONLY_ASK: u32 = 1;
    if format.is_null() {
        return INVALID_PARAMETER;
    }
    if number != ANY && number >= count() || count() == 0 {
        return BAD_DEVICE;
    }
    // SAFETY: the caller guarantees the pointers and the function.
    unsafe {
        let Some(format) = Format::read(format) else {
            return BAD_FORMAT;
        };
        if flags & ONLY_ASK != 0 {
            return NO_ERROR;
        }
        if target.is_null() {
            return INVALID_PARAMETER;
        }
        let Some(notice) = Notice::read(flags, callback) else {
            return INVALID_FLAG;
        };
        match open(format, notice, instance) {
            Ok(device) => {
                *target = device.handle();
                device.notify(OPENED, 0);
                NO_ERROR
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutClose(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    {
        let mut state = device.state.lock();
        if !state.blocks.is_empty() {
            return STILL_PLAYING;
        }
        state.is_closed = true;
    }
    DEVICES.lock().retain(|one| !Arc::ptr_eq(one, &device));
    // SAFETY: the event is still open: there is a reference here.
    unsafe { SetEvent(device.wake) };
    device.notify(CLOSED, 0);
    NO_ERROR
}

/// Checks a block and its size.
pub unsafe fn header<'a>(header: *const Header, size: u32) -> Option<&'a Header> {
    // SAFETY: the caller guarantees it.
    (size as usize >= size_of::<Header>())
        .then(|| unsafe { header.as_ref() })
        .flatten()
}

/// Marks a block as prepared, or unmarks it.
pub unsafe fn prepare(block: *const Header, size: u32, is_prepared: bool) -> u32 {
    // SAFETY: the caller guarantees it.
    let Some(header) = (unsafe { header(block, size) }) else {
        return INVALID_PARAMETER;
    };
    if header.flags.load(Relaxed) & IN_QUEUE != 0 {
        return STILL_PLAYING;
    }
    match is_prepared {
        true => header.flags.fetch_or(PREPARED, Relaxed),
        false => header.flags.fetch_and(!PREPARED, Relaxed),
    };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutPrepareHeader(
    handle: u64,
    block: *const Header,
    size: u32,
) -> u32 {
    if find(handle).is_none() {
        return INVALID_HANDLE;
    }
    // SAFETY: the caller guarantees it.
    unsafe { prepare(block, size, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutUnprepareHeader(
    handle: u64,
    block: *const Header,
    size: u32,
) -> u32 {
    if find(handle).is_none() {
        return INVALID_HANDLE;
    }
    // SAFETY: the caller guarantees it.
    unsafe { prepare(block, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutWrite(handle: u64, block: *const Header, size: u32) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    // SAFETY: the caller guarantees it.
    let Some(header) = (unsafe { header(block, size) }) else {
        return INVALID_PARAMETER;
    };
    let flags = header.flags.load(Relaxed);
    if flags & PREPARED == 0 {
        return UNPREPARED;
    }
    if flags & IN_QUEUE != 0 {
        return STILL_PLAYING;
    }
    if header.data.is_null() && header.length > 0 {
        return INVALID_PARAMETER;
    }
    header.flags.fetch_and(!DONE, Relaxed);
    header.flags.fetch_or(IN_QUEUE, Relaxed);
    let block = Block {
        header: block as u64,
        end: None,
    };
    device.state.lock().blocks.push_back(block);
    // SAFETY: the event lives for as long as the device.
    unsafe { SetEvent(device.wake) };
    NO_ERROR
}

/// Gives back all the blocks and starts counting from zero.
#[unsafe(no_mangle)]
pub extern "system" fn waveOutReset(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    let blocks = {
        let mut state = device.state.lock();
        device.stream.stop();
        device.stream.reset();
        state.converter.reset();
        state.ready.clear();
        (state.at, state.byte, state.turn) = (0, 0, None);
        (state.is_paused, state.is_running) = (false, false);
        core::mem::take(&mut state.blocks)
    };
    for block in blocks {
        device.finish(block.header);
    }
    NO_ERROR
}

fn pause(handle: u64, is_paused: bool) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    device.state.lock().is_paused = is_paused;
    // SAFETY: the event lives for as long as the device.
    unsafe { SetEvent(device.wake) };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutPause(handle: u64) -> u32 {
    pause(handle, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutRestart(handle: u64) -> u32 {
    pause(handle, false)
}

/// The loop goes on up to its end, and no further.
#[unsafe(no_mangle)]
pub extern "system" fn waveOutBreakLoop(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    if let Some((_, turns)) = &mut device.state.lock().turn {
        *turns = 1;
    }
    NO_ERROR
}

/// `MMTIME`: which unit and its value, from those frames of the program's.
pub unsafe fn give_time(target: *mut [u32; 3], size: u32, format: Format, frames: u64) -> u32 {
    const MILLISECONDS: u32 = 1;
    const SAMPLES: u32 = 2;
    const BYTES: u32 = 4;
    if target.is_null() || (size as usize) < size_of::<[u32; 3]>() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let (unit, value) = match (*target)[0] {
            MILLISECONDS => (MILLISECONDS, frames * 1000 / format.rate as u64),
            SAMPLES => (SAMPLES, frames),
            _ => (BYTES, frames * format.frame as u64),
        };
        (*target)[0] = unit;
        (*target)[1] = value as u32;
    }
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetPosition(
    handle: u64,
    target: *mut [u32; 3],
    size: u32,
) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    let position = device.stream.information().position;
    let frames = device.state.lock().converter.heard(position);
    // SAFETY: the caller guarantees it.
    unsafe { give_time(target, size, device.format, frames) }
}

/// Of an open device, or of the next ones if it is given a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetVolume(handle: u64, target: *mut u32) -> u32 {
    if target.is_null() {
        return INVALID_PARAMETER;
    }
    let volume = match find(handle) {
        Some(device) => device.volume.load(Relaxed),
        None if handle as u32 == ANY || handle < count() as u64 => VOLUME.load(Relaxed),
        None => return INVALID_HANDLE,
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = volume };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetVolume(handle: u64, both: u32) -> u32 {
    let change = |device: &Arc<Device>| {
        device.volume.store(both, Relaxed);
        device.stream.set_volume(volume(both));
    };
    match find(handle) {
        Some(device) => change(&device),
        None if handle as u32 == ANY || handle < count() as u64 => {
            VOLUME.store(both, Relaxed);
            DEVICES.lock().iter().for_each(change);
        }
        None => return INVALID_HANDLE,
    }
    NO_ERROR
}

/// Neither the pitch nor the rate can be changed, and the capabilities say so.
fn unsupported(handle: u64) -> u32 {
    match find(handle) {
        Some(_) => NOT_SUPPORTED,
        None => INVALID_HANDLE,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutGetPitch(handle: u64, _: u64) -> u32 {
    unsupported(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetPitch(handle: u64, _: u32) -> u32 {
    unsupported(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutGetPlaybackRate(handle: u64, _: u64) -> u32 {
    unsupported(handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn waveOutSetPlaybackRate(handle: u64, _: u32) -> u32 {
    unsupported(handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetID(handle: u64, target: *mut u32) -> u32 {
    if find(handle).is_none() {
        return INVALID_HANDLE;
    }
    if target.is_null() {
        return INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    NO_ERROR
}

/// `WAVEOUTCAPS`, with a name of as many bytes or units.
#[repr(C)]
struct Capabilities<Name> {
    maker: u16,
    product: u16,
    version: u32,
    name: Name,
    formats: u32,
    channels: u16,
    reserved: u16,
    support: u32,
}

const NAME: &str = "Altavoces (windrost)";

/// From 11 to 96 kHz, with one or two channels and with 8 or 16 bits.
pub const ALL_FORMATS: u32 = 0xF_FFFF;

fn capabilities<Name>(name: Name) -> Capabilities<Name> {
    /// Volume, on each side, and an exact position.
    const SUPPORT: u32 = 4 | 8 | 0x20;
    Capabilities {
        maker: 1,
        product: 1,
        version: 0xA00,
        name,
        formats: ALL_FORMATS,
        channels: 2,
        reserved: 0,
        support: SUPPORT,
    }
}

/// Copies what the caller has room for.
unsafe fn give_capabilities<Name>(
    device: u64,
    target: *mut u8,
    size: u32,
    capabilities: Capabilities<Name>,
) -> u32 {
    if target.is_null() {
        return INVALID_PARAMETER;
    }
    if count() == 0 || device as u32 != ANY && device >= count() as u64 && find(device).is_none() {
        return BAD_DEVICE;
    }
    let size = (size as usize).min(size_of::<Capabilities<Name>>());
    // SAFETY: the caller guarantees the target, and there are no gaps between the fields.
    unsafe { target.copy_from_nonoverlapping((&raw const capabilities).cast(), size) };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetDevCapsW(device: u64, target: *mut u8, size: u32) -> u32 {
    let mut name = [0u16; 32];
    // SAFETY: it is told its size, and the caller guarantees the rest.
    unsafe {
        give(NAME, name.as_mut_ptr(), 32);
        give_capabilities(device, target, size, capabilities(name))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutGetDevCapsA(device: u64, target: *mut u8, size: u32) -> u32 {
    let mut name = [0u8; 32];
    // SAFETY: as above.
    unsafe {
        give_narrow(NAME, name.as_mut_ptr(), 32);
        give_capabilities(device, target, size, capabilities(name))
    }
}

/// Messages for the driver. Only the one that asks which device is the usual one has an answer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveOutMessage(
    _device: u64,
    message: u32,
    first: *mut u32,
    second: *mut u32,
) -> u32 {
    const PREFERRED: u32 = 0x2015;
    if message != PREFERRED || first.is_null() || second.is_null() {
        return NOT_SUPPORTED;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *first = if count() == 0 { ANY } else { 0 };
        *second = 0;
    }
    NO_ERROR
}

/// A whole sound, for `PlaySound`: it is heard up to the end or until `stop` is set.
pub unsafe fn play(format: *const u8, data: &[u8], turns: u32, stop: u64) -> bool {
    // SAFETY: the caller guarantees the format; the block lives until it has been given back.
    unsafe {
        let Some(format) = Format::read(format) else {
            return false;
        };
        let event = CreateEventW(0, 0, 0, 0);
        if event == 0 {
            return false;
        }
        let Ok(device) = open(format, Notice::Event(event), 0) else {
            CloseHandle(event);
            return false;
        };
        let block = Box::new(Header {
            data: data.as_ptr().cast_mut(),
            length: data.len() as u32,
            recorded: AtomicU32::new(0),
            user: 0,
            flags: AtomicU32::new(PREPARED | LOOP_STARTS | LOOP_ENDS),
            loops: turns,
            next: 0,
            reserved: 0,
        });
        let result = waveOutWrite(device.handle(), &*block, size_of::<Header>() as u32);
        while result == NO_ERROR && block.flags.load(Relaxed) & DONE == 0 {
            let handles = [event, stop];
            if WaitForMultipleObjects(2, handles.as_ptr(), 0, u32::MAX) != 0 {
                waveOutReset(device.handle());
            }
        }
        waveOutClose(device.handle());
        CloseHandle(event);
        result == NO_ERROR
    }
}
