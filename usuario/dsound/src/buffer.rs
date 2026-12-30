//! What a buffer holds and how it is played.

use crate::convert::{Format, between};
use crate::engine::{Engine, loudness, set_event};
use crate::space::{self, Listener, Place, Settings};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;

/// Of the places in a buffer: 32 bits for the frame and 32 for the part of it.
const ONE: u64 = 1 << 32;
/// How far ahead of what is already mixed it is no longer worth writing: 10 ms.
const MARGIN: u64 = sound::RATE as u64 / 100;
/// Frames in which a change of volume is made, so that it does not click.
const RAMP: f32 = 240.0;

/// `DSBCAPS_…`.
pub mod flag {
    pub const PRIMARY: u32 = 0x1;
    pub const IN_HARDWARE: u32 = 0x4;
    pub const IN_SOFTWARE: u32 = 0x8;
    pub const HAS_PLACE: u32 = 0x10;
    pub const HAS_FREQUENCY: u32 = 0x20;
    pub const HAS_PAN: u32 = 0x40;
    pub const HAS_VOLUME: u32 = 0x80;
    pub const HAS_NOTICES: u32 = 0x100;
    pub const HAS_EFFECTS: u32 = 0x200;
    pub const STICKY_FOCUS: u32 = 0x4000;
    pub const GLOBAL_FOCUS: u32 = 0x8000;
    pub const SILENT_FAR: u32 = 0x2_0000;
}

/// The bytes that the program writes. Duplicates share them.
pub struct Memory {
    bytes: *mut u8,
    pub size: usize,
}

// SAFETY: the program and the mixer look at them at the same time, as on Windows: at worst a click
// is heard. They are only reached through the pointer.
unsafe impl Send for Memory {}
// SAFETY: as above.
unsafe impl Sync for Memory {}

impl Memory {
    pub fn new(size: usize, silence: u8) -> Option<Self> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).ok()?;
        bytes.resize(size, silence);
        let bytes = alloc::boxed::Box::into_raw(bytes.into_boxed_slice()).cast();
        Some(Self { bytes, size })
    }

    pub fn at(&self, offset: usize) -> *mut u8 {
        // SAFETY: the caller has checked that it is inside.
        unsafe { self.bytes.add(offset) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        let bytes = core::ptr::slice_from_raw_parts_mut(self.bytes, self.size);
        // SAFETY: it is the box from `new`, and nobody has it any more.
        drop(unsafe { alloc::boxed::Box::from_raw(bytes) });
    }
}

/// A place that notifies: `DSBPOSITIONNOTIFY`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mark {
    pub offset: u32,
    pub event: u64,
}

/// The one that notifies of the buffer stopping.
pub const ON_STOP: u32 = u32::MAX;

/// From which frame of the kernel's on, which place of the buffer is heard, and how fast it goes.
#[derive(Clone, Copy)]
struct Step {
    made: u64,
    at: u64,
    speed: u64,
}

struct Play {
    is_playing: bool,
    is_looping: bool,
    /// Counted from the start of the buffer without going back in each turn.
    at: u64,
    steps: VecDeque<Step>,
    /// The frame of the kernel's with which it ends.
    end: Option<u64>,
    /// Up to where the marks have been looked at.
    told: u64,
    volume: i32,
    pan: i32,
    rate: u32,
    /// What each side is being multiplied by. `None` if it is starting.
    sides: Option<[f32; 2]>,
    marks: Vec<Mark>,
}

pub struct Buffer {
    pub format: Format,
    /// The `WAVEFORMATEX` that the program gave.
    pub description: Vec<u8>,
    pub flags: u32,
    pub memory: Arc<Memory>,
    frames: u64,
    play: Lock<Play>,
    pub place: Lock<Settings<Place>>,
}

impl Buffer {
    pub fn new(format: Format, description: Vec<u8>, flags: u32, memory: Arc<Memory>) -> Self {
        Self {
            format,
            description,
            flags,
            frames: (memory.size / format.frame) as u64,
            memory,
            play: Lock::new(Play {
                is_playing: false,
                is_looping: false,
                at: 0,
                steps: VecDeque::new(),
                end: None,
                told: 0,
                volume: 0,
                pan: 0,
                rate: format.rate,
                sides: None,
                marks: Vec::new(),
            }),
            place: Lock::default(),
        }
    }

    /// Another one with the same bytes and the same settings, but stopped.
    pub fn duplicate(&self) -> Self {
        let new = Self::new(
            self.format,
            self.description.clone(),
            self.flags,
            self.memory.clone(),
        );
        {
            let old = self.play.lock();
            let mut play = new.play.lock();
            (play.volume, play.pan, play.rate) = (old.volume, old.pan, old.rate);
        }
        *new.place.lock() = *self.place.lock();
        new
    }

    pub fn volume(&self) -> i32 {
        self.play.lock().volume
    }

    pub fn set_volume(&self, volume: i32) {
        self.play.lock().volume = volume;
    }

    pub fn pan(&self) -> i32 {
        self.play.lock().pan
    }

    pub fn set_pan(&self, pan: i32) {
        self.play.lock().pan = pan;
    }

    pub fn rate(&self) -> u32 {
        self.play.lock().rate
    }

    /// Zero is the one of its format.
    pub fn set_rate(&self, rate: u32) {
        self.play.lock().rate = match rate {
            0 => self.format.rate,
            rate => rate,
        };
    }

    /// Returns whether it is playing: then they cannot be changed.
    pub fn set_marks(&self, marks: Vec<Mark>) -> bool {
        let mut play = self.play.lock();
        if !play.is_playing {
            play.marks = marks;
        }
        play.is_playing
    }

    pub fn start(self: &Arc<Self>, engine: &Engine, is_looping: bool) {
        let mut play = self.play.lock();
        play.is_looping = is_looping;
        // One that is finishing starts again.
        if !play.is_playing || play.end.is_some() {
            let at = play.at;
            play.go(at % (self.frames * ONE));
            play.is_playing = true;
            play.sides = None;
        }
        drop(play);
        engine.play(self.clone());
    }

    pub fn stop(self: &Arc<Self>, engine: &Engine) {
        engine.forget(self);
        self.play.lock().stop();
    }

    /// Goes to a byte.
    pub fn go(&self, offset: u32) {
        let mut play = self.play.lock();
        play.go(offset as u64 / self.format.frame as u64 * ONE);
    }

    /// Whether it is playing, and whether it is doing so in a loop.
    pub fn status(&self, engine: &Engine) -> (bool, bool) {
        let play = self.play.lock();
        let is_playing = play.is_playing && play.end.is_none_or(|end| end > engine.heard());
        (is_playing, is_playing && play.is_looping)
    }

    /// The byte that is being heard and the first one that can be written.
    pub fn cursors(&self, engine: &Engine) -> [u32; 2] {
        let heard = engine.heard();
        let mut play = self.play.lock();
        if !play.is_playing {
            return [self.byte(play.at); 2];
        }
        let ahead = play.steps.back().map_or(0, |step| step.speed * MARGIN);
        [self.byte(play.heard(heard)), self.byte(play.at + ahead)]
    }

    fn byte(&self, at: u64) -> u32 {
        ((at / ONE) % self.frames) as u32 * self.format.frame as u32
    }

    /// Sets the marks that have already been heard. Returns whether there is still something left.
    pub fn keeps_playing(&self, heard: u64) -> bool {
        let mut play = self.play.lock();
        if !play.is_playing {
            return false;
        }
        let now = play.heard(heard);
        let (from, mut to) = (play.told / ONE, now / ONE);
        if !play.is_looping {
            // At the end there is no other turn.
            to = to.min(self.frames - 1);
        }
        for mark in play.marks.iter().filter(|mark| mark.offset != ON_STOP) {
            let place = mark.offset as u64 / self.format.frame as u64;
            // How many times it has been passed by up to each instant.
            let times = |at: u64| (at + self.frames - place) / self.frames;
            if times(to) > times(from) {
                set_event(mark.event);
            }
        }
        play.told = play.told.max(now);
        play.forget_turns(self.frames * ONE);
        if play.end.is_some_and(|end| end <= heard) {
            play.go(0);
            play.stop();
            return false;
        }
        true
    }

    fn sample(&self, frame: i64, is_looping: bool) -> [f32; 2] {
        let count = self.frames as i64;
        let frame = match is_looping {
            true => frame.rem_euclid(count),
            false if !(0..count).contains(&frame) => return [0.0; 2],
            false => frame,
        };
        let at = self.memory.at(frame as usize * self.format.frame);
        // SAFETY: the frame is inside, and see `Memory` about who else may be writing.
        self.format
            .stereo(unsafe { core::slice::from_raw_parts(at, self.format.frame) })
    }

    /// Adds its sound to what goes from the frame `made` of the kernel's on.
    pub fn mix(&self, mix: &mut [[f32; 2]], made: u64, listener: &Listener, is_in_front: bool) {
        let place = self.place.lock().used;
        let mut play = self.play.lock();
        let play = &mut *play;
        if !play.is_playing || play.end.is_some() {
            return;
        }
        let mut wanted = [loudness(play.volume); 2];
        let mut pitch = 1.0;
        match play.pan {
            0 => {}
            right @ 1.. => wanted[0] *= loudness(-right),
            left => wanted[1] *= loudness(left),
        }
        if self.flags & flag::HAS_PLACE != 0 {
            let (sides, doppler) = space::hear(&place, &listener.used);
            let is_far = self.flags & flag::SILENT_FAR != 0 && place.is_past(&listener.used);
            for (total, side) in wanted.iter_mut().zip(sides) {
                *total *= if is_far { 0.0 } else { side };
            }
            pitch = doppler;
        }
        if !is_in_front && self.flags & (flag::GLOBAL_FOCUS | flag::STICKY_FOCUS) == 0 {
            wanted = [0.0; 2];
        }
        let speed = (play.rate as f64 * pitch as f64 / sound::RATE as f64 * ONE as f64) as u64;
        let speed = speed.max(1);
        play.steps.push_back(Step {
            made,
            at: play.at,
            speed,
        });
        let last = self.frames * ONE;
        let mut sides = play.sides.unwrap_or(wanted);
        let change = [0, 1].map(|side| (wanted[side] - sides[side]) / RAMP);
        for (index, total) in mix.iter_mut().enumerate() {
            if !play.is_looping && play.at >= last {
                play.end = Some(made + index as u64);
                break;
            }
            if (index as f32) < RAMP {
                sides = [0, 1].map(|side| sides[side] + change[side]);
            }
            let (frame, part) = ((play.at / ONE) as i64, play.at % ONE);
            let sample = match part {
                0 => self.sample(frame, play.is_looping),
                part => {
                    let around = [-1, 0, 1, 2].map(|by| {
                        // Before the first turn there was nothing.
                        self.sample(frame + by, play.is_looping && frame + by >= 0)
                    });
                    let part = part as f32 / ONE as f32;
                    [0, 1].map(|side| between(around.map(|frame| frame[side]), part))
                }
            };
            total[0] += sample[0] * sides[0];
            total[1] += sample[1] * sides[1];
            play.at += speed;
        }
        play.sides = Some(wanted);
    }
}

impl Play {
    fn go(&mut self, at: u64) {
        self.at = at;
        self.told = at;
        self.steps.clear();
        self.end = None;
    }

    fn stop(&mut self) {
        if core::mem::take(&mut self.is_playing) {
            for mark in self.marks.iter().filter(|mark| mark.offset == ON_STOP) {
                set_event(mark.event);
            }
        }
        self.steps.clear();
        self.end = None;
    }

    /// Takes away the turns that everyone has already finished, so that the count does not grow for
    /// ever.
    fn forget_turns(&mut self, turn: u64) {
        let first = self.steps.front().map_or(self.at, |step| step.at);
        let past = first.min(self.told) / turn * turn;
        self.at -= past;
        self.told -= past;
        self.steps.iter_mut().for_each(|step| step.at -= past);
    }

    /// The place that was heard at that frame of the kernel's.
    fn heard(&mut self, now: u64) -> u64 {
        while self.steps.get(1).is_some_and(|next| next.made <= now) {
            self.steps.pop_front();
        }
        match self.steps.front() {
            Some(step) => {
                let at = step.at + now.saturating_sub(step.made) * step.speed;
                at.min(self.at)
            }
            None => self.at,
        }
    }
}

impl Place {
    fn is_past(&self, ears: &space::Ears) -> bool {
        let from = match self.mode {
            space::DISABLED => return false,
            space::RELATIVE => self.position,
            _ => [0, 1, 2].map(|axis| self.position[axis] - ears.position[axis]),
        };
        from.iter().map(|axis| axis * axis).sum::<f32>() > self.most * self.most
    }
}
