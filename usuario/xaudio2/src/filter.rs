//! The filter that each voice has, and that of each of its outputs.

use alloc::vec::Vec;

/// `XAUDIO2_FILTER_PARAMETERS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    pub kind: u32,
    /// Twice the sine of half the angle of each frame, or the weight of the new one in the simplest.
    pub frequency: f32,
    /// The inverse of how narrow it is.
    pub width: f32,
}

pub const KINDS: u32 = 6;
pub const WIDEST: f32 = 1.5;

/// The one that lets everything through.
pub const OPEN: Shape = Shape {
    kind: 0,
    frequency: 1.0,
    width: 1.0,
};

pub struct Filter {
    pub shape: Shape,
    /// The low part and the middle one, of each channel.
    state: Vec<[f32; 2]>,
}

impl Filter {
    pub fn new() -> Self {
        Self {
            shape: OPEN,
            state: Vec::new(),
        }
    }

    pub fn apply(&mut self, block: &mut [f32], channels: usize) {
        const LOW_PASS: u32 = 0;
        const BAND_PASS: u32 = 1;
        const HIGH_PASS: u32 = 2;
        const NOTCH: u32 = 3;
        const SIMPLE_LOW_PASS: u32 = 4;
        self.state.resize(channels, [0.0; 2]);
        let Shape {
            kind,
            frequency,
            width,
        } = self.shape;
        if (kind, frequency, width) == (OPEN.kind, OPEN.frequency, OPEN.width) {
            // The sums would only delay it by one sample.
            self.state.fill([0.0; 2]);
            return;
        }
        for frame in block.chunks_exact_mut(channels) {
            for (sample, [low, band]) in frame.iter_mut().zip(&mut self.state) {
                if kind >= SIMPLE_LOW_PASS {
                    *low += frequency * (*sample - *low);
                    *sample = match kind {
                        SIMPLE_LOW_PASS => *low,
                        _ => *sample - *low,
                    };
                    continue;
                }
                *low += frequency * *band;
                let high = *sample - *low - width * *band;
                *band += frequency * high;
                *sample = match kind {
                    LOW_PASS => *low,
                    BAND_PASS => *band,
                    HIGH_PASS => high,
                    NOTCH => *low + high,
                    _ => *sample,
                };
            }
        }
        // What is left when there is no longer any sound is not worth the time it takes.
        for value in self.state.iter_mut().flatten() {
            if value.abs() < 1e-15 || !value.is_finite() {
                *value = 0.0;
            }
        }
    }
}
