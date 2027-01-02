//! What a disk says of the pool it is of: its four labels, each one with the configuration and with the
//! last uberblocks, which are where everything starts.

use super::pointer::{POINTER, Pointer};
use crate::bytes::u64_at;
use crate::{Error, Result, Source, hash};
use alloc::string::String;
use alloc::vec::Vec;
use core::convert::Infallible;

const LABEL: u64 = 256 << 10;
const CONFIGURATION: usize = 16 << 10;
const CONFIGURATION_SIZE: usize = 112 << 10;
const RING: usize = 128 << 10;
/// What is in the disk after the two first labels starts here, and the pointers count from it.
pub const START: u64 = 4 << 20;

const UBERBLOCK: u64 = 0x00BA_B10C;
const SUM_MAGIC: u64 = 0x0210_DA7A_B10C_7A11;
/// The magic number and the checksum, at the end.
const SUM: usize = 40;

/// What changes how it is read and is known. Of those that only some datasets use, those that are not
/// known how to read fail on their own.
const KNOWN: &[&str] = &[
    "com.datto:encryption",
    "com.delphix:embedded_data",
    "com.delphix:extensible_dataset",
    "com.delphix:head_errlog",
    "com.delphix:hole_birth",
    "com.delphix:redacted_datasets",
    "com.delphix:redaction_bookmarks",
    "com.delphix:redaction_list_spill",
    "com.joyent:multi_vdev_crash_dump",
    "com.klarasystems:large_microzap",
    "com.klarasystems:vdev_zaps_v2",
    "org.freebsd:zstd_compress",
    "org.illumos:edonr",
    "org.illumos:lz4_compress",
    "org.illumos:sha512",
    "org.illumos:skein",
    "org.open-zfs:large_blocks",
    "org.openzfs:blake3",
    "org.zfsonlinux:large_dnode",
    "org.zfsonlinux:longname",
    "com.klarasystems:longname",
];

pub struct Label {
    pub name: String,
    pub id: u64,
    /// What can be used of the disk, in bytes.
    pub size: u64,
    /// Which of the devices of the pool it is.
    pub device: u64,
    /// The latest ones first.
    pub starts: Vec<Start>,
}

/// A state of the whole pool.
pub struct Start {
    pub change: u64,
    pub root: Pointer,
}

/// Whether what ends with its checksum is right. `seed` takes the place of the checksum meanwhile.
pub fn is_sealed(data: &[u8], seed: [u64; 4]) -> bool {
    let Some(at) = data.len().checked_sub(SUM) else {
        return false;
    };
    let mut copy = data.to_vec();
    let sum: Vec<u64> = (0..4).map(|word| u64_at(data, at + 8 + word * 8)).collect();
    for (word, seed) in copy[at + 8..].as_chunks_mut::<8>().0.iter_mut().zip(seed) {
        *word = seed.to_le_bytes();
    }
    u64_at(data, at) == SUM_MAGIC && sum == words(&hash::sha256(&copy))
}

/// The numbers that ZFS makes out of a digest.
pub fn words(digest: &[u8; 32]) -> [u64; 4] {
    let mut words = [0; 4];
    for (word, bytes) in words.iter_mut().zip(digest.as_chunks().0) {
        *word = u64::from_be_bytes(*bytes);
    }
    words
}

fn places(size: u64) -> [u64; 4] {
    let end = size / LABEL * LABEL;
    [
        0,
        LABEL,
        end.saturating_sub(2 * LABEL),
        end.saturating_sub(LABEL),
    ]
}

pub fn is_there<S: Source>(source: &mut S) -> Result<bool, S::Error> {
    if source.size() < START + 2 * LABEL {
        return Ok(false);
    }
    // The configuration ends with the same number whatever it has.
    let mut end = [0; crate::SECTOR];
    for place in places(source.size()) {
        let at = place + (CONFIGURATION + CONFIGURATION_SIZE - end.len()) as u64;
        source.read(at, &mut end).map_err(Error::Disk)?;
        if u64_at(&end, end.len() - SUM) == SUM_MAGIC {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The best of the labels, with the states of all of them.
pub fn read<S: Source>(source: &mut S) -> Result<Label, S::Error> {
    let mut best: Option<(u64, Label)> = None;
    let mut starts = Vec::new();
    let mut problem = Error::Damaged;
    for place in places(source.size()) {
        let mut data = alloc::vec![0; LABEL as usize];
        source.read(place, &mut data).map_err(Error::Disk)?;
        let configuration = &data[CONFIGURATION..RING];
        let seed = [place + CONFIGURATION as u64, 0, 0, 0];
        if !is_sealed(configuration, seed) {
            continue;
        }
        match configure(configuration) {
            Ok((change, shift, label)) => {
                starts.extend(
                    states(&data[RING..], place + RING as u64, shift)
                        .map(|(time, start)| (label.id, time, start)),
                );
                if best.as_ref().is_none_or(|&(other, _)| other < change) {
                    best = Some((change, label));
                }
            }
            Err(error) => problem = error,
        }
    }
    let Some((_, mut label)) = best else {
        return Err(match problem {
            Error::Unknown => Error::Unknown,
            Error::Elsewhere => Error::Elsewhere,
            Error::Missing => Error::Missing,
            _ => Error::Damaged,
        });
    };
    starts.retain(|&(id, ..)| id == label.id);
    starts.sort_by_key(|(_, time, start)| core::cmp::Reverse((start.change, *time)));
    starts.dedup_by_key(|(_, _, start)| start.change);
    label.starts = starts.into_iter().map(|(.., start)| start).collect();
    label.size = label.size.min(source.size());
    Ok(label)
}

/// The states that a ring has, with their times.
fn states(ring: &[u8], place: u64, shift: u32) -> impl Iterator<Item = (u64, Start)> {
    const ROOT: usize = 40;
    let size = 1_usize << shift.clamp(10, 13);
    let slots = ring.chunks_exact(size).enumerate();
    slots.filter_map(move |(at, slot)| {
        let seed = [place + (at * size) as u64, 0, 0, 0];
        let is_right = u64_at(slot, 0) == UBERBLOCK && is_sealed(slot, seed);
        is_right.then(|| {
            let root = Pointer::read(slot[ROOT..][..POINTER].try_into().expect("its size"));
            let change = u64_at(slot, 16);
            (u64_at(slot, 32), Start { change, root })
        })
    })
}

/// What a configuration says: its change, the size of the blocks of the disk and the pool.
fn configure(data: &[u8]) -> Result<(u64, u32, Label), Infallible> {
    const XDR: u8 = 1;
    /// The states of a pool that can be opened: in use, and given up to be taken to another system.
    const USABLE: [u64; 2] = [0, 1];
    if data[0] != XDR {
        return Err(Error::Unknown);
    }
    let all = List(&data[4..]);
    if !USABLE.contains(&all.number("state").ok_or(Error::Damaged)?) {
        // It has been destroyed, or it is a spare one.
        return Err(Error::Missing);
    }
    // Before the features, the versions went up to 28.
    if !matches!(all.number("version"), Some(1..=28 | 5000)) {
        return Err(Error::Unknown);
    }
    if let Some(features) = all.list("features_for_read")
        && !features.names().all(|name| KNOWN.contains(&name))
    {
        return Err(Error::Unknown);
    }
    let tree = all.list("vdev_tree").ok_or(Error::Damaged)?;
    match tree.text("type").ok_or(Error::Damaged)? {
        "disk" | "file" | "mirror" | "replacing" | "spare" => {}
        _ => return Err(Error::Elsewhere),
    }
    if all.number("vdev_children").unwrap_or(1) != 1 {
        return Err(Error::Elsewhere);
    }
    let shift = tree
        .number("ashift")
        .filter(|shift| (9..=16).contains(shift));
    let label = Label {
        name: all.text("name").ok_or(Error::Damaged)?.into(),
        id: all.number("pool_guid").ok_or(Error::Damaged)?,
        size: tree.number("asize").unwrap_or(u64::MAX),
        device: tree.number("id").unwrap_or(0),
        starts: Vec::new(),
    };
    let change = all.number("txg").unwrap_or(0);
    Ok((change, shift.ok_or(Error::Damaged)? as u32, label))
}

/// A list of names and values, as XDR has it: in the order of the networks, and by fours.
#[derive(Clone, Copy)]
struct List<'a>(&'a [u8]);

/// One of its values: its kind and what it has.
type Value<'a> = (u32, &'a [u8]);

impl<'a> List<'a> {
    fn pairs(self) -> impl Iterator<Item = (&'a str, Value<'a>)> {
        const HEAD: usize = 8;
        let mut rest = self.0.get(HEAD..).unwrap_or_default();
        core::iter::from_fn(move || {
            let size = number(rest, 0)? as usize;
            // A size of zero is the end.
            let pair = rest.get(..size).filter(|pair| pair.len() > HEAD)?;
            rest = &rest[size..];
            let length = number(pair, 8)? as usize;
            let name = str::from_utf8(pair.get(12..)?.get(..length)?).ok()?;
            let at = 12 + length.next_multiple_of(4);
            Some((name, (number(pair, at)?, pair.get(at + 8..)?)))
        })
    }

    fn names(self) -> impl Iterator<Item = &'a str> {
        self.pairs().map(|(name, _)| name)
    }

    fn get(self, name: &str, kind: u32) -> Option<&'a [u8]> {
        let mut pairs = self.pairs();
        let (_, value) = pairs.find(|&(one, (other, _))| one == name && other == kind)?;
        Some(value.1)
    }

    fn number(self, name: &str) -> Option<u64> {
        const KIND: u32 = 8;
        let bytes = self.get(name, KIND)?.first_chunk()?;
        Some(u64::from_be_bytes(*bytes))
    }

    fn text(self, name: &str) -> Option<&'a str> {
        const KIND: u32 = 9;
        let value = self.get(name, KIND)?;
        let text = value.get(4..)?.get(..number(value, 0)? as usize)?;
        str::from_utf8(text).ok()
    }

    fn list(self, name: &str) -> Option<Self> {
        const KIND: u32 = 19;
        self.get(name, KIND).map(Self)
    }
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..)?
        .first_chunk()
        .map(|&bytes| u32::from_be_bytes(bytes))
}
