//! USB sticks for the tests, made as other systems make them, and what is in them afterwards: with
//! nothing in common with the file system of windrost. The volume for records of the image for real
//! computers is made in the same way.

use crate::{Result, vbox};
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const SECTOR: usize = 512;
const RESERVED: u32 = 32;
const COPIES: u32 = 2;
const END: u32 = 0x0FFF_FFFF;
const ENTRY: usize = 32;
const FOLDER: u8 = 0x10;
const LONG: u8 = 0x0F;
/// Where the characters of a long name go in each entry.
const PLACES: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// One without a partition table, as some of them are, and small clusters.
pub const PLAIN: Shape = Shape {
    name: "stick-plain",
    megabytes: 48,
    start: 0,
    per_cluster: 1,
    label: "SIN TABLA",
};
/// As Windows leaves them.
pub const USUAL: Shape = Shape {
    name: "stick-usual",
    megabytes: 300,
    start: 2048,
    per_cluster: 8,
    label: "LAPIZ USB",
};
/// The same, for the test that ejects it: they may run at the same time.
pub const EJECTED: Shape = Shape {
    name: "stick-ejected",
    ..USUAL
};
/// The one that comes and goes while somebody is told.
pub const NOTICED: Shape = Shape {
    name: "stick-noticed",
    ..USUAL
};
/// The one that is formatted.
pub const FORMATTED: Shape = Shape {
    name: "stick-formatted",
    ..USUAL
};
/// The one that must not be touched.
pub const ALONE: Shape = Shape {
    name: "stick-alone",
    megabytes: 48,
    start: 2048,
    per_cluster: 1,
    label: "NO TOCAR",
};

/// Another one, for a test that may run at the same time.
pub const BESIDE: Shape = Shape {
    name: "stick-beside",
    ..ALONE
};
/// The volume for records. Its place is after the image, and it is of the size that Windows also takes
/// for FAT32 with such small clusters.
const RECORDS: Shape = Shape {
    name: "stick-report",
    megabytes: 0,
    start: 0,
    per_cluster: 1,
    label: "REGISTROS",
};
const RECORDS_MEGABYTES: u32 = 64;
/// The kernel only opens a volume that has it. `kernel/src/fs/fat.rs` has the same one.
const RECORDS_MAKER: &[u8; 8] = b"MI-OSLOG";
const USUAL_MAKER: &[u8; 8] = b"MSDOS5.0";
const USUAL_SERIAL: u32 = 0x1234_ABCD;

pub struct Shape {
    pub name: &'static str,
    pub megabytes: u32,
    /// The first sector of the volume.
    pub start: u32,
    pub per_cluster: u32,
    pub label: &'static str,
}

impl Shape {
    pub fn path(&self, tests: &Path) -> PathBuf {
        tests.join(format!("{}.vhd", self.name))
    }

    pub fn total(&self) -> u32 {
        self.megabytes * 2048 - self.start
    }

    /// The sectors of each copy of the table.
    fn table(&self) -> u32 {
        (self.total() - RESERVED).div_ceil((256 * self.per_cluster + COPIES) / 2)
    }

    fn data(&self) -> u32 {
        self.start + RESERVED + COPIES * self.table()
    }

    fn cluster(&self) -> usize {
        self.per_cluster as usize * SECTOR
    }

    fn place(&self, cluster: u32) -> u64 {
        u64::from(self.data() + (cluster - 2) * self.per_cluster) * SECTOR as u64
    }
}

fn put(data: &mut [u8], at: usize, value: &[u8]) {
    data[at..at + value.len()].copy_from_slice(value);
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

struct Maker<'a, D> {
    shape: &'a Shape,
    disk: D,
    table: Vec<u32>,
    names: u32,
}

impl<'a, D: Write + Seek> Maker<'a, D> {
    fn new(shape: &'a Shape, disk: D) -> Self {
        Self {
            shape,
            disk,
            table: vec![0x0FFF_FFF8, END, END],
            names: 0,
        }
    }

    fn write(&mut self, at: u64, data: &[u8]) -> Result {
        self.disk.seek(SeekFrom::Start(at))?;
        Ok(self.disk.write_all(data)?)
    }

    /// Saves something in clusters one after another, and returns the first one.
    fn save(&mut self, data: &[u8]) -> Result<u32> {
        let first = self.table.len() as u32;
        let count = data.len().div_ceil(self.shape.cluster()).max(1) as u32;
        self.table.extend(first + 1..first + count);
        self.table.push(END);
        self.write(self.shape.place(first), data)?;
        Ok(first)
    }

    /// The entries of a file or folder: those of its long name and the usual one.
    fn entry(&mut self, name: &str, kind: u8, first: u32, size: usize) -> Vec<u8> {
        self.names += 1;
        let short = format!("NOMBRE{:02}   ", self.names).into_bytes();
        let sum = short
            .iter()
            .fold(0_u8, |sum, &c| sum.rotate_right(1).wrapping_add(c));
        let mut units: Vec<u16> = name.encode_utf16().collect();
        if units.len() % PLACES.len() != 0 {
            units.push(0);
        }
        while units.len() % PLACES.len() != 0 {
            units.push(0xFFFF);
        }
        let count = units.len() / PLACES.len();
        let mut all = Vec::new();
        for (at, part) in units.chunks(PLACES.len()).enumerate().rev() {
            let mut raw = [0; ENTRY];
            raw[0] = at as u8 + 1 | if at + 1 == count { 0x40 } else { 0 };
            (raw[11], raw[13]) = (LONG, sum);
            for (place, unit) in PLACES.into_iter().zip(part) {
                put(&mut raw, place, &unit.to_le_bytes());
            }
            all.extend(raw);
        }
        all.extend(plain_entry(&short, kind, first, size));
        all
    }

    fn finish(mut self, (maker, serial): (&[u8; 8], u32), root: &[u8]) -> Result {
        let shape = self.shape;
        assert!(root.len() <= shape.cluster(), "too much in the root");
        self.write(shape.place(2), root)?;
        let table: Vec<u8> = self
            .table
            .iter()
            .flat_map(|one| one.to_le_bytes())
            .collect();
        for copy in 0..COPIES {
            let sector = shape.start + RESERVED + copy * shape.table();
            self.write(u64::from(sector) * SECTOR as u64, &table)?;
        }
        let mut boot = [0; SECTOR];
        put(&mut boot, 0, &[0xEB, 0x58, 0x90]);
        put(&mut boot, 3, maker);
        put(&mut boot, 11, &(SECTOR as u16).to_le_bytes());
        boot[13] = shape.per_cluster as u8;
        put(&mut boot, 14, &(RESERVED as u16).to_le_bytes());
        (boot[16], boot[21]) = (COPIES as u8, 0xF8);
        put(&mut boot, 24, &[63, 0, 255, 0]);
        for (at, value) in [
            (28, shape.start),
            (32, shape.total()),
            (36, shape.table()),
            (44, 2),
            (48, 6 << 16 | 1),
            (67, serial),
        ] {
            put(&mut boot, at, &value.to_le_bytes());
        }
        (boot[64], boot[66]) = (0x80, 0x29);
        put(&mut boot, 71, b"NO NAME    FAT32   ");
        put(&mut boot, 510, &[0x55, 0xAA]);
        let clusters = (shape.total() - RESERVED - COPIES * shape.table()) / shape.per_cluster;
        let mut info = [0; SECTOR];
        let used = self.table.len() as u32;
        for (at, value) in [
            (0, 0x4161_5252),
            (484, 0x6141_7272),
            (488, clusters + 2 - used),
            (492, used),
            (508, 0xAA55_0000),
        ] {
            put(&mut info, at, &u32::to_le_bytes(value));
        }
        for copy in [0, 6] {
            let at = u64::from(shape.start + copy) * SECTOR as u64;
            self.write(at, &[boot, info].concat())?;
        }
        Ok(())
    }
}

/// Writes a partition in one of the places of the table.
fn describe(first: &mut [u8], number: usize, shape: &Shape) {
    let at = 446 + 16 * number;
    first[at + 4] = 0x0C;
    put(first, at + 8, &shape.start.to_le_bytes());
    put(first, at + 12, &shape.total().to_le_bytes());
    put(first, 510, &[0x55, 0xAA]);
}

fn label(shape: &Shape) -> Vec<u8> {
    const LABEL: u8 = 0x08;
    let name = format!("{:11}", shape.label);
    Vec::from(plain_entry(name.as_bytes(), LABEL, 0, 0))
}

/// Adds the volume for records to an image that is going to be written on a stick. The image takes the
/// first place of the partition table. The kernel looks for the serial number that it is told.
pub fn add_records(image: &mut Vec<u8>, serial: u32) -> Result {
    const MEGABYTE: usize = 1 << 20;
    let start = image.len().div_ceil(MEGABYTE) as u32;
    let megabytes = start + RECORDS_MEGABYTES;
    let shape = Shape {
        megabytes,
        start: start * (MEGABYTE / SECTOR) as u32,
        ..RECORDS
    };
    image.resize(megabytes as usize * MEGABYTE, 0);
    let place = &mut image[446 + 16..][..16];
    if place.iter().any(|&byte| byte != 0) {
        return Err("the image already has another partition".into());
    }
    describe(image, 1, &shape);
    Maker::new(&shape, Cursor::new(&mut image[..])).finish((RECORDS_MAKER, serial), &label(&shape))
}

/// The volume for records that an image has.
pub fn shape_of(image: &[u8]) -> Shape {
    Shape {
        megabytes: (image.len() >> 20) as u32,
        start: u32_at(image, 446 + 16 + 8),
        ..RECORDS
    }
}

/// A stick with an image that has the volume for records.
pub fn from_image(image: &Path, path: &Path) -> Result {
    let image = fs::read(image)?;
    let shape = shape_of(&image);
    renew(path, shape.megabytes)?;
    Ok(File::options().write(true).open(path)?.write_all(&image)?)
}

/// A stick with one of the volumes of the tests of `cow`: how large it is, and the sectors that are not
/// zeros, each one after its number.
pub fn from_sectors(packed: &[u8], path: &Path) -> Result {
    let data = firmware::open(packed).ok_or("the volume of the test is damaged")?;
    let (size, sectors) = data.split_first_chunk().ok_or("it is empty")?;
    renew(path, (u64::from_le_bytes(*size) >> 20) as u32)?;
    let mut file = File::options().write(true).open(path)?;
    for sector in sectors.chunks_exact(8 + SECTOR) {
        let (number, data) = sector.split_first_chunk().expect("its size");
        file.seek(SeekFrom::Start(u64::from_le_bytes(*number) * SECTOR as u64))?;
        file.write_all(data)?;
    }
    Ok(())
}

fn renew(path: &Path, megabytes: u32) -> Result {
    // That of a test that did not finish.
    _ = vbox::forget_disk(path);
    if path.exists() {
        fs::remove_file(path)?;
    }
    vbox::create_test_disk(path, megabytes)
}

fn plain_entry(name: &[u8], kind: u8, first: u32, size: usize) -> [u8; ENTRY] {
    /// The 30th of December of 2026, at noon.
    const DAY: u16 = 46 << 9 | 12 << 5 | 30;
    const NOON: u16 = 12 << 11;
    let mut raw = [0; ENTRY];
    put(&mut raw, 0, name);
    raw[11] = kind;
    for (at, value) in [
        (14, NOON),
        (16, DAY),
        (18, DAY),
        (20, (first >> 16) as u16),
        (22, NOON),
        (24, DAY),
        (26, first as u16),
    ] {
        put(&mut raw, at, &value.to_le_bytes());
    }
    put(&mut raw, 28, &(size as u32).to_le_bytes());
    raw
}

/// Makes a stick with some files. Those with a folder in the name go in it.
pub fn make(shape: &Shape, tests: &Path, files: &[(&str, Vec<u8>)]) -> Result {
    make_at(shape, &shape.path(tests), files)
}

pub fn make_at(shape: &Shape, path: &Path, files: &[(&str, Vec<u8>)]) -> Result {
    renew(path, shape.megabytes)?;
    let mut maker = Maker::new(shape, File::options().write(true).open(path)?);
    let mut root = label(shape);
    for (name, data) in files {
        let first = maker.save(data)?;
        match name.split_once('\\') {
            None => root.extend(maker.entry(name, 0x20, first, data.len())),
            Some((folder, name)) => {
                let own = maker.table.len() as u32;
                let mut inside = Vec::from(plain_entry(b".          ", FOLDER, own, 0));
                inside.extend(plain_entry(b"..         ", FOLDER, 0, 0));
                inside.extend(maker.entry(name, 0x20, first, data.len()));
                maker.save(&inside)?;
                root.extend(maker.entry(folder, FOLDER, own, 0));
            }
        }
    }
    if shape.start != 0 {
        let mut first = [0; SECTOR];
        describe(&mut first, 0, shape);
        maker.write(0, &first)?;
    }
    maker.finish((USUAL_MAKER, USUAL_SERIAL), &root)
}

fn read(disk: &mut File, at: u64, size: usize) -> Result<Vec<u8>> {
    let mut data = vec![0; size];
    disk.seek(SeekFrom::Start(at))?;
    disk.read_exact(&mut data)?;
    Ok(data)
}

/// What a file of the root has, in a stick that is unplugged. It also looks at whether the volume is
/// as other systems expect it.
pub fn look(shape: &Shape, tests: &Path, name: &str) -> Result<Vec<u8>> {
    look_at(shape, &shape.path(tests), name)
}

pub fn look_at(shape: &Shape, path: &Path, name: &str) -> Result<Vec<u8>> {
    let mut disk = File::open(path)?;
    let size = shape.table() as usize * SECTOR;
    let start = u64::from(shape.start + RESERVED) * SECTOR as u64;
    let table = read(&mut disk, start, size)?;
    if read(&mut disk, start + size as u64, size)? != table {
        return Err("the two copies of the table are not the same".into());
    }
    let info = read(
        &mut disk,
        u64::from(shape.start + 1) * SECTOR as u64,
        SECTOR,
    )?;
    if u32_at(&info, 488) != u32::MAX {
        return Err("the stick goes on saying how much was free before".into());
    }
    let mut contents = |first: u32| -> Result<Vec<u8>> {
        let (mut all, mut cluster) = (Vec::new(), first);
        while (2..0x0FFF_FFF8).contains(&cluster) {
            all.extend(read(&mut disk, shape.place(cluster), shape.cluster())?);
            cluster = u32_at(&table, cluster as usize * 4) & 0x0FFF_FFFF;
        }
        Ok(all)
    };
    let root = contents(2)?;
    let mut long: Vec<u16> = Vec::new();
    for raw in root.chunks(ENTRY).take_while(|raw| raw[0] != 0) {
        if raw[0] == 0xE5 {
            long.clear();
        } else if raw[11] == LONG {
            long.splice(0..0, PLACES.map(|at| u16_at(raw, at)));
        } else {
            let end = long.iter().position(|&unit| unit == 0);
            let found = String::from_utf16_lossy(&long[..end.unwrap_or(long.len())]);
            long.clear();
            if found == name {
                let first = u32::from(u16_at(raw, 20)) << 16 | u32::from(u16_at(raw, 26));
                let mut data = contents(first)?;
                data.truncate(u32_at(raw, 28) as usize);
                return Ok(data);
            }
        }
    }
    Err(format!("{name} is not in the stick").into())
}

/// Looks at the volume of a stick that is unplugged, whatever its format, as the test of the cuts does.
pub fn check(path: &Path) -> Result {
    let output = Command::new(env!("CARGO"))
        .current_dir(crate::root())
        .args([
            "run",
            "--quiet",
            "--release",
            "--package",
            "cortes",
            "--",
            "--read",
        ])
        .arg(path)
        .output()?;
    match output.status.success() {
        true => Ok(()),
        false => Err(format!("stick:\n{}", String::from_utf8_lossy(&output.stderr)).into()),
    }
}
