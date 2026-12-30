//! What a source voice plays: its queue of buffers, decoded and brought to the rate of the voices
//! it goes to.

use crate::adpcm::Blocks;
use crate::convert::{Format, between};
use crate::{E_INVALIDARG, INVALID_CALL};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

const MOST_BUFFERS: usize = 64;
/// Frames that are decoded each time.
const CHUNK: u32 = 256;
/// Of the places between frames: 32 bits for the frame and 32 for the part of it.
const ONE: u64 = 1 << 32;
const INFINITE: u32 = 255;

pub enum Samples {
    Plain(Format),
    Blocks(Blocks),
}

impl Samples {
    pub unsafe fn read(format: *const u8) -> Option<Self> {
        unsafe {
            Format::read(format)
                .map(Self::Plain)
                .or_else(|| Blocks::read(format).map(Self::Blocks))
        }
    }

    pub fn channels(&self) -> usize {
        match self {
            Self::Plain(format) => format.channels as usize,
            Self::Blocks(blocks) => blocks.channels,
        }
    }

    pub fn rate(&self) -> u32 {
        match self {
            Self::Plain(format) => format.rate,
            Self::Blocks(blocks) => blocks.rate,
        }
    }

    /// Whole frames that there are in that many bytes.
    fn frames(&self, bytes: usize) -> u32 {
        (match self {
            Self::Plain(format) => bytes / format.frame,
            Self::Blocks(blocks) => bytes / blocks.size * blocks.frames,
        }) as u32
    }

    /// How many bytes that many frames take up.
    fn bytes(&self, frames: u32) -> u32 {
        match self {
            Self::Plain(format) => frames * format.frame as u32,
            Self::Blocks(blocks) => frames.div_ceil(blocks.frames as u32) * blocks.size as u32,
        }
    }
}

/// `XAUDIO2_BUFFER`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Description {
    pub flags: u32,
    pub bytes: u32,
    pub data: *const u8,
    pub start: u32,
    pub length: u32,
    pub loop_start: u32,
    pub loop_length: u32,
    pub loops: u32,
    pub context: u64,
}

const _: () = assert!(size_of::<Description>() == 44);

struct Buffer {
    data: *const u8,
    at: u32,
    end: u32,
    loop_start: u32,
    loop_end: u32,
    loops: u32,
    context: u64,
    has_started: bool,
    is_last: bool,
}

// SAFETY: the program guarantees that the samples are there until it is told that they are over.
unsafe impl Send for Buffer {}

/// What a program is told of: the number of the function and what goes with it.
#[derive(Clone, Copy)]
pub enum Event {
    StreamEnd,
    Start(u64),
    End(u64),
    LoopEnd(u64),
}

pub struct Source {
    pub samples: Samples,
    pub rate: u32,
    pub ratio: f32,
    pub most_ratio: f32,
    /// The object that has to be told, or zero.
    pub callback: u64,
    pub is_playing: bool,
    /// The effects go on after stopping.
    pub has_tail: bool,
    queue: VecDeque<Buffer>,
    /// Taken away by the program, which has not been told yet.
    flushed: Vec<u64>,
    pub played: u64,
    /// Decoded, with one frame before the one that is being heard.
    decoded: Vec<f32>,
    /// Between the first of the decoded ones and the next.
    at: u64,
    /// The block that is decoded, and which one it is.
    block: (*const u8, Vec<f32>),
}

// SAFETY: the address of the block is only compared.
unsafe impl Send for Source {}

impl Source {
    pub fn new(samples: Samples, most_ratio: f32, callback: u64) -> Self {
        let channels = samples.channels();
        Self {
            rate: samples.rate(),
            samples,
            ratio: 1.0,
            most_ratio,
            callback,
            is_playing: false,
            has_tail: false,
            queue: VecDeque::new(),
            flushed: Vec::new(),
            played: 0,
            decoded: alloc::vec![0.0; channels],
            at: 0,
            block: (core::ptr::null(), Vec::new()),
        }
    }

    pub fn submit(&mut self, buffer: &Description) -> Result<(), i32> {
        const END_OF_STREAM: u32 = 0x40;
        if self.queued() >= MOST_BUFFERS {
            return Err(INVALID_CALL);
        }
        let all = self.samples.frames(buffer.bytes as usize);
        let end = match buffer.length {
            0 => all,
            length => buffer.start.checked_add(length).ok_or(E_INVALIDARG)?,
        };
        if buffer.data.is_null() || end > all || buffer.start >= end {
            return Err(E_INVALIDARG);
        }
        let mut loop_end = end;
        if buffer.loops != 0 {
            if buffer.loop_length != 0 {
                let after = buffer.loop_start.checked_add(buffer.loop_length);
                loop_end = after.ok_or(E_INVALIDARG)?;
            }
            // The loop has to be inside what is played.
            if buffer.loops > INFINITE
                || loop_end > end
                || buffer.loop_start >= loop_end
                || loop_end <= buffer.start
            {
                return Err(E_INVALIDARG);
            }
        }
        self.queue.push_back(Buffer {
            data: buffer.data,
            at: buffer.start,
            end,
            loop_start: buffer.loop_start,
            loop_end,
            loops: buffer.loops,
            context: buffer.context,
            has_started: false,
            is_last: buffer.flags & END_OF_STREAM != 0,
        });
        Ok(())
    }

    /// Takes away those that have not started, or all of them if it is stopped.
    pub fn flush(&mut self) {
        let keeps = self.is_playing && self.queue.front().is_some_and(|one| one.has_started);
        for buffer in self.queue.drain(keeps as usize..) {
            self.flushed.push(buffer.context);
        }
    }

    pub fn queued(&self) -> usize {
        self.queue.len() + self.flushed.len()
    }

    pub fn context(&self) -> u64 {
        self.queue.front().map_or(0, |buffer| buffer.context)
    }

    pub fn end_loop(&mut self) {
        if let Some(buffer) = self.queue.front_mut() {
            buffer.loops = 0;
        }
    }

    /// The last one that has been queued is the end of the stream.
    pub fn end_stream(&mut self) {
        if let Some(buffer) = self.queue.back_mut() {
            buffer.is_last = true;
        }
    }

    pub fn tell_flushed(&mut self, events: &mut Vec<Event>) {
        events.extend(self.flushed.drain(..).map(Event::End));
    }

    fn step(&self, rate: u32) -> u64 {
        let step = self.rate as f64 * self.ratio as f64 / rate as f64;
        ((step * ONE as f64) as u64).max(1)
    }

    /// The bytes that are missing to be able to make `frames` at that rate.
    pub fn missing(&self, frames: usize, rate: u32) -> u32 {
        let have = self.queue.iter().map(|buffer| match buffer.loops {
            INFINITE => u32::MAX as u64,
            loops => {
                let each = (buffer.loop_end - buffer.loop_start) as u64;
                (buffer.end - buffer.at) as u64 + loops as u64 * each
            }
        });
        let decoded = (self.decoded.len() / self.samples.channels()) as u64;
        let have = have.sum::<u64>() + decoded.saturating_sub(self.at / ONE);
        let wanted = (self.at % ONE + frames as u64 * self.step(rate)).div_ceil(ONE) + 3;
        self.samples.bytes(wanted.saturating_sub(have) as u32)
    }

    /// Fills `block` up to those frames. If it is left with nothing to play and there is something
    /// to tell the program, it returns false: it may have more afterwards.
    pub fn render(
        &mut self,
        block: &mut Vec<f32>,
        frames: usize,
        rate: u32,
        events: &mut Vec<Event>,
    ) -> bool {
        let channels = self.samples.channels();
        let step = self.step(rate);
        while block.len() < frames * channels {
            let at = (self.at / ONE) as usize * channels;
            let Some(around) = self.decoded.get(at..at + 4 * channels) else {
                let used = at.min(self.decoded.len());
                self.decoded.drain(..used);
                self.at -= (used / channels) as u64 * ONE;
                if !self.decode(events) {
                    if !events.is_empty() {
                        return false;
                    }
                    self.decoded.resize(self.decoded.len() + channels, 0.0);
                }
                continue;
            };
            let part = (self.at % ONE) as f32 / ONE as f32;
            block.extend((0..channels).map(|channel| match part {
                0.0 => around[channels + channel],
                part => between([0, 1, 2, 3].map(|by| around[by * channels + channel]), part),
            }));
            self.at += step;
        }
        true
    }

    /// Decodes a little more. Returns false if there is nothing left.
    fn decode(&mut self, events: &mut Vec<Event>) -> bool {
        let Some(buffer) = self.queue.front_mut() else {
            return false;
        };
        if !buffer.has_started {
            buffer.has_started = true;
            events.push(Event::Start(buffer.context));
        }
        let end = match buffer.loops {
            0 => buffer.end,
            _ => buffer.loop_end,
        };
        let count = CHUNK.min(end.saturating_sub(buffer.at));
        // SAFETY: `submit` has checked that they are inside.
        match &self.samples {
            Samples::Plain(format) => {
                let bytes = unsafe {
                    let start = buffer.data.add(buffer.at as usize * format.frame);
                    core::slice::from_raw_parts(start, count as usize * format.frame)
                };
                for frame in bytes.chunks_exact(format.frame) {
                    let channels = 0..format.channels as usize;
                    self.decoded
                        .extend(channels.map(|channel| format.channel(frame, channel)));
                }
            }
            Samples::Blocks(blocks) => {
                for frame in buffer.at as usize..(buffer.at + count) as usize {
                    let start = unsafe { buffer.data.add(frame / blocks.frames * blocks.size) };
                    // At the start of a buffer, another one may be in the same place.
                    if self.block.0 != start || self.block.1.is_empty() {
                        self.block.1.clear();
                        let bytes = unsafe { core::slice::from_raw_parts(start, blocks.size) };
                        blocks.decode(bytes, &mut self.block.1);
                        self.block.0 = start;
                    }
                    let at = frame % blocks.frames * blocks.channels;
                    self.decoded
                        .extend_from_slice(&self.block.1[at..at + blocks.channels]);
                }
            }
        }
        buffer.at += count;
        self.played += count as u64;
        if buffer.at < end {
            return true;
        }
        if buffer.loops > 0 {
            if buffer.loops != INFINITE {
                buffer.loops -= 1;
            }
            buffer.at = buffer.loop_start;
            events.push(Event::LoopEnd(buffer.context));
            return true;
        }
        events.push(Event::End(buffer.context));
        if buffer.is_last {
            events.push(Event::StreamEnd);
            self.played = 0;
        }
        self.queue.pop_front();
        self.block.1.clear();
        true
    }
}
