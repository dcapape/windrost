//! Matroska and WebM files (RFC 9559). They are read in order; the index says where to go to.

use crate::bits;
use crate::reader::{
    Container, File, Owned, Piece, common_rate, guide, lead, rate_from, sound_codec, video_codec,
};
use crate::shared::{Codec, SECOND, Track};
use std::collections::VecDeque;

mod id {
    pub const EBML: u32 = 0x1A45_DFA3;
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const SEEK_HEAD: u32 = 0x114D_9B74;
    pub const SEEK: u32 = 0x4DBB;
    pub const SEEK_ID: u32 = 0x53AB;
    pub const SEEK_POSITION: u32 = 0x53AC;
    pub const INFO: u32 = 0x1549_A966;
    pub const SCALE: u32 = 0x2AD7B1;
    pub const DURATION: u32 = 0x4489;
    pub const TRACKS: u32 = 0x1654_AE6B;
    pub const TRACK: u32 = 0xAE;
    pub const NUMBER: u32 = 0xD7;
    pub const KIND: u32 = 0x83;
    pub const CODEC: u32 = 0x86;
    pub const PRIVATE: u32 = 0x63A2;
    pub const DEFAULT_DURATION: u32 = 0x23E383;
    pub const LANGUAGE: u32 = 0x22B59C;
    pub const VIDEO: u32 = 0xE0;
    pub const WIDTH: u32 = 0xB0;
    pub const HEIGHT: u32 = 0xBA;
    pub const COLOR_SPACE: u32 = 0x2E_B524;
    pub const COLORS: u32 = 0x55B0;
    pub const MATRIX: u32 = 0x55B1;
    pub const RANGE: u32 = 0x55B9;
    pub const AUDIO: u32 = 0xE1;
    pub const RATE: u32 = 0xB5;
    pub const CHANNELS: u32 = 0x9F;
    pub const BITS: u32 = 0x6264;
    pub const ENCODINGS: u32 = 0x6D80;
    pub const ENCODING: u32 = 0x6240;
    pub const COMPRESSION: u32 = 0x5034;
    pub const ALGORITHM: u32 = 0x4254;
    pub const SETTINGS: u32 = 0x4255;
    pub const CUES: u32 = 0x1C53_BB6B;
    pub const CUE: u32 = 0xBB;
    pub const CUE_TIME: u32 = 0xB3;
    pub const CUE_PLACES: u32 = 0xB7;
    pub const CUE_TRACK: u32 = 0xF7;
    pub const CUE_CLUSTER: u32 = 0xF1;
    pub const CLUSTER: u32 = 0x1F43_B675;
    pub const TIME: u32 = 0xE7;
    pub const SIMPLE_BLOCK: u32 = 0xA3;
    pub const GROUP: u32 = 0xA0;
    pub const BLOCK: u32 = 0xA1;
    pub const BLOCK_DURATION: u32 = 0x9B;
    pub const REFERENCE: u32 = 0xFB;
}

/// A number with its size in its first bits, and how many bytes it takes. With all ones it is a
/// size that is not known.
fn variable(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    let size = first.leading_zeros() as usize + 1;
    let mut value = first as u64 & (0xFF >> size.min(8));
    for &byte in data.get(1..size)? {
        value = value << 8 | byte as u64;
    }
    let is_unknown = value == (1 << (7 * size)) - 1;
    Some((if is_unknown { u64::MAX } else { value }, size))
}

/// Which element it is, how much its data takes and its header.
fn header(data: &[u8]) -> Option<(u32, u64, usize)> {
    let length = data.first()?.leading_zeros() as usize + 1;
    let name = data.get(..length).filter(|_| length <= 4)?;
    let name = name.iter().fold(0, |sum, &byte| sum << 8 | byte as u32);
    let (size, more) = variable(&data[length..])?;
    Some((name, size, length + more))
}

fn elements(data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (name, size, start) = header(rest)?;
        let end = start.saturating_add(size as usize).min(rest.len());
        let body = &rest[start..end];
        rest = &rest[end..];
        Some((name, body))
    })
}

fn find(data: &[u8], wanted: u32) -> Option<&[u8]> {
    elements(data)
        .find(|(name, _)| *name == wanted)
        .map(|(_, body)| body)
}

fn whole(data: &[u8]) -> u64 {
    data.iter().fold(0, |sum, &byte| sum << 8 | byte as u64)
}

fn float(data: &[u8]) -> Option<f64> {
    match data.len() {
        4 => Some(f32::from_be_bytes(data.try_into().ok()?) as f64),
        8 => Some(f64::from_be_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

struct Trail {
    number: u64,
    /// Between pieces that come together, in nanoseconds.
    each: u64,
    length_size: usize,
    /// What is missing at the start of each piece because it is always the same.
    prefix: Vec<u8>,
    swap: usize,
}

/// A place where it is possible to start: its time and the cluster it is in.
#[derive(Clone, Copy)]
struct Cue {
    time: i64,
    cluster: u64,
}

pub struct Matroska {
    file: File,
    tracks: Vec<Owned>,
    trails: Vec<Trail>,
    /// Nanoseconds of each unit.
    scale: u64,
    cues: Vec<Cue>,
    is_indexed: bool,
    /// Where the clusters start, and where the file is being read.
    start: u64,
    at: u64,
    cluster: u64,
    ready: VecDeque<Piece>,
    /// Those of the track that decides that come before are not given.
    from: Option<i64>,
}

/// The three headers of Vorbis, which come joined, without the one of the comments.
fn vorbis_config(data: &[u8]) -> Option<Vec<u8>> {
    let mut at = 1;
    let mut size = || {
        let mut sum = 0;
        loop {
            let byte = *data.get(at)?;
            at += 1;
            sum += byte as usize;
            if byte != 255 {
                return Some(sum);
            }
        }
    };
    let (first, second) = (size()?, size()?);
    let mut out = data.get(at..at + first)?.to_vec();
    out.extend(data.get(at + first + second..)?);
    Some(out)
}

fn read_track(data: &[u8]) -> Option<(Owned, Trail)> {
    let number = |data: &[u8], name| find(data, name).map(whole);
    let mut trail = Trail {
        number: number(data, id::NUMBER)?,
        each: number(data, id::DEFAULT_DURATION).unwrap_or(0),
        length_size: 0,
        prefix: Vec::new(),
        swap: 0,
    };
    let name = std::str::from_utf8(find(data, id::CODEC)?).ok()?;
    let name = name.trim_end_matches('\0');
    let mut config = find(data, id::PRIVATE).unwrap_or(&[]).to_vec();
    let mut info = Track::EMPTY;
    let language = find(data, id::LANGUAGE).unwrap_or(b"eng");
    if let Some(letters) = language.get(..3) {
        info.language[..3].copy_from_slice(letters);
    }
    if let Some(encoding) = find(data, id::ENCODINGS).and_then(|e| find(e, id::ENCODING)) {
        // Encrypted or compressed in another way.
        let compression = find(encoding, id::COMPRESSION)?;
        if number(compression, id::ALGORITHM).unwrap_or(0) != 3 {
            return None;
        }
        trail.prefix = find(compression, id::SETTINGS).unwrap_or(&[]).to_vec();
    }
    match number(data, id::KIND)? {
        1 => {
            let video = find(data, id::VIDEO)?;
            info.is_video = true;
            info.width = number(video, id::WIDTH)? as u32;
            info.height = number(video, id::HEIGHT)? as u32;
            info.rate = rate_from(trail.each, 1_000_000_000);
            if let Some(colors) = find(video, id::COLORS) {
                info.matrix = number(colors, id::MATRIX).unwrap_or(0) as u32;
                info.is_full = number(colors, id::RANGE) == Some(2);
            }
            info.codec = match name {
                "V_MPEG4/ISO/AVC" => Codec::H264,
                "V_MPEGH/ISO/HEVC" => Codec::Hevc,
                "V_VP8" => Codec::Vp8,
                "V_VP9" => Codec::Vp9,
                "V_AV1" => Codec::Av1,
                "V_MJPEG" => Codec::Jpeg,
                "V_UNCOMPRESSED" => {
                    let space = find(video, id::COLOR_SPACE)?;
                    info.tag = u32::from_le_bytes(space.try_into().ok()?);
                    video_codec(info.tag)
                }
                // The configuration is a `BITMAPINFOHEADER`.
                "V_MS/VFW/FOURCC" => {
                    info.tag = u32::from_le_bytes(config.get(16..20)?.try_into().ok()?);
                    info.bits = u16::from_le_bytes([config[14], config[15]]) as u32;
                    config.drain(..config.len().min(40));
                    video_codec(info.tag)
                }
                _ => Codec::Unknown,
            };
            let read = match info.codec {
                Codec::H264 => bits::from_avcc(&config),
                Codec::Hevc => bits::from_hvcc(&config),
                _ => None,
            };
            // One from AVI already has start codes.
            if let Some(read) = read.filter(|_| config.first() == Some(&1)) {
                (config, trail.length_size) = read;
            }
        }
        2 => {
            let audio = find(data, id::AUDIO)?;
            let rate = find(audio, id::RATE).and_then(float).unwrap_or(8000.0);
            info.sample_rate = rate as u32;
            info.channels = number(audio, id::CHANNELS).unwrap_or(1) as u32;
            info.bits = number(audio, id::BITS).unwrap_or(0) as u32;
            info.codec = match name {
                "A_OPUS" => {
                    info.sample_rate = 48_000;
                    Codec::Opus
                }
                "A_VORBIS" => {
                    config = vorbis_config(&config)?;
                    Codec::Vorbis
                }
                "A_FLAC" => {
                    // After its mark and the header of its first block.
                    config = config.get(8..42)?.to_vec();
                    Codec::Flac
                }
                "A_ALAC" => Codec::Alac,
                "A_MPEG/L3" => Codec::Mp3,
                "A_MPEG/L1" | "A_MPEG/L2" => Codec::Mpeg,
                "A_PCM/INT/LIT" => Codec::Pcm,
                "A_PCM/INT/BIG" => {
                    trail.swap = info.bits as usize / 8;
                    Codec::Pcm
                }
                "A_PCM/FLOAT/IEEE" => Codec::Float,
                // The configuration is a `WAVEFORMATEX`.
                "A_MS/ACM" => {
                    info.tag = u16::from_le_bytes([*config.first()?, *config.get(1)?]) as u32;
                    info.block = u16::from_le_bytes([*config.get(12)?, *config.get(13)?]) as u32;
                    config.drain(..config.len().min(18));
                    sound_codec(info.tag)
                }
                _ if name.starts_with("A_AAC") => {
                    if config.is_empty() {
                        config = crate::sound::aac_config(info.sample_rate, info.channels);
                    }
                    Codec::Aac
                }
                _ => Codec::Unknown,
            };
            if info.codec == Codec::Aac {
                (info.sample_rate, info.channels) = crate::sound::aac_shape(&config)?;
            }
            if let Codec::Pcm | Codec::Float = info.codec {
                info.block = info.channels * info.bits / 8;
            }
        }
        _ => return None,
    }
    Some((Owned::new(info, config), trail))
}

/// The pieces of a block: they may come several together.
fn unlace(data: &[u8], flags: u8) -> Option<Vec<&[u8]>> {
    let kind = flags >> 1 & 3;
    if kind == 0 {
        return Some(vec![data]);
    }
    let count = *data.first()? as usize + 1;
    let mut at = 1;
    let mut sizes = Vec::with_capacity(count);
    match kind {
        1 => {
            for _ in 1..count {
                let mut size = 0;
                loop {
                    let byte = *data.get(at)?;
                    at += 1;
                    size += byte as usize;
                    if byte != 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        3 => {
            let mut size = 0i64;
            for index in 1..count {
                let (value, length) = variable(data.get(at..)?)?;
                at += length;
                // The first is whole, and the others the difference with the one before.
                let middle = (1i64 << (7 * length - 1)) - 1;
                size = if index == 1 {
                    value as i64
                } else {
                    size + value as i64 - middle
                };
                sizes.push(usize::try_from(size).ok()?);
            }
        }
        _ => sizes.resize(count - 1, (data.len() - 1) / count),
    }
    let mut pieces = Vec::with_capacity(count);
    for size in sizes {
        pieces.push(data.get(at..at.checked_add(size)?)?);
        at += size;
    }
    pieces.push(data.get(at..)?);
    Some(pieces)
}

impl Matroska {
    pub fn open(mut file: File) -> Option<Self> {
        let (name, size, length) = Self::header_at(&mut file, 0)?;
        let segment = (name == id::EBML).then(|| size.checked_add(length as u64))??;
        let (name, _, length) = Self::header_at(&mut file, segment)?;
        let base = segment + length as u64;
        let mut media = Self {
            file,
            tracks: Vec::new(),
            trails: Vec::new(),
            scale: 1_000_000,
            cues: Vec::new(),
            is_indexed: false,
            start: 0,
            at: base,
            cluster: 0,
            ready: VecDeque::new(),
            from: None,
        };
        let mut duration = 0.0;
        let mut index = None;
        while name == id::SEGMENT {
            let Some((name, size, length)) = Self::header_at(&mut media.file, media.at) else {
                break;
            };
            if name == id::CLUSTER {
                media.start = media.at;
                break;
            }
            let body = media.at + length as u64;
            media.at = body.checked_add(size)?;
            if !matches!(name, id::INFO | id::TRACKS | id::SEEK_HEAD | id::CUES) {
                continue;
            }
            let data = media.file.exact(body, usize::try_from(size).ok()?)?;
            match name {
                id::INFO => {
                    media.scale = find(&data, id::SCALE).map_or(media.scale, whole).max(1);
                    duration = find(&data, id::DURATION).and_then(float).unwrap_or(0.0);
                }
                id::TRACKS => {
                    for (_, track) in elements(&data).filter(|part| part.0 == id::TRACK) {
                        if let Some((track, trail)) = read_track(track) {
                            media.tracks.push(track);
                            media.trails.push(trail);
                        }
                    }
                }
                id::CUES => media.read_cues(&data, base),
                _ => {
                    for (_, place) in elements(&data).filter(|part| part.0 == id::SEEK) {
                        if find(place, id::SEEK_ID).map(whole) == Some(id::CUES as u64) {
                            index = find(place, id::SEEK_POSITION).map(|at| base + whole(at));
                        }
                    }
                }
            }
        }
        if media.start == 0 || media.tracks.is_empty() {
            return None;
        }
        if let Some(at) = index.filter(|_| !media.is_indexed)
            && let Some((id::CUES, size, length)) = Self::header_at(&mut media.file, at)
            && let Some(data) = media
                .file
                .exact(at + length as u64, size.min(1 << 28) as usize)
        {
            media.read_cues(&data, base);
        }
        let duration = (duration * media.scale as f64 / 100.0) as i64;
        for track in &mut media.tracks {
            track.info.duration = duration;
        }
        media.measure();
        Some(media)
    }

    fn header_at(file: &mut File, at: u64) -> Option<(u32, u64, usize)> {
        let left = file.length().checked_sub(at)?.min(12) as usize;
        header(&file.exact(at, left)?)
    }

    fn time(&self, units: u64) -> i64 {
        (units as i128 * self.scale as i128 / 100) as i64
    }

    fn read_cues(&mut self, data: &[u8], base: u64) {
        let number = self
            .trails
            .get(guide(&self.tracks))
            .map(|trail| trail.number);
        for (_, cue) in elements(data).filter(|part| part.0 == id::CUE) {
            let Some(time) = find(cue, id::CUE_TIME).map(whole) else {
                continue;
            };
            for (_, place) in elements(cue).filter(|part| part.0 == id::CUE_PLACES) {
                if find(place, id::CUE_TRACK).map(whole) == number
                    && let Some(cluster) = find(place, id::CUE_CLUSTER)
                {
                    let (time, cluster) = (self.time(time), base + whole(cluster));
                    self.cues.push(Cue { time, cluster });
                }
            }
        }
        self.is_indexed = !self.cues.is_empty();
    }

    /// Without an index one is made, going through the whole file once.
    fn index(&mut self) {
        let guide = guide(&self.tracks);
        self.go(self.start);
        let mut cluster = self.start;
        loop {
            let before = self.at;
            if !self.step(true) {
                break;
            }
            if before != self.start
                && Self::header_at(&mut self.file, before).is_some_and(|h| h.0 == id::CLUSTER)
            {
                cluster = before;
            }
            for piece in std::mem::take(&mut self.ready) {
                if piece.track == guide && piece.is_key {
                    self.cues.push(Cue {
                        time: piece.time,
                        cluster,
                    });
                }
            }
        }
        self.is_indexed = true;
    }

    fn go(&mut self, at: u64) {
        self.at = at;
        self.ready.clear();
        self.from = None;
    }

    /// One more element. In `is_quick` only the start of each piece is read.
    fn step(&mut self, is_quick: bool) -> bool {
        const ENOUGH: usize = 64;
        let Some((name, size, length)) = Self::header_at(&mut self.file, self.at) else {
            return false;
        };
        let body = self.at + length as u64;
        // What is inside a cluster is read as if it were outside, so its size does not matter.
        if name == id::CLUSTER || name == id::SEGMENT {
            self.at = body;
            return true;
        }
        let Some(end) = body
            .checked_add(size)
            .filter(|end| *end <= self.file.length())
        else {
            return false;
        };
        self.at = end;
        if !matches!(name, id::TIME | id::SIMPLE_BLOCK | id::GROUP) {
            return true;
        }
        let is_short = is_quick && name == id::SIMPLE_BLOCK;
        let wanted = if is_short {
            (size as usize).min(ENOUGH)
        } else {
            size as usize
        };
        let Some(data) = self.file.exact(body, wanted) else {
            return false;
        };
        match name {
            id::TIME => self.cluster = whole(&data),
            id::SIMPLE_BLOCK => {
                let is_key = data.get(3).is_some_and(|flags| flags & 0x80 != 0);
                self.block(&data, is_key, None);
            }
            _ => {
                let is_key = find(&data, id::REFERENCE).is_none();
                let duration = find(&data, id::BLOCK_DURATION).map(whole);
                if let Some(block) = find(&data, id::BLOCK) {
                    self.block(block, is_key, duration);
                }
            }
        }
        true
    }

    fn block(&mut self, data: &[u8], is_key: bool, duration: Option<u64>) -> Option<()> {
        let (number, length) = variable(data)?;
        let track = self
            .trails
            .iter()
            .position(|trail| trail.number == number)?;
        let relative = i16::from_be_bytes(data.get(length..length + 2)?.try_into().ok()?);
        let flags = *data.get(length + 2)?;
        let start = self.time(self.cluster.checked_add_signed(relative as i64)?);
        let pieces = unlace(data.get(length + 3..)?, flags)?;
        let trail = &self.trails[track];
        let each = match duration {
            Some(duration) => self.time(duration) / pieces.len() as i64,
            None => (trail.each / 100) as i64,
        };
        for (index, piece) in pieces.into_iter().enumerate() {
            let mut data = trail.prefix.clone();
            data.extend(piece);
            if trail.length_size != 0 {
                data = bits::with_start_codes(&data, trail.length_size).unwrap_or_default();
            }
            if trail.swap > 1 {
                data.chunks_exact_mut(trail.swap).for_each(<[u8]>::reverse);
            }
            self.ready.push_back(Piece {
                track,
                time: start + each * index as i64,
                duration: each,
                is_key: is_key || !self.tracks[track].info.is_video,
                data,
            });
        }
        Some(())
    }

    /// The rate, when it does not say it, from the first images.
    fn measure(&mut self) {
        /// Enough for those that go in any order to be there.
        const LOOKED_AT: usize = 40;
        let guide = guide(&self.tracks);
        let info = &self.tracks[guide].info;
        if info.is_video {
            if info.rate != [0; 2] {
                // It comes rounded to nanoseconds.
                let each = info.rate[1] as f64 / info.rate[0] as f64 * SECOND as f64;
                self.tracks[guide].info.rate = common_rate(each);
            } else {
                let mut times = Vec::new();
                while times.len() < LOOKED_AT && self.step(true) {
                    let ready = std::mem::take(&mut self.ready);
                    let own = ready.iter().filter(|piece| piece.track == guide);
                    times.extend(own.map(|piece| piece.time));
                }
                times.sort_unstable();
                times.truncate(times.len().saturating_sub(4).max(2));
                if let [first, .., last] = times[..] {
                    let each = (last - first) as f64 / (times.len() - 1) as f64;
                    self.tracks[guide].info.rate = common_rate(each);
                }
            }
        }
        self.go(self.start);
    }
}

impl Container for Matroska {
    fn tracks(&self) -> &[Owned] {
        &self.tracks
    }

    fn next(&mut self) -> Option<Piece> {
        let guide = guide(&self.tracks);
        loop {
            while let Some(piece) = self.ready.pop_front() {
                match self.from {
                    Some(from) if piece.track == guide => {
                        if piece.time < from || !piece.is_key {
                            continue;
                        }
                        self.from = None;
                    }
                    // Of the others, what sounds a little before is needed.
                    Some(from) if piece.time + SECOND / 2 < from => continue,
                    _ => {}
                }
                return Some(piece);
            }
            if !self.step(false) {
                return None;
            }
        }
    }

    fn seek(&mut self, time: i64) -> bool {
        if !self.is_indexed {
            self.index();
        }
        let time = time - lead(self.tracks[guide(&self.tracks)].info.codec);
        let cue = self.cues.iter().rfind(|cue| cue.time <= time).copied();
        self.go(cue.map_or(self.start, |cue| cue.cluster));
        self.from = cue.map(|cue| cue.time);
        true
    }
}
