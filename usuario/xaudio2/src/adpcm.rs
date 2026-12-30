//! Microsoft's ADPCM: 4 bits per sample, in blocks that are decoded on their own.

use alloc::vec::Vec;

const STEPS: [i32; 16] = [
    230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
];

/// What an `ADPCMWAVEFORMAT` says.
#[derive(Clone)]
pub struct Blocks {
    pub channels: usize,
    pub rate: u32,
    /// Bytes of a block, and frames that come out of it.
    pub size: usize,
    pub frames: usize,
    weights: Vec<[i32; 2]>,
}

impl Blocks {
    /// `None` if it is not that, or it makes no sense.
    pub unsafe fn read(format: *const u8) -> Option<Self> {
        const ADPCM: u16 = 2;
        // SAFETY: the caller guarantees it, and the size says what goes after the fixed part.
        unsafe {
            let short = |at: usize| format.add(at).cast::<u16>().read_unaligned();
            if short(0) != ADPCM || short(16) < 4 {
                return None;
            }
            let channels = short(2) as usize;
            let (size, frames, count) =
                (short(12) as usize, short(18) as usize, short(20) as usize);
            if !(1..=2).contains(&channels) || short(16) as usize + 18 < 22 + count * 4 {
                return None;
            }
            let start = 7 * channels;
            let most = 2 + size.checked_sub(start)? * 2 / channels;
            let weight = |at: usize| {
                let at = 22 + at * 4;
                [short(at) as i16 as i32, short(at + 2) as i16 as i32]
            };
            let is_valid = (2..=most).contains(&frames) && count > 0;
            is_valid.then(|| Self {
                channels,
                rate: format.add(4).cast::<u32>().read_unaligned(),
                size,
                frames,
                weights: (0..count).map(weight).collect(),
            })
        }
    }

    /// Decodes a whole block, with the channels interleaved.
    pub fn decode(&self, block: &[u8], target: &mut Vec<f32>) {
        let channels = self.channels;
        let short = |at: usize| i16::from_le_bytes([block[at], block[at + 1]]) as i32;
        let mut put = |sample: i32| target.push(sample as f32 / 32_768.0);
        let mut state = [([0; 2], 0, 0, 0); 2];
        for (channel, state) in state.iter_mut().enumerate().take(channels) {
            let kind = block[channel] as usize;
            *state = (
                self.weights.get(kind).copied().unwrap_or_default(),
                short(channels + channel * 2),
                short(channels * 3 + channel * 2),
                short(channels * 5 + channel * 2),
            );
        }
        // The older one goes first.
        state[..channels].iter().for_each(|state| put(state.3));
        state[..channels].iter().for_each(|state| put(state.2));
        let nibbles = block[7 * channels..].iter();
        let nibbles = nibbles.flat_map(|byte| [byte >> 4, byte & 15]);
        let count = (self.frames - 2) * channels;
        for (at, nibble) in nibbles.take(count).enumerate() {
            let (weights, step, last, older) = &mut state[at % channels];
            let guess = (*last * weights[0] + *older * weights[1]) / 256;
            let change = (nibble as i32 ^ 8) - 8;
            let sample = (guess + change * *step).clamp(i16::MIN as i32, i16::MAX as i32);
            put(sample);
            (*older, *last) = (*last, sample);
            *step = (*step * STEPS[nibble as usize] / 256).max(16);
        }
    }
}
