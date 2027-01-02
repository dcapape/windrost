//! Damaged volumes, also by someone who puts the checksums right afterwards: they may give errors or
//! something strange, but never a panic nor something that does not end.

mod common;

use common::{Memory, compare, expected, read_all};
use cow::hash::crc32c;
use cow::{Volume, unpack, zfs};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Each volume, which Linux has made, and what Linux sees in it. `tests/images/make.sh` makes them.
const IMAGES: [(&str, &[u8], &str); 2] = [
    (
        "Btrfs",
        include_bytes!("images/btrfs.gz"),
        include_str!("images/btrfs.txt"),
    ),
    (
        "ZFS",
        include_bytes!("images/zfs.gz"),
        include_str!("images/zfs.txt"),
    ),
];

/// A list of the sectors that are not zeros: the number of each one and what it has.
fn open(packed: &[u8]) -> Memory {
    const HEAD: usize = 10;
    let (start, end) = packed.split_at(packed.len() - 8);
    let size = u32::from_le_bytes(end[4..].try_into().unwrap()) as usize;
    let data = unpack::inflate(&start[HEAD..], size).unwrap();
    assert_eq!(data.len(), size);
    let (size, sectors) = data.split_first_chunk().unwrap();
    let sectors = sectors.as_chunks::<{ 8 + 512 }>().0.iter().map(|sector| {
        let (number, data) = sector.split_first_chunk().unwrap();
        (u64::from_le_bytes(*number), data.try_into().unwrap())
    });
    Memory {
        size: u64::from_le_bytes(*size),
        sectors: sectors.collect(),
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % most
    }
}

#[test]
fn whole() {
    for (name, packed, text) in IMAGES {
        let mut volume = Volume::open(open(packed)).unwrap();
        println!("{name}: {:?}", volume.about());
        compare(&read_all(&mut volume).unwrap(), &expected(text));
    }
}

/// Saved without checksums: nothing can tell that its contents are damaged, and only its length is known.
const NO_SUMS: &str = "no sums/file";

/// Whatever is read without an error has to be what there was.
#[test]
fn never_wrong() {
    for (name, packed, text) in IMAGES {
        let image = open(packed);
        let expected = expected(text);
        let places: Vec<u64> = image.sectors.keys().copied().collect();
        let mut random = Random(99);
        let mut errors = 0;
        for _ in 0..150 {
            let mut image = image.clone();
            for _ in 0..3 {
                let place = places[random.below(places.len())];
                let sector = image.sectors.get_mut(&place).unwrap();
                sector[random.below(512)] ^= 1 << random.below(8);
            }
            match Volume::open(image).and_then(|mut volume| read_all(&mut volume)) {
                Ok(mut found) => {
                    if let (Some(file), Some(right)) =
                        (found.get_mut(NO_SUMS), expected.get(NO_SUMS))
                    {
                        let length = |about: &str| about.split(' ').next().map(str::to_owned);
                        assert_eq!(length(&file.1), length(&right.1));
                        file.1.clone_from(&right.1);
                    }
                    compare(&found, &expected);
                }
                Err(_) => errors += 1,
            }
        }
        println!("{name}: {errors} errors");
        assert!(errors > 0);
    }
}

fn no_panic(name: &str, round: usize, action: impl FnOnce()) {
    let result = catch_unwind(AssertUnwindSafe(action));
    assert!(result.is_ok(), "{name}: panic in round {round}");
}

/// The blocks of Btrfs, with their checksums put right.
#[test]
fn forged_btrfs() {
    const NODE: u64 = 16384 / 512;
    let image = open(IMAGES[0].1);
    let block = |image: &Memory, place: u64, count: u64| -> Vec<u8> {
        let sectors = (place..place + count).map(|at| image.sectors.get(&at).unwrap_or(&[0; 512]));
        sectors.flatten().copied().collect()
    };
    let id = block(&image, 128, 1)[32..48].to_vec();
    // The superblock, and whatever begins as a block of a tree.
    let mut blocks = vec![(128, 8)];
    let starts = image.sectors.iter().filter(|(_, data)| data[32..48] == id);
    let starts = starts.filter(|&(&at, _)| at % 8 == 0 && at > 136);
    blocks.extend(starts.map(|(&at, _)| (at, NODE)));
    assert!(blocks.len() > 8);
    let mut random = Random(5);
    for round in 0..1500 {
        let mut image = image.clone();
        for _ in 0..1 + random.below(3) {
            let (place, count) = blocks[random.below(blocks.len())];
            let mut data = block(&image, place, count);
            let most = if random.below(2) == 0 {
                400
            } else {
                data.len()
            };
            for _ in 0..1 + random.below(4) {
                let at = 48 + random.below(most - 48);
                data[at] = match random.below(3) {
                    0 => 0xFF,
                    1 => 0,
                    _ => random.below(256) as u8,
                };
            }
            let sum = crc32c(&data[32..]).to_le_bytes();
            data[..4].copy_from_slice(&sum);
            for (at, sector) in (place..).zip(data.as_chunks::<512>().0) {
                image.sectors.insert(at, *sector);
            }
        }
        no_panic("Btrfs", round, || {
            _ = Volume::open(image).and_then(|mut volume| read_all(&mut volume));
        });
    }
}

/// Those of ZFS, without looking at the checksums.
#[test]
fn forged_zfs() {
    let image = open(IMAGES[1].1);
    let places: Vec<u64> = image.sectors.keys().copied().collect();
    let places: Vec<u64> = places.into_iter().filter(|&at| at > 8192).collect();
    let mut random = Random(6);
    for round in 0..1500 {
        let mut image = image.clone();
        for _ in 0..1 + random.below(6) {
            let place = places[random.below(places.len())];
            let sector = image.sectors.get_mut(&place).unwrap();
            sector[random.below(512)] = match random.below(3) {
                0 => 0xFF,
                1 => 0,
                _ => random.below(256) as u8,
            };
        }
        no_panic("ZFS", round, || {
            if let Ok(volume) = zfs::Volume::open_with(image, true) {
                _ = read_all(&mut Volume::Zfs(volume));
            }
        });
    }
}

#[test]
fn forged_data() {
    type Unpack = fn(&[u8], usize) -> Option<Vec<u8>>;
    let all: [(&str, Unpack); 7] = [
        ("zlib", unpack::zlib),
        ("inflate", unpack::inflate),
        ("lz4", unpack::lz4),
        ("lzo", unpack::lzo),
        ("lzjb", unpack::lzjb),
        ("zle", unpack::zle),
        ("zstd", unpack::zstd),
    ];
    let mut random = Random(7);
    let packed = include_bytes!("images/text.zst");
    for round in 0..20_000 {
        let size = random.below(300);
        let noise: Vec<u8> = (0..size).map(|_| random.below(256) as u8).collect();
        for (name, unpack) in all {
            no_panic(name, round, || {
                let out = unpack(&noise, 5000);
                assert!(out.is_none_or(|out| out.len() <= 5000));
            });
        }
        let mut data = packed.to_vec();
        let at = random.below(data.len());
        data[at] = random.below(256) as u8;
        no_panic("zstd", round, || _ = unpack::zstd(&data, 200_000));
    }
}
