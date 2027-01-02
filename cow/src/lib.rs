//! Btrfs and ZFS, only to read them. Both are copy-on-write: what is in use is never written over, so
//! what the last finished change left is always whole, even if the disk was unplugged in the middle of
//! another one. What was still only in their logs is not seen.
//!
//! It does not depend on the kernel: whoever uses it brings a [`Source`], which cannot be written. All
//! that is read is checked, with the checksums of the volume, before it is believed.
//!
//! Only volumes that are whole in one disk: mirrors too, but not what is shared out between several.

#![no_std]

extern crate alloc;

pub mod btrfs;
mod bytes;
mod cache;
pub mod hash;
pub mod unpack;
pub mod zfs;

use alloc::string::String;
use alloc::vec::Vec;

/// A disk or a partition. What is asked for always starts and ends in a multiple of [`SECTOR`].
pub trait Source {
    type Error;
    /// In bytes.
    fn size(&self) -> u64;
    fn read(&mut self, at: u64, data: &mut [u8]) -> core::result::Result<(), Self::Error>;
}

pub const SECTOR: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error<E> {
    /// What the disk says.
    Disk(E),
    /// There is no volume of this kind.
    Missing,
    /// Something in it is not as it should be.
    Damaged,
    /// It uses something that is not known.
    Unknown,
    /// A part of it is in another disk.
    Elsewhere,
    Encrypted,
    /// It is not a folder, or it is not a file.
    WrongKind,
}

pub type Result<T, E> = core::result::Result<T, Error<E>>;

/// A file or a folder: in which tree, which is a subvolume or a dataset, and its number there.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Id {
    pub tree: u64,
    pub number: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Folder,
    Link,
    /// A device, a pipe or a socket.
    Other,
}

impl Kind {
    /// From the mode that Unix gives to each file.
    fn of_mode(mode: u64) -> Self {
        match mode & 0o170_000 {
            0o100_000 => Self::File,
            0o040_000 => Self::Folder,
            0o120_000 => Self::Link,
            _ => Self::Other,
        }
    }
}

/// Seconds since 1970, and nanoseconds.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Time {
    pub seconds: i64,
    pub nanoseconds: u32,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    pub size: u64,
    /// How many names it has.
    pub links: u32,
    pub created: Time,
    pub modified: Time,
}

/// What a folder has. The names are bytes, which are nearly always UTF-8.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    pub name: Vec<u8>,
    pub id: Id,
}

/// What a volume says of itself.
#[derive(Clone, Debug)]
pub struct About {
    pub label: String,
    pub id: u64,
    /// In bytes.
    pub size: u64,
    pub free: u64,
}

/// The largest target of a link that is believed.
const LONGEST_LINK: u64 = 4096;

/// Any of both.
pub enum Volume<S: Source> {
    Btrfs(btrfs::Volume<S>),
    Zfs(zfs::Volume<S>),
}

macro_rules! each {
    ($self:expr, $volume:ident => $action:expr) => {
        match $self {
            Volume::Btrfs($volume) => $action,
            Volume::Zfs($volume) => $action,
        }
    };
}

/// Which of both there is, by its marks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Btrfs,
    Zfs,
}

pub fn look<S: Source>(source: &mut S) -> Result<Option<Format>, S::Error> {
    if btrfs::is_there(source)? {
        return Ok(Some(Format::Btrfs));
    }
    Ok(zfs::is_there(source)?.then_some(Format::Zfs))
}

impl<S: Source> Volume<S> {
    pub fn open(mut source: S) -> Result<Self, S::Error> {
        match look(&mut source)? {
            Some(Format::Btrfs) => btrfs::Volume::open(source).map(Self::Btrfs),
            Some(Format::Zfs) => zfs::Volume::open(source).map(Self::Zfs),
            None => Err(Error::Missing),
        }
    }

    pub fn format(&self) -> Format {
        match self {
            Self::Btrfs(_) => Format::Btrfs,
            Self::Zfs(_) => Format::Zfs,
        }
    }

    /// The disk, for something else.
    pub fn into_source(self) -> S {
        each!(self, volume => volume.source)
    }

    pub fn about(&self) -> &About {
        each!(self, volume => volume.about())
    }

    pub fn root(&self) -> Id {
        each!(self, volume => volume.root())
    }

    pub fn node(&mut self, id: Id) -> Result<Node, S::Error> {
        each!(self, volume => volume.node(id))
    }

    /// Without `.` and `..`.
    pub fn list(&mut self, folder: Id) -> Result<Vec<Item>, S::Error> {
        each!(self, volume => volume.list(folder))
    }

    /// Reads from `offset`, and returns how many bytes there were.
    pub fn read(&mut self, file: Id, offset: u64, data: &mut [u8]) -> Result<usize, S::Error> {
        each!(self, volume => volume.read(file, offset, data))
    }

    /// Where a link leads.
    pub fn target(&mut self, link: Id) -> Result<Vec<u8>, S::Error> {
        each!(self, volume => volume.target(link))
    }
}
