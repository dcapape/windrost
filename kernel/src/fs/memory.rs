//! A disk that only exists in memory: what is written on it is lost when the machine is turned off.

use super::disk::{Drive, Result, SECTOR};
use super::volume::{Format, permission};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PER_PAGE: usize = PAGE_SIZE as usize / SECTOR;
/// What a page that nobody has written yet has instead of an address.
const BLANK: u64 = 0;

/// How many pages have been taken.
static TAKEN: AtomicUsize = AtomicUsize::new(0);

pub fn taken() -> usize {
    TAKEN.load(Relaxed)
}

pub struct Memory {
    /// The address of each page. They are only taken when there is something to keep in them.
    pages: Vec<u64>,
}

impl Memory {
    /// It comes with the permission to format it.
    pub fn new(sectors: u32) -> Result<Self> {
        let count = sectors as usize / PER_PAGE;
        let mut pages = Vec::new();
        pages
            .try_reserve_exact(count)
            .map_err(|_| Status::NO_MEMORY)?;
        pages.resize(count, BLANK);
        let mut memory = Self { pages };
        let first = permission(memory.sectors() as u32, Format::Ntfs);
        memory.write(0, &[first])?;
        Ok(memory)
    }
}

/// The page of a sector, and which one of those of that page it is.
fn place(sector: usize) -> (usize, usize) {
    (sector / PER_PAGE, sector % PER_PAGE)
}

impl Drive for Memory {
    fn sectors(&self) -> u64 {
        (self.pages.len() * PER_PAGE) as u64
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        for (sector, data) in (sector as usize..).zip(buffer) {
            let (page, at) = place(sector);
            *data = match self.pages[page] {
                BLANK => [0; SECTOR],
                // SAFETY: the page is of this disk, and `at` is one of its sectors.
                phys => unsafe { phys_to_virt::<[u8; SECTOR]>(phys).add(at).read() },
            };
        }
        Ok(())
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result {
        for (sector, data) in (sector as usize..).zip(data) {
            let (page, at) = place(sector);
            let page = &mut self.pages[page];
            if *page == BLANK {
                if data.iter().all(|&byte| byte == 0) {
                    continue;
                }
                *page = frames::allocate_spare().map_err(|_| Status::DISK_FULL)?;
                TAKEN.fetch_add(1, Relaxed);
            }
            // SAFETY: as in `read`.
            unsafe { phys_to_virt::<[u8; SECTOR]>(*page).add(at).write(*data) };
        }
        Ok(())
    }

    fn flush(&mut self) -> Result {
        Ok(())
    }
}
