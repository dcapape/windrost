//! The effects of a voice, ours or the program's: XAPO objects that are given the sound and return
//! it changed.

use crate::object::{method, release};
use crate::{CREATION_FAILED, CoTaskMemFree, E_INVALIDARG, matrix};
use alloc::vec::Vec;

pub const XAPO: u128 = 0xA410B984_9839_4819_A0BE_2856AE6B3ADB;
pub const PARAMETERS: u128 = 0x26D95C66_80F2_499A_AD54_5AE7F01C6D98;

/// `XAPO_REGISTRATION_PROPERTIES`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Properties {
    pub class: [u8; 16],
    pub name: [u16; 256],
    pub copyright: [u16; 256],
    pub version: [u32; 2],
    pub flags: u32,
    /// The least and the most, of inputs and of outputs.
    pub buffers: [u32; 4],
}

pub const CHANNELS_MUST_MATCH: u32 = 1;
pub const IN_PLACE: u32 = 0x10;

#[repr(C, packed)]
pub struct Locked {
    pub format: *const u8,
    pub frames: u32,
}

#[repr(C, packed)]
pub struct Piece {
    pub samples: *mut f32,
    /// Zero if it is silence.
    pub flags: u32,
    pub frames: u32,
}

/// A `WAVEFORMATEXTENSIBLE` with 32-bit floating-point samples.
pub fn format(rate: u32, channels: usize) -> [u8; 40] {
    const REST: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
    let mut bytes = [0; 40];
    let mut put = |at: usize, value: &[u8]| bytes[at..at + value.len()].copy_from_slice(value);
    let frame = channels as u32 * 4;
    put(0, &0xFFFE_u16.to_le_bytes());
    put(2, &(channels as u16).to_le_bytes());
    put(4, &rate.to_le_bytes());
    put(8, &(rate * frame).to_le_bytes());
    put(12, &(frame as u16).to_le_bytes());
    put(14, &32_u16.to_le_bytes());
    put(16, &22_u16.to_le_bytes());
    put(18, &32_u16.to_le_bytes());
    put(20, &matrix::speakers(channels).to_le_bytes());
    put(24, &[3, 0]);
    put(26, &REST);
    bytes
}

/// As it is kept in memory.
pub fn bytes(id: u128) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

unsafe fn interface(object: u64, id: u128) -> u64 {
    let mut target = 0;
    let id = bytes(id);
    unsafe {
        let ask: unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32 = method(object, 0);
        match ask(object, id.as_ptr(), &mut target) {
            0.. => target,
            _ => 0,
        }
    }
}

/// `XAUDIO2_EFFECT_DESCRIPTOR` and `XAUDIO2_EFFECT_CHAIN`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Description {
    effect: u64,
    is_enabled: i32,
    channels: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Descriptions {
    count: u32,
    all: *const Description,
}

struct Effect {
    object: u64,
    /// Its `IXAPOParameters`, if it has it.
    parameters: u64,
    is_locked: bool,
    is_enabled: bool,
    is_in_place: bool,
    channels: usize,
}

// SAFETY: they are only used with the voices locked.
unsafe impl Send for Effect {}

impl Drop for Effect {
    fn drop(&mut self) {
        // SAFETY: both are references of ours.
        unsafe {
            if self.is_locked {
                method::<unsafe extern "system" fn(u64)>(self.object, 9)(self.object);
            }
            release(self.parameters);
            release(self.object);
        }
    }
}

impl Effect {
    unsafe fn new(wanted: &Description, rate: u32, from: usize, last: bool) -> Result<Self, i32> {
        type GetProperties = unsafe extern "system" fn(u64, *mut *mut Properties) -> i32;
        type Lock = unsafe extern "system" fn(u64, u32, *const Locked, u32, *const Locked) -> i32;
        if wanted.effect == 0 || !(1..=64).contains(&{ wanted.channels }) {
            return Err(E_INVALIDARG);
        }
        let channels = wanted.channels as usize;
        unsafe {
            let object = interface(wanted.effect, XAPO);
            if object == 0 {
                return Err(CREATION_FAILED);
            }
            let mut effect = Self {
                object,
                parameters: interface(wanted.effect, PARAMETERS),
                is_locked: false,
                is_enabled: wanted.is_enabled != 0,
                is_in_place: false,
                channels,
            };
            let mut properties = core::ptr::null_mut();
            let status = method::<GetProperties>(object, 3)(object, &mut properties);
            if status < 0 || properties.is_null() {
                return Err(CREATION_FAILED);
            }
            let flags = (*properties).flags;
            CoTaskMemFree(properties.cast());
            if flags & CHANNELS_MUST_MATCH != 0 && channels != from {
                return Err(E_INVALIDARG);
            }
            effect.is_in_place = flags & IN_PLACE != 0 && channels == from;
            let formats = [format(rate, from), format(rate, channels)];
            let locked = formats.each_ref().map(|format| Locked {
                format: format.as_ptr(),
                frames: rate / crate::graph::PASSES,
            });
            let status = method::<Lock>(object, 8)(object, 1, &locked[0], 1, &locked[1]);
            if status < 0 {
                return Err(match last {
                    // It is the one that says how many the voice has.
                    true => status,
                    false => CREATION_FAILED,
                });
            }
            effect.is_locked = true;
            Ok(effect)
        }
    }
}

#[derive(Default)]
pub struct Chain {
    effects: Vec<Effect>,
    /// Channels that come in.
    channels: usize,
    other: Vec<f32>,
}

impl Chain {
    /// Prepares the effects that the program asks for. The voices must not be locked.
    pub unsafe fn new(
        wanted: *const Descriptions,
        rate: u32,
        channels: usize,
    ) -> Result<Self, i32> {
        let mut chain = Self {
            channels,
            ..Self::default()
        };
        if wanted.is_null() {
            return Ok(chain);
        }
        let wanted = unsafe { wanted.read() };
        if wanted.count == 0 || wanted.all.is_null() {
            return Err(E_INVALIDARG);
        }
        let mut from = channels;
        for at in 0..wanted.count as usize {
            unsafe {
                let one = wanted.all.add(at).read();
                let effect = Effect::new(&one, rate, from, at + 1 == wanted.count as usize)?;
                from = effect.channels;
                chain.effects.push(effect);
            }
        }
        Ok(chain)
    }

    pub fn channels(&self) -> usize {
        self.effects
            .last()
            .map_or(self.channels, |last| last.channels)
    }

    pub fn enable(&mut self, index: u32, is_enabled: bool) {
        if let Some(effect) = self.effects.get_mut(index as usize) {
            effect.is_enabled = is_enabled;
        }
    }

    pub fn is_enabled(&self, index: u32) -> Option<bool> {
        Some(self.effects.get(index as usize)?.is_enabled)
    }

    /// Whether that one can be given parameters.
    pub fn has_parameters(&self, index: u32) -> bool {
        let effect = self.effects.get(index as usize);
        effect.is_some_and(|effect| effect.parameters != 0)
    }

    pub fn set(&mut self, index: u32, values: &[u8]) {
        type Set = unsafe extern "system" fn(u64, *const u8, u32);
        if self.has_parameters(index) {
            let object = self.effects[index as usize].parameters;
            // SAFETY: it is an `IXAPOParameters`.
            unsafe { method::<Set>(object, 3)(object, values.as_ptr(), values.len() as u32) };
        }
    }

    pub unsafe fn get(&self, index: u32, values: *mut u8, size: u32) {
        type Get = unsafe extern "system" fn(u64, *mut u8, u32);
        if self.has_parameters(index) {
            let object = self.effects[index as usize].parameters;
            unsafe { method::<Get>(object, 4)(object, values, size) };
        }
    }

    pub fn process(&mut self, block: &mut Vec<f32>, frames: usize) {
        type Process = unsafe extern "system" fn(u64, u32, *const Piece, u32, *mut Piece, i32);
        const VALID: u32 = 1;
        for effect in &self.effects {
            let input = Piece {
                samples: block.as_mut_ptr(),
                flags: VALID,
                frames: frames as u32,
            };
            self.other.clear();
            self.other.resize(frames * effect.channels, 0.0);
            let mut output = Piece {
                samples: match effect.is_in_place {
                    true => block.as_mut_ptr(),
                    false => self.other.as_mut_ptr(),
                },
                ..input
            };
            // SAFETY: both have room for those frames with the channels that it was told.
            unsafe {
                let process: Process = method(effect.object, 10);
                let is_enabled = effect.is_enabled as i32;
                process(effect.object, 1, &input, 1, &mut output, is_enabled);
            }
            if !effect.is_in_place {
                core::mem::swap(block, &mut self.other);
            }
            if output.flags != VALID {
                block.fill(0.0);
            }
        }
    }
}
