//! Recording: `IAudioCaptureClient`, and the volume of what a program records, `ISimpleAudioVolume`.
//! The rest of the client is like that of the ones that sound.

use crate::client::{self, INVALID_SIZE, OUT_OF_ORDER, Shared, client, give, put};
use crate::convert::{Format, Frame, Recorder};
use crate::object::{Object, Table, UNKNOWN, query};
use crate::session::VOLUME;
use crate::stream::Stream;
use crate::{E_INVALIDARG, E_POINTER, S_OK};
use alloc::vec::Vec;
use comun::nt::sound;

pub const CAPTURE: u128 = 0xC8ADBD64_E71E_48A0_A4DE_185C395CD317;

/// Packets per second.
const PACKETS: u32 = 100;

/// What has been recorded and the program has not taken yet.
pub struct Input {
    recorder: Recorder,
    /// The volume of each side, from zero to one.
    pub gain: [f32; 2],
    frames: Vec<Frame>,
    /// In the program's format, and how many of its frames it has already taken.
    pending: Vec<u8>,
    taken: u64,
    /// Frames of the kernel's that have come from it, or that have been lost.
    read: u64,
    /// Something has been lost before what is pending.
    is_cut: bool,
}

impl Input {
    pub fn new(format: Format) -> Self {
        Self {
            recorder: Recorder::new(format),
            gain: [1.0; 2],
            frames: Vec::new(),
            pending: Vec::new(),
            taken: 0,
            read: 0,
            is_cut: false,
        }
    }

    pub fn waiting(&self) -> u32 {
        (self.pending.len() / self.recorder.format.frame) as u32
    }

    /// Brings what the kernel has. With a packet in the hands of the program, nothing is dropped.
    pub fn collect(&mut self, stream: &Stream, capacity: u32, is_asked: bool) {
        let now = stream.information();
        let start = now.position - now.queued as u64;
        if start > self.read {
            self.is_cut = true;
            self.read = start;
        }
        self.frames.clear();
        stream.read(&mut self.frames);
        self.read += self.frames.len() as u64;
        if self.gain != [1.0; 2] {
            for frame in &mut self.frames {
                frame[0] = (frame[0] as f32 * self.gain[0]) as i16;
                frame[1] = (frame[1] as f32 * self.gain[1]) as i16;
            }
        }
        self.recorder.push(&self.frames, &mut self.pending);
        let extra = self.waiting().saturating_sub(capacity);
        if extra > 0 && !is_asked {
            self.drop_first(extra);
            self.is_cut = true;
        }
    }

    fn drop_first(&mut self, frames: u32) {
        let size = frames as usize * self.recorder.format.frame;
        self.pending.drain(..size);
        self.taken += frames as u64;
    }

    /// Frames of the next packet, or zero if there is not a whole one.
    fn packet(&self) -> u32 {
        let packet = (self.recorder.format.rate / PACKETS).max(1);
        if self.waiting() < packet { 0 } else { packet }
    }

    pub fn reset(&mut self) {
        self.recorder.reset();
        self.pending.clear();
        (self.taken, self.read, self.is_cut) = (0, 0, false);
    }
}

// --- `IAudioCaptureClient` ---

static TABLE: Table<6> = Table([
    capture_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    get_buffer as *const (),
    release_buffer as *const (),
    next_packet as *const (),
]);

pub fn create(client: Shared) -> u64 {
    Object::create(&TABLE, client)
}

unsafe extern "system" fn capture_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, CAPTURE]) }
}

unsafe extern "system" fn get_buffer(
    this: u64,
    target: *mut u64,
    count: *mut u32,
    flags: *mut u32,
    position: *mut u64,
    time: *mut u64,
) -> i32 {
    const NOTHING: i32 = 0x0889_0001;
    const IS_CUT: u32 = 1;
    if target.is_null() || count.is_null() || flags.is_null() {
        return E_POINTER;
    }
    unsafe {
        (*target, *count, *flags) = (0, 0, 0);
        client(this).with(|state| {
            if state.asked.is_some() {
                return Err(OUT_OF_ORDER);
            }
            let Some(input) = &mut state.input else {
                return Err(OUT_OF_ORDER);
            };
            input.collect(&state.stream, state.capacity, false);
            let packet = input.packet();
            if packet == 0 {
                return Err(NOTHING);
            }
            let size = packet as usize * input.recorder.format.frame;
            let buffer = state.buffer.as_mut_ptr().cast::<u8>();
            // SAFETY: the buffer has room for `capacity` frames, and a packet has fewer.
            buffer.copy_from_nonoverlapping(input.pending.as_ptr(), size);
            state.asked = Some(packet);
            (*target, *count) = (buffer as u64, packet);
            if core::mem::take(&mut input.is_cut) {
                *flags = IS_CUT;
            }
            if !position.is_null() {
                *position = input.taken;
            }
            if !time.is_null() {
                // The last one that there is has just come.
                let now = state.stream.information();
                let behind = now.queued as u64
                    + input.waiting() as u64 * sound::RATE as u64
                        / input.recorder.format.rate as u64;
                *time = (now.time as u64).saturating_sub(behind * 10_000_000 / sound::RATE as u64);
            }
            Ok(())
        })
    }
}

/// The whole packet, or none of it: then it is given again.
unsafe extern "system" fn release_buffer(this: u64, count: u32) -> i32 {
    unsafe {
        client(this).with(|state| {
            let Some(asked) = state.asked else {
                return if count == 0 {
                    Ok(())
                } else {
                    Err(OUT_OF_ORDER)
                };
            };
            if count != 0 && count != asked {
                return Err(INVALID_SIZE);
            }
            state.asked = None;
            if let Some(input) = &mut state.input {
                input.drop_first(count);
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn next_packet(this: u64, target: *mut u32) -> i32 {
    unsafe {
        client(this).with(|state| {
            let packet = match &mut state.input {
                Some(input) => {
                    input.collect(&state.stream, state.capacity, state.asked.is_some());
                    input.packet()
                }
                None => 0,
            };
            give(target, packet)
        })
    }
}

// --- `ISimpleAudioVolume` ---

static VOLUME_TABLE: Table<7> = Table([
    volume_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    set_volume as *const (),
    get_volume as *const (),
    set_mute as *const (),
    get_mute as *const (),
]);

pub fn volume(client: Shared) -> u64 {
    Object::create(&VOLUME_TABLE, client)
}

unsafe extern "system" fn volume_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[UNKNOWN, VOLUME]) }
}

unsafe extern "system" fn set_volume(this: u64, level: f32, _context: u64) -> i32 {
    if !client::is_level(level) {
        return E_INVALIDARG;
    }
    let client = unsafe { client(this) };
    client.level.lock().0 = level;
    client.apply();
    S_OK
}

unsafe extern "system" fn get_volume(this: u64, target: *mut f32) -> i32 {
    unsafe { put(target, client(this).level.lock().0) }
}

unsafe extern "system" fn set_mute(this: u64, is_muted: i32, _context: u64) -> i32 {
    let client = unsafe { client(this) };
    client.level.lock().1 = is_muted != 0;
    client.apply();
    S_OK
}

unsafe extern "system" fn get_mute(this: u64, target: *mut i32) -> i32 {
    unsafe { put(target, client(this).level.lock().1 as i32) }
}
