//! Puts windrost on a whole disk, so that it starts from it with UEFI: a partition for the firmware,
//! with Limine and the kernel, and that of `C:`, with a place for its journal.
//!
//! Nothing is written before there is a [`Confirmation`], which is only given for the disk that somebody
//! has typed the word for. The first thing written is a mark in the first sector, in the place of the
//! old table, and the last one the new table: until then nothing starts from the disk, and if the
//! power is cut it is known what was being done, and it can be done again from the beginning.

use super::bounds::Bounds;
use super::disk::{Disk, Label, SECTOR};
use super::fat::{self, DIRECTORY, Entry, Place};
use super::partitions;
pub use super::partitions::{Contents, Kind, Piece};
use super::volume::{FormatOptions, Volume};
use super::{FILES, Files, Result, ntfs, setup};
use crate::arch::cpu;
use crate::{limine, scheduler};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use core::ops::Range;
use gpt::{ALIGNMENT, Guid, Partition, Table};

/// That of the firmware, in sectors: half a gigabyte, so that several kernels fit.
const START_SIZE: u64 = 1 << 20;
/// What has to be left free in `C:` after copying everything, in bytes.
const ROOM: u64 = 1 << 30;

/// The files that only an installation uses go to this drive, which does not exist. See
/// `xtask/src/main.rs`.
const START_FILES: &str = r"EFI:\";
/// Where the firmware looks for it, without having to be told.
const LIMINE: &str = r"EFI:\EFI\BOOT\BOOTX64.EFI";
const KERNEL: &str = r"EFI:\boot\kernel.elf";

/// Why windrost cannot be put on a disk.
#[derive(Clone, Copy, PartialEq)]
pub enum Problem {
    /// With so many sectors, their numbers do not fit.
    TooLarge,
    /// With the bytes that it needs.
    TooSmall(u64),
    /// Until it has been tried more, only in virtual machines.
    RealComputer,
}

/// A disk that can be looked at, and where nothing can be written yet.
pub struct Target {
    disk: Disk,
    pub label: Label,
    /// In bytes.
    pub size: u64,
    /// Or why it cannot be read.
    pub contents: Result<Contents>,
    pub problem: Option<Problem>,
}

/// Somebody has typed the word for that disk. It is used up on installing.
pub struct Confirmation(Target);

/// The files to copy to `C:`, and those to start.
pub struct Source {
    files: Vec<(&'static str, &'static [u8])>,
    start: Vec<(&'static str, &'static [u8])>,
}

impl Source {
    /// What there is in the image, and the kernel.
    pub fn new(
        all: impl Iterator<Item = (&'static str, &'static [u8])>,
        kernel: Option<&'static [u8]>,
    ) -> Self {
        let (mut start, files): (Vec<_>, _) =
            all.partition(|(path, _)| path.starts_with(START_FILES));
        start.extend(kernel.map(|data| (KERNEL, data)));
        Self { files, start }
    }

    /// Of an image that can be installed.
    pub fn is_whole(&self) -> bool {
        let has = |wanted| self.start.iter().any(|(path, _)| *path == wanted);
        !self.files.is_empty() && has(KERNEL) && has(LIMINE)
    }

    /// Bytes of what goes to `C:`.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|(_, data)| data.len() as u64).sum()
    }

    fn needed(&self) -> u64 {
        START_SIZE * SECTOR as u64 + self.size() + ROOM
    }
}

/// All the disks that there are. Those that are plugged in by USB are not looked at.
pub fn targets(source: &Source) -> Vec<Target> {
    let target = |mut disk: Disk| {
        let size = disk.whole_size() * SECTOR as u64;
        let contents = partitions::look(&mut disk);
        let problem = if disk.whole_size() > u32::MAX.into() {
            Some(Problem::TooLarge)
        } else if size < source.needed() {
            Some(Problem::TooSmall(source.needed()))
        } else if !cpu::is_virtual() {
            Some(Problem::RealComputer)
        } else {
            None
        };
        Target {
            label: disk.label(),
            disk,
            size,
            contents,
            problem,
        }
    };
    Disk::all().map(target).collect()
}

impl Target {
    /// Only with the whole word, and if windrost can be put there.
    pub fn confirm(self, typed: &str, word: &str) -> core::result::Result<Confirmation, Self> {
        match typed == word && !word.is_empty() && self.problem.is_none() {
            true => Ok(Confirmation(self)),
            false => Err(self),
        }
    }
}

/// What is being done.
#[derive(Clone, Copy, PartialEq)]
pub enum Step {
    Erasing,
    Formatting,
    /// With how many bytes there are already.
    Copying(u64),
    Starting,
    Finishing,
}

fn random() -> Guid {
    let halves = [comun::random::next(), comun::random::next()];
    let mut bytes = [0; 16];
    for (to, from) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(halves) {
        *to = from.to_le_bytes();
    }
    Guid::random(bytes)
}

/// Erases the disk and puts windrost on it. If it fails, or the power is cut, it can be done again.
pub fn install(
    Confirmation(target): Confirmation,
    source: &Source,
    tell: &mut dyn FnMut(Step),
) -> Result {
    let mut disk = target.disk;
    let whole = 0..disk.sectors;
    let limit = |disk: &mut Disk| disk.limit(Bounds::new(whole.clone(), 0..0));

    let mut table = Table::new(random(), disk.whole_size()).ok_or(Status::DISK_FULL)?;
    let free = table.free().into_iter().next().ok_or(Status::DISK_FULL)?;
    let middle = free.start() + START_SIZE;
    let of_start = partition(Guid::EFI, "EFI system partition", *free.start()..middle);
    let of_files = partition(Guid::BASIC_DATA, "windrost", middle..free.end() + 1);
    let start_place = of_start.first as u32..of_start.last as u32 + 1;
    let place = partitions::place(&of_files).ok_or(Status::DISK_FULL)?;
    let (id, last) = (of_files.id, of_files.last as u32);
    table.add(of_start).ok_or(Status::DISK_FULL)?;
    table.add(of_files).ok_or(Status::DISK_FULL)?;

    tell(Step::Erasing);
    limit(&mut disk);
    let mark = partitions::unfinished(disk.sectors);
    partitions::erase(&mut disk, &mark)?;
    // So that an old journal is not taken for that of this volume.
    disk.write(place.journal, &[0; SECTOR])?;
    disk.flush()?;

    tell(Step::Formatting);
    let options = FormatOptions {
        label: "WINDROST",
        is_own: true,
        ..FormatOptions::default()
    };
    let volume = place.start..place.start + place.length;
    let mut disk = ntfs::format_at(disk, volume, &options)?;
    // Others look for the copy of the first sector at the end of the partition, and there, behind the
    // journal, there is place for one more.
    limit(&mut disk);
    let mut boot = [0; SECTOR];
    disk.read(place.start, &mut boot)?;
    disk.write(last, &boot)?;
    let volume = ntfs::Volume::open_at(disk, &place, true)?;
    let mut disk = copy(Volume::Ntfs(volume), source, tell)?;

    tell(Step::Starting);
    limit(&mut disk);
    let mut disk = make_start(disk, start_place, source, id)?;

    tell(Step::Finishing);
    limit(&mut disk);
    partitions::write(&mut disk, &table)?;
    // And nothing else is written there.
    disk.limit(Bounds::default());
    Ok(())
}

fn partition(kind: Guid, name: &str, place: Range<u64>) -> Partition {
    debug_assert!(place.start.is_multiple_of(ALIGNMENT));
    Partition {
        kind,
        id: random(),
        first: place.start,
        last: place.end - 1,
        attributes: 0,
        name: name.into(),
    }
}

/// Puts the files in that volume, which meanwhile is `C:`, as an image does when it starts.
fn copy(volume: Volume, source: &Source, tell: &mut dyn FnMut(Step)) -> Result<Disk> {
    *FILES.lock() = Some(Files::new('C', volume));
    let mut done = 0;
    tell(Step::Copying(done));
    let result = setup::install(source.files.iter().copied(), &mut |size| {
        done += size as u64;
        tell(Step::Copying(done));
    });
    // Whoever looks for something in `C:`, such as a driver for its firmware, ends soon.
    let files = loop {
        let mut files = FILES.lock();
        if files.as_ref().is_none_or(|files| files.open.is_empty()) {
            break files.take();
        }
        drop(files);
        scheduler::sleep_ms(10);
    };
    result?;
    files.ok_or(Status::NO_SUCH_DEVICE)?.volume.unmount()
}

/// What the firmware starts: Limine, where it is looked for without having to tell the firmware, the
/// kernel, and which partition is that of `C:`.
fn make_start(disk: Disk, place: Range<u32>, source: &Source, id: Guid) -> Result<Disk> {
    let options = FormatOptions {
        label: "EFI",
        ..FormatOptions::default()
    };
    let disk = fat::format_at(disk, place.clone(), &options)?;
    let place = Place {
        start: place.start,
        length: place.end - place.start,
        has_gap: false,
        journal: 0,
    };
    let mut volume = Volume::Fat(fat::Volume::open_at(disk, &place, false)?);
    let commit = match limine::option(limine::COMMIT) {
        Some(commit) => format!("{}{commit} ", limine::COMMIT),
        None => String::new(),
    };
    let config = format!(
        "timeout: 0\n\n/windrost\n    protocol: limine\n    path: boot():/boot/kernel.elf\n    \
         cmdline: {commit}{}{id}\n",
        limine::PARTITION
    );
    let config = (r"EFI:\boot\limine\limine.conf", config.as_bytes());
    for &(path, data) in source.start.iter().chain([&config]) {
        let path = &path[START_FILES.len()..];
        let (folders, name) = path.rsplit_once('\\').unwrap_or(("", path));
        let mut folder = volume.root();
        for name in folders.split('\\').filter(|name| !name.is_empty()) {
            folder = enter(&mut volume, &folder, name)?;
        }
        // Little by little: the heap of the kernel does not shrink.
        const PIECE: usize = 1 << 20;
        let pieces = || (0..).step_by(PIECE).zip(data.chunks(PIECE));
        let mut file = volume.create(&folder, name, 0)?;
        for (at, piece) in pieces() {
            volume.write(&mut file, at, piece)?;
        }
        volume.flush()?;
        // It has reached the disk as it is.
        let mut found = alloc::vec![0; PIECE.min(data.len())];
        for (at, piece) in pieces() {
            let found = &mut found[..piece.len()];
            if volume.read(&file, at, found)? != piece.len() || found != piece {
                return Err(Status::IO_DEVICE_ERROR);
            }
        }
    }
    volume.unmount()
}

fn enter(volume: &mut Volume, folder: &Entry, name: &str) -> Result<Entry> {
    match volume.find(folder, name)? {
        Some(found) => Ok(found),
        None => volume.create(folder, name, DIRECTORY),
    }
}

/// How a disk is called, to tell it apart from the others.
pub fn name(target: &Target) -> String {
    let Label {
        place,
        model,
        serial,
    } = &target.label;
    let mut name = match model.as_str() {
        "" => place.clone(),
        model => format!("{model} ({place})"),
    };
    if !serial.is_empty() {
        name += &format!(", n/s {serial}");
    }
    name
}
