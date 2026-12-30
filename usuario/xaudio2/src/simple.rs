//! The effects that are not reverb: the one that measures the volume, the equalizer, the limiter
//! and the echo.

use crate::xapo::{Work, give, take};
use alloc::vec::Vec;
use core::f32::consts::TAU;

/// How loud each channel is: the peak and the average of the last pass.
#[derive(Default)]
pub struct Meter {
    peaks: Vec<f32>,
    averages: Vec<f32>,
}

/// `XAUDIO2FX_VOLUMEMETER_LEVELS`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Levels {
    peaks: *mut f32,
    averages: *mut f32,
    channels: u32,
}

impl Work for Meter {
    fn prepare(&mut self, _rate: u32, from: usize, _to: usize) {
        self.peaks = alloc::vec![0.0; from];
        self.averages = alloc::vec![0.0; from];
    }

    fn work(&mut self, input: &[f32], output: &mut [f32]) {
        output.copy_from_slice(input);
        let channels = self.peaks.len();
        let frames = (input.len() / channels).max(1) as f32;
        let levels = self.peaks.iter_mut().zip(&mut self.averages);
        for (channel, (peak, average)) in levels.enumerate() {
            let samples = input[channel.min(input.len())..].iter().step_by(channels);
            let (most, squares) = samples.fold((0.0_f32, 0.0), |(most, squares), sample| {
                (most.max(sample.abs()), squares + sample * sample)
            });
            (*peak, *average) = (most, libm::sqrtf(squares / frames));
        }
    }

    fn set(&mut self, _values: &[u8]) -> bool {
        false
    }

    unsafe fn get(&self, target: *mut u8, size: usize) {
        if size < size_of::<Levels>() {
            return;
        }
        let levels = unsafe { target.cast::<Levels>().read() };
        let count = self.peaks.len().min(levels.channels as usize);
        for (target, source) in [
            (levels.peaks, &self.peaks),
            (levels.averages, &self.averages),
        ] {
            if !target.is_null() {
                unsafe { target.copy_from_nonoverlapping(source.as_ptr(), count) };
            }
        }
    }
}

/// A second-order filter, with its state for each channel.
#[derive(Default)]
struct Band {
    /// Of what comes in, and of what already came out.
    weights: ([f32; 3], [f32; 2]),
    state: Vec<[f32; 2]>,
}

impl Band {
    /// Raises or lowers what is around a frequency.
    fn peak(rate: f32, centre: f32, gain: f32, octaves: f32) -> ([f32; 3], [f32; 2]) {
        let turn = TAU * centre.min(rate * 0.49) / rate;
        let (sin, cos) = (libm::sinf(turn), libm::cosf(turn));
        let wide = core::f32::consts::LN_2 / 2.0 * octaves * turn / sin;
        let alpha = sin * libm::sinhf(wide);
        let root = libm::sqrtf(gain);
        let scale = 1.0 / (1.0 + alpha / root);
        (
            [
                (1.0 + alpha * root) * scale,
                -2.0 * cos * scale,
                (1.0 - alpha * root) * scale,
            ],
            [-2.0 * cos * scale, (1.0 - alpha / root) * scale],
        )
    }

    fn apply(&mut self, block: &mut [f32], channels: usize) {
        self.state.resize(channels, [0.0; 2]);
        let ([a, b, c], [d, e]) = self.weights;
        for frame in block.chunks_exact_mut(channels) {
            for (sample, [one, two]) in frame.iter_mut().zip(&mut self.state) {
                let input = *sample;
                let output = a * input + *one;
                *one = b * input - d * output + *two;
                *two = c * input - e * output;
                *sample = output;
            }
        }
        for value in self.state.iter_mut().flatten() {
            if value.abs() < 1e-15 {
                *value = 0.0;
            }
        }
    }
}

/// `FXEQ`: four bands, each with its centre, its gain and its width in octaves.
pub struct Equalizer {
    parameters: [[f32; 3]; 4],
    bands: [Band; 4],
    rate: u32,
    channels: usize,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            parameters: [100.0, 800.0, 2000.0, 10_000.0].map(|centre| [centre, 1.0, 1.0]),
            bands: Default::default(),
            rate: 0,
            channels: 0,
        }
    }
}

impl Equalizer {
    fn tune(&mut self) {
        if self.rate == 0 {
            return;
        }
        for (band, &[centre, gain, octaves]) in self.bands.iter_mut().zip(&self.parameters) {
            band.weights = Band::peak(self.rate as f32, centre, gain, octaves);
        }
    }
}

impl Work for Equalizer {
    fn prepare(&mut self, rate: u32, from: usize, _to: usize) {
        (self.rate, self.channels) = (rate, from);
        self.bands.iter_mut().for_each(|band| band.state.clear());
        self.tune();
    }

    fn work(&mut self, input: &[f32], output: &mut [f32]) {
        output.copy_from_slice(input);
        for (band, [_, gain, _]) in self.bands.iter_mut().zip(self.parameters) {
            if gain != 1.0 {
                band.apply(output, self.channels);
            }
        }
    }

    fn set(&mut self, values: &[u8]) -> bool {
        let Some(new) = take::<[[f32; 3]; 4]>(values) else {
            return false;
        };
        self.parameters = new.map(|[centre, gain, octaves]| {
            [
                centre.clamp(20.0, 20_000.0),
                gain.clamp(0.126, 7.94),
                octaves.clamp(0.1, 2.0),
            ]
        });
        self.tune();
        true
    }

    unsafe fn get(&self, target: *mut u8, size: usize) {
        unsafe { give(&self.parameters, target, size) };
    }
}

/// `FXMasteringLimiter`: what would be too loud is turned down, little by little.
pub struct Limiter {
    /// How long it takes to go back, in units of 20 ms, and how loud it is.
    parameters: [u32; 2],
    rate: u32,
    channels: usize,
    gain: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            parameters: [6, 1000],
            rate: 0,
            channels: 0,
            gain: 1.0,
        }
    }
}

impl Work for Limiter {
    fn prepare(&mut self, rate: u32, from: usize, _to: usize) {
        (self.rate, self.channels, self.gain) = (rate, from, 1.0);
    }

    fn work(&mut self, input: &[f32], output: &mut [f32]) {
        let [release, loudness] = self.parameters;
        let loud = loudness as f32 / 1000.0;
        let back = 1.0 - libm::expf(-1.0 / (release as f32 * 0.02 * self.rate as f32));
        let frames = input.chunks_exact(self.channels);
        for (input, output) in frames.zip(output.chunks_exact_mut(self.channels)) {
            let peak = input.iter().fold(0.0_f32, |most, one| most.max(one.abs())) * loud;
            let wanted = if peak > 1.0 { 1.0 / peak } else { 1.0 };
            self.gain = match wanted < self.gain {
                true => wanted,
                false => self.gain + (wanted - self.gain) * back,
            };
            for (to, from) in output.iter_mut().zip(input) {
                *to = from * loud * self.gain;
            }
        }
    }

    fn set(&mut self, values: &[u8]) -> bool {
        let Some([release, loudness]) = take::<[u32; 2]>(values) else {
            return false;
        };
        self.parameters = [release.clamp(1, 20), loudness.clamp(1, 1800)];
        true
    }

    unsafe fn get(&self, target: *mut u8, size: usize) {
        unsafe { give(&self.parameters, target, size) };
    }
}

/// `FXEcho`: what is mixed, what is repeated, and after how many milliseconds.
pub struct Echo {
    parameters: [f32; 3],
    most: f32,
    rate: u32,
    channels: usize,
    line: Vec<f32>,
    at: usize,
}

const LONGEST_ECHO: f32 = 2000.0;

impl Echo {
    /// The longest delay may come in the data with which it is created.
    pub fn new(most: Option<f32>) -> Self {
        Self {
            parameters: [0.5, 0.5, 500.0],
            most: most.unwrap_or(LONGEST_ECHO).clamp(1.0, LONGEST_ECHO),
            rate: 0,
            channels: 0,
            line: Vec::new(),
            at: 0,
        }
    }
}

impl Work for Echo {
    fn prepare(&mut self, rate: u32, from: usize, _to: usize) {
        (self.rate, self.channels, self.at) = (rate, from, 0);
        let frames = (self.most * rate as f32 / 1000.0) as usize + 1;
        self.line = alloc::vec![0.0; frames * from];
    }

    fn work(&mut self, input: &[f32], output: &mut [f32]) {
        let [mix, again, delay] = self.parameters;
        let size = self.line.len();
        let frames = (delay.min(self.most) * self.rate as f32 / 1000.0) as usize;
        let delay = (frames * self.channels).clamp(self.channels, size - self.channels);
        for (to, from) in output.iter_mut().zip(input) {
            let old = self.line[(self.at + size - delay) % size];
            self.line[self.at] = from + old * again;
            self.at = (self.at + 1) % size;
            *to = from * (1.0 - mix) + old * mix;
        }
    }

    fn set(&mut self, values: &[u8]) -> bool {
        let Some([mix, again, delay]) = take::<[f32; 3]>(values) else {
            return false;
        };
        self.parameters = [
            mix.clamp(0.0, 1.0),
            again.clamp(0.0, 1.0),
            delay.clamp(1.0, LONGEST_ECHO),
        ];
        true
    }

    unsafe fn get(&self, target: *mut u8, size: usize) {
        unsafe { give(&self.parameters, target, size) };
    }
}
