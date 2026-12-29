//! An open file: its tracks, and their pieces one by one.

use crate::shared::{Codec, Packet, SECOND, Source, Track};
use crate::{avi, matroska, mp4, other};
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::ptr;

/// A slice that may come from C, where an empty one can be a null.
pub unsafe fn slice<'a>(data: *const u8, length: usize) -> &'a [u8] {
    if data.is_null() || length == 0 {
        return &[];
    }
    // SAFETY: the caller guarantees it.
    unsafe { std::slice::from_raw_parts(data, length) }
}

/// A track with its configuration.
#[derive(Clone)]
pub struct Owned {
    pub info: Track,
    pub config: Vec<u8>,
}

// SAFETY: the pointer inside `info` is not used: `describe` puts the good one.
unsafe impl Send for Owned {}
// SAFETY: the same.
unsafe impl Sync for Owned {}

/// How long before a moment a sound has to start to be decoded so that it is right by then: each
/// piece needs something of the previous ones.
pub fn lead(codec: Codec) -> i64 {
    match codec {
        Codec::Aac => SECOND / 20,
        Codec::Mp3 | Codec::Opus | Codec::Vorbis => SECOND / 10,
        _ => 0,
    }
}

impl Owned {
    pub fn new(info: Track, config: Vec<u8>) -> Self {
        Self { info, config }
    }

    pub unsafe fn from(track: &Track) -> Self {
        // SAFETY: the caller guarantees it.
        let config = unsafe { slice(track.config, track.config_length) };
        Self::new(*track, config.to_vec())
    }

    pub fn describe(&self) -> Track {
        Track {
            config: self.config.as_ptr(),
            config_length: self.config.len(),
            ..self.info
        }
    }
}

/// What a container gives.
pub struct Piece {
    pub track: usize,
    pub time: i64,
    pub duration: i64,
    pub is_key: bool,
    pub data: Vec<u8>,
}

pub trait Container {
    fn tracks(&self) -> &[Owned];
    /// The next piece of any track.
    fn next(&mut self) -> Option<Piece>;
    /// The next one of a track, if the container can skip the others.
    fn next_of(&mut self, _track: usize) -> Option<Option<Piece>> {
        None
    }
    fn seek(&mut self, time: i64) -> bool;
}

/// The file, read through the functions of whoever opened it, in large pieces.
pub struct File {
    source: Source,
    at: u64,
    buffer: Vec<u8>,
    start: u64,
}

impl File {
    const PIECE: usize = 256 << 10;

    pub fn new(source: Source) -> Self {
        Self {
            source,
            at: 0,
            buffer: Vec::new(),
            start: 0,
        }
    }

    pub fn length(&self) -> u64 {
        self.source.length
    }

    /// Exactly that much, from that place.
    pub fn exact(&mut self, at: u64, length: usize) -> Option<Vec<u8>> {
        if at.checked_add(length as u64)? > self.source.length {
            return None;
        }
        let mut data = vec![0; length];
        self.seek(SeekFrom::Start(at)).ok()?;
        self.read_exact(&mut data).ok()?;
        Some(data)
    }

    fn fetch(&self, at: u64, target: &mut [u8]) -> io::Result<usize> {
        let Source { context, read, .. } = self.source;
        // SAFETY: it writes at most that much.
        let count = unsafe { read(context, at, target.as_mut_ptr(), target.len()) };
        usize::try_from(count).map_err(|_| io::Error::other("cannot be read"))
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: nothing else is asked of it.
        unsafe { (self.source.close)(self.source.context) };
    }
}

impl Read for File {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        let end = self.start + self.buffer.len() as u64;
        if !(self.start..end).contains(&self.at) {
            if target.len() >= Self::PIECE {
                let count = self.fetch(self.at, target)?;
                self.at += count as u64;
                return Ok(count);
            }
            let mut buffer = std::mem::take(&mut self.buffer);
            buffer.resize(Self::PIECE, 0);
            let count = self.fetch(self.at, &mut buffer)?;
            buffer.truncate(count);
            self.buffer = buffer;
            self.start = self.at;
        }
        let ready = &self.buffer[(self.at - self.start) as usize..];
        let count = ready.len().min(target.len());
        target[..count].copy_from_slice(&ready[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(distance) => self.source.length.checked_add_signed(distance),
            SeekFrom::Current(distance) => self.at.checked_add_signed(distance),
        };
        self.at = at.ok_or_else(|| io::Error::other("before the start"))?;
        Ok(self.at)
    }
}

pub struct Media {
    container: Box<dyn Container>,
    /// What came out while another track was being read.
    waiting: Vec<VecDeque<Piece>>,
    wanted: Vec<bool>,
    /// The last one given of each track, which whoever asked is still using.
    given: Vec<Vec<u8>>,
}

impl Media {
    pub fn open(source: Source) -> Option<Self> {
        let mut file = File::new(source);
        let start = file.exact(0, 12)?;
        let container: Box<dyn Container> = match (&start[..4], &start[4..8], &start[8..]) {
            (b"RIFF", _, b"AVI ") => Box::new(avi::Avi::open(file)?),
            (_, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip", _) => {
                Box::new(mp4::Mp4::open(file)?)
            }
            ([0x1A, 0x45, 0xDF, 0xA3], ..) => Box::new(matroska::Matroska::open(file)?),
            _ => Box::new(other::Other::open(file)?),
        };
        let count = container.tracks().len();
        (count > 0).then(|| Self {
            container,
            waiting: (0..count).map(|_| VecDeque::new()).collect(),
            wanted: vec![true; count],
            given: vec![Vec::new(); count],
        })
    }

    pub fn tracks(&self) -> &[Owned] {
        self.container.tracks()
    }

    pub fn want(&mut self, index: usize, is_wanted: bool) {
        if let Some(wanted) = self.wanted.get_mut(index) {
            *wanted = is_wanted;
            if !is_wanted {
                self.waiting[index].clear();
            }
        }
    }

    pub fn read(&mut self, index: usize) -> Option<Packet> {
        let given = self.given.get_mut(index)?;
        let piece = match self.waiting[index].pop_front() {
            Some(piece) => piece,
            None => match self.container.next_of(index) {
                Some(piece) => piece?,
                None => loop {
                    let piece = self.container.next()?;
                    if piece.track == index {
                        break piece;
                    }
                    if self.wanted[piece.track] {
                        self.waiting[piece.track].push_back(piece);
                    }
                },
            },
        };
        *given = piece.data;
        Some(Packet {
            time: piece.time,
            duration: piece.duration,
            is_key: piece.is_key,
            data: if given.is_empty() {
                ptr::null()
            } else {
                given.as_ptr()
            },
            length: given.len(),
        })
    }

    pub fn seek(&mut self, time: i64) -> bool {
        self.waiting.iter_mut().for_each(VecDeque::clear);
        self.container.seek(time.max(0))
    }
}

/// The track that decides where it is possible to go: the first one with images.
pub fn guide(tracks: &[Owned]) -> usize {
    let first = tracks.iter().position(|track| track.info.is_video);
    first.unwrap_or(0)
}

/// How long the images are seen for, in hundreds of nanoseconds, as a fraction of a second.
pub fn rate_from(units: u64, scale: u64) -> [u32; 2] {
    fn divisor(a: u64, b: u64) -> u64 {
        if b == 0 { a } else { divisor(b, a % b) }
    }
    if units == 0 || scale == 0 {
        return [0; 2];
    }
    let common = divisor(units, scale);
    let (mut top, mut bottom) = (scale / common, units / common);
    while top.max(bottom) > u32::MAX as u64 {
        (top, bottom) = (top / 2, bottom / 2);
    }
    [top as u32, bottom.max(1) as u32]
}

/// The usual rate that is closest to what an image lasts, because the times come rounded.
pub fn common_rate(each: f64) -> [u32; 2] {
    const RATES: [[u32; 2]; 12] = [
        [24000, 1001],
        [24, 1],
        [25, 1],
        [30000, 1001],
        [30, 1],
        [48, 1],
        [50, 1],
        [60000, 1001],
        [60, 1],
        [90, 1],
        [120, 1],
        [15, 1],
    ];
    if each <= 0.0 {
        return [0; 2];
    }
    let rate = SECOND as f64 / each;
    let distance = |[top, bottom]: [u32; 2]| (top as f64 / bottom as f64 / rate - 1.0).abs();
    let nearest = RATES
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
    match nearest.filter(|nearest| distance(*nearest) < 0.004) {
        Some(nearest) => nearest,
        None => [(rate * 1000.0).round() as u32, 1000],
    }
}

/// Which codec uses each name of a `BITMAPINFOHEADER` or of an MP4.
pub fn video_codec(tag: u32) -> Codec {
    let letters = tag.to_le_bytes().map(|letter| letter.to_ascii_uppercase());
    match &letters {
        b"H264" | b"X264" | b"AVC1" | b"AVC3" | b"DAVC" => Codec::H264,
        b"HEVC" | b"H265" | b"X265" | b"HVC1" | b"HEV1" => Codec::Hevc,
        b"VP80" | b"VP08" => Codec::Vp8,
        b"VP90" | b"VP09" => Codec::Vp9,
        b"AV01" => Codec::Av1,
        b"MJPG" | b"JPEG" | b"MJPA" | b"AVRN" => Codec::Jpeg,
        b"\0\0\0\0" | b"YUY2" | b"UYVY" | b"NV12" | b"YV12" | b"I420" | b"IYUV" => Codec::Raw,
        _ => Codec::Unknown,
    }
}

/// And each number of a `WAVEFORMATEX`.
pub fn sound_codec(tag: u32) -> Codec {
    match tag {
        1 => Codec::Pcm,
        2 => Codec::MsAdpcm,
        3 => Codec::Float,
        6 => Codec::ALaw,
        7 => Codec::MuLaw,
        0x11 => Codec::ImaAdpcm,
        0x50 => Codec::Mpeg,
        0x55 => Codec::Mp3,
        0xFF | 0x1600 | 0x1610 | 0x706D => Codec::Aac,
        0xF1AC => Codec::Flac,
        0x704F => Codec::Opus,
        _ => Codec::Unknown,
    }
}
