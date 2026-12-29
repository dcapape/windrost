//! The containers that Symphonia reads, all of them of sound: Ogg, WAVE, AIFF, MP3, FLAC and AAC.

use crate::reader::{Container, File, Owned, Piece, lead};
use crate::shared::{Codec, Track};
use std::sync::Mutex;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioCodecParameters, well_known as audio};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::units::{Time, TimeBase, Timestamp};

/// Symphonia may ask for the file from several threads.
struct Shared(Mutex<File>);

// SAFETY: the functions of whoever opened the file can be called from any thread.
unsafe impl Send for File {}

impl std::io::Read for Shared {
    fn read(&mut self, target: &mut [u8]) -> std::io::Result<usize> {
        self.0
            .get_mut()
            .map_err(|_| std::io::Error::other("lock"))?
            .read(target)
    }
}

impl std::io::Seek for Shared {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0
            .get_mut()
            .map_err(|_| std::io::Error::other("lock"))?
            .seek(to)
    }
}

impl MediaSource for Shared {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.0.lock().ok()?.length())
    }
}

pub struct Other {
    reader: Box<dyn FormatReader>,
    tracks: Vec<Owned>,
    /// Of each of ours: its number and its units.
    places: Vec<(u32, TimeBase)>,
    /// PCM from greatest to least weight, or of 8 bits with sign.
    changes: Vec<Change>,
}

#[derive(Clone, Copy)]
enum Change {
    None,
    Swap(usize),
    Sign,
}

fn time_of(base: TimeBase, stamp: Timestamp) -> i64 {
    let time = base.calc_time(stamp).map_or(0, |time| time.as_nanos());
    (time / 100) as i64
}

fn sound_track(parameters: &AudioCodecParameters) -> (Track, Vec<u8>, Change) {
    let mut info = Track {
        sample_rate: parameters.sample_rate.unwrap_or(0),
        channels: parameters
            .channels
            .as_ref()
            .map_or(0, |channels| channels.count() as u32),
        bits: parameters.bits_per_sample.unwrap_or(0),
        ..Track::EMPTY
    };
    let mut change = Change::None;
    let mut plain = |codec, bits: u32, changed| {
        (info.bits, change) = (bits, changed);
        codec
    };
    info.codec = match parameters.codec {
        audio::CODEC_ID_PCM_U8 => plain(Codec::Pcm, 8, Change::None),
        audio::CODEC_ID_PCM_S8 => plain(Codec::Pcm, 8, Change::Sign),
        audio::CODEC_ID_PCM_S16LE => plain(Codec::Pcm, 16, Change::None),
        audio::CODEC_ID_PCM_S24LE => plain(Codec::Pcm, 24, Change::None),
        audio::CODEC_ID_PCM_S32LE => plain(Codec::Pcm, 32, Change::None),
        audio::CODEC_ID_PCM_S16BE => plain(Codec::Pcm, 16, Change::Swap(2)),
        audio::CODEC_ID_PCM_S24BE => plain(Codec::Pcm, 24, Change::Swap(3)),
        audio::CODEC_ID_PCM_S32BE => plain(Codec::Pcm, 32, Change::Swap(4)),
        audio::CODEC_ID_PCM_F32LE => plain(Codec::Float, 32, Change::None),
        audio::CODEC_ID_PCM_F64LE => plain(Codec::Float, 64, Change::None),
        audio::CODEC_ID_PCM_F32BE => plain(Codec::Float, 32, Change::Swap(4)),
        audio::CODEC_ID_PCM_F64BE => plain(Codec::Float, 64, Change::Swap(8)),
        audio::CODEC_ID_PCM_ALAW => plain(Codec::ALaw, 8, Change::None),
        audio::CODEC_ID_PCM_MULAW => plain(Codec::MuLaw, 8, Change::None),
        audio::CODEC_ID_ADPCM_MS => plain(Codec::MsAdpcm, 4, Change::None),
        audio::CODEC_ID_ADPCM_IMA_WAV => plain(Codec::ImaAdpcm, 4, Change::None),
        audio::CODEC_ID_AAC => Codec::Aac,
        audio::CODEC_ID_MP3 => Codec::Mp3,
        audio::CODEC_ID_MP1 | audio::CODEC_ID_MP2 => Codec::Mpeg,
        audio::CODEC_ID_FLAC => Codec::Flac,
        audio::CODEC_ID_ALAC => Codec::Alac,
        audio::CODEC_ID_VORBIS => Codec::Vorbis,
        audio::CODEC_ID_OPUS => Codec::Opus,
        _ => Codec::Unknown,
    };
    let mut config = parameters
        .extra_data
        .as_ref()
        .map_or(Vec::new(), |data| data.to_vec());
    if info.codec == Codec::Aac {
        if config.is_empty() {
            config = crate::sound::aac_config(info.sample_rate, info.channels);
        } else if let Some((rate, channels)) = crate::sound::aac_shape(&config) {
            (info.sample_rate, info.channels) = (rate, channels);
        }
    }
    info.block = match info.codec {
        Codec::Pcm | Codec::Float | Codec::ALaw | Codec::MuLaw => info.channels * info.bits / 8,
        // What a block has in it, with which its size comes out.
        Codec::MsAdpcm | Codec::ImaAdpcm => {
            let frames = parameters.frames_per_block.unwrap_or(0) as u32;
            match info.codec {
                Codec::MsAdpcm => (frames.saturating_sub(2) / 2 + 7) * info.channels,
                _ => (frames.saturating_sub(1) / 2 + 4) * info.channels,
            }
        }
        _ => 0,
    };
    (info, config, change)
}

impl Other {
    pub fn open(file: File) -> Option<Self> {
        let stream = MediaSourceStream::new(Box::new(Shared(Mutex::new(file))), Default::default());
        let probe = symphonia::default::get_probe();
        let reader = probe
            .probe(&Hint::new(), stream, Default::default(), Default::default())
            .ok()?;
        let mut other = Self {
            tracks: Vec::new(),
            places: Vec::new(),
            changes: Vec::new(),
            reader,
        };
        for track in other.reader.tracks() {
            let Some(CodecParameters::Audio(parameters)) = &track.codec_params else {
                continue;
            };
            let (mut info, config, change) = sound_track(parameters);
            let base = match (track.time_base, info.sample_rate) {
                (Some(base), _) => base,
                (None, rate) => TimeBase::try_new(1, rate.max(1))?,
            };
            if let Some(duration) = track.duration.or(track.num_frames.map(Into::into)) {
                info.duration = time_of(base, Timestamp::new(duration.get() as i64));
            }
            if let Some(language) = &track.language
                && let Some(letters) = language.as_bytes().get(..3)
            {
                info.language[..3].copy_from_slice(letters);
            }
            other.tracks.push(Owned::new(info, config));
            other.places.push((track.id, base));
            other.changes.push(change);
        }
        Some(other)
    }
}

impl Container for Other {
    fn tracks(&self) -> &[Owned] {
        &self.tracks
    }

    fn next(&mut self) -> Option<Piece> {
        loop {
            let packet = self.reader.next_packet().ok()??;
            let place = self
                .places
                .iter()
                .position(|place| place.0 == packet.track_id);
            let Some(track) = place else {
                continue;
            };
            let base = self.places[track].1;
            let mut data = packet.data.into_vec();
            match self.changes[track] {
                Change::None => {}
                Change::Swap(size) => data.chunks_exact_mut(size).for_each(<[u8]>::reverse),
                Change::Sign => data.iter_mut().for_each(|sample| *sample ^= 0x80),
            }
            return Some(Piece {
                track,
                time: time_of(base, packet.pts),
                duration: time_of(base, Timestamp::new(packet.dur.get() as i64)),
                is_key: true,
                data,
            });
        }
    }

    fn seek(&mut self, time: i64) -> bool {
        let time = (time - lead(self.tracks[0].info.codec)).max(0);
        let to = SeekTo::Time {
            time: Time::from_nanos(time * 100),
            track_id: Some(self.places[0].0),
        };
        self.reader.seek(SeekMode::Accurate, to).is_ok()
    }
}
