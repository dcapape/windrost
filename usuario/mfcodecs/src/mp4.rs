//! MP4 and QuickTime files (ISO/IEC 14496-12), whole or in fragments. Of each track a list is made
//! of where its pieces are, and with it any place can be reached at once.

use crate::bits;
use crate::reader::{
    Container, File, Owned, Piece, common_rate, guide, lead, rate_from, sound_codec, video_codec,
};
use crate::shared::{Codec, SECOND, Track};

struct Sample {
    at: u64,
    length: u32,
    /// In the units of its track.
    decoded: i64,
    shown: i32,
    duration: u32,
    is_key: bool,
}

struct Trail {
    id: u32,
    scale: u64,
    samples: Vec<Sample>,
    next: usize,
    /// What the edit list takes away from the start, in the units of the track.
    offset: i64,
    /// Of the lengths in front of each piece of H.264 and H.265.
    length_size: usize,
    /// PCM from greatest to least weight, which has to be turned around, and of how many bytes.
    swap: usize,
}

/// What a fragment does not say of its track (`trex`).
#[derive(Clone, Copy, Default)]
struct Defaults {
    duration: u32,
    length: u32,
    flags: u32,
}

pub struct Mp4 {
    file: File,
    tracks: Vec<Owned>,
    trails: Vec<Trail>,
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn short(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// The boxes of a piece of memory: their names and what is in them.
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (mut length, mut header) = (number(rest, 0)? as u64, 8);
        let name = rest.get(4..8)?.try_into().ok()?;
        match length {
            0 => length = rest.len() as u64,
            1 => (length, header) = (long(rest, 8)?, 16),
            _ => {}
        }
        let length = usize::try_from(length).ok()?.min(rest.len());
        let body = rest.get(header..length)?;
        rest = &rest[length..];
        Some((name, body))
    })
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, wanted| {
        boxes(data)
            .find(|(name, _)| name == wanted)
            .map(|(_, body)| body)
    })
}

/// The entries of a table: after the version, how many there are, and the rest.
fn entries(data: &[u8], size: usize) -> impl Iterator<Item = &[u8]> {
    let count = number(data, 4).unwrap_or(0) as usize;
    data.get(8..).unwrap_or(&[]).chunks_exact(size).take(count)
}

/// A length of those of MPEG-4, of seven bits in each byte.
fn descriptor<'a>(data: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
    let kind = *data.first()?;
    let (mut length, mut at) = (0, 1);
    loop {
        let byte = *data.get(at)?;
        at += 1;
        length = length << 7 | (byte & 127) as usize;
        if byte & 128 == 0 {
            break;
        }
    }
    let body = data.get(at..(at + length).min(data.len()))?;
    *data = &data[(at + length).min(data.len())..];
    Some((kind, body))
}

/// The kind of audio of an `esds` box and its configuration.
fn elementary(data: &[u8]) -> Option<(Codec, Vec<u8>)> {
    let mut data = data.get(4..)?;
    let (_, body) = descriptor(&mut data).filter(|(kind, _)| *kind == 3)?;
    let flags = *body.get(2)?;
    let mut at = 3;
    at += if flags & 0x80 != 0 { 2 } else { 0 };
    at += if flags & 0x40 != 0 {
        1 + *body.get(at)? as usize
    } else {
        0
    };
    at += if flags & 0x20 != 0 { 2 } else { 0 };
    let mut body = body.get(at..)?;
    let (_, decoder) = descriptor(&mut body).filter(|(kind, _)| *kind == 4)?;
    let codec = match decoder.first()? {
        0x40 | 0x66..=0x68 => Codec::Aac,
        0x69 | 0x6B => Codec::Mp3,
        _ => Codec::Unknown,
    };
    let mut rest = decoder.get(13..)?;
    let config = descriptor(&mut rest).filter(|(kind, _)| *kind == 5);
    Some((
        codec,
        config.map_or(Vec::new(), |(_, config)| config.to_vec()),
    ))
}

impl Trail {
    /// From the units of the track.
    fn time(&self, units: i64) -> i64 {
        (units as i128 * SECOND as i128 / self.scale.max(1) as i128) as i64
    }

    fn shown(&self, sample: &Sample) -> i64 {
        self.time(sample.decoded + sample.shown as i64 - self.offset)
    }

    /// The tables of a file that is not in fragments (`stbl`).
    fn list(&mut self, table: &[u8]) -> Option<()> {
        let sizes = find(table, &[b"stsz"])?;
        let (fixed, count) = (number(sizes, 4)?, number(sizes, 8)? as usize);
        // Nothing that the file says without having it.
        let count = if fixed == 0 {
            count.min(sizes.len().saturating_sub(12) / 4)
        } else {
            count.min(1 << 26)
        };
        let keys = find(table, &[b"stss"]);
        self.samples = (0..count)
            .map(|index| Sample {
                at: 0,
                length: if fixed != 0 {
                    fixed
                } else {
                    number(sizes, 12 + index * 4).unwrap_or(0)
                },
                decoded: 0,
                shown: 0,
                duration: 0,
                is_key: keys.is_none(),
            })
            .collect();
        for entry in keys.into_iter().flat_map(|keys| entries(keys, 4)) {
            let index = number(entry, 0)?.wrapping_sub(1) as usize;
            if let Some(sample) = self.samples.get_mut(index) {
                sample.is_key = true;
            }
        }
        let (mut index, mut time) = (0, 0);
        for entry in entries(find(table, &[b"stts"])?, 8) {
            for _ in 0..number(entry, 0)? {
                let Some(sample) = self.samples.get_mut(index) else {
                    break;
                };
                (sample.decoded, sample.duration) = (time, number(entry, 4)?);
                time += sample.duration as i64;
                index += 1;
            }
        }
        let mut index = 0;
        for entry in find(table, &[b"ctts"])
            .into_iter()
            .flat_map(|t| entries(t, 8))
        {
            for _ in 0..number(entry, 0)? {
                let Some(sample) = self.samples.get_mut(index) else {
                    break;
                };
                sample.shown = number(entry, 4)? as i32;
                index += 1;
            }
        }
        // Where each chunk starts, and how many pieces there are in those of each stretch.
        let chunks: Vec<u64> = match find(table, &[b"stco"]) {
            Some(table) => entries(table, 4)
                .filter_map(|e| Some(number(e, 0)? as u64))
                .collect(),
            None => entries(find(table, &[b"co64"])?, 8)
                .filter_map(|e| long(e, 0))
                .collect(),
        };
        let stretches: Vec<_> = entries(find(table, &[b"stsc"])?, 12)
            .filter_map(|entry| Some((number(entry, 0)? as usize, number(entry, 4)?)))
            .collect();
        let mut samples = self.samples.iter_mut();
        for (index, &(first, each)) in stretches.iter().enumerate() {
            let end = stretches
                .get(index + 1)
                .map_or(chunks.len() + 1, |next| next.0);
            for chunk in first..end {
                let Some(&(mut at)) = chunks.get(chunk.wrapping_sub(1)) else {
                    break;
                };
                for sample in samples.by_ref().take(each as usize) {
                    sample.at = at;
                    at += sample.length as u64;
                }
            }
        }
        Some(())
    }

    /// What there is of this track in a fragment (`traf`). `at` is where its `moof` starts.
    fn add(&mut self, fragment: &[u8], start: u64, defaults: Defaults) -> Option<()> {
        const NOT_SYNC: u32 = 0x10000;
        let header = find(fragment, &[b"tfhd"])?;
        let flags = number(header, 0)? & 0xFF_FFFF;
        let mut at = 8;
        let mut take = |bit: u32, size: usize| {
            let place = (flags & bit != 0).then_some(at);
            at += if place.is_some() { size } else { 0 };
            place
        };
        let base = take(1, 8).and_then(|at| long(header, at)).unwrap_or(start);
        take(2, 4);
        let duration = take(8, 4).and_then(|at| number(header, at));
        let length = take(0x10, 4).and_then(|at| number(header, at));
        let usual = take(0x20, 4).and_then(|at| number(header, at));
        let (duration, length, usual) = (
            duration.unwrap_or(defaults.duration),
            length.unwrap_or(defaults.length),
            usual.unwrap_or(defaults.flags),
        );
        let last = self.samples.last();
        let mut time = last.map_or(0, |last| last.decoded + last.duration as i64);
        if let Some(start) = find(fragment, &[b"tfdt"]) {
            time = match start.first()? {
                1 => long(start, 4)? as i64,
                _ => number(start, 4)? as i64,
            };
        }
        let mut place = base;
        for (_, run) in boxes(fragment).filter(|(name, _)| *name == b"trun") {
            let flags = number(run, 0)? & 0xFF_FFFF;
            let count = number(run, 4)?;
            let mut at = 8;
            if flags & 1 != 0 {
                place = base.checked_add_signed(number(run, at)? as i32 as i64)?;
                at += 4;
            }
            let mut first = None;
            if flags & 4 != 0 {
                first = number(run, at);
                at += 4;
            }
            for _ in 0..count {
                let mut take = |bit: u32| {
                    let value = (flags & bit != 0).then(|| number(run, at))?;
                    at += 4;
                    value
                };
                let duration = take(0x100).unwrap_or(duration);
                let length = take(0x200).unwrap_or(length);
                let own = take(0x400);
                let shown = take(0x800).unwrap_or(0) as i32;
                let flags = first.take().or(own).unwrap_or(usual);
                if at > run.len() {
                    return None;
                }
                self.samples.push(Sample {
                    at: place,
                    length,
                    decoded: time,
                    shown,
                    duration,
                    is_key: flags & NOT_SYNC == 0,
                });
                place += length as u64;
                time += duration as i64;
            }
        }
        Some(())
    }
}

/// How the sound of a QuickTime is written, if it is not compressed: its name, whether the greatest
/// weight goes first and its bits.
fn plain_sound(name: &[u8; 4], bits: u32) -> Option<(Codec, bool, u32)> {
    Some(match name {
        b"sowt" => (Codec::Pcm, false, 16),
        b"twos" => (Codec::Pcm, true, bits),
        b"in24" => (Codec::Pcm, true, 24),
        b"in32" => (Codec::Pcm, true, 32),
        b"fl32" => (Codec::Float, true, 32),
        b"fl64" => (Codec::Float, true, 64),
        b"lpcm" => (Codec::Pcm, false, bits),
        b"ulaw" => (Codec::MuLaw, false, 8),
        b"alaw" => (Codec::ALaw, false, 8),
        _ => return None,
    })
}

/// The first description of `stsd`: which codec, what is in it and its configuration.
fn describe(table: &[u8], is_video: bool, trail: &mut Trail) -> Option<Owned> {
    let (name, body) = boxes(find(table, &[b"stsd"])?.get(8..)?).next()?;
    let mut info = Track {
        is_video,
        tag: u32::from_le_bytes(*name),
        ..Track::EMPTY
    };
    let mut config = Vec::new();
    if is_video {
        info.codec = video_codec(info.tag);
        (info.width, info.height) = (short(body, 24)? as u32, short(body, 26)? as u32);
        info.bits = short(body, 74)? as u32;
        let extra = body.get(78..)?;
        let part = |name| find(extra, &[name]);
        match info.codec {
            Codec::H264 => (config, trail.length_size) = bits::from_avcc(part(b"avcC")?)?,
            Codec::Hevc => (config, trail.length_size) = bits::from_hvcc(part(b"hvcC")?)?,
            Codec::Av1 => config = part(b"av1C").unwrap_or(&[]).to_vec(),
            Codec::Vp9 => config = part(b"vpcC").unwrap_or(&[]).to_vec(),
            // With the lines in its own order.
            Codec::Raw => info.codec = Codec::Unknown,
            _ => {}
        }
        // The colors, with the numbers of the standards. QuickTime does not say the range.
        if let Some(colors) = part(b"colr")
            && let Some(b"nclx" | b"nclc") = colors.first_chunk()
        {
            info.matrix = short(colors, 8)? as u32;
            info.is_full = colors.get(10).is_some_and(|flags| flags & 0x80 != 0);
        } else if info.codec == Codec::H264 {
            (info.matrix, info.is_full) = crate::video::h264_colors(&config);
        }
        return Some(Owned::new(info, config));
    }
    info.channels = short(body, 16)? as u32;
    info.bits = short(body, 18)? as u32;
    info.sample_rate = number(body, 24)? >> 16;
    let extra = match short(body, 8)? {
        1 => body.get(44..)?,
        2 => {
            info.sample_rate = f64::from_bits(long(body, 32)?) as u32;
            info.channels = number(body, 40)?;
            body.get(64..)?
        }
        _ => body.get(28..)?,
    };
    // QuickTime puts some inside another box.
    let part = |name| find(extra, &[name]).or_else(|| find(extra, &[b"wave", name]));
    if let Some((codec, is_swapped, bits)) = plain_sound(name, info.bits) {
        (info.codec, info.bits) = (codec, bits);
        info.block = info.channels * bits / 8;
        trail.swap = if is_swapped { bits as usize / 8 } else { 0 };
        return Some(Owned::new(info, config));
    }
    match name {
        b"mp4a" => (info.codec, config) = elementary(part(b"esds")?)?,
        b".mp3" => info.codec = Codec::Mp3,
        b"Opus" => {
            info.codec = Codec::Opus;
            config = opus_head(part(b"dOps")?)?;
            info.sample_rate = 48_000;
        }
        b"fLaC" => {
            info.codec = Codec::Flac;
            // After the version and the header of its first block.
            config = part(b"dfLa")?.get(8..42)?.to_vec();
        }
        b"alac" => {
            info.codec = Codec::Alac;
            config = part(b"alac")?.get(4..)?.to_vec();
        }
        _ => {
            // Some keep the number of `WAVEFORMATEX` in their name.
            if name.starts_with(b"ms") {
                info.codec = sound_codec(u16::from_be_bytes([name[2], name[3]]) as u32);
            }
        }
    }
    if info.codec == Codec::Aac
        && let Some((rate, channels)) = crate::sound::aac_shape(&config)
    {
        (info.sample_rate, info.channels) = (rate, channels);
    }
    if info.codec != Codec::Alac && info.codec != Codec::Flac {
        info.bits = 0;
    }
    Some(Owned::new(info, config))
}

/// The header of an Opus file from the box of an MP4, which has the same with the greatest weight
/// first.
fn opus_head(data: &[u8]) -> Option<Vec<u8>> {
    let mut head = b"OpusHead\x01".to_vec();
    head.push(*data.get(1)?);
    head.extend(short(data, 2)?.to_le_bytes());
    head.extend(number(data, 4)?.to_le_bytes());
    head.extend(short(data, 8)?.to_le_bytes());
    head.extend(data.get(10..)?);
    Some(head)
}

/// How much the matrix of a track turns it, in degrees to the right.
fn rotation(header: &[u8]) -> Option<u32> {
    const ONE: i32 = 1 << 16;
    let at = if *header.first()? == 1 { 52 } else { 40 };
    let part = |index: usize| number(header, at + index * 4).map(|part| part as i32);
    Some(match (part(0)?, part(1)?, part(3)?, part(4)?) {
        (0, ONE, m, 0) if m == -ONE => 90,
        (a, 0, 0, d) if a == -ONE && d == -ONE => 180,
        (0, b, ONE, 0) if b == -ONE => 270,
        _ => 0,
    })
}

fn read_track(data: &[u8], movie_scale: u64) -> Option<(Owned, Trail)> {
    let header = find(data, &[b"tkhd"])?;
    let id = number(header, if *header.first()? == 1 { 20 } else { 12 })?;
    let media = find(data, &[b"mdia"])?;
    let is_video = match find(media, &[b"hdlr"])?.get(8..12)? {
        b"vide" => true,
        b"soun" => false,
        _ => return None,
    };
    let times = find(media, &[b"mdhd"])?;
    let (scale, duration, language) = match times.first()? {
        1 => (number(times, 20)?, long(times, 24)?, short(times, 32)?),
        _ => (
            number(times, 12)?,
            number(times, 16)? as u64,
            short(times, 20)?,
        ),
    };
    let mut trail = Trail {
        id,
        scale: scale as u64,
        samples: Vec::new(),
        next: 0,
        offset: 0,
        length_size: 0,
        swap: 0,
    };
    // What the edit list says: a wait before starting, and where the first image is.
    for entry in find(data, &[b"edts", b"elst"])
        .into_iter()
        .flat_map(|list| {
            let size = if list.first() == Some(&1) { 20 } else { 12 };
            entries(list, size)
        })
    {
        let (length, start) = if entry.len() == 20 {
            (long(entry, 0)?, long(entry, 8)? as i64)
        } else {
            (number(entry, 0)? as u64, number(entry, 4)? as i32 as i64)
        };
        if start >= 0 {
            trail.offset += start;
            break;
        }
        trail.offset -= (length as u128 * scale as u128 / movie_scale.max(1) as u128) as i64;
    }
    let table = find(media, &[b"minf", b"stbl"])?;
    let mut track = describe(table, is_video, &mut trail)?;
    trail.list(table);
    track.info.rotation = if is_video { rotation(header)? } else { 0 };
    track.info.duration = trail.time(duration as i64);
    if language != 0 {
        let letter = |shift: u16| (language >> shift & 31) as u8 + 0x60;
        track.info.language = [letter(10), letter(5), letter(0), 0];
    }
    Some((track, trail))
}

impl Mp4 {
    pub fn open(mut file: File) -> Option<Self> {
        /// Nothing sensible has larger tables.
        const LARGEST: u64 = 1 << 30;
        let mut tracks = Vec::new();
        let mut trails: Vec<Trail> = Vec::new();
        let mut defaults = Vec::new();
        let mut at = 0;
        while let Some(header) = file.exact(at, 8) {
            let mut length = number(&header, 0)? as u64;
            let mut start = 8;
            match length {
                0 => length = file.length() - at,
                1 => (length, start) = (long(&file.exact(at + 8, 8)?, 0)?, 16),
                _ => {}
            }
            if length < start {
                break;
            }
            let name = &header[4..];
            if (name == b"moov" || name == b"moof") && length < LARGEST {
                let Some(data) = file.exact(at + start, (length - start) as usize) else {
                    break;
                };
                if name == b"moov" {
                    let movie = find(&data, &[b"mvhd"])?;
                    let place = if *movie.first()? == 1 { 20 } else { 12 };
                    let scale = number(movie, place)? as u64;
                    for (_, track) in boxes(&data).filter(|(name, _)| *name == b"trak") {
                        if let Some((track, trail)) = read_track(track, scale) {
                            tracks.push(track);
                            trails.push(trail);
                        }
                    }
                    let extends = find(&data, &[b"mvex"]).unwrap_or(&[]);
                    for (_, body) in boxes(extends).filter(|(name, _)| *name == b"trex") {
                        let usual = Defaults {
                            duration: number(body, 12)?,
                            length: number(body, 16)?,
                            flags: number(body, 20)?,
                        };
                        defaults.push((number(body, 4)?, usual));
                    }
                } else {
                    for (_, fragment) in boxes(&data).filter(|(name, _)| *name == b"traf") {
                        let id = number(find(fragment, &[b"tfhd"])?, 4)?;
                        let usual = defaults.iter().find(|usual| usual.0 == id);
                        let usual = usual.map_or(Defaults::default(), |usual| usual.1);
                        if let Some(trail) = trails.iter_mut().find(|trail| trail.id == id) {
                            trail.add(fragment, at, usual);
                        }
                    }
                }
            }
            at = at.checked_add(length)?;
        }
        for (track, trail) in tracks.iter_mut().zip(&trails) {
            let info: &mut Track = &mut track.info;
            let end = trail
                .samples
                .last()
                .map_or(0, |last| last.decoded + last.duration as i64);
            if info.duration == 0 {
                info.duration = trail.time(end);
            }
            if info.is_video && !trail.samples.is_empty() {
                let first = trail.samples[0].decoded;
                let count = trail.samples.len() as u64;
                info.rate = steady_rate(trail)
                    .unwrap_or_else(|| common_rate(trail.time(end - first) as f64 / count as f64));
            }
        }
        Some(Self {
            file,
            tracks,
            trails,
        })
    }

    fn piece(&mut self, track: usize) -> Option<Piece> {
        let trail = &mut self.trails[track];
        let sample = trail.samples.get(trail.next)?;
        let mut data = self.file.exact(sample.at, sample.length as usize)?;
        let (time, duration) = (trail.shown(sample), trail.time(sample.duration as i64));
        let is_key = sample.is_key;
        trail.next += 1;
        if trail.swap > 1 {
            data.chunks_exact_mut(trail.swap).for_each(<[u8]>::reverse);
        }
        if trail.length_size != 0 {
            data = bits::with_start_codes(&data, trail.length_size).unwrap_or_default();
        }
        Some(Piece {
            track,
            time,
            duration,
            is_key,
            data,
        })
    }

    /// The pieces of plain sound are of a single instant: they are given in larger ones.
    fn joined(&mut self, track: usize) -> Option<Piece> {
        const TOGETHER: i64 = SECOND / 20;
        let mut piece = self.piece(track)?;
        let codec = self.tracks[track].info.codec;
        if !matches!(
            codec,
            Codec::Pcm | Codec::Float | Codec::ALaw | Codec::MuLaw
        ) {
            return Some(piece);
        }
        let start = self.trails[track].next - 1;
        while self.trails[track].time((self.trails[track].next - start) as i64) < TOGETHER {
            let Some(next) = self.piece(track) else {
                break;
            };
            piece.data.extend(next.data);
        }
        let trail = &self.trails[track];
        piece.duration = trail.time((trail.next - start) as i64);
        Some(piece)
    }
}

/// How often the images come if they all last the same, which is more exact than dividing.
fn steady_rate(trail: &Trail) -> Option<[u32; 2]> {
    let each = trail.samples[0].duration;
    // The last one may be shorter.
    let mut body = trail.samples[..trail.samples.len() - 1].iter();
    (each != 0 && body.all(|sample| sample.duration == each))
        .then(|| rate_from(each as u64, trail.scale))
}

impl Container for Mp4 {
    fn tracks(&self) -> &[Owned] {
        &self.tracks
    }

    fn next(&mut self) -> Option<Piece> {
        let waiting = self.trails.iter().enumerate().filter_map(|(index, trail)| {
            let sample = trail.samples.get(trail.next)?;
            Some((trail.time(sample.decoded - trail.offset), index))
        });
        let (_, track) = waiting.min()?;
        self.joined(track)
    }

    fn next_of(&mut self, track: usize) -> Option<Option<Piece>> {
        Some(self.joined(track))
    }

    fn seek(&mut self, time: i64) -> bool {
        let guide = guide(&self.tracks);
        let time = time - lead(self.tracks[guide].info.codec);
        let trail = &mut self.trails[guide];
        let samples = trail.samples.iter().enumerate();
        let mut keys = samples.filter(|(_, sample)| sample.is_key);
        let first = keys.next().map_or(0, |(index, _)| index);
        let found = keys
            .take_while(|(_, sample)| trail.shown(sample) <= time)
            .last();
        let index = found.map_or(first, |(index, _)| index);
        trail.next = index;
        let start = trail
            .samples
            .get(index)
            .map_or(0, |sample| trail.shown(sample));
        // The others start where that image is.
        for (index, trail) in self.trails.iter_mut().enumerate() {
            if index != guide {
                let samples = &trail.samples;
                let start = start - lead(self.tracks[index].info.codec);
                let before = samples.partition_point(|sample| trail.shown(sample) <= start);
                trail.next = before.saturating_sub(1);
            }
        }
        true
    }
}
