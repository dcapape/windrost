//! The sound decoders. What comes out is always in floating point.

use crate::reader::Owned;
use crate::shared::{Codec, Sound, Track};
use rusty_aac::AacDecoder;
use rusty_opus::multistream::{ChannelLayout, OpusMSDecoder};
use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, well_known as audio};
use symphonia::core::packet::PacketRef;
use symphonia::core::units::{Duration, Timestamp};

enum Kind {
    Aac(Box<AacDecoder>),
    Opus(Box<OpusMSDecoder>),
    /// MP3, FLAC, ALAC, Vorbis and ADPCM.
    Symphonia(Box<dyn AudioDecoder>),
    Plain,
}

pub struct Decoder {
    kind: Kind,
    track: Owned,
    samples: Vec<f32>,
    sample_rate: u32,
    channels: u32,
    time: i64,
    is_ready: bool,
}

/// The longest that an Opus packet lasts, 120 ms, at 48 kHz.
const OPUS_LONGEST: usize = 5760;
const OPUS_RATE: u32 = 48_000;

/// Frequency and channels of the configuration of an AAC, as it will come out.
pub fn aac_shape(config: &[u8]) -> Option<(u32, u32)> {
    let config = rusty_aac::parse_audio_specific_config(config).ok()?;
    (config.sample_rate != 0).then_some((config.sample_rate, config.channels as u32))
}

/// The configuration of an ordinary AAC (`LC`).
pub fn aac_config(rate: u32, channels: u32) -> Vec<u8> {
    let index = rusty_aac::sf_index_for_rate(rate).unwrap_or(4) as u16;
    let bits = 2 << 11 | index << 7 | (channels as u16 & 15) << 3;
    bits.to_be_bytes().to_vec()
}

/// How many samples of each channel there are in a block of ADPCM.
fn block_frames(info: &Track) -> Option<u64> {
    let each = (info.block / info.channels.max(1)) as u64;
    Some(match info.codec {
        Codec::MsAdpcm => each.checked_sub(7)? * 2 + 2,
        _ => each.checked_sub(4)? * 2 + 1,
    })
}

fn new_kind(track: &Owned) -> Option<Kind> {
    let info = &track.info;
    let codec = match info.codec {
        Codec::Aac => {
            // Without a configuration it is in each piece, with its ADTS header.
            let decoder = if track.config.is_empty() {
                AacDecoder::new()
            } else {
                AacDecoder::with_config_bytes(&track.config).ok()?
            };
            return Some(Kind::Aac(Box::new(decoder)));
        }
        Codec::Opus => {
            let head = if track.config.len() >= 19 {
                track.config.clone()
            } else {
                let mut head = b"OpusHead\x01".to_vec();
                head.push(info.channels.clamp(1, 2) as u8);
                head.extend([0; 9]);
                head
            };
            let layout = ChannelLayout::from_opus_head(&head).ok()?;
            let decoder = OpusMSDecoder::with_layout(OPUS_RATE as i32, layout).ok()?;
            return Some(Kind::Opus(Box::new(decoder)));
        }
        Codec::Pcm | Codec::Float | Codec::ALaw | Codec::MuLaw => return Some(Kind::Plain),
        Codec::Mp3 => audio::CODEC_ID_MP3,
        Codec::Mpeg => audio::CODEC_ID_MP2,
        Codec::Flac => audio::CODEC_ID_FLAC,
        Codec::Alac => audio::CODEC_ID_ALAC,
        Codec::Vorbis => audio::CODEC_ID_VORBIS,
        Codec::MsAdpcm => audio::CODEC_ID_ADPCM_MS,
        Codec::ImaAdpcm => audio::CODEC_ID_ADPCM_IMA_WAV,
        _ => return None,
    };
    let channels = info.channels.max(1);
    let mut parameters = AudioCodecParameters::new();
    parameters
        .for_codec(codec)
        .with_sample_rate(info.sample_rate)
        .with_channels(Channels::Discrete(channels as u16));
    if !track.config.is_empty() {
        parameters.with_extra_data(track.config.clone().into_boxed_slice());
    }
    if let Codec::MsAdpcm | Codec::ImaAdpcm = info.codec {
        let frames = block_frames(info)?;
        parameters.with_frames_per_block(frames);
        parameters.with_max_frames_per_packet(frames);
        parameters.with_bits_per_coded_sample(4);
    }
    let codecs = symphonia::default::get_codecs();
    let decoder = codecs
        .make_audio_decoder(&parameters, &Default::default())
        .ok()?;
    Some(Kind::Symphonia(decoder))
}

impl Decoder {
    pub fn new(track: &Owned) -> Option<Self> {
        Some(Self {
            kind: new_kind(track)?,
            samples: Vec::new(),
            sample_rate: track.info.sample_rate,
            channels: track.info.channels,
            time: 0,
            is_ready: false,
            track: track.clone(),
        })
    }

    pub fn forget(&mut self) {
        self.is_ready = false;
        self.samples.clear();
        match &mut self.kind {
            Kind::Symphonia(decoder) => decoder.reset(),
            Kind::Plain => {}
            kind => {
                if let Some(new) = new_kind(&self.track) {
                    *kind = new;
                }
            }
        }
    }

    pub fn push(&mut self, data: &[u8], time: i64) -> bool {
        self.samples.clear();
        self.time = time;
        let info = &self.track.info;
        match &mut self.kind {
            Kind::Aac(decoder) => {
                let Ok(sound) = decoder.decode(data, None) else {
                    return false;
                };
                (self.sample_rate, self.channels) = (sound.sample_rate, sound.channels as u32);
                self.samples = sound.samples;
            }
            Kind::Opus(decoder) => {
                self.channels = decoder.layout().nb_channels as u32;
                self.sample_rate = OPUS_RATE;
                self.samples
                    .resize(OPUS_LONGEST * self.channels as usize, 0.0);
                match decoder.decode(data, OPUS_LONGEST, &mut self.samples) {
                    Ok(count) => {
                        self.samples.truncate(count * self.channels as usize);
                        to_wave_order(&mut self.samples, self.channels as usize);
                    }
                    Err(_) => {
                        self.samples.clear();
                        return false;
                    }
                }
            }
            Kind::Symphonia(decoder) => {
                // Several blocks may come together, and of each one it asks how many samples it has.
                let (block, frames) = match info.codec {
                    Codec::MsAdpcm | Codec::ImaAdpcm => {
                        (info.block as usize, block_frames(info).unwrap_or(0))
                    }
                    _ => (data.len().max(1), 0),
                };
                let frames = Duration::new(frames);
                let mut understood = false;
                let mut piece = Vec::new();
                for data in data.chunks(block) {
                    let packet = PacketRef::new(0, Timestamp::new(0), frames, data);
                    let Ok(sound) = decoder.decode_ref(&packet) else {
                        continue;
                    };
                    self.sample_rate = sound.spec().rate();
                    self.channels = sound.spec().channels().count() as u32;
                    sound.copy_to_vec_interleaved(&mut piece);
                    self.samples.extend(&piece);
                    understood = true;
                }
                if !understood {
                    return false;
                }
            }
            Kind::Plain => plain(info.codec, info.bits, data, &mut self.samples),
        }
        self.is_ready = !self.samples.is_empty();
        true
    }

    pub fn next(&mut self) -> Option<Sound> {
        if !std::mem::take(&mut self.is_ready) {
            return None;
        }
        Some(Sound {
            time: self.time,
            sample_rate: self.sample_rate,
            channels: self.channels,
            data: self.samples.as_ptr(),
            frames: self.samples.len() / self.channels.max(1) as usize,
        })
    }
}

/// Opus keeps the channels in the order of Vorbis, and in Windows they go in that of WAVE.
fn to_wave_order(samples: &mut [f32], channels: usize) {
    let order: &[usize] = match channels {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        7 => &[0, 2, 1, 6, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => return,
    };
    let mut before = [0.0; 8];
    for frame in samples.chunks_exact_mut(channels) {
        before[..channels].copy_from_slice(frame);
        for (sample, &from) in frame.iter_mut().zip(order) {
            *sample = before[from];
        }
    }
}

/// What needs no decoder.
fn plain(codec: Codec, bits: u32, data: &[u8], out: &mut Vec<f32>) {
    match (codec, bits) {
        (Codec::Pcm, 8) => out.extend(data.iter().map(|&v| (v as f32 - 128.0) / 128.0)),
        (Codec::Pcm, 16) => {
            let samples = data.chunks_exact(2);
            out.extend(samples.map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.0));
        }
        (Codec::Pcm, 24) => out.extend(
            data.chunks_exact(3)
                .map(|v| i32::from_le_bytes([0, v[0], v[1], v[2]]) as f32 / 2_147_483_648.0),
        ),
        (Codec::Pcm, 32) => out.extend(
            data.chunks_exact(4)
                .map(|v| i32::from_le_bytes([v[0], v[1], v[2], v[3]]) as f32 / 2_147_483_648.0),
        ),
        (Codec::Float, 64) => {
            out.extend(data.chunks_exact(8).map(|v| {
                f64::from_le_bytes([v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]]) as f32
            }))
        }
        (Codec::Float, _) => {
            let samples = data.chunks_exact(4);
            out.extend(samples.map(|v| f32::from_le_bytes([v[0], v[1], v[2], v[3]])));
        }
        (Codec::ALaw, _) => out.extend(data.iter().map(|&v| a_law(v) as f32 / 32768.0)),
        (Codec::MuLaw, _) => out.extend(data.iter().map(|&v| mu_law(v) as f32 / 32768.0)),
        _ => {}
    }
}

/// G.711 of Europe.
fn a_law(value: u8) -> i32 {
    let value = value ^ 0x55;
    let (exponent, low) = ((value >> 4 & 7) as i32, ((value & 15) as i32) << 4);
    let size = match exponent {
        0 => low + 8,
        _ => (low + 0x108) << (exponent - 1),
    };
    if value & 0x80 != 0 { size } else { -size }
}

/// And that of America.
fn mu_law(value: u8) -> i32 {
    const BIAS: i32 = 0x84;
    let value = !value;
    let size = ((((value & 15) as i32) << 3) + BIAS << (value >> 4 & 7)) - BIAS;
    if value & 0x80 != 0 { -size } else { size }
}
