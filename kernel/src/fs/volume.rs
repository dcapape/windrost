//! What a volume can do, whichever its format is: NTFS, which is the one windrost gives, FAT32, which is
//! that of the disks that older versions made, or exFAT. The last two are those of the USB sticks. Those
//! of Btrfs and ZFS, which other systems make, are only read.

use super::bounds::Bounds;
use super::disk::{Disk, SECTOR};
use super::exfat;
use super::fat::{self, Entry, put32};
use super::flight::Flight;
use super::ntfs;
use super::partitions;
use super::unix;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::Status;
use gpt::Guid;

type Result<T = ()> = core::result::Result<T, Status>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Ntfs,
    /// What the versions before NTFS gave. Only the tests ask for it.
    Fat32,
    /// Only of the drives that are plugged in.
    ExFat,
}

/// Why a volume that can be read cannot be changed.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u32)]
pub enum OnlyRead {
    /// Something in it is not right.
    Damaged = 1,
    /// The disk has failed while it was being changed.
    Failed,
    /// Another system has not finished with it: it was taken out without ejecting it.
    InUse,
    /// The log of NTFS has changes that only Windows knows how to finish.
    Log,
    /// Windows is hibernating in it.
    Hibernated,
    /// It is a version of NTFS that is not known how to change.
    Unknown,
    /// windrost only reads that format. The numbers in between are not of a volume.
    Foreign = 9,
}

/// How a volume is made, for `format_at` of each format.
#[derive(Clone, Copy, Default)]
pub struct FormatOptions<'a> {
    /// Its name, or none.
    pub label: &'a str,
    /// Sectors of each cluster, or those that suit its size.
    pub cluster: Option<u32>,
    /// It is for the files of windrost, which then uses a journal and can change it if it is NTFS.
    pub is_own: bool,
}

/// What has the first sector of a disk that may be formatted. Only whoever makes the disk writes it,
/// as `cargo xtask` does: a blank one may be someone's. It says how many sectors there are, so that a
/// copy in another disk is not worth anything.
pub fn permission(sectors: u32, format: Format) -> [u8; SECTOR] {
    let mut sector = [0; SECTOR];
    sector[..16].copy_from_slice(b"MI-OS: FORMATEAR");
    put32(&mut sector, 16, sectors);
    sector[20] = (format == Format::Fat32) as u8;
    sector
}

pub enum Volume {
    Fat(fat::Volume),
    ExFat(exfat::Volume),
    Ntfs(ntfs::Volume),
    Unix(unix::Volume),
}

/// Does the same in all of them.
macro_rules! each {
    ($self:expr, $volume:ident => $action:expr) => {
        match $self {
            Volume::Fat($volume) => $action,
            Volume::ExFat($volume) => $action,
            Volume::Ntfs($volume) => $action,
            Volume::Unix($volume) => $action,
        }
    };
}

impl Volume {
    /// Opens the volume of `C:`, which has to be one of ours: nothing is written on any other disk.
    /// It only formats the disk if whoever made it has left the permission written in it.
    pub fn mount(mut disk: Disk) -> Result<Self> {
        disk.limit(Bounds::default());
        let mut sector = [0; SECTOR];
        disk.read(0, &mut sector)?;
        if sector == permission(disk.sectors, Format::Ntfs) {
            disk = ntfs::format(disk)?;
        } else if sector == permission(disk.sectors, Format::Fat32) {
            disk = fat::format(disk)?;
        }
        match ntfs::is_there(&mut disk)? {
            true => ntfs::Volume::mount(disk).map(Self::Ntfs),
            false => fat::Volume::mount(disk).map(Self::Fat),
        }
    }

    /// Opens the volume of `C:` of an installed system, which is that partition of a GPT disk and no
    /// other. Nothing is written outside of it.
    pub fn mount_partition(mut disk: Disk, id: Guid) -> Result<Self> {
        disk.limit(Bounds::default());
        let place = partitions::find(&mut disk, id)?;
        ntfs::Volume::open_at(disk, &place, true).map(Self::Ntfs)
    }

    /// Opens the volume of a disk of anyone's, without ever formatting it.
    pub fn open(mut disk: Disk) -> Result<Self> {
        disk.limit(Bounds::default());
        if ntfs::is_there(&mut disk)? {
            return ntfs::Volume::open(disk).map(Self::Ntfs);
        }
        if exfat::is_there(&mut disk)? {
            return exfat::Volume::open(disk).map(Self::ExFat);
        }
        match unix::find(&mut disk)? {
            Some(_) => unix::Volume::open(disk).map(Self::Unix),
            None => fat::Volume::open(disk).map(Self::Fat),
        }
    }

    pub fn open_records(disk: Disk, serial: u32) -> Result<Self> {
        fat::Volume::open_records(disk, serial).map(Self::Fat)
    }

    /// The name of its format.
    pub fn system(&self) -> &'static str {
        match self {
            Self::Fat(_) => "FAT32",
            Self::ExFat(_) => "exFAT",
            Self::Ntfs(_) => "NTFS",
            Self::Unix(volume) => volume.system(),
        }
    }

    /// Whether what it has can be changed.
    pub fn can_write(&self) -> bool {
        match self {
            Self::Fat(_) => true,
            _ => self.only_read().is_none(),
        }
    }

    /// Why it cannot be changed, if it cannot.
    pub fn only_read(&self) -> Option<OnlyRead> {
        match self {
            Self::Fat(_) => None,
            Self::ExFat(volume) => volume.only_read(),
            Self::Ntfs(volume) => volume.only_read(),
            Self::Unix(_) => Some(OnlyRead::Foreign),
        }
    }

    pub fn flush(&mut self) -> Result {
        each!(self, volume => volume.flush())
    }

    pub fn tick(&mut self) -> Result {
        each!(self, volume => volume.tick())
    }

    pub fn finish(&mut self) -> Result {
        each!(self, volume => volume.finish())
    }

    pub fn unmount(self) -> Result<Disk> {
        each!(self, volume => volume.unmount())
    }

    /// Clusters it has and sectors in each.
    pub fn geometry(&self) -> (u32, u32) {
        each!(self, volume => volume.geometry())
    }

    /// Its serial number and its name.
    pub fn identity(&mut self) -> Result<(u32, String)> {
        each!(self, volume => volume.identity())
    }

    /// Changes its name.
    pub fn set_label(&mut self, label: &str) -> Result {
        each!(self, volume => volume.set_label(label))
    }

    /// The extended attributes of a file, as they are in the disk.
    pub fn extended(&mut self, entry: &Entry) -> Result<Vec<u8>> {
        match self {
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Err(Status::EXTENDED_NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.extended(entry),
        }
    }

    pub fn set_extended(&mut self, entry: &Entry, data: &[u8], summary: &[u8]) -> Result {
        match self {
            Self::Fat(_) | Self::ExFat(_) if data.is_empty() => Ok(()),
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Err(Status::EXTENDED_NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.set_extended(entry, data, summary),
        }
    }

    pub fn capacity(&self) -> u64 {
        each!(self, volume => volume.capacity())
    }

    pub fn root(&self) -> Entry {
        each!(self, volume => volume.root())
    }

    pub fn is_root(entry: &Entry) -> bool {
        fat::Volume::is_root(entry)
    }

    pub fn free_clusters(&mut self) -> Result<u32> {
        each!(self, volume => volume.free_clusters())
    }

    /// Reads from `offset` and returns how many bytes there were.
    pub fn read(&mut self, entry: &Entry, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        each!(self, volume => volume.read(entry, offset, buffer))
    }

    /// The same read, to be done without holding the volume. `None` if it has to be done here.
    pub fn plan(&mut self, entry: &Entry, offset: u64, length: usize) -> Result<Option<Flight>> {
        each!(self, volume => volume.plan(entry, offset, length))
    }

    /// Writes at `offset`, extending the file if needed.
    pub fn write(&mut self, entry: &mut Entry, offset: u64, data: &[u8]) -> Result {
        each!(self, volume => volume.write(entry, offset, data))
    }

    /// Bytes of each cluster.
    pub fn unit(&self) -> usize {
        each!(self, volume => volume.unit())
    }

    /// Changes the size, and what grows keeps whatever the disk had.
    pub fn reserve(&mut self, entry: &mut Entry, size: u64) -> Result {
        match self {
            Self::Fat(volume) => volume.reserve(entry, size),
            Self::ExFat(volume) => volume.set_size(entry, size),
            // It already remembers up to where it has been written.
            Self::Ntfs(volume) => volume.set_size(entry, size),
            Self::Unix(volume) => volume.set_size(entry, size),
        }
    }

    pub fn clusters(&mut self, entry: &Entry) -> Result<Vec<u32>> {
        match self {
            Self::Fat(volume) => volume.clusters(entry),
            // Only the page file needs them, which is in `C:`.
            Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.clusters(entry),
        }
    }

    /// Reads some clusters already known, without going through the entry of the file.
    pub fn read_at(&mut self, clusters: &[u32], offset: u64, buffer: &mut [u8]) -> Result {
        match self {
            Self::Fat(volume) => volume.read_at(clusters, offset, buffer),
            Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.read_at(clusters, offset, buffer),
        }
    }

    pub fn write_at(&mut self, clusters: &[u32], offset: u64, data: &[u8]) -> Result {
        match self {
            Self::Fat(volume) => volume.write_at(clusters, offset, data),
            Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.write_at(clusters, offset, data),
        }
    }

    /// Changes the size. Whatever grows is zeros.
    pub fn set_size(&mut self, entry: &mut Entry, size: u64) -> Result {
        each!(self, volume => volume.set_size(entry, size))
    }

    /// Contents of a folder, with `.` and `..` if it has them.
    pub fn list(&mut self, directory: &Entry) -> Result<Vec<Entry>> {
        each!(self, volume => volume.list(directory))
    }

    pub fn find(&mut self, directory: &Entry, name: &str) -> Result<Option<Entry>> {
        each!(self, volume => volume.find(directory, name))
    }

    /// Whether an entry is one of those of a folder.
    pub fn is_in(&self, entry: &Entry, folder: &Entry) -> bool {
        match self {
            Self::Fat(_) | Self::ExFat(_) => fat::Volume::is_in(entry, folder),
            Self::Ntfs(_) => ntfs::Volume::is_in(entry, folder),
            Self::Unix(_) => unix::Volume::is_in(entry, folder),
        }
    }

    /// When a folder was created and when it changed, as the disk says. The root of FAT32 has no
    /// dates.
    pub fn times(&mut self, folder: &Entry) -> Result<[i64; 2]> {
        each!(self, volume => volume.times(folder))
    }

    /// Creates a file or a folder. The name must not already exist.
    pub fn create(&mut self, parent: &Entry, name: &str, attributes: u8) -> Result<Entry> {
        self.create_with(parent, name, attributes, None)
    }

    /// The same, and it has that security if the volume keeps it.
    pub fn create_with(
        &mut self,
        parent: &Entry,
        name: &str,
        attributes: u8,
        descriptor: Option<&[u8]>,
    ) -> Result<Entry> {
        match self {
            Self::Fat(volume) => volume.create(parent, name, attributes),
            Self::ExFat(volume) => volume.create(parent, name, attributes),
            Self::Ntfs(volume) => volume.create(parent, name, attributes, descriptor),
            Self::Unix(_) => Err(Status::MEDIA_WRITE_PROTECTED),
        }
    }

    /// Whether each file has its security in the disk. Only in those that can be changed.
    pub fn has_security(&self) -> bool {
        matches!(self, Self::Ntfs(volume) if volume.is_own())
    }

    /// The security descriptor of a file as the disk has it.
    pub fn security(&mut self, entry: &Entry) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Ok(None),
            Self::Ntfs(volume) => volume.security(entry),
        }
    }

    pub fn set_security(&mut self, entry: &Entry, descriptor: &[u8]) -> Result {
        match self {
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.set_security(entry, descriptor),
        }
    }

    /// As if another system had used it. For the tests.
    pub fn set_out(&mut self) {
        if let Self::Ntfs(volume) = self {
            volume.set_out();
        }
    }

    /// Whether another system had used it before it was mounted. Of FAT32 it is not known.
    pub fn was_out(&self) -> bool {
        matches!(self, Self::Ntfs(volume) if volume.was_out())
    }

    /// Renames a file or moves it to another folder. The new name must not exist, unless it is its
    /// own with different case or that of `replaced`, which is deleted. After a power cut either
    /// the old or the new one is there, whole: never neither.
    pub fn rename(
        &mut self,
        entry: &Entry,
        parent: &Entry,
        name: &str,
        replaced: Option<&Entry>,
    ) -> Result<Entry> {
        each!(self, volume => volume.rename(entry, parent, name, replaced))
    }

    /// Gives a file one more name.
    pub fn link(&mut self, entry: &Entry, parent: &Entry, name: &str) -> Result<Entry> {
        match self {
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.link(entry, parent, name),
        }
    }

    /// How many names a file has.
    pub fn links(&mut self, entry: &Entry) -> Result<u32> {
        match self {
            Self::Fat(_) | Self::ExFat(_) => Ok(1),
            Self::Ntfs(volume) => volume.links(entry),
            Self::Unix(volume) => volume.links(entry),
        }
    }

    /// The paths of a file that has several names. Empty if it only has one.
    pub fn paths(&mut self, entry: &Entry) -> Result<Vec<String>> {
        match self {
            Self::Fat(_) | Self::ExFat(_) | Self::Unix(_) => Ok(Vec::new()),
            Self::Ntfs(volume) => volume.paths(entry),
        }
    }

    /// If there are many changes, saves them: what is done next will be saved in the same step.
    pub fn make_room(&mut self) -> Result {
        each!(self, volume => volume.make_room())
    }

    /// Changes the data of an entry, except the name.
    pub fn update(&mut self, entry: &Entry) -> Result {
        each!(self, volume => volume.update(entry))
    }

    /// Turns a file or a folder, which must be empty, into a link.
    pub fn set_link(&mut self, entry: &mut Entry, data: &[u8]) -> Result {
        match self {
            Self::Fat(volume) => volume.set_link(entry, data),
            Self::ExFat(_) | Self::Unix(_) => Err(Status::NOT_SUPPORTED),
            Self::Ntfs(volume) => volume.set_link(entry, data),
        }
    }

    /// Deletes a file, or a folder that is already empty. If it has more names, only this one goes.
    pub fn remove(&mut self, entry: &Entry) -> Result {
        each!(self, volume => volume.remove(entry))
    }

    pub fn is_empty(&mut self, directory: &Entry) -> Result<bool> {
        let entries = self.list(directory)?;
        let mut names = entries.iter().map(|entry| entry.name.as_str());
        Ok(names.all(|name| matches!(name, "." | "..")))
    }

    /// Walks the whole volume and says what is wrong with it. Empty list: nothing.
    pub fn check(&mut self) -> Result<Vec<String>> {
        each!(self, volume => volume.check())
    }
}
