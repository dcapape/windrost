//! The page file, `C:\pagefile.sys`: where the memory that programs have gone longest without using goes when there
//! is not enough. As in Windows, nobody else can open it while the system is running.

use super::{OpenFile, OpenOptions, Result, WRITE_ACCESS, open, split_drive, with_files};
use crate::limine;
use alloc::vec::Vec;
use comun::nt::{Status, file};

const HIDDEN_AND_SYSTEM: u32 = 0x06;

pub struct PageFile {
    /// Without sharing anything: as long as it is there, neither its place on the disk nor what it
    /// holds, which belongs to every program, is within anyone's reach.
    file: OpenFile,
    clusters: Vec<u32>,
}

impl PageFile {
    /// It starts empty: what it had was from before powering off.
    pub fn create(path: &str) -> Result<Self> {
        let (letter, _) = split_drive(path)?;
        // Another drive may be unplugged at any time.
        if letter != 'C' || limine::has(limine::IN_MEMORY) {
            return Err(Status::NOT_SUPPORTED);
        }
        let options = OpenOptions {
            access: file::READ_DATA | WRITE_ACCESS,
            share: 0,
            disposition: file::OPEN_IF,
            options: file::NON_DIRECTORY_FILE,
            attributes: HIDDEN_AND_SYSTEM,
        };
        let (file, _) = open(path, &options)?;
        file.set_size(0)?;
        Ok(Self {
            file,
            clusters: Vec::new(),
        })
    }

    /// The size it could reach if it took up all that is free on the disk.
    pub fn room() -> Result<u64> {
        with_files(|files| {
            let free = files.volume.free_clusters()? as u64;
            Ok(free * files.volume.unit() as u64)
        })
    }

    /// What it gains keeps what the disk had: it is always written before being read.
    pub fn grow(&mut self, size: u64) -> Result {
        let id = self.file.id;
        self.clusters = with_files(|files| {
            let mut entry = files.shared(id)?.entry.clone();
            let result = files.volume.reserve(&mut entry, size);
            files.shared(id)?.entry = entry.clone();
            result?;
            files.volume.clusters(&entry)
        })?;
        Ok(())
    }

    pub fn read(&self, offset: u64, buffer: &mut [u8]) -> Result {
        with_files(|files| files.volume.read_at(&self.clusters, offset, buffer))
    }

    pub fn write(&self, offset: u64, data: &[u8]) -> Result {
        with_files(|files| files.volume.write_at(&self.clusters, offset, data))
    }
}
