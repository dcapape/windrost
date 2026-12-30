//! Reverb: a few early reflections, and eight delays that feed each other and fade out. It uses the
//! parameters of `AudioReverb`, or the two of `FXReverb`.

use crate::xapo::{Work, give, take};
use alloc::vec::Vec;

/// `XAUDIO2FX_REVERB_PARAMETERS`, of version 2.9.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Parameters {
    /// Percentage.
    mix: f32,
    /// In milliseconds.
    reflections_delay: u32,
    reverb_delay: u8,
    rear_delay: u8,
    side_delay: u8,
    positions: [u8; 4],
    early_diffusion: u8,
    late_diffusion: u8,
    /// The gain and the cutoff of the low notes, and those of the high ones.
    equalizer: [u8; 4],
    room_frequency: f32,
    /// In decibels.
    room: f32,
    room_high: f32,
    reflections: f32,
    reverb: f32,
    /// In seconds.
    decay: f32,
    density: f32,
    /// In feet.
    size: f32,
    has_no_late: i32,
}

const SIZE: usize = size_of::<Parameters>();
const _: () = assert!(SIZE == 57);
/// In 2.8 there is no delay for the sides, and in 2.7 the last field is also missing.
const SIDE_DELAY: usize = 10;

const USUAL: Parameters = Parameters {
    mix: 100.0,
    reflections_delay: 5,
    reverb_delay: 5,
    rear_delay: 5,
    side_delay: 5,
    positions: [6, 6, 27, 27],
    early_diffusion: 8,
    late_diffusion: 8,
    equalizer: [8, 4, 8, 4],
    room_frequency: 5000.0,
    room: 0.0,
    room_high: 0.0,
    reflections: 0.0,
    reverb: 0.0,
    decay: 1.0,
    density: 100.0,
    size: 100.0,
    has_no_late: 0,
};

/// Those of `FXReverb`: how diffuse it is, and how large the room is, from 0 to 1.
const ROOM: [f32; 2] = [0.9, 0.6];

const LINES: usize = 8;
/// The delays, in milliseconds: without common factors, so that they do not ring together.
const DELAYS: [f32; LINES] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.3, 73.1];
/// The early reflections, with respect to the first one.
const EARLY: [(f32, f32); 4] = [(0.0, 0.5), (7.3, -0.38), (13.7, 0.3), (19.1, -0.24)];
/// The longest wait before the sound comes back: 300 ms, 85 more, and the reflections.
const LONGEST: f32 = 420.0;

pub struct Reverb {
    parameters: Parameters,
    /// If it is `FXReverb`, its own.
    room: Option<[f32; 2]>,
    rate: f32,
    channels: [usize; 2],
    first: Vec<f32>,
    at: usize,
    lines: [Vec<f32>; LINES],
    places: [usize; LINES],
    /// The low part of what goes round each one, and of what comes in.
    low: [f32; LINES],
    entrance: f32,
}

impl Reverb {
    pub fn new(is_simple: bool) -> Self {
        let mut new = Self {
            parameters: USUAL,
            room: is_simple.then_some(ROOM),
            rate: 48_000.0,
            channels: [1; 2],
            first: Vec::new(),
            at: 0,
            lines: Default::default(),
            places: [0; LINES],
            low: [0.0; LINES],
            entrance: 0.0,
        };
        new.fit_room();
        new
    }

    fn fit_room(&mut self) {
        if let Some([diffusion, size]) = self.room {
            self.parameters = Parameters {
                mix: 30.0,
                decay: 0.3 + size * 2.7,
                size: 20.0 + size * 80.0,
                late_diffusion: (diffusion * 15.0) as u8,
                reflections: -6.0,
                reverb: -3.0,
                ..USUAL
            };
        }
    }

    fn frames(&self, milliseconds: f32) -> usize {
        (milliseconds * self.rate / 1000.0) as usize
    }
}

fn loud(decibels: f32) -> f32 {
    match decibels {
        ..=-100.0 => 0.0,
        decibels => libm::powf(10.0, decibels / 20.0),
    }
}

impl Work for Reverb {
    const KEEPS_CHANNELS: bool = false;

    fn is_valid(from: usize, to: usize) -> bool {
        from <= 2 && (to == from || to == 6 || from == 1 && to == 2) || from == to
    }

    fn prepare(&mut self, rate: u32, from: usize, to: usize) {
        self.rate = rate as f32;
        self.channels = [from, to];
        self.first = alloc::vec![0.0; self.frames(LONGEST) + 1];
        self.at = 0;
        // The largest room has the longest ones.
        self.lines = DELAYS.map(|delay| alloc::vec![0.0; self.frames(delay) + 1]);
        self.places = [0; LINES];
        self.low = [0.0; LINES];
        self.entrance = 0.0;
    }

    fn work(&mut self, input: &[f32], output: &mut [f32]) {
        let all = self.parameters;
        let [from, to] = self.channels;
        let mix = (all.mix / 100.0).clamp(0.0, 1.0);
        let (early, late) = (loud(all.reflections), loud(all.reverb));
        let late = if all.has_no_late != 0 {
            0.0
        } else {
            late * 0.5
        };
        let room = loud(all.room);
        let size = 0.4 + 0.6 * (all.size / 100.0).clamp(0.0, 1.0);
        let lengths = DELAYS.map(|delay| self.frames(delay * size).max(1));
        // After the decay time, a thousandth is left.
        let decays = lengths
            .map(|length| libm::powf(10.0, -3.0 * length as f32 / self.rate / all.decay.max(0.1)));
        let weight = |frequency: f32| {
            let turn = core::f32::consts::TAU * frequency / self.rate;
            1.0 - libm::expf(-turn)
        };
        // The high notes fade out sooner: how much depends on their gain, whose middle is 8.
        let high_loss = loud(all.equalizer[2] as f32 - 8.0).min(1.0);
        let damping = weight(1000.0 + 500.0 * all.equalizer[3] as f32);
        let room_weight = weight(all.room_frequency.clamp(20.0, 20_000.0));
        let room_high = loud(all.room_high);
        let start = self.frames(all.reflections_delay as f32);
        let taps = EARLY.map(|(delay, loud)| (start + self.frames(delay), loud * early));
        let late_start = start + self.frames(all.reverb_delay as f32);
        let spread = 0.3 + 0.7 * all.late_diffusion as f32 / 15.0;
        let count = self.first.len();
        let old = |line: &[f32], at: usize, delay: usize| {
            line[(at + line.len() - delay.min(line.len() - 1)) % line.len()]
        };
        for (input, output) in input.chunks_exact(from).zip(output.chunks_exact_mut(to)) {
            let mono = input.iter().sum::<f32>() / from as f32;
            self.entrance += room_weight * (mono - self.entrance);
            self.first[self.at] = (self.entrance + (mono - self.entrance) * room_high) * room;
            let mut wet = [0.0; 2];
            for (index, (delay, loud)) in taps.into_iter().enumerate() {
                wet[index % 2] += old(&self.first, self.at, delay) * loud;
            }
            let fresh = old(&self.first, self.at, late_start);
            self.at = (self.at + 1) % count;

            let mut heard = [0.0; LINES];
            for (index, line) in self.lines.iter().enumerate() {
                let sample = old(line, self.places[index], lengths[index]);
                self.low[index] += damping * (sample - self.low[index]);
                let sample = self.low[index] + (sample - self.low[index]) * high_loss;
                heard[index] = sample * decays[index];
            }
            // Each one goes back to all of them, without gaining or losing anything.
            let shared = heard.iter().sum::<f32>() * 2.0 / LINES as f32;
            for (index, line) in self.lines.iter_mut().enumerate() {
                let sign = if index % 2 == 0 { 1.0 } else { -1.0 };
                line[self.places[index]] = fresh * sign + heard[index] - shared;
                self.places[index] = (self.places[index] + 1) % line.len();
                let cross = 1.0 - spread;
                wet[index % 2] += heard[index] * late;
                wet[(index + 1) % 2] += heard[index] * late * cross;
            }
            for (channel, sample) in output.iter_mut().enumerate() {
                // Of the six, the fourth is for the low notes, which have no reverb.
                let (dry, wet) = match (to, channel) {
                    (1, _) => (mono, (wet[0] + wet[1]) * 0.5),
                    (6, 2) => (0.0, (wet[0] + wet[1]) * 0.5),
                    (6, 3) => (0.0, 0.0),
                    (_, 0 | 1) => (input[channel % from], wet[channel]),
                    _ if from == to => (input[channel], wet[channel % 2]),
                    _ => (0.0, wet[channel % 2]),
                };
                *sample = dry * (1.0 - mix) + wet * mix;
            }
        }
        for value in &mut self.low {
            if value.abs() < 1e-15 {
                *value = 0.0;
            }
        }
    }

    fn set(&mut self, values: &[u8]) -> bool {
        if let Some(room) = &mut self.room {
            let Some(new) = take::<[f32; 2]>(values) else {
                return false;
            };
            *room = new.map(|value| value.clamp(0.0001, 1.0));
            self.fit_room();
            return true;
        }
        let mut whole = [0; SIZE];
        match values.len() {
            SIZE => whole.copy_from_slice(values),
            size if size == SIZE - 1 || size == SIZE - 5 => {
                whole[..SIDE_DELAY].copy_from_slice(&values[..SIDE_DELAY]);
                whole[SIDE_DELAY] = USUAL.side_delay;
                whole[SIDE_DELAY + 1..size + 1].copy_from_slice(&values[SIDE_DELAY..]);
            }
            _ => return false,
        }
        if let Some(new) = take(&whole) {
            self.parameters = new;
        }
        true
    }

    unsafe fn get(&self, target: *mut u8, size: usize) {
        unsafe {
            if let Some(room) = &self.room {
                return give(room, target, size);
            }
            let mut whole = [0; SIZE];
            give(&self.parameters, whole.as_mut_ptr(), SIZE);
            match size {
                SIZE.. => give(&whole, target, size),
                SIDE_DELAY.. => {
                    target.copy_from_nonoverlapping(whole.as_ptr(), SIDE_DELAY);
                    let rest = &whole[SIDE_DELAY + 1..];
                    let count = rest.len().min(size - SIDE_DELAY);
                    target
                        .add(SIDE_DELAY)
                        .copy_from_nonoverlapping(rest.as_ptr(), count);
                }
                _ => {}
            }
        }
    }
}
