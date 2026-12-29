//! What has to be known of the compressed data without decoding it: where each piece of H.264 and
//! H.265 starts, and which images are complete.

use crate::shared::Codec;

const START: [u8; 4] = [0, 0, 0, 1];

/// From pieces with their length in front, as in MP4 and Matroska, to pieces with a start code.
/// `None` if the lengths do not match.
pub fn with_start_codes(data: &[u8], length_size: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut rest = data;
    while rest.len() > length_size {
        let (length, after) = rest.split_at(length_size);
        let length = length.iter().fold(0, |sum, &byte| sum << 8 | byte as usize);
        let piece = after.get(..length)?;
        out.extend(START);
        out.extend(piece);
        rest = &after[length..];
    }
    Some(out)
}

/// The `SPS` and `PPS` of an `avcC` box, and how many bytes the lengths take.
pub fn from_avcc(config: &[u8]) -> Option<(Vec<u8>, usize)> {
    let length_size = (config.get(4)? & 3) as usize + 1;
    let mut out = Vec::new();
    let mut at = 6;
    let mut take = |at: &mut usize, count: usize| {
        for _ in 0..count {
            let length = u16::from_be_bytes(config.get(*at..*at + 2)?.try_into().ok()?) as usize;
            out.extend(START);
            out.extend(config.get(*at + 2..*at + 2 + length)?);
            *at += 2 + length;
        }
        Some(())
    };
    take(&mut at, (config.get(5)? & 31) as usize)?;
    let count = *config.get(at)? as usize;
    at += 1;
    take(&mut at, count)?;
    Some((out, length_size))
}

/// The same of an `hvcC` box.
pub fn from_hvcc(config: &[u8]) -> Option<(Vec<u8>, usize)> {
    let length_size = (config.get(21)? & 3) as usize + 1;
    let mut out = Vec::new();
    let mut at = 23;
    for _ in 0..*config.get(22)? {
        let count = u16::from_be_bytes(config.get(at + 1..at + 3)?.try_into().ok()?);
        at += 3;
        for _ in 0..count {
            let length = u16::from_be_bytes(config.get(at..at + 2)?.try_into().ok()?) as usize;
            out.extend(START);
            out.extend(config.get(at + 2..at + 2 + length)?);
            at += 2 + length;
        }
    }
    Some((out, length_size))
}

/// The first byte of each piece with a start code.
pub fn headers(data: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let starts = data.windows(4).filter(|part| part[..3] == [0, 0, 1]);
    starts.map(|part| part[3])
}

/// The kinds of H.265 pictures that start again: `BLA`, `IDR` and `CRA`.
pub fn hevc_starts(header: u8) -> bool {
    (16..=21).contains(&(header >> 1 & 63))
}

/// The pictures that follow one of those and need others from before (`RASL`).
pub fn hevc_leads(header: u8) -> bool {
    matches!(header >> 1 & 63, 8 | 9)
}

/// Can the decoding start here?
pub fn is_key(codec: Codec, data: &[u8]) -> bool {
    let first = data.first().copied().unwrap_or(0);
    match codec {
        Codec::H264 => headers(data).any(|header| header & 31 == 5),
        Codec::Hevc => headers(data).any(hevc_starts),
        Codec::Vp8 => first & 1 == 0,
        // The mark, the profile, `show_existing_frame` and `frame_type`.
        Codec::Vp9 => {
            let is_last_profile = first & 0x30 == 0x30;
            let shift = if is_last_profile { 1 } else { 2 };
            first >> 6 == 2 && first >> (shift + 1) & 1 == 0 && first >> shift & 1 == 0
        }
        // A sequence header goes before each complete image.
        Codec::Av1 => obus(data).any(|(kind, _)| kind == 1),
        _ => true,
    }
}

/// The parts of an AV1 packet: which one, and what is in it.
fn obus(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let header = *rest.first()?;
        let mut at = 1 + (header >> 2 & 1) as usize;
        let length = if header & 2 != 0 {
            let mut length = 0;
            for index in 0..8 {
                let byte = *rest.get(at)?;
                at += 1;
                length |= ((byte & 127) as usize) << (7 * index);
                if byte & 128 == 0 {
                    break;
                }
            }
            length
        } else {
            rest.len().checked_sub(at)?
        };
        let body = rest.get(at..at.checked_add(length)?)?;
        rest = &rest[at + length..];
        Some((header >> 3 & 15, body))
    })
}
