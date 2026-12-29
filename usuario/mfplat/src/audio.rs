//! Sound without compression: from any format to any other, changing its frequency and channels.

use crate::types::{Sound, usual_mask};
use std::f64::consts::PI;

/// The samples in floating point.
pub fn to_floats(data: &[u8], from: &Sound, out: &mut Vec<f32>) {
    const FULL: f32 = 2_147_483_648.0;
    match (from.is_float, from.bits) {
        (true, 64) => {
            out.extend(data.chunks_exact(8).map(|v| {
                f64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]) as f32
            }))
        }
        (true, _) => {
            let samples = data.chunks_exact(4);
            out.extend(samples.map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])));
        }
        (_, 8) => out.extend(data.iter().map(|&v| (v as f32 - 128.0) / 128.0)),
        (_, 16) => {
            let samples = data.chunks_exact(2);
            out.extend(samples.map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0));
        }
        (_, 24) => {
            let samples = data.chunks_exact(3);
            out.extend(samples.map(|v| i32::from_le_bytes([0, v[0], v[1], v[2]]) as f32 / FULL));
        }
        _ => {
            let samples = data.chunks_exact(4);
            out.extend(samples.map(|v| i32::from_le_bytes([v[0], v[1], v[2], v[3]]) as f32 / FULL));
        }
    }
}

pub fn from_floats(samples: &[f32], to: &Sound, out: &mut Vec<u8>) {
    let whole = |sample: f32, bits: u32| {
        let full = (1i64 << (bits - 1)) as f64;
        (sample as f64 * full).round().clamp(-full, full - 1.0) as i32
    };
    match (to.is_float, to.bits) {
        (true, 64) => out.extend(samples.iter().flat_map(|&v| (v as f64).to_le_bytes())),
        (true, _) => out.extend(samples.iter().flat_map(|v| v.to_le_bytes())),
        (_, 8) => out.extend(samples.iter().map(|&v| (whole(v, 8) + 128) as u8)),
        (_, 16) => out.extend(
            samples
                .iter()
                .flat_map(|&v| (whole(v, 16) as i16).to_le_bytes()),
        ),
        (_, 24) => out.extend(samples.iter().flat_map(|&v| {
            let bytes = whole(v, 24).to_le_bytes();
            [bytes[0], bytes[1], bytes[2]]
        })),
        _ => out.extend(samples.iter().flat_map(|&v| whole(v, 32).to_le_bytes())),
    }
}

/// How much of each channel goes to each speaker: rows are the outputs.
fn matrix(from: &Sound, to: &Sound) -> Vec<f32> {
    let speakers = |sound: &Sound| -> Vec<u32> {
        let mask = if sound.mask != 0 {
            sound.mask
        } else {
            usual_mask(sound.channels)
        };
        let mut list: Vec<u32> = (0..32).filter(|bit| mask >> bit & 1 != 0).collect();
        // Those without a speaker are nobody's.
        list.resize(sound.channels as usize, u32::MAX);
        list
    };
    let (inputs, outputs) = (speakers(from), speakers(to));
    let mut matrix = vec![0.0; inputs.len() * outputs.len()];
    let mut add = |speaker: u32, input: usize, how_much: f32| -> bool {
        let place = outputs.iter().position(|output| *output == speaker);
        if let Some(place) = place {
            matrix[place * inputs.len() + input] += how_much;
        }
        place.is_some()
    };
    const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let is_one = from.channels == 1;
    for (input, &speaker) in inputs.iter().enumerate() {
        if speaker == u32::MAX || add(speaker, input, 1.0) {
            continue;
        }
        match speaker {
            // The center goes to both sides, whole if it is the only one.
            2 => {
                let how_much = if is_one { 1.0 } else { HALF };
                add(0, input, how_much);
                add(1, input, how_much);
            }
            // The sides, to the center.
            0 | 1 => {
                add(2, input, 0.5);
            }
            // Those behind, to the others behind or to the front.
            4 | 9 => {
                let other = if speaker == 4 { 9 } else { 4 };
                let _ = add(other, input, 1.0) || add(0, input, HALF) || add(2, input, 0.5);
            }
            5 | 10 => {
                let other = if speaker == 5 { 10 } else { 5 };
                let _ = add(other, input, 1.0) || add(1, input, HALF) || add(2, input, 0.5);
            }
            8 => {
                let _ = add(0, input, 0.5) && add(1, input, 0.5) || add(2, input, 0.5);
            }
            // The lowest one is lost, as in Windows.
            _ => {}
        }
    }
    // Nothing may add up to more than it had.
    for row in matrix.chunks_exact_mut(inputs.len()) {
        let sum: f32 = row.iter().sum();
        if sum > 1.0 {
            row.iter_mut().for_each(|value| *value /= sum);
        }
    }
    matrix
}

/// Half of the samples that count for each new one.
const REACH: usize = 16;
/// Places between two samples for which the weights are ready.
const PLACES: usize = 512;

pub struct Mixer {
    pub from: Sound,
    pub to: Sound,
    matrix: Option<Vec<f32>>,
    /// The weights of each place, or nothing if the frequency is the same.
    weights: Vec<f32>,
    taps: usize,
    /// Samples from before that are still needed, already with the final channels.
    pending: Vec<f32>,
    /// How far the next one is from the start of `pending`, in samples of the input.
    at: f64,
    step: f64,
}

impl Mixer {
    /// `speed` is how many times faster it has to go.
    pub fn new(from: Sound, to: Sound, speed: f64) -> Self {
        let step = from.rate as f64 * speed / to.rate as f64;
        let is_like = from.channels == to.channels
            && (from.mask == to.mask || from.mask == 0 || to.mask == 0);
        let mut mixer = Self {
            from,
            to,
            matrix: (!is_like).then(|| matrix(&from, &to)),
            weights: Vec::new(),
            taps: 0,
            pending: Vec::new(),
            at: 0.0,
            step,
        };
        if (step - 1.0).abs() > 1e-9 {
            // When there are fewer samples, those that would not fit are filtered.
            let cut = (1.0 / step).min(1.0) * 0.97;
            let reach = (REACH as f64 * step.clamp(1.0, 8.0)).ceil() as usize;
            mixer.taps = reach * 2;
            for place in 0..=PLACES {
                let place = place as f64 / PLACES as f64;
                let start = mixer.weights.len();
                for tap in 0..mixer.taps {
                    let x = tap as f64 - (reach as f64 - 1.0) - place;
                    let wave = if x == 0.0 {
                        cut
                    } else {
                        (PI * x * cut).sin() / (PI * x)
                    };
                    let edge = (x / reach as f64).clamp(-1.0, 1.0);
                    let window = 0.42 + 0.5 * (PI * edge).cos() + 0.08 * (2.0 * PI * edge).cos();
                    mixer.weights.push((wave * window) as f32);
                }
                let sum: f32 = mixer.weights[start..].iter().sum();
                mixer.weights[start..]
                    .iter_mut()
                    .for_each(|weight| *weight /= sum);
            }
            mixer.forget();
        }
        mixer
    }

    pub fn forget(&mut self) {
        self.pending.clear();
        self.at = 0.0;
        if self.taps != 0 {
            // Silence before the first one, so that it is in the middle.
            let before = (self.taps / 2 - 1) * self.to.channels as usize;
            self.pending.resize(before, 0.0);
        }
    }

    /// From the input format to the output one.
    pub fn mix(&mut self, data: &[u8]) -> Vec<u8> {
        let mut samples = Vec::with_capacity(data.len() / self.from.bits.max(8) as usize * 8);
        to_floats(data, &self.from, &mut samples);
        let samples = self.mix_floats(&samples);
        let mut out = Vec::with_capacity(samples.len() * self.to.bits as usize / 8);
        from_floats(&samples, &self.to, &mut out);
        out
    }

    pub fn mix_floats(&mut self, samples: &[f32]) -> Vec<f32> {
        let mixed = match &self.matrix {
            None => samples.to_vec(),
            Some(matrix) => {
                let (inputs, outputs) = (self.from.channels as usize, self.to.channels as usize);
                let mut mixed = Vec::with_capacity(samples.len() / inputs * outputs);
                for frame in samples.chunks_exact(inputs) {
                    for row in matrix.chunks_exact(inputs) {
                        mixed.push(row.iter().zip(frame).map(|(a, b)| a * b).sum());
                    }
                }
                mixed
            }
        };
        if self.taps == 0 {
            return mixed;
        }
        self.pending.extend(mixed);
        self.resample()
    }

    /// What was still waiting for others.
    pub fn finish(&mut self) -> Vec<f32> {
        if self.taps == 0 {
            return Vec::new();
        }
        let after = self.taps / 2 * self.to.channels as usize;
        self.pending.resize(self.pending.len() + after, 0.0);
        let out = self.resample();
        self.forget();
        out
    }

    fn resample(&mut self) -> Vec<f32> {
        let channels = self.to.channels as usize;
        let frames = self.pending.len() / channels;
        let mut out = Vec::new();
        while (self.at as usize) + self.taps <= frames {
            let start = self.at as usize;
            let place = ((self.at - start as f64) * PLACES as f64).round() as usize;
            let weights = &self.weights[place * self.taps..][..self.taps];
            let window = &self.pending[start * channels..][..self.taps * channels];
            for channel in 0..channels {
                let samples = window.iter().skip(channel).step_by(channels);
                out.push(samples.zip(weights).map(|(a, b)| a * b).sum());
            }
            self.at += self.step;
        }
        let done = (self.at as usize).min(frames);
        self.pending.drain(..done * channels);
        self.at -= done as f64;
        out
    }
}
