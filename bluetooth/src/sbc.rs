//! How sound travels to a loudspeaker (SBC): 48 kHz, both sides together, sixteen blocks of eight
//! bands. Only whole numbers, because the kernel uses it. The numbers of the filter are those of the
//! appendix of the A2DP specification.

use alloc::vec::Vec;

const BANDS: usize = 8;
const BLOCKS: usize = 16;
/// Frames of sound that go in each one of the encoder.
pub const FRAMES: usize = BANDS * BLOCKS;
/// What precedes them, except how much room there is: the 48 kHz, the blocks, both sides together,
/// giving more to what is heard more, and the bands.
const HEADER: [u8; 2] = [0x9C, 0xFD];

/// Fractional bits of the filter, and of what comes out of it.
const FILTER_BITS: u32 = 30;
const BAND_BITS: u32 = 12;

const HALF_FILTER: [f64; 41] = [
    0.0,
    1.565_753_98E-04,
    3.432_564_25E-04,
    5.546_202_02E-04,
    8.239_195_06E-04,
    1.139_925_07E-03,
    1.476_401_69E-03,
    1.783_717_25E-03,
    2.011_825_42E-03,
    2.103_719_89E-03,
    1.994_545_54E-03,
    1.616_562_83E-03,
    9.021_545_02E-04,
    -1.788_053_61E-04,
    -1.649_730_98E-03,
    -3.497_174_54E-03,
    5.659_494_73E-03,
    8.029_411_63E-03,
    1.045_844_43E-02,
    1.274_723_35E-02,
    1.465_252_63E-02,
    1.590_456_03E-02,
    1.622_084_71E-02,
    1.531_841_06E-02,
    1.293_718_06E-02,
    8.857_575_40E-03,
    2.924_084_42E-03,
    -4.915_780_24E-03,
    -1.464_040_76E-02,
    -2.610_987_52E-02,
    -3.907_513_81E-02,
    -5.318_730_32E-02,
    6.799_894_31E-02,
    8.298_475_78E-02,
    9.757_539_18E-02,
    1.111_966_89E-01,
    1.232_645_48E-01,
    1.332_644_15E-01,
    1.407_535_05E-01,
    1.453_898_47E-01,
    1.469_550_68E-01,
];

/// The second half is the first one backwards, but the first of each sixteen changes its sign.
const FILTER: [i64; 80] = {
    let mut filter = [0; 80];
    let mut at = 0;
    while at < 80 {
        let value = match at {
            0..=40 => HALF_FILTER[at],
            _ if at % 16 == 0 => -HALF_FILTER[80 - at],
            _ => HALF_FILTER[80 - at],
        };
        filter[at] = (value * (1u64 << FILTER_BITS) as f64) as i64;
        at += 1;
    }
    filter
};

/// The cosine of so many sixteenths of half a turn.
const fn cosine(sixteenths: i32) -> i64 {
    const QUARTER: [f64; 9] = [
        1.0,
        0.980_785_280_403_230_4,
        0.923_879_532_511_286_7,
        0.831_469_612_302_545_2,
        0.707_106_781_186_547_5,
        0.555_570_233_019_602_2,
        0.382_683_432_365_089_8,
        0.195_090_322_016_128_3,
        0.0,
    ];
    let at = sixteenths.rem_euclid(32);
    let at = if at > 16 { 32 - at } else { at };
    let value = if at > 8 {
        -QUARTER[(16 - at) as usize]
    } else {
        QUARTER[at as usize]
    };
    (value * (1u64 << FILTER_BITS) as f64) as i64
}

const ANALYSIS: [[i64; 16]; BANDS] = {
    let mut all = [[0; 16]; BANDS];
    let mut band = 0;
    while band < BANDS {
        let mut at = 0;
        while at < 16 {
            all[band][at] = cosine((2 * band as i32 + 1) * (at as i32 - 4));
            at += 1;
        }
        band += 1;
    }
    all
};

/// One side: what has been heard last, the newest first.
struct Side([i32; 80]);

impl Side {
    fn analyze(&mut self, samples: [i16; BANDS]) -> [i32; BANDS] {
        self.0.copy_within(..80 - BANDS, BANDS);
        for (at, sample) in samples.into_iter().rev().enumerate() {
            self.0[at] = sample.into();
        }
        let mut partial = [0i64; 16];
        for (at, (&sample, &weight)) in self.0.iter().zip(&FILTER).enumerate() {
            partial[at % 16] += i64::from(sample) * weight;
        }
        // Room for the next product.
        let partial = partial.map(|sum| sum >> (FILTER_BITS - BAND_BITS));
        ANALYSIS.map(|row| {
            let sum: i64 = row.iter().zip(&partial).map(|(a, b)| a * b).sum();
            (sum >> FILTER_BITS) as i32
        })
    }
}

/// How many bits of a whole number each band needs: the least that covers all its values.
fn scale(values: impl Iterator<Item = i32>) -> u8 {
    let largest = values.map(i32::unsigned_abs).max().unwrap_or(0) >> BAND_BITS;
    // It covers up to twice two to that.
    (32 - largest.leading_zeros()).saturating_sub(1).min(15) as u8
}

type Scales = [[u8; BANDS]; 2];

/// Shares out the bits that there are: more to the bands with more sound.
fn share(scales: &Scales, pool: i32) -> [[u8; BANDS]; 2] {
    const HEARD: [i32; BANDS] = [-4, 0, 0, 0, 0, 0, 1, 2];
    let mut need = [[0i32; BANDS]; 2];
    for (need, scales) in need.iter_mut().zip(scales) {
        for (band, need) in need.iter_mut().enumerate() {
            let loudness = i32::from(scales[band]) - HEARD[band];
            *need = match loudness {
                _ if scales[band] == 0 => -5,
                1.. => loudness / 2,
                _ => loudness,
            };
        }
    }
    let mut slice = need.iter().flatten().copied().max().unwrap_or(0) + 1;
    let (mut count, mut more) = (0, 0);
    loop {
        slice -= 1;
        count += more;
        more = need
            .iter()
            .flatten()
            .map(|&need| match need - slice {
                1 => 2,
                2..16 => 1,
                _ => 0,
            })
            .sum();
        if count + more >= pool {
            break;
        }
    }
    if count + more == pool {
        count += more;
        slice -= 1;
    }
    let mut bits = need.map(|side| {
        side.map(|need| {
            if need < slice + 2 {
                0
            } else {
                (need - slice).min(16)
            }
        })
    });
    let places = || (0..BANDS).flat_map(|band| [(0, band), (1, band)]);
    for (side, band) in places() {
        if count >= pool {
            break;
        }
        let own = &mut bits[side][band];
        if (2..16).contains(own) {
            *own += 1;
            count += 1;
        } else if need[side][band] == slice + 1 && pool > count + 1 {
            *own = 2;
            count += 2;
        }
    }
    for (side, band) in places() {
        if count >= pool {
            break;
        }
        if bits[side][band] < 16 {
            bits[side][band] += 1;
            count += 1;
        }
    }
    bits.map(|side| side.map(|bits| bits as u8))
}

/// The checksum of what must not arrive wrong.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x0F, |sum, byte| {
        (0..8).fold(sum ^ byte, |sum, _| {
            sum << 1 ^ if sum & 0x80 != 0 { 0x1D } else { 0 }
        })
    })
}

/// Bytes of each frame with that room.
pub const fn size(pool: u8) -> usize {
    13 + 2 * pool as usize
}

struct Bits {
    bytes: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u8) {
        self.pending = self.pending << bits | u64::from(value);
        self.count += u32::from(bits);
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.pending >> self.count) as u8);
        }
    }
}

pub struct Encoder([Side; 2]);

impl Default for Encoder {
    fn default() -> Self {
        Self([Side([0; 80]), Side([0; 80])])
    }
}

impl Encoder {
    pub fn encode(&mut self, sound: &[[i16; 2]; FRAMES], pool: u8) -> Vec<u8> {
        let mut bands = [[[0i32; BANDS]; BLOCKS]; 2];
        for (block, sound) in sound.as_chunks::<BANDS>().0.iter().enumerate() {
            for (side, filter) in self.0.iter_mut().enumerate() {
                bands[side][block] = filter.analyze(sound.map(|frame| frame[side]));
            }
        }
        let mut scales: Scales = [[0; BANDS]; 2];
        let mut together = 0;
        for band in 0..BANDS {
            let [left, right] = [0, 1].map(|side| scale(bands[side].iter().map(|all| all[band])));
            [scales[0][band], scales[1][band]] = [left, right];
            // The last one always goes on its own.
            if band == BANDS - 1 {
                break;
            }
            let both: [[i32; 2]; BLOCKS] = core::array::from_fn(|block| {
                let (left, right) = (bands[0][block][band], bands[1][block][band]);
                [(left + right) >> 1, (left - right) >> 1]
            });
            let [sum, rest] = [0, 1].map(|which| scale(both.iter().map(|both| both[which])));
            if sum + rest < left + right {
                together |= 0x80 >> band;
                [scales[0][band], scales[1][band]] = [sum, rest];
                for (block, both) in both.into_iter().enumerate() {
                    [bands[0][block][band], bands[1][block][band]] = both;
                }
            }
        }
        let mut bits = Bits {
            bytes: Vec::with_capacity(size(pool)),
            pending: 0,
            count: 0,
        };
        for byte in [HEADER[0], HEADER[1], pool, 0, together] {
            bits.put(byte.into(), 8);
        }
        for &scale in scales.iter().flatten() {
            bits.put(scale.into(), 4);
        }
        let shares = share(&scales, pool.into());
        for (block, side) in (0..BLOCKS).flat_map(|block| [(block, 0), (block, 1)]) {
            for (band, &value) in bands[side][block].iter().enumerate() {
                let count = shares[side][band];
                if count == 0 {
                    continue;
                }
                let levels = (1i64 << count) - 1;
                let value = i64::from(value);
                let whole = BAND_BITS + u32::from(scales[side][band]) + 1;
                let level = (((value * levels) >> whole) + levels) >> 1;
                bits.put(level.clamp(0, levels - 1) as u32, count);
            }
        }
        // What is left of the last byte.
        if bits.count > 0 {
            bits.put(0, 8 - bits.count as u8);
        }
        let mut bytes = bits.bytes;
        bytes[3] = checksum(&[&bytes[1..3], &bytes[4..13]].concat());
        bytes.resize(size(pool), 0);
        bytes
    }
}

/// The way back, only for the made-up loudspeaker.
#[cfg(any(test, feature = "simulator"))]
pub struct Decoder([[i64; 160]; 2]);

#[cfg(any(test, feature = "simulator"))]
impl Default for Decoder {
    fn default() -> Self {
        Self([[0; 160]; 2])
    }
}

#[cfg(any(test, feature = "simulator"))]
impl Decoder {
    /// Nothing if it is not one of those that the encoder makes.
    pub fn decode(&mut self, bytes: &[u8]) -> Option<Vec<[i16; 2]>> {
        let pool = *bytes.get(2)?;
        if bytes.len() < size(pool) || bytes[..2] != HEADER {
            return None;
        }
        if bytes[3] != checksum(&[&bytes[1..3], &bytes[4..13]].concat()) {
            return None;
        }
        let mut at = 32;
        let mut take = |count: u8| {
            (0..count).fold(0u32, |value, _| {
                let bit = bytes.get(at / 8).map_or(0, |byte| byte >> (7 - at % 8) & 1);
                at += 1;
                value << 1 | u32::from(bit)
            })
        };
        let together = take(8);
        let mut scales: Scales = [[0; BANDS]; 2];
        for scale in scales.iter_mut().flatten() {
            *scale = take(4) as u8;
        }
        let shares = share(&scales, pool.into());
        let mut sound = Vec::new();
        for _ in 0..BLOCKS {
            let mut bands = [[0i64; BANDS]; 2];
            for side in 0..2 {
                for band in 0..BANDS {
                    let count = shares[side][band];
                    if count > 0 {
                        let levels = (1i64 << count) - 1;
                        let value = i64::from(take(count)) * 2 + 1;
                        let whole = 1i64 << (BAND_BITS + u32::from(scales[side][band]) + 1);
                        bands[side][band] = whole * value / levels - whole;
                    }
                }
            }
            for band in 0..BANDS {
                if together >> (7 - band) & 1 != 0 {
                    let [sum, rest] = [bands[0][band], bands[1][band]];
                    [bands[0][band], bands[1][band]] = [sum + rest, sum - rest];
                }
            }
            let sides = [0, 1].map(|side| Self::synthesize(&mut self.0[side], bands[side]));
            sound.extend((0..BANDS).map(|at| [sides[0][at], sides[1][at]]));
        }
        Some(sound)
    }

    fn synthesize(memory: &mut [i64; 160], bands: [i64; BANDS]) -> [i16; BANDS] {
        memory.copy_within(..144, 16);
        for (at, place) in memory[..16].iter_mut().enumerate() {
            let each = bands.iter().enumerate();
            let sum: i64 = each
                .map(|(band, value)| value * cosine((2 * band as i32 + 1) * (at as i32 + 4)))
                .sum();
            *place = sum >> FILTER_BITS;
        }
        core::array::from_fn(|at| {
            let sum: i64 = (0..5)
                .map(|turn| {
                    memory[turn * 32 + at] * FILTER[turn * 16 + at]
                        + memory[turn * 32 + 24 + at] * FILTER[turn * 16 + 8 + at]
                })
                .sum();
            let sample = (sum * -8) >> (FILTER_BITS + BAND_BITS);
            sample.clamp(i16::MIN.into(), i16::MAX.into()) as i16
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// What comes out is what went in, a little later.
    #[test]
    fn there_and_back() {
        const LATER: usize = 73;
        let wave =
            |hertz: f64, at: usize| (12000.0 * (TAU * hertz * at as f64 / 48000.0).sin()) as i16;
        for (left, right) in [(440.0, 440.0), (1000.0, 3300.0), (150.0, 9000.0)] {
            let sound: Vec<[i16; 2]> = (0..FRAMES * 40)
                .map(|at| [wave(left, at), wave(right, at)])
                .collect();
            let (mut encoder, mut decoder) = (Encoder::default(), Decoder::default());
            let mut back = Vec::new();
            for sound in sound.as_chunks::<FRAMES>().0 {
                let bytes = encoder.encode(sound, 51);
                assert_eq!(bytes.len(), 115);
                back.extend(decoder.decode(&bytes).unwrap());
            }
            for side in 0..2 {
                let pairs = sound.iter().zip(&back[LATER..]).skip(FRAMES);
                let (mut signal, mut noise) = (0.0, 0.0);
                for (a, b) in pairs {
                    signal += f64::from(a[side]).powi(2);
                    noise += (f64::from(a[side]) - f64::from(b[side])).powi(2);
                }
                let ratio = 10.0 * (signal / noise).log10();
                assert!(ratio > 30.0, "{left} {right}, side {side}: {ratio:.1} dB");
            }
        }
    }

    #[test]
    fn sharing() {
        for scales in [
            [[0; 8]; 2],
            [[15; 8]; 2],
            [[9, 8, 7, 5, 3, 2, 1, 0], [3; 8]],
        ] {
            for pool in [2, 19, 51, 53] {
                let shared: u32 = share(&scales, pool)
                    .iter()
                    .flatten()
                    .map(|&bits| u32::from(bits))
                    .sum();
                assert!(
                    shared <= pool as u32 && shared + 2 > pool as u32,
                    "{scales:?} {pool}: {shared}"
                );
            }
        }
        let mut decoder = Decoder::default();
        assert_eq!(decoder.decode(&[0x9C, 0xFD, 51, 0]), None);
        assert_eq!(decoder.decode(&[0; 200]), None);
    }
}
