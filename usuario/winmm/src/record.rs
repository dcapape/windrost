//! Recording sound: `waveIn`. There is one device, if the card has an input, and it can be opened as
//! many times as wanted.
//!
//! Each open device has a thread that fills the program's blocks with what the kernel gives.

use crate::convert::{Format, Recorder};
use crate::stream::{self, Stream};
use crate::text::{give, give_narrow};
use crate::wave::{
    ALL_FORMATS, ANY, BAD_DEVICE, BAD_FORMAT, CloseHandle, CreateEventW, CreateThread, DONE,
    Header, IN_QUEUE, INVALID_FLAG, INVALID_HANDLE, INVALID_PARAMETER, NO_ERROR, NO_MEMORY,
    NOT_SUPPORTED, Notice, PREPARED, STILL_PLAYING, SetEvent, SetThreadPriority, UNPREPARED,
    WaitForSingleObject, give_time, header, prepare,
};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;
use core::sync::atomic::Ordering::Relaxed;

const OPENED: u32 = 0x3BE;
const CLOSED: u32 = 0x3BF;
const DATA: u32 = 0x3C0;

/// What is kept in the kernel at most until the thread comes for it: half a second.
const KEPT: u32 = sound::RATE / 2;

struct State {
    recorder: Recorder,
    blocks: VecDeque<u64>,
    is_running: bool,
    is_closed: bool,
    /// Bytes given to the program since the last reset.
    given: u64,
    /// Converted, but with no block to go in yet.
    ready: Vec<u8>,
}

struct Device {
    stream: Stream,
    format: Format,
    notice: Notice,
    instance: u64,
    /// Wakes the thread. The kernel also sets it.
    wake: u64,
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

fn find(handle: u64) -> Option<Arc<Device>> {
    let devices = DEVICES.lock();
    devices
        .iter()
        .find(|device| Arc::as_ptr(device) as u64 == handle)
        .cloned()
}

impl Device {
    /// Without the lock: the program may call back.
    fn notify(&self, message: u32, block: u64) {
        let handle = &raw const *self as u64;
        self.notice.tell(handle, message, self.instance, block);
    }

    fn finish(&self, block: u64) {
        // SAFETY: while it is in the queue, the program does not free it.
        let flags = unsafe { &(*(block as *const Header)).flags };
        flags.fetch_and(!IN_QUEUE, Relaxed);
        flags.fetch_or(DONE, Relaxed);
        self.notify(DATA, block);
    }

    /// Fills blocks with what has been recorded, and returns those that are full.
    fn round(&self) -> Vec<u64> {
        let mut state = self.state.lock();
        let state = &mut *state;
        if !state.is_running {
            return Vec::new();
        }
        let mut frames = Vec::new();
        self.stream.read(&mut frames);
        state.recorder.push(&frames, &mut state.ready);
        let mut full = Vec::new();
        let mut used = 0;
        while let Some(&block) = state.blocks.front() {
            // SAFETY: while it is in the queue, the program does not free it.
            let header = unsafe { &*(block as *const Header) };
            let room = header.length as usize / self.format.frame * self.format.frame;
            let recorded = header.recorded.load(Relaxed) as usize;
            let count = (room - recorded).min(state.ready.len() - used);
            // SAFETY: the program guarantees its data, and there is room for them.
            unsafe {
                let source = state.ready.as_ptr().add(used);
                let target = header.data.add(recorded);
                target.copy_from_nonoverlapping(source, count);
            }
            used += count;
            header.recorded.store((recorded + count) as u32, Relaxed);
            if recorded + count < room {
                break;
            }
            state.blocks.pop_front();
            full.push(block);
        }
        state.given += used as u64;
        state.ready.drain(..used);
        // Without blocks, what does not fit in the kernel would not fit here either.
        let most = KEPT as usize * self.format.frame;
        let extra = state.ready.len().saturating_sub(most);
        state
            .ready
            .drain(..extra.next_multiple_of(self.format.frame));
        full
    }

    fn work(&self) {
        for block in self.round() {
            self.finish(block);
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
        device.work();
    }
}

fn open(format: Format, notice: Notice, instance: u64) -> Result<Arc<Device>, u32> {
    const TIME_CRITICAL: i32 = 15;
    let stream = Stream::record(KEPT).ok_or(NO_MEMORY)?;
    // SAFETY: the handles are ours.
    unsafe {
        let wake = CreateEventW(0, 0, 0, 0);
        if wake == 0 {
            return Err(NO_MEMORY);
        }
        stream.set_event(wake);
        let device = Arc::new(Device {
            stream,
            format,
            notice,
            instance,
            wake,
            state: Lock::new(State {
                recorder: Recorder::new(format),
                blocks: VecDeque::new(),
                is_running: false,
                is_closed: false,
                given: 0,
                ready: Vec::new(),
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
    stream::card().can_record
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInGetNumDevs() -> u32 {
    count()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInOpen(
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
                *target = Arc::as_ptr(&device) as u64;
                device.notify(OPENED, 0);
                NO_ERROR
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInClose(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    {
        let mut state = device.state.lock();
        if !state.blocks.is_empty() {
            return STILL_PLAYING;
        }
        state.is_closed = true;
        device.stream.stop();
    }
    DEVICES.lock().retain(|one| !Arc::ptr_eq(one, &device));
    // SAFETY: the event is still open: there is a reference here.
    unsafe { SetEvent(device.wake) };
    device.notify(CLOSED, 0);
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInPrepareHeader(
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
pub unsafe extern "system" fn waveInUnprepareHeader(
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
pub unsafe extern "system" fn waveInAddBuffer(handle: u64, block: *const Header, size: u32) -> u32 {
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
    if header.data.is_null() || (header.length as usize) < device.format.frame {
        return INVALID_PARAMETER;
    }
    header.recorded.store(0, Relaxed);
    header.flags.fetch_and(!DONE, Relaxed);
    header.flags.fetch_or(IN_QUEUE, Relaxed);
    device.state.lock().blocks.push_back(block as u64);
    // SAFETY: the event lives for as long as the device.
    unsafe { SetEvent(device.wake) };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn waveInStart(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    device.state.lock().is_running = true;
    device.stream.start();
    NO_ERROR
}

/// Stops recording, and gives back the block that was being filled as it is.
#[unsafe(no_mangle)]
pub extern "system" fn waveInStop(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    device.stream.stop();
    device.work();
    let block = {
        let mut state = device.state.lock();
        let was_running = core::mem::take(&mut state.is_running);
        state.ready.clear();
        state.recorder.reset();
        let is_started = |&mut block: &mut u64| {
            // SAFETY: while it is in the queue, the program does not free it.
            let recorded = unsafe { &(*(block as *const Header)).recorded };
            was_running && recorded.load(Relaxed) > 0
        };
        state.blocks.pop_front_if(is_started)
    };
    if let Some(block) = block {
        device.finish(block);
    }
    NO_ERROR
}

/// Stops recording, gives back all the blocks and starts counting from zero.
#[unsafe(no_mangle)]
pub extern "system" fn waveInReset(handle: u64) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    let blocks = {
        let mut state = device.state.lock();
        device.stream.stop();
        device.stream.reset();
        state.recorder.reset();
        state.ready.clear();
        (state.is_running, state.given) = (false, 0);
        core::mem::take(&mut state.blocks)
    };
    for block in blocks {
        device.finish(block);
    }
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetPosition(
    handle: u64,
    target: *mut [u32; 3],
    size: u32,
) -> u32 {
    let Some(device) = find(handle) else {
        return INVALID_HANDLE;
    };
    let frames = device.state.lock().given / device.format.frame as u64;
    // SAFETY: the caller guarantees it.
    unsafe { give_time(target, size, device.format, frames) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetID(handle: u64, target: *mut u32) -> u32 {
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

/// `WAVEINCAPS`, with a name of as many bytes or units.
#[repr(C)]
struct Capabilities<Name> {
    maker: u16,
    product: u16,
    version: u32,
    name: Name,
    formats: u32,
    channels: u16,
    reserved: u16,
}

const NAME: &str = "Micrófono (windrost)";

/// Copies what the caller has room for.
unsafe fn give_capabilities<Name>(device: u64, target: *mut u8, size: u32, name: Name) -> u32 {
    if target.is_null() {
        return INVALID_PARAMETER;
    }
    if count() == 0 || device as u32 != ANY && device >= count() as u64 && find(device).is_none() {
        return BAD_DEVICE;
    }
    let capabilities = Capabilities {
        maker: 1,
        product: 2,
        version: 0xA00,
        name,
        formats: ALL_FORMATS,
        channels: 2,
        reserved: 0,
    };
    let size = (size as usize).min(size_of::<Capabilities<Name>>());
    // SAFETY: the caller guarantees the target, and there are no gaps between the fields.
    unsafe { target.copy_from_nonoverlapping((&raw const capabilities).cast(), size) };
    NO_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetDevCapsW(device: u64, target: *mut u8, size: u32) -> u32 {
    let mut name = [0u16; 32];
    // SAFETY: it is told its size, and the caller guarantees the rest.
    unsafe {
        give(NAME, name.as_mut_ptr(), 32);
        give_capabilities(device, target, size, name)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInGetDevCapsA(device: u64, target: *mut u8, size: u32) -> u32 {
    let mut name = [0u8; 32];
    // SAFETY: as above.
    unsafe {
        give_narrow(NAME, name.as_mut_ptr(), 32);
        give_capabilities(device, target, size, name)
    }
}

/// As `waveOutMessage`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn waveInMessage(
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
