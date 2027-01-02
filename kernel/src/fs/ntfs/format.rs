//! Gives a disk an NTFS volume, with everything that Windows expects to find in it.

use super::super::bounds::Bounds;
use super::super::disk::Disk;
use super::super::fat::{put32, u32_at};
use super::super::journal::{Journal, Tables};
use super::super::volume::FormatOptions;
use super::index::{self, Item, Kind};
use super::record::{
    self, Attr, BITMAP, DATA, FILE_NAME, File, IN_USE, Run, SECURITY, STANDARD, Stored,
    VOLUME_INFORMATION, VOLUME_NAME, Value, put16, put64, total, units,
};
use super::{
    ACCESSED, ATTRIBUTES, BAD, BITMAP_FILE, CHANGED, CREATED, EXTEND, FIRST_USER, LOG, MAKER,
    MAKER_AT, MFT, MIRROR, MIRRORED, MODIFIED, NAME_LENGTH, NAME_SUMMARY, RECORD, ROOT, Result,
    SECTOR, SECURE, SECURITY_ID, STANDARD_SIZE, UPCASE, VOLUME, Volume, journal, secure, upcase,
};
use crate::time;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;

const UNIT: u32 = 8;
const UNIT_SIZE: usize = UNIT as usize * SECTOR;
/// Records that the MFT starts with.
const RECORDS: u64 = 256;
const ATTRIBUTE_NAMES: u64 = 4;
const BOOT: u64 = 7;
const QUOTA: u64 = FIRST_USER;
const OBJECTS: u64 = FIRST_USER + 1;
const LINKS: u64 = FIRST_USER + 2;

const HIDDEN_AND_SYSTEM: u32 = 6;
const ARCHIVE: u32 = 0x20;
/// The file has an index that is not of names.
const HAS_VIEW: u32 = 0x2000_0000;

/// The numbers of the security descriptors that the volume starts with: those of the files of the volume
/// itself, for reading and for writing, and those of the root folder and what is created in it.
const READ_ONLY_ID: u32 = 0x100;
const WRITABLE_ID: u32 = 0x101;
const ROOT_ID: u32 = 0x102;
const FOLDER_ID: u32 = 0x103;
const FILE_ID: u32 = 0x104;

/// The security of what is created, if nobody says it.
pub fn inherited(is_directory: bool) -> u32 {
    if is_directory { FOLDER_ID } else { FILE_ID }
}

const SYSTEM: &[u32] = &[18];
const ADMINISTRATORS: &[u32] = &[32, 544];
const USERS: &[u32] = &[32, 545];
const AUTHENTICATED: &[u32] = &[11];

/// A security descriptor: its owner, who can do what, and how it is inherited.
fn descriptor(control: u16, flags: u8, grants: &[(&[u32], u32)]) -> Vec<u8> {
    let sid = |parts: &[u32]| {
        let mut sid = alloc::vec![1, parts.len() as u8, 0, 0, 0, 0, 0, 5];
        sid.extend(parts.iter().flat_map(|part| part.to_le_bytes()));
        sid
    };
    let mut entries = Vec::new();
    for (who, rights) in grants {
        let who = sid(who);
        entries.extend([0, flags]);
        entries.extend((8 + who.len() as u16).to_le_bytes());
        entries.extend(rights.to_le_bytes());
        entries.extend(who);
    }
    const HEADER: usize = 20;
    let owner = sid(ADMINISTRATORS);
    let list = 8 + entries.len();
    let mut data = alloc::vec![0; HEADER + 8];
    data[0] = 1;
    put16(&mut data, 2, control);
    put32(&mut data, 4, (HEADER + list) as u32);
    put32(&mut data, 8, (HEADER + list + owner.len()) as u32);
    put32(&mut data, 16, HEADER as u32);
    data[HEADER] = 2;
    put16(&mut data, HEADER + 2, list as u16);
    put16(&mut data, HEADER + 4, grants.len() as u16);
    data.extend(entries);
    data.extend(&owner);
    data.extend(&owner);
    data
}

fn descriptors() -> [(u32, Vec<u8>); 5] {
    const ALL: u32 = 0x1F_01FF;
    const MODIFY: u32 = 0x13_01BF;
    const READ: u32 = 0x12_00A9;
    /// It has a list, and it is in a single piece. And the list comes from the folder.
    const OWN: u16 = 0x8004;
    const INHERITED: u16 = 0x8404;
    let users: &[(&[u32], u32)] = &[
        (ADMINISTRATORS, ALL),
        (SYSTEM, ALL),
        (AUTHENTICATED, MODIFY),
        (USERS, READ),
    ];
    let of_volume = |rights| descriptor(OWN, 0, &[(SYSTEM, rights), (ADMINISTRATORS, rights)]);
    [
        (READ_ONLY_ID, of_volume(0x12_0089)),
        (WRITABLE_ID, of_volume(0x12_019F)),
        // Files and folders in it inherit it.
        (ROOT_ID, descriptor(OWN, 3, users)),
        (FOLDER_ID, descriptor(INHERITED, 0x13, users)),
        (FILE_ID, descriptor(INHERITED, 0x10, users)),
    ]
}

/// The list of all the security descriptors, twice, and its two indexes.
fn security() -> (Vec<u8>, Vec<(Kind, Item)>) {
    const COPY: usize = secure::COPY as usize;
    let mut data = Vec::new();
    let mut items = Vec::new();
    for (id, descriptor) in descriptors() {
        let head = secure::head(id, data.len() as u64, &descriptor);
        items.extend(secure::items(&head));
        data.extend(head);
        data.extend(descriptor);
        data.resize(data.len().next_multiple_of(16), 0);
    }
    // The last one is not padded.
    let last = items
        .last()
        .map(|(_, item)| &item.data)
        .expect("hay varios");
    let end = (record::u64_at(last, 8) + u32_at(last, 16) as u64) as usize;
    data.truncate(end);
    let first = data.clone();
    data.resize(COPY, 0);
    data.extend(first);
    (data, items)
}

/// The kinds of attributes there can be: number, name, flags, and least and most size.
fn attribute_names() -> Vec<u8> {
    const LINE: usize = 160;
    const ANY: u64 = u64::MAX;
    let mut data = alloc::vec![0; LINE * 16];
    for (line, (kind, name, flags, least, most)) in data.as_chunks_mut::<LINE>().0.iter_mut().zip([
        (STANDARD, "$STANDARD_INFORMATION", 0x40, 0x30, 0x48),
        (record::LIST, "$ATTRIBUTE_LIST", 0x80, 0, ANY),
        (FILE_NAME, "$FILE_NAME", 0x42, 0x44, 0x242),
        (0x40, "$OBJECT_ID", 0x40, 0, 0x100),
        (SECURITY, "$SECURITY_DESCRIPTOR", 0x80, 0, ANY),
        (VOLUME_NAME, "$VOLUME_NAME", 0x40, 2, 0x100),
        (VOLUME_INFORMATION, "$VOLUME_INFORMATION", 0x40, 0xC, 0xC),
        (DATA, "$DATA", 0, 0, ANY),
        (record::INDEX_ROOT, "$INDEX_ROOT", 0x40, 0, ANY),
        (record::INDEX_ALLOCATION, "$INDEX_ALLOCATION", 0x80, 0, ANY),
        (BITMAP, "$BITMAP", 0x80, 0, ANY),
        (record::REPARSE, "$REPARSE_POINT", 0x80, 0, 0x4000),
        (0xD0, "$EA_INFORMATION", 0x40, 8, 8),
        (0xE0, "$EA", 0, 0, 0x1_0000),
        (0x100, "$LOGGED_UTILITY_STREAM", 0x80, 0, 0x1_0000),
    ]) {
        for (i, unit) in name.encode_utf16().enumerate() {
            put16(line, i * 2, unit);
        }
        put32(line, 128, kind);
        put32(line, 140, flags);
        put64(line, 144, least);
        put64(line, 152, most);
    }
    data
}

/// The sizes of the log that Windows gives.
fn log_size(sectors: u32) -> u64 {
    match sectors {
        0..0x10_0000 => 2 << 20,
        0x10_0000..0x100_0000 => 4 << 20,
        _ => 64 << 20,
    }
}

/// Creates an NTFS partition that takes up the whole disk.
pub fn format(mut disk: Disk) -> Result<Disk> {
    const START: u32 = journal::RESERVED;
    let length = disk.sectors.saturating_sub(START);
    disk.limit(Bounds::new(0..disk.sectors, 0..0));
    disk.write(journal::HEADER, &[0; SECTOR])?;
    let options = FormatOptions {
        label: "WINDROST",
        is_own: true,
        ..FormatOptions::default()
    };
    let mut disk = format_at(disk, START..START + length, &options)?;

    // The partition table goes last: if something fails before, the permission is still there and it
    // can be tried again.
    disk.limit(Bounds::new(0..disk.sectors, 0..0));
    let mut table = [0; SECTOR];
    let partition = &mut table[446..462];
    partition[1..4].fill(0xFF); // no CHS address: the LBA one is used
    partition[4] = 0x07; // NTFS
    partition[5..8].fill(0xFF);
    put32(partition, 8, START);
    put32(partition, 12, length);
    table[510..].copy_from_slice(&[0x55, 0xAA]);
    disk.write(0, &table)?;
    disk.flush()?;
    Ok(disk)
}

/// Gives a place of the disk an NTFS volume. It writes nothing outside of it, and from then on the disk
/// can only be written there. Its clusters can only be of 4 KB.
pub fn format_at(mut disk: Disk, place: Range<u32>, options: &FormatOptions) -> Result<Disk> {
    const LEAST: u32 = 16 << 11;
    /// Of the names of the volumes, in characters.
    const LONGEST: usize = 32;
    let start = place.start;
    let length = place.end.saturating_sub(start);
    if place.end > disk.sectors || options.cluster.is_some_and(|sectors| sectors != UNIT) {
        return Err(Status::INVALID_PARAMETER);
    }
    if options.label.encode_utf16().count() > LONGEST {
        return Err(Status::INVALID_VOLUME_LABEL);
    }
    if length < LEAST {
        return Err(Status::DISK_FULL);
    }
    // The last sector of the partition is for a copy of the first one.
    let clusters = (length - 1) / UNIT;
    disk.limit(Bounds::new(place.clone(), 0..0));
    let tables = Tables {
        start,
        sectors: 0,
        count: 1,
        end: place.end,
        // It is not used.
        journal: 0,
    };
    let journal = Journal::open(disk, tables, false, false)?;
    let mut volume = Volume::new(journal, start, UNIT, clusters, RECORD);
    volume.marked = true;
    let boot = volume.fill_in(length, options)?;
    volume.flush()?;
    let mut disk = volume.journal.into_disk();
    disk.write(place.end - 1, &boot)?;
    disk.write(start, &boot)?;
    disk.flush()?;
    Ok(disk)
}

/// What is given a place when formatting.
struct Places {
    next: u32,
}

impl Places {
    fn take(&mut self, bytes: usize) -> Vec<Run> {
        let count = bytes.div_ceil(UNIT_SIZE) as u32;
        let place = Some(self.next);
        self.next += count;
        alloc::vec![Run { place, count }]
    }
}

fn stored(runs: &[Run], size: u64) -> Value {
    Value::Stored(Stored {
        runs: runs.to_vec(),
        allocated: total(runs) * UNIT_SIZE as u64,
        size,
        valid: size,
        ..Stored::default()
    })
}

fn attr(kind: u32, name: &str, value: Value) -> Attr {
    Attr {
        kind,
        name: units(name),
        flags: 0,
        value,
    }
}

impl Volume {
    /// Writes everything but the first sector, which it returns.
    fn fill_in(&mut self, length: u32, options: &FormatOptions) -> Result<[u8; SECTOR]> {
        self.upcase = upcase::table();
        let mut places = Places { next: 0 };
        let boot = places.take(8192);
        let mirror = places.take(MIRRORED as usize * RECORD);
        let log = places.take(log_size(length) as usize);
        let names = places.take(attribute_names().len());
        let table = places.take(upcase::UNITS * 2);
        let (security, security_items) = security();
        let secure = places.take(security.len());
        let bitmap_size = (self.clusters as usize).div_ceil(8).next_multiple_of(8);
        let bitmap = places.take(bitmap_size);
        let record_bits = places.take(UNIT_SIZE);
        let mft = places.take(RECORDS as usize * RECORD);

        // First the bitmap, without which nothing can be given.
        self.fill(&bitmap, 0, total(&bitmap) * UNIT_SIZE as u64, 0)?;
        self.set_bitmap(bitmap.clone());
        self.mark_clusters(0, places.next, true)?;
        let end = bitmap_size * 8;
        if end > self.clusters as usize {
            // Those that do not exist count as used.
            let at = self.clusters as usize / 8;
            let mut last = [0_u8; 8];
            let base = at / 8 * 8;
            self.read_runs(&bitmap, base as u64, &mut last)?;
            for bit in self.clusters as usize - base * 8..64 {
                last[bit / 8] |= 1 << (bit % 8);
            }
            self.change_runs(&bitmap, base as u64, &last)?;
        }

        self.fill(&log, 0, total(&log) * UNIT_SIZE as u64, 0xFF)?;
        self.fill(&boot, 0, total(&boot) * UNIT_SIZE as u64, 0)?;
        self.write_runs(&names, 0, &attribute_names())?;
        let upper: Vec<u8> = self
            .upcase
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        self.write_runs(&table, 0, &upper)?;
        self.write_runs(&secure, 0, &security)?;

        // And the records, all of them empty. The first sixteen are of the volume, used or not.
        self.set_mft(mft.clone(), RECORDS);
        self.mirror = mirror[0].place.unwrap_or_default();
        for number in 0..RECORDS {
            let sequence = if number < FIRST_USER {
                number.max(1) as u16
            } else {
                1
            };
            let raw = Self::empty_record(sequence).encode(number, RECORD);
            self.write_runs(&mft, number * RECORD as u64, &raw)?;
        }
        let mut bits = alloc::vec![0; RECORDS as usize / 8];
        (bits[0], bits[1], bits[3]) = (0xFF, 0xFF, 7);
        self.fill(&record_bits, 0, UNIT_SIZE as u64, 0)?;
        self.write_runs(&record_bits, 0, &bits)?;

        let file = |number: u64, attributes: u32, id: u32, attrs: Vec<Attr>| {
            let now = time::now() as u64;
            let mut standard = alloc::vec![0; STANDARD_SIZE];
            for at in [CREATED, MODIFIED, CHANGED, ACCESSED] {
                put64(&mut standard, at, now);
            }
            put32(&mut standard, ATTRIBUTES, HIDDEN_AND_SYSTEM | attributes);
            put32(&mut standard, SECURITY_ID, id);
            let mut all = alloc::vec![Attr::new(STANDARD, "", standard)];
            all.extend(attrs);
            let is_directory = all.iter().any(|a| a.name == units(index::NAMES.name));
            let is_view = attributes & HAS_VIEW != 0;
            /// It is one of those in `$Extend`, or `$Secure`, with an index that is not of names.
            const VIEW: u16 = 8;
            const IN_EXTEND: u16 = 4;
            let flags = IN_USE
                | if is_directory { record::DIRECTORY } else { 0 }
                | if is_view { VIEW } else { 0 }
                | if number >= FIRST_USER { IN_EXTEND } else { 0 };
            File {
                number,
                sequence: if number < FIRST_USER {
                    number.max(1) as u16
                } else {
                    1
                },
                flags,
                attrs: all,
                others: Vec::new(),
                list: Vec::new(),
            }
        };
        let data = |runs: &[Run], size: u64| attr(DATA, "", stored(runs, size));
        let whole = |runs: &[Run]| data(runs, total(runs) * UNIT_SIZE as u64);

        // The folders come first, so that the others can go in them.
        self.save(&mut file(
            ROOT,
            0,
            ROOT_ID,
            alloc::vec![index::empty(index::NAMES)],
        ))?;
        let extend = alloc::vec![index::empty(index::NAMES)];
        self.save(&mut file(EXTEND, 0, WRITABLE_ID, extend))?;

        let mut information = alloc::vec![0; 12];
        (information[8], information[9]) = (3, 1);
        let label = options
            .label
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let bad = attr(
            DATA,
            "$Bad",
            Value::Stored(Stored {
                runs: alloc::vec![Run {
                    place: None,
                    count: self.clusters,
                }],
                allocated: self.capacity(),
                size: self.capacity(),
                ..Stored::default()
            }),
        );
        let mut upcase_information = alloc::vec![0; 32];
        upcase_information[0] = 32;
        // The one of this table, which is always the same.
        upcase_information[8..16]
            .copy_from_slice(&[0x0C, 0x69, 0x1B, 0x6B, 0x77, 0x7E, 0xDC, 0xDA]);
        let mft_data = data(&mft, RECORDS * RECORD as u64);
        let mft_bits = attr(BITMAP, "", stored(&record_bits, bits.len() as u64));
        let nothing = || Attr::new(DATA, "", Vec::new());

        let files = [
            (MFT, "$MFT", READ_ONLY_ID, alloc::vec![mft_data, mft_bits]),
            (
                MIRROR,
                "$MFTMirr",
                READ_ONLY_ID,
                alloc::vec![whole(&mirror)],
            ),
            (LOG, "$LogFile", READ_ONLY_ID, alloc::vec![whole(&log)]),
            (
                VOLUME,
                "$Volume",
                WRITABLE_ID,
                alloc::vec![
                    Attr::new(VOLUME_NAME, "", label),
                    Attr::new(VOLUME_INFORMATION, "", information),
                    nothing(),
                ],
            ),
            (
                ATTRIBUTE_NAMES,
                "$AttrDef",
                WRITABLE_ID,
                alloc::vec![data(&names, attribute_names().len() as u64)],
            ),
            (
                BITMAP_FILE,
                "$Bitmap",
                READ_ONLY_ID,
                alloc::vec![data(&bitmap, bitmap_size as u64)],
            ),
            (BOOT, "$Boot", WRITABLE_ID, alloc::vec![whole(&boot)]),
            (BAD, "$BadClus", READ_ONLY_ID, alloc::vec![nothing(), bad]),
            (
                SECURE,
                "$Secure",
                WRITABLE_ID,
                alloc::vec![
                    attr(DATA, "$SDS", stored(&secure, security.len() as u64)),
                    index::empty(index::SECURITY_HASHES),
                    index::empty(index::SECURITY_IDS),
                ],
            ),
            (
                UPCASE,
                "$UpCase",
                READ_ONLY_ID,
                alloc::vec![
                    data(&table, upper.len() as u64),
                    Attr::new(DATA, "$Info", upcase_information),
                ],
            ),
            (
                QUOTA,
                "$Quota",
                WRITABLE_ID,
                alloc::vec![index::empty(index::OWNERS), index::empty(index::QUOTAS),],
            ),
            (
                OBJECTS,
                "$ObjId",
                WRITABLE_ID,
                alloc::vec![index::empty(index::OBJECTS)],
            ),
            (
                LINKS,
                "$Reparse",
                WRITABLE_ID,
                alloc::vec![index::empty(index::LINKS)],
            ),
        ];
        for (number, name, id, attrs) in files {
            let attributes = match number {
                SECURE => HAS_VIEW,
                FIRST_USER.. => HAS_VIEW | ARCHIVE,
                _ => 0,
            };
            let mut file = file(number, attributes, id, attrs);
            let folder = if number >= FIRST_USER { EXTEND } else { ROOT };
            self.add_own_name(folder, &mut file, name)?;
            match number {
                SECURE => {
                    for (kind, item) in &security_items {
                        self.insert(&mut file, *kind, item.clone())?;
                    }
                }
                QUOTA => self.add_quotas(&mut file)?,
                _ => {}
            }
            self.save(&mut file)?;
            self.stale.insert(number);
        }
        // The root is also in itself, with a dot.
        for (number, name) in [(EXTEND, "$Extend"), (ROOT, ".")] {
            let mut file = File::clone(&*self.load(number)?);
            if number == ROOT {
                let value = self.own_name(&file, &file, name)?;
                let item = Item::named(file.reference(), value.clone());
                file.attrs.push(Attr::new(FILE_NAME, "", value));
                self.insert(&mut file, index::NAMES, item)?;
            } else {
                self.add_own_name(ROOT, &mut file, name)?;
            }
            self.save(&mut file)?;
        }
        // Those that nobody uses yet, but which are of the volume.
        for number in 12..16 {
            let mut file = file(number, 0, WRITABLE_ID, alloc::vec![nothing()]);
            self.save(&mut file)?;
        }
        Ok(self.boot_sector(length, &mft, &mirror, options.is_own))
    }

    fn own_name(&mut self, folder: &File, file: &File, name: &str) -> Result<Vec<u8>> {
        /// It serves both for Windows and for MS-DOS.
        const BOTH: u8 = 3;
        let mut value = index::name_key(name);
        put64(&mut value, 0, folder.reference());
        value[NAME_SUMMARY..NAME_LENGTH].copy_from_slice(&self.summary(file)?);
        value[super::NAME_SPACE] = BOTH;
        Ok(value)
    }

    fn add_own_name(&mut self, folder: u64, file: &mut File, name: &str) -> Result {
        let folder = self.load(folder)?;
        let value = self.own_name(&folder, file, name)?;
        let mut folder = File::clone(&*folder);
        let item = Item::named(file.reference(), value.clone());
        self.insert(&mut folder, index::NAMES, item)?;
        self.save(&mut folder)?;
        file.attrs.push(Attr::new(FILE_NAME, "", value));
        Ok(())
    }

    /// Nobody has quotas, but the default one and that of the administrators have to be there.
    fn add_quotas(&mut self, file: &mut File) -> Result {
        const FIRST: u32 = 1;
        const OF_ADMINISTRATORS: u32 = 0x100;
        const NO_LIMIT: u64 = u64::MAX;
        let mut owner = alloc::vec![1, 2, 0, 0, 0, 0, 0, 5];
        owner.extend(ADMINISTRATORS.iter().flat_map(|part| part.to_le_bytes()));
        for (id, owner) in [(FIRST, &[][..]), (OF_ADMINISTRATORS, &owner)] {
            let mut data = alloc::vec![0; 48];
            put32(&mut data, 0, 2);
            put32(&mut data, 4, 1);
            put64(&mut data, 16, time::now() as u64);
            put64(&mut data, 24, NO_LIMIT);
            put64(&mut data, 32, NO_LIMIT);
            data.extend(owner);
            let item = Item::view(id.to_le_bytes().to_vec(), data);
            self.insert(file, index::QUOTAS, item)?;
        }
        let item = Item::view(owner, OF_ADMINISTRATORS.to_le_bytes().to_vec());
        self.insert(file, index::OWNERS, item)
    }

    fn boot_sector(&self, length: u32, mft: &[Run], mirror: &[Run], is_own: bool) -> [u8; SECTOR] {
        let place = |runs: &[Run]| runs[0].place.unwrap_or_default() as u64;
        let mut boot = [0; SECTOR];
        boot[..3].copy_from_slice(&[0xEB, 0x52, 0x90]);
        boot[3..11].copy_from_slice(b"NTFS    ");
        put16(&mut boot, 11, SECTOR as u16);
        boot[13] = UNIT as u8;
        boot[21] = 0xF8; // disco fijo
        put16(&mut boot, 24, 63);
        put16(&mut boot, 26, 255);
        put32(&mut boot, 28, self.start);
        put32(&mut boot, 36, 0x0080_0080);
        put64(&mut boot, 40, length as u64 - 1);
        put64(&mut boot, 48, place(mft));
        put64(&mut boot, 56, place(mirror));
        boot[64] = -(RECORD.trailing_zeros() as i8) as u8;
        boot[68] = 1; // clusters of each block of an index
        put64(
            &mut boot,
            72,
            (time::now() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15),
        );
        if is_own {
            boot[MAKER_AT..][..8].copy_from_slice(MAKER);
        }
        boot[510..].copy_from_slice(&[0x55, 0xAA]);
        boot
    }
}
