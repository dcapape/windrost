//! From the format of each program to the only one of the kernel, 48 000 frames per second with two
//! 16-bit samples, and the other way round for what is recorded. `winmm` also uses it.

use alloc::vec::Vec;
use comun::nt::sound;

pub type Frame = [i16; 2];

#[derive(Clone, Copy, PartialEq)]
enum Samples {
    /// Without a sign, with 128 as silence.
    Byte,
    Short,
    /// Of 24 bits, in three bytes.
    Three,
    Long,
    Float,
    Double,
}

/// What a `WAVEFORMATEX` says, already checked.
#[derive(Clone, Copy, PartialEq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
    /// Bytes of a frame.
    pub frame: usize,
    samples: Samples,
}

pub const SLOWEST: u32 = 1_000;
pub const FASTEST: u32 = 384_000;
const MOST_CHANNELS: u16 = 8;

impl Format {
    /// `None` if it cannot be played.
    pub unsafe fn read(format: *const u8) -> Option<Self> {
        const INTEGERS: u16 = 1;
        const FLOATS: u16 = 3;
        const EXTENSIBLE: u16 = 0xFFFE;
        /// Bytes that go after the fixed ones in the extensible format.
        const EXTRA: u16 = 22;
        /// The rest of the identifier of its subformats, whose first bytes are the old number.
        const REST: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];
        // SAFETY: the caller guarantees it.
        let (mut kind, channels, rate, frame, bits) = unsafe {
            let short = |at: usize| format.add(at).cast::<u16>().read_unaligned();
            let rate = format.add(4).cast::<u32>().read_unaligned();
            (short(0), short(2), rate, short(12), short(14))
        };
        if kind == EXTENSIBLE {
            // SAFETY: if the size says so, they are there.
            unsafe {
                if format.add(16).cast::<u16>().read_unaligned() < EXTRA
                    || format.add(26).cast::<[u8; 14]>().read_unaligned() != REST
                {
                    return None;
                }
                kind = format.add(24).cast::<u16>().read_unaligned();
            }
        }
        let samples = match (kind, bits) {
            (INTEGERS, 8) => Samples::Byte,
            (INTEGERS, 16) => Samples::Short,
            (INTEGERS, 24) => Samples::Three,
            (INTEGERS, 32) => Samples::Long,
            (FLOATS, 32) => Samples::Float,
            (FLOATS, 64) => Samples::Double,
            _ => return None,
        };
        let is_valid = (1..=MOST_CHANNELS).contains(&channels)
            && (SLOWEST..=FASTEST).contains(&rate)
            && frame as u32 == channels as u32 * bits as u32 / 8;
        is_valid.then_some(Self {
            rate,
            channels,
            frame: frame as usize,
            samples,
        })
    }

    #[allow(dead_code)]
    /// The byte with which silence is filled.
    pub fn silence(self) -> u8 {
        match self.samples {
            Samples::Byte => 128,
            _ => 0,
        }
    }

    /// One sample, between -1 and 1.
    fn sample(self, bytes: &[u8]) -> f32 {
        let four = |bytes: &[u8]| [bytes[0], bytes[1], bytes[2], bytes[3]];
        match self.samples {
            Samples::Byte => (bytes[0] as f32 - 128.0) / 128.0,
            Samples::Short => i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32_768.0,
            Samples::Three => {
                i32::from_le_bytes([0, bytes[0], bytes[1], bytes[2]]) as f32 / 2_147_483_648.0
            }
            Samples::Long => i32::from_le_bytes(four(bytes)) as f32 / 2_147_483_648.0,
            Samples::Float => f32::from_le_bytes(four(bytes)),
            Samples::Double => {
                let mut whole = [0; 8];
                whole.copy_from_slice(&bytes[..8]);
                f64::from_le_bytes(whole) as f32
            }
        }
    }

    /// A frame of the kernel's, in this format. Whoever wants more than two channels has silence in
    /// the rest.
    #[allow(dead_code)]
    fn put(self, [left, right]: Frame, target: &mut Vec<u8>) {
        for channel in 0..self.channels {
            let sample = match (self.channels, channel) {
                (1, _) => ((left as i32 + right as i32) / 2) as i16,
                (_, 0) => left,
                (_, 1) => right,
                _ => 0,
            };
            let part = sample as f32 / 32_768.0;
            match self.samples {
                Samples::Byte => target.push(((sample >> 8) + 128) as u8),
                Samples::Short => target.extend(sample.to_le_bytes()),
                Samples::Three => target.extend(&((sample as i32) << 8).to_le_bytes()[..3]),
                Samples::Long => target.extend(((sample as i32) << 16).to_le_bytes()),
                Samples::Float => target.extend(part.to_le_bytes()),
                Samples::Double => target.extend((part as f64).to_le_bytes()),
            }
        }
    }

    /// The sample of one channel of a frame, between -1 and 1.
    #[allow(dead_code)]
    pub fn channel(self, frame: &[u8], index: usize) -> f32 {
        self.sample(&frame[index * (self.frame / self.channels as usize)..])
    }

    /// A frame, with its channels brought down to two.
    pub fn stereo(self, bytes: &[u8]) -> [f32; 2] {
        /// Of those heard on both sides, or from behind.
        const HALF: f32 = core::f32::consts::FRAC_1_SQRT_2;
        let channels = self.channels as usize;
        let size = self.frame / channels;
        let at = |index: usize| match index < channels {
            true => self.sample(&bytes[index * size..]),
            false => 0.0,
        };
        match channels {
            1 => [at(0); 2],
            2 => [at(0), at(1)],
            // Left, right and centre; or with four, the two at the back.
            3 => mix([at(0), at(1)], at(2) * HALF, [0.0; 2], 1.0 + HALF),
            4 => mix(
                [at(0), at(1)],
                0.0,
                [at(2) * HALF, at(3) * HALF],
                1.0 + HALF,
            ),
            // The fourth one is only for the low notes, and is left out as Windows does.
            _ => {
                let back = [(at(4) + at(6)) * HALF, (at(5) + at(7)) * HALF];
                let most = if channels > 6 { 3.0 } else { 2.0 };
                mix([at(0), at(1)], at(2) * HALF, back, 1.0 + most * HALF)
            }
        }
    }
}

fn mix(front: [f32; 2], centre: f32, back: [f32; 2], most: f32) -> [f32; 2] {
    [0, 1].map(|side| (front[side] + centre + back[side]) / most)
}

/// What there is `part` of the way from the second of these samples to the third: a curve that goes
/// through both.
#[allow(dead_code)]
pub fn between([a, b, c, d]: [f32; 4], part: f32) -> f32 {
    let slope = 0.5 * (c - a);
    let bend = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let twist = 0.5 * (d - a) + 1.5 * (b - c);
    ((twist * part + bend) * part + slope) * part + b
}

/// From between -1 and 1 to the 16 bits of the kernel.
pub fn round(sample: f32) -> i16 {
    let sample = sample * 32_768.0;
    let half = if sample < 0.0 { -0.5 } else { 0.5 };
    // The conversion clamps what does not fit, and turns what is not a number into zero.
    (sample + half) as i16
}

/// Frames before and after each instant that are looked at to change the rate.
const REACH: usize = 16;
/// Instants between two frames for which there are weights already calculated.
const MOST_PHASES: usize = 1024;

/// Changes the rate, with a low-pass filter so that nothing appears that was not there.
struct Resampler {
    /// The rates, without their common factor.
    from: usize,
    to: usize,
    /// How many frames each side of the filter takes in.
    reach: usize,
    phases: usize,
    /// For each phase, `2 * reach` weights.
    weights: Vec<f32>,
    /// The latest frames, starting with the first one that is still needed.
    history: Vec<[f32; 2]>,
    /// Which instant of the original comes next, in frames and in parts of `to`.
    at: usize,
    part: usize,
}

fn common(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        let (from, to) = (from as usize, to as usize);
        let divisor = common(from, to);
        let (from, to) = (from / divisor, to / divisor);
        let phases = to.min(MOST_PHASES);
        // Lowering the rate, the filter has to be wider for the same quality.
        let shrink = (from as f64 / to as f64).max(1.0);
        let reach = libm::ceil(REACH as f64 * shrink) as usize;
        let mut weights = Vec::with_capacity(phases * reach * 2);
        for phase in 0..phases {
            let start = weights.len();
            for index in 0..2 * reach {
                let distance = index as f64 - (reach - 1) as f64 - phase as f64 / phases as f64;
                weights.push(weight(distance, reach as f64, 0.95 / shrink) as f32);
            }
            // Together they have to leave a constant value as it is.
            let total: f32 = weights[start..].iter().sum();
            weights[start..].iter_mut().for_each(|one| *one /= total);
        }
        Self {
            from,
            to,
            reach,
            phases,
            weights,
            history: alloc::vec![[0.0; 2]; reach - 1],
            at: 0,
            part: 0,
        }
    }

    fn push(&mut self, new: impl Iterator<Item = [f32; 2]>, target: &mut Vec<Frame>) {
        self.history.extend(new);
        let width = 2 * self.reach;
        while self.at + width <= self.history.len() {
            let phase = self.part * self.phases / self.to;
            let weights = &self.weights[phase * width..][..width];
            let mut total = [0.0; 2];
            for (frame, weight) in self.history[self.at..][..width].iter().zip(weights) {
                total[0] += frame[0] * weight;
                total[1] += frame[1] * weight;
            }
            target.push(total.map(round));
            self.part += self.from;
            self.at += self.part / self.to;
            self.part %= self.to;
        }
        let used = self.at.min(self.history.len());
        self.history.drain(..used);
        self.at -= used;
    }
}

impl Resampler {
    fn reset(&mut self) {
        self.history.clear();
        self.history.resize(self.reach - 1, [0.0; 2]);
        (self.at, self.part) = (0, 0);
    }
}

/// From what is recorded to the format of a program.
#[allow(dead_code)]
pub struct Recorder {
    pub format: Format,
    resampler: Option<Resampler>,
    /// It is reused each time.
    frames: Vec<Frame>,
}

#[allow(dead_code)]
impl Recorder {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            resampler: (format.rate != sound::RATE)
                .then(|| Resampler::new(sound::RATE, format.rate)),
            frames: Vec::new(),
        }
    }

    /// Adds to `target` what comes out of those frames.
    pub fn push(&mut self, frames: &[Frame], target: &mut Vec<u8>) {
        let Some(resampler) = &mut self.resampler else {
            frames
                .iter()
                .for_each(|&frame| self.format.put(frame, target));
            return;
        };
        let parts = |frame: &Frame| frame.map(|sample| sample as f32 / 32_768.0);
        self.frames.clear();
        resampler.push(frames.iter().map(parts), &mut self.frames);
        for &frame in &self.frames {
            self.format.put(frame, target);
        }
    }

    pub fn reset(&mut self) {
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
    }
}

/// The ideal filter, softened towards the edges with a Blackman window.
fn weight(distance: f64, reach: f64, cut: f64) -> f64 {
    use core::f64::consts::PI;
    let place = distance / reach;
    if !(-1.0..=1.0).contains(&place) {
        return 0.0;
    }
    let window = 0.42 + 0.5 * libm::cos(PI * place) + 0.08 * libm::cos(2.0 * PI * place);
    let turn = PI * distance * cut;
    let ideal = if turn == 0.0 {
        1.0
    } else {
        libm::sin(turn) / turn
    };
    ideal * window * cut
}

pub struct Converter {
    pub format: Format,
    /// Frames of the program's that have gone in and of the kernel's that have come out.
    given: u64,
    pub made: u64,
    resampler: Option<Resampler>,
}

impl Converter {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            given: 0,
            made: 0,
            resampler: (format.rate != sound::RATE)
                .then(|| Resampler::new(format.rate, sound::RATE)),
        }
    }

    /// Adds to `target` what comes out of those bytes. A piece of a frame at the end is lost.
    pub fn push(&mut self, bytes: &[u8], target: &mut Vec<Frame>) {
        let format = self.format;
        let before = target.len();
        let frames = bytes.chunks_exact(format.frame);
        self.given += frames.len() as u64;
        let frames = frames.map(|bytes| format.stereo(bytes));
        match &mut self.resampler {
            Some(resampler) => resampler.push(frames, target),
            None => target.extend(frames.map(|frame| frame.map(round))),
        }
        self.made += (target.len() - before) as u64;
    }

    /// How many of the program's frames have been heard, when the kernel says that so many of its
    /// own have. The filter always has a few of the last ones that are waiting for more.
    pub fn heard(&self, position: u64) -> u64 {
        if position >= self.made {
            return self.given;
        }
        let frames = position * self.format.rate as u64 / sound::RATE as u64;
        frames.min(self.given)
    }

    /// Forgets the latest frames and starts counting from zero.
    pub fn reset(&mut self) {
        (self.given, self.made) = (0, 0);
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
    }

    #[allow(dead_code)]
    /// The most frames that may come out of so many of the program's.
    pub fn most(&self, frames: u64) -> u64 {
        (frames * sound::RATE as u64).div_ceil(self.format.rate as u64) + 1
    }
}
