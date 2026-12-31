//! The memory that a program hands out itself (AWE).

use super::*;
use comun::nt::memory::physical;

impl Call<'_> {
    pub fn physical_pages(&self) -> Result<Status> {
        /// Of what is asked for in a call.
        const MOST: u64 = 0x10_0000;
        security::need(comun::privilege::LOCK_MEMORY)?;
        let operation = self.arg(0)? as u32;
        let process = self.memory_owner(1, rights::process::MEMORY)?;
        let (count, numbers_at) = (self.arg(2)?, self.arg(3)?);
        match operation {
            physical::ALLOCATE => {
                let wanted: u64 = self.read(count)?;
                let room = alloc::vec![0_u64; wanted.min(MOST) as usize];
                // If there is nowhere to write them, it had better be known before.
                self.write_many(numbers_at, &room)?;
                let numbers = process.space.lock().allocate_physical(room.len())?;
                self.write_many(numbers_at, &numbers)?;
                self.write(count, numbers.len() as u64)?;
            }
            physical::FREE => {
                let wanted: u64 = self.read(count)?;
                let numbers = self.read_many(numbers_at, wanted.min(MOST) as usize)?;
                let freed = process.space.lock().free_physical(&numbers);
                self.write(count, freed as u64)?;
                if freed < wanted as usize {
                    return Err(Status::INVALID_PARAMETER);
                }
            }
            physical::MAP | physical::SCATTER => {
                if count > MOST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let place = self.arg(4)?;
                let numbers = match numbers_at {
                    0 => alloc::vec![0; count as usize],
                    _ => self.read_many(numbers_at, count as usize)?,
                };
                let pages: Vec<u64> = if operation == physical::MAP {
                    let next = |at| place.checked_add(at * crate::memory::PAGE_SIZE);
                    let pages: Option<_> = (0..count).map(next).collect();
                    pages.ok_or(Status::INVALID_PARAMETER)?
                } else {
                    self.read_many(place, count as usize)?
                };
                process.space.lock().map_physical(&pages, &numbers)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }
}
