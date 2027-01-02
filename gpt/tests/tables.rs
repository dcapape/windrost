//! Tables that are right, and above all those that are not.

use gpt::{
    ALIGNMENT, Blocks, Error, Guid, Health, Partition, SECTOR, Table, erase, mbr, read, write,
};

const SECTORS: usize = 8 * 2048;
const LAST: usize = SECTORS - 1;
const LIST: usize = 32;

#[derive(Clone)]
struct Memory {
    data: Vec<u8>,
    /// How many more writes work before the power is cut.
    left: usize,
    /// Each write, by its first sector and how many.
    written: Vec<(u64, usize)>,
    /// A sector that cannot be read.
    broken: Option<u64>,
}

#[derive(Debug, PartialEq, Clone, Copy)]
struct Broken;

impl Blocks for Memory {
    type Error = Broken;
    fn sectors(&self) -> u64 {
        (self.data.len() / SECTOR) as u64
    }
    fn read(&mut self, sector: u64, data: &mut [u8]) -> Result<(), Broken> {
        assert_eq!(data.len() % SECTOR, 0);
        let count = (data.len() / SECTOR) as u64;
        if self
            .broken
            .is_some_and(|one| (sector..sector + count).contains(&one))
        {
            return Err(Broken);
        }
        let at = sector as usize * SECTOR;
        data.copy_from_slice(self.data.get(at..at + data.len()).ok_or(Broken)?);
        Ok(())
    }
    fn write(&mut self, sector: u64, data: &[u8]) -> Result<(), Broken> {
        // Sector by sector: the power can be cut between any two.
        for (number, one) in (sector as usize..).zip(data.chunks(SECTOR)) {
            self.left = self.left.checked_sub(1).ok_or(Broken)?;
            self.data[number * SECTOR..][..SECTOR].copy_from_slice(one);
        }
        self.written.push((sector, data.len() / SECTOR));
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Broken> {
        Ok(())
    }
}

fn blank() -> Memory {
    Memory {
        data: vec![0; SECTORS * SECTOR],
        left: usize::MAX,
        written: Vec::new(),
        broken: None,
    }
}

fn id(number: u8) -> Guid {
    Guid::random([number; 16])
}

fn partition(number: u8, first: u64, last: u64) -> Partition {
    Partition {
        kind: Guid::BASIC_DATA,
        id: id(number),
        first,
        last,
        attributes: 0,
        name: format!("Partición {number}"),
    }
}

fn table() -> Table {
    let mut table = Table::new(id(1), SECTORS as u64).unwrap();
    table.add(partition(2, 2048, 4095)).unwrap();
    table.add(partition(3, 4096, 10_000)).unwrap();
    table
}

fn disk() -> Memory {
    let mut disk = blank();
    write(&mut disk, &table()).unwrap();
    disk
}

/// Calculated apart, with the definition of the specification.
fn crc(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                crc >> 1 ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Changes something of a header and puts its checksum right, as a program that is wrong would do.
fn forge(disk: &mut Memory, sector: usize, at: usize, value: &[u8]) {
    let header = &mut disk.data[sector * SECTOR..][..SECTOR];
    header[at..at + value.len()].copy_from_slice(value);
    header[16..20].fill(0);
    let sum = crc(&header[..92]);
    header[16..20].copy_from_slice(&sum.to_le_bytes());
}

/// The same with an entry of the first list.
fn forge_entry(disk: &mut Memory, entry: usize, at: usize, value: &[u8]) {
    for (header, list) in [(1, 2), (LAST, LAST - LIST)] {
        let place = list * SECTOR + entry * 128 + at;
        disk.data[place..place + value.len()].copy_from_slice(value);
        let sum = crc(&disk.data[list * SECTOR..][..LIST * SECTOR]);
        forge(disk, header, 88, &sum.to_le_bytes());
    }
}

#[test]
fn the_checksum_is_the_usual_one() {
    assert_eq!(crc(b"123456789"), 0xCBF4_3926);
    let disk = disk();
    let mut header = disk.data[SECTOR..][..92].to_vec();
    let sum = u32::from_le_bytes(header[16..20].try_into().unwrap());
    header[16..20].fill(0);
    assert_eq!(crc(&header), sum);
}

#[test]
fn guids_are_written_as_everyone_does() {
    let text = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
    assert_eq!(Guid::EFI.to_string(), text);
    assert_eq!(Guid::parse(&text.to_uppercase()), Some(Guid::EFI));
    let bytes = [
        0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
    ];
    assert_eq!(Guid::EFI.0, bytes);
    for wrong in [
        "",
        "c12a7328",
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93",
        "c12a7328-f81f-11d2-ba4b+00a0c93ec93b",
        "g12a7328-f81f-11d2-ba4b-00a0c93ec93b",
        "ñ12a7328-f81f-11d2-ba4b-00a0c93ec93",
    ] {
        assert_eq!(Guid::parse(wrong), None, "{wrong}");
    }
}

#[test]
fn what_is_written_is_read() {
    let mut disk = disk();
    assert_eq!(read(&mut disk), Ok((table(), Health::Whole)));
    let (first, _) = disk.data.split_at(SECTOR);
    let first: &[u8; SECTOR] = first.try_into().unwrap();
    assert!(mbr::is_protective(first));
    assert_eq!(mbr::partitions(first)[0].sectors as usize, SECTORS - 1);
    // Nothing between the two copies.
    let inside = &disk.data[(2 + LIST) * SECTOR..(LAST - LIST) * SECTOR];
    assert!(inside.iter().all(|&byte| byte == 0));
}

#[test]
fn one_copy_is_enough() {
    for (at, health) in [
        (1, Health::NoPrimary),
        (2, Health::NoPrimary),
        (LAST, Health::NoBackup),
        (LAST - LIST, Health::NoBackup),
    ] {
        for byte in [0, 20, 24, 40, 60, 90] {
            let mut disk = disk();
            disk.data[at * SECTOR + byte] ^= 1;
            assert_eq!(read(&mut disk), Ok((table(), health)), "{at} {byte}");
            // Writing it again repairs it.
            write(&mut disk, &table()).unwrap();
            assert_eq!(read(&mut disk), Ok((table(), Health::Whole)));
        }
        let mut disk = disk();
        disk.broken = Some(at as u64);
        assert_eq!(read(&mut disk), Ok((table(), health)));
    }
}

#[test]
fn without_either_it_is_damaged_and_nothing_is_written() {
    let mut disk = disk();
    disk.data[SECTOR + 30] ^= 1;
    disk.data[LAST * SECTOR + 30] ^= 1;
    disk.written.clear();
    assert_eq!(read(&mut disk), Err(Error::Damaged));
    assert!(disk.written.is_empty());

    disk.broken = Some(1);
    assert_eq!(read(&mut disk), Err(Error::Disk(Broken)));
}

#[test]
fn tables_of_other_kinds() {
    assert_eq!(read(&mut blank()), Err(Error::Missing));
    // Without the sector that protects it, it is not said that there is nothing.
    let mut one = disk();
    one.data[..SECTOR].fill(0);
    assert_eq!(read(&mut one), Err(Error::Damaged));
    // With an old table on top, that is the one that counts.
    one.data[446 + 4] = 7;
    one.data[510..512].copy_from_slice(&[0x55, 0xAA]);
    assert_eq!(read(&mut one), Err(Error::Missing));
    let mut none = blank();
    none.data.clear();
    assert_eq!(read(&mut none), Err(Error::Missing));
}

#[test]
fn what_makes_no_sense_is_not_believed_even_if_its_checksum_is_right() {
    let big = u64::MAX.to_le_bytes();
    let number = |value: u64| value.to_le_bytes();
    for (at, value) in [
        (8, &2_u32.to_le_bytes()[..]), // revision
        (12, &91_u32.to_le_bytes()),   // size of the header
        (12, &513_u32.to_le_bytes()),
        (12, &u32::MAX.to_le_bytes()),
        (24, &number(7)), // its own place
        (40, &number(5)), // usable, over the list
        (40, &big),
        (48, &number(3)),
        (48, &number(SECTORS as u64)),
        (48, &big),
        (72, &number(0)), // the list
        (72, &number(1)),
        (72, &number(5000)),
        (72, &number(SECTORS as u64 - 3)),
        (72, &big),
        (80, &0_u32.to_le_bytes()), // how many
        (80, &u32::MAX.to_le_bytes()),
        (84, &0_u32.to_le_bytes()), // the size of each one
        (84, &64_u32.to_le_bytes()),
        (84, &u32::MAX.to_le_bytes()),
    ] {
        let mut disk = disk();
        for header in [1, LAST] {
            forge(&mut disk, header, at, value);
        }
        assert_eq!(read(&mut disk), Err(Error::Damaged), "{at} {value:?}");
    }
    for (entry, at, value) in [
        (0, 32, number(1)),              // over the table
        (0, 32, number(4096)),           // it ends before it starts
        (0, 40, number(4096)),           // over the next one
        (1, 32, number(4000)),           // over the previous one
        (1, 40, number(SECTORS as u64)), // outside
        (1, 40, big),
    ] {
        let mut disk = disk();
        forge_entry(&mut disk, entry, at, &value);
        assert_eq!(read(&mut disk), Err(Error::Damaged), "{entry} {at}");
    }
    // Two with the same identifier: the one of `C:` could be any of them.
    let mut disk = disk();
    forge_entry(&mut disk, 1, 16, &id(2).0);
    assert_eq!(read(&mut disk), Err(Error::Damaged));
}

#[test]
fn damage_anywhere_never_gives_another_table() {
    const PLACES: [usize; 5] = [0, 1, 2, LAST, LAST - LIST];
    let mut seed = 0x1234_5678_9ABC_DEF0_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let whole = disk();
    let mut disk = whole.clone();
    for _ in 0..4000 {
        for sector in PLACES {
            let place = sector * SECTOR..(sector + 1) * SECTOR;
            disk.data[place.clone()].copy_from_slice(&whole.data[place]);
        }
        for _ in 0..1 + random(6) {
            // In the first sector, the headers or the lists.
            let sector = PLACES[random(PLACES.len())];
            let at = sector * SECTOR + random(SECTOR);
            disk.data[at] = random(256) as u8;
        }
        match read(&mut disk) {
            Ok((found, _)) => assert_eq!(found, table()),
            Err(error) => assert!(matches!(error, Error::Damaged | Error::Missing)),
        }
    }
}

#[test]
fn a_cut_leaves_the_old_table_or_the_new_one() {
    let mut new = table();
    new.remove(2).unwrap();
    new.add(partition(9, 12_288, 13_000)).unwrap();
    for health in [Health::Whole, Health::NoPrimary, Health::NoBackup] {
        let mut start = disk();
        match health {
            Health::NoPrimary => start.data[SECTOR + 20] ^= 1,
            Health::NoBackup => start.data[LAST * SECTOR + 20] ^= 1,
            _ => {}
        }
        for left in 0..2 * (LIST + 1) {
            let mut disk = start.clone();
            disk.left = left;
            assert!(write(&mut disk, &new).is_err());
            let (found, _) = read(&mut disk).unwrap_or_else(|e| panic!("{health:?} {left} {e:?}"));
            assert!(found == table() || found == new, "{health:?} {left}");
            // And it can be done again.
            disk.left = usize::MAX;
            write(&mut disk, &new).unwrap();
            assert_eq!(read(&mut disk), Ok((new.clone(), Health::Whole)));
        }
    }
}

#[test]
fn a_new_table_appears_all_at_once() {
    for left in 0..=2 * (LIST + 1) {
        let mut disk = blank();
        disk.left = left;
        assert!(write(&mut disk, &table()).is_err());
        assert!(read(&mut disk).is_err(), "{left}");
    }
}

#[test]
fn erasing_leaves_neither_copy() {
    let mut disk = disk();
    let mark = [7; SECTOR];
    disk.written.clear();
    erase(&mut disk, &mark).unwrap();
    assert_eq!(disk.written[0], (0, 1));
    assert_eq!(disk.data[..SECTOR], mark);
    assert!(disk.data[SECTOR..].iter().all(|&byte| byte == 0));
    assert_eq!(read(&mut disk), Err(Error::Missing));
}

#[test]
fn only_what_fits_is_added_or_written() {
    let mut table = table();
    for (first, last) in [
        (33, 40),
        (3000, 3001),
        (1, SECTORS as u64),
        (13_000, SECTORS as u64 - 33),
        (13_001, 13_000),
    ] {
        assert_eq!(table.add(partition(9, first, last)), None, "{first}");
    }
    assert_eq!(table.add(partition(2, 13_000, 13_001)), None);
    assert_eq!(
        table.add(partition(9, 13_000, SECTORS as u64 - 34)),
        Some(3)
    );
    let mut long = partition(10, 12_000, 12_001);
    long.name = "a".repeat(37);
    assert_eq!(table.add(long), None);

    // That table is of a larger disk.
    let large = Table::new(id(1), 2 * SECTORS as u64).unwrap();
    let mut disk = disk();
    disk.written.clear();
    assert_eq!(write(&mut disk, &large), Err(Error::Invalid));
    assert!(disk.written.is_empty());
    assert!(Table::new(id(1), 67).is_none());
    assert!(Table::new(id(1), 68).is_some());
}

#[test]
fn free_places_are_whole_megabytes() {
    let end = (SECTORS as u64 - 33) / ALIGNMENT * ALIGNMENT - 1;
    let empty = Table::new(id(1), SECTORS as u64).unwrap();
    assert_eq!(empty.free(), [2048..=end]);
    assert_eq!(table().free(), [10_240..=end]);
    let mut table = table();
    table.remove(1).unwrap();
    assert_eq!(table.free(), [2048..=4095, 10_240..=end]);
    assert_eq!(table.remove(1), None);
    assert_eq!(table.remove(0), None);
    assert_eq!(table.remove(500), None);
}

#[test]
fn a_disk_that_has_grown_keeps_its_table() {
    let mut disk = disk();
    disk.data.resize(2 * SECTORS * SECTOR, 0);
    assert_eq!(read(&mut disk), Ok((table(), Health::Whole)));
}
