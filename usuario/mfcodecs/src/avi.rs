//! AVI files. The list of pieces is made with the index at the end or, if there is none, by going
//! through the file.

use crate::bits;
use crate::reader::{
    Container, File, Owned, Piece, common_rate, guide, lead, rate_from, sound_codec, video_codec,
};
use crate::shared::{Codec, SECOND, Track};

struct Chunk {
    at: u64,
    length: u32,
    is_key: bool,
    /// Of the track: which image it is, or how many bytes or blocks there are before.
    start: u64,
}

struct Trail {
    chunks: Vec<Chunk>,
    next: usize,
    /// `scale / rate` is what each unit lasts.
    scale: u64,
    rate: u64,
    /// Bytes of each unit, or zero if each piece is one.
    unit: u32,
    /// Of what is not `avc1`, where the pieces already have start codes.
    length_size: usize,
}

impl Trail {
    fn time(&self, units: u64) -> i64 {
        (units as u128 * self.scale as u128 * SECOND as u128 / self.rate.max(1) as u128) as i64
    }

    fn units(&self, chunk: &Chunk) -> u64 {
        match self.unit {
            0 => 1,
            unit => (chunk.length / unit) as u64,
        }
    }
}

pub struct Avi {
    file: File,
    tracks: Vec<Owned>,
    trails: Vec<Trail>,
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn short(data: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?) as u32)
}

fn chunks(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let length = number(rest, 4)? as usize;
        let name = &rest[..4];
        let body = rest.get(8..(8 + length).min(rest.len()))?;
        rest = rest.get((8 + length).next_multiple_of(2)..).unwrap_or(&[]);
        Some((name, body))
    })
}

fn read_track(list: &[u8]) -> Option<(Owned, Trail)> {
    let part = |wanted: &[u8; 4]| {
        chunks(list)
            .find(|(name, _)| name == wanted)
            .map(|part| part.1)
    };
    let (header, format) = (part(b"strh")?, part(b"strf")?);
    let mut trail = Trail {
        chunks: Vec::new(),
        next: 0,
        scale: number(header, 20)? as u64,
        rate: number(header, 24)? as u64,
        unit: number(header, 44)?,
        length_size: 0,
    };
    let mut info = Track::EMPTY;
    let mut config;
    match &header[..4] {
        b"vids" => {
            info.is_video = true;
            info.tag = number(format, 16)?;
            info.codec = video_codec(info.tag);
            info.width = number(format, 4)?;
            // Less than zero if the first line is the top one.
            let height = number(format, 8)? as i32;
            info.height = height.unsigned_abs();
            info.bits = short(format, 14)?;
            info.block = (height < 0) as u32;
            info.rate = rate_from(trail.scale, trail.rate);
            trail.unit = 0;
            let extra = format.get(40..).unwrap_or(&[]);
            config = extra.to_vec();
            if extra.first() == Some(&1) {
                let read = match info.codec {
                    Codec::H264 => bits::from_avcc(extra),
                    Codec::Hevc => bits::from_hvcc(extra),
                    _ => None,
                };
                if let Some((read, length_size)) = read {
                    (config, trail.length_size) = (read, length_size);
                }
            }
        }
        b"auds" => {
            info.tag = short(format, 0)?;
            info.channels = short(format, 2)?;
            info.sample_rate = number(format, 4)?;
            info.block = short(format, 12)?;
            info.bits = short(format, 14)?;
            config = format.get(18..).unwrap_or(&[]).to_vec();
            if info.tag == 0xFFFE {
                info.tag = short(&config, 6)?;
            }
            info.codec = sound_codec(info.tag);
        }
        _ => return None,
    }
    Some((Owned::new(info, config), trail))
}

/// The track of a piece, if its name is one: `00dc`, `01wb`.
fn track_of(name: &[u8]) -> Option<usize> {
    let digit = |letter: u8| (letter as char).to_digit(16);
    let is_data = matches!(&name[2..4], b"dc" | b"db" | b"wb" | b"DC" | b"DB" | b"WB");
    is_data.then(|| Some((digit(name[0])? * 16 + digit(name[1])?) as usize))?
}

impl Avi {
    pub fn open(mut file: File) -> Option<Self> {
        let mut tracks = Vec::new();
        let mut trails = Vec::new();
        // Which of ours is each one of the file.
        let mut places = Vec::new();
        let mut movies = Vec::new();
        let mut index = None;
        let mut at = 12;
        while let Some(header) = file.exact(at, 12) {
            let length = number(&header, 4)? as u64;
            match (&header[..4], &header[8..]) {
                (b"LIST", b"hdrl") => {
                    let data = file.exact(at + 12, length.checked_sub(4)? as usize)?;
                    for (_, list) in chunks(&data).filter(|part| part.1.starts_with(b"strl")) {
                        places.push(read_track(&list[4..]).map(|(track, trail)| {
                            tracks.push(track);
                            trails.push(trail);
                            tracks.len() - 1
                        }));
                    }
                }
                (b"LIST", b"movi") => movies.push((at + 8, at + 8 + length)),
                (b"idx1", _) => index = file.exact(at + 8, length as usize),
                // The rest of a file of more than a gigabyte.
                (b"RIFF", _) => {
                    at += 12;
                    continue;
                }
                _ => {}
            }
            at += 8 + length.next_multiple_of(2);
        }
        let mut avi = Self {
            file,
            tracks,
            trails,
        };
        match index.filter(|_| movies.len() == 1) {
            Some(index) => avi.list(&index, movies[0].0, &places)?,
            None => {
                for (start, end) in movies {
                    avi.walk(start + 4, end, &places);
                }
            }
        }
        for (track, trail) in avi.tracks.iter_mut().zip(&mut avi.trails) {
            let last = trail.chunks.last();
            let units = last.map_or(0, |last| last.start + trail.units(last));
            track.info.duration = trail.time(units);
            // An empty image repeats the one before.
            if track.info.is_video {
                trail.chunks.retain(|chunk| chunk.length != 0);
                let count = trail.chunks.len() as u64;
                if count != 0 && count < units {
                    let each = track.info.duration as f64 / count as f64;
                    track.info.rate = common_rate(each);
                }
            }
        }
        Some(avi)
    }

    fn add(&mut self, name: &[u8], at: u64, length: u32, is_key: bool, places: &[Option<usize>]) {
        let track = track_of(name).and_then(|track| *places.get(track)?);
        if let Some(track) = track {
            let trail = &mut self.trails[track];
            let last = trail.chunks.last();
            let start = last.map_or(0, |last| last.start + trail.units(last));
            trail.chunks.push(Chunk {
                at,
                length,
                is_key,
                start,
            });
        }
    }

    fn list(&mut self, index: &[u8], start: u64, places: &[Option<usize>]) -> Option<()> {
        const KEY: u32 = 0x10;
        let mut base = None;
        for entry in index.chunks_exact(16) {
            let place = number(entry, 8)? as u64;
            // Some count from the list and others from the file.
            let base = match base {
                Some(base) => base,
                None => {
                    let is_there =
                        self.file.exact(start + place, 4).as_deref() == Some(&entry[..4]);
                    *base.insert(if is_there { start } else { 0 })
                }
            };
            let is_key = number(entry, 4)? & KEY != 0;
            self.add(
                &entry[..4],
                base + place + 8,
                number(entry, 12)?,
                is_key,
                places,
            );
        }
        Some(())
    }

    fn walk(&mut self, mut at: u64, end: u64, places: &[Option<usize>]) {
        while at < end {
            let Some(header) = self.file.exact(at, 8) else {
                return;
            };
            if &header[..4] == b"LIST" {
                at += 12;
                continue;
            }
            let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
            let track = track_of(&header).and_then(|track| *places.get(track)?);
            let is_key = track.is_none_or(|track| {
                let codec = self.tracks[track].info.codec;
                let start = self.file.exact(at + 8, length.min(256) as usize);
                self.trails[track].chunks.is_empty()
                    || bits::is_key(codec, &start.unwrap_or_default())
            });
            self.add(&header, at + 8, length, is_key, places);
            at += 8 + (length as u64).next_multiple_of(2);
        }
    }

    fn piece(&mut self, track: usize) -> Option<Piece> {
        let trail = &mut self.trails[track];
        let chunk = trail.chunks.get(trail.next)?;
        trail.next += 1;
        let after = trail
            .chunks
            .get(trail.next)
            .map(|next| next.start - chunk.start);
        let mut data = self.file.exact(chunk.at, chunk.length as usize)?;
        if trail.length_size != 0 {
            data = bits::with_start_codes(&data, trail.length_size).unwrap_or(data);
        }
        Some(Piece {
            track,
            time: trail.time(chunk.start),
            duration: trail.time(after.unwrap_or(trail.units(chunk))),
            is_key: chunk.is_key,
            data,
        })
    }
}

impl Container for Avi {
    fn tracks(&self) -> &[Owned] {
        &self.tracks
    }

    fn next(&mut self) -> Option<Piece> {
        let waiting = self.trails.iter().enumerate();
        let waiting =
            waiting.filter_map(|(at, trail)| Some((trail.chunks.get(trail.next)?.at, at)));
        let (_, track) = waiting.min()?;
        self.piece(track)
    }

    fn next_of(&mut self, track: usize) -> Option<Option<Piece>> {
        Some(self.piece(track))
    }

    fn seek(&mut self, time: i64) -> bool {
        let guide = guide(&self.tracks);
        let time = time - lead(self.tracks[guide].info.codec);
        let trail = &mut self.trails[guide];
        let count = trail
            .chunks
            .partition_point(|chunk| trail.time(chunk.start) <= time);
        let key = trail.chunks[..count].iter().rposition(|chunk| chunk.is_key);
        trail.next = key.unwrap_or(0);
        let start = trail
            .chunks
            .get(trail.next)
            .map_or(0, |chunk| trail.time(chunk.start));
        for (index, trail) in self.trails.iter_mut().enumerate() {
            if index != guide {
                let start = start - lead(self.tracks[index].info.codec);
                let before = trail
                    .chunks
                    .partition_point(|chunk| trail.time(chunk.start) <= start);
                trail.next = before.saturating_sub(1);
            }
        }
        true
    }
}
