//! An in-memory disk that records everything it is asked to do, so that its power can be cut at any
//! point.

use crate::fs::bounds::Bounds;
use crate::fs::flight::Flights;
use comun::nt::Status;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub const SECTOR: usize = 512;
pub const MAX_SECTORS: usize = 256;

pub type Result<T = ()> = std::result::Result<T, Status>;

/// The kernel keeps count of them; here nobody asks.
pub fn count_read<T>(_sector: u32, _bytes: usize, read: impl FnOnce() -> T) -> T {
    read()
}

/// Only the sectors that are not zero.
pub type Image = HashMap<u32, [u8; SECTOR]>;

pub enum Event {
    Write(u32, Box<[u8; SECTOR]>),
    /// What has been written up to here can no longer be lost.
    Flush,
}

pub struct Disk {
    pub sectors: u32,
    /// None: this disk does one thing at a time.
    pub flights: Option<Arc<Flights>>,
    image: Image,
    events: Rc<RefCell<Vec<Event>>>,
    bounds: Bounds,
}

pub fn store(image: &mut Image, sector: u32, data: &[u8; SECTOR]) {
    if data.iter().all(|&byte| byte == 0) {
        image.remove(&sector);
    } else {
        image.insert(sector, *data);
    }
}

impl Disk {
    pub fn new(sectors: u32, image: Image) -> (Self, Rc<RefCell<Vec<Event>>>) {
        let events = Rc::default();
        let disk = Self {
            sectors,
            flights: None,
            image,
            events: Rc::clone(&events),
            bounds: Bounds::default(),
        };
        (disk, events)
    }

    pub fn whole_size(&self) -> u64 {
        self.sectors.into()
    }

    pub fn limit(&mut self, bounds: Bounds) {
        self.bounds = bounds;
    }

    fn check(&self, sector: u32, bytes: usize) -> Result {
        let end = sector as u64 + (bytes / SECTOR) as u64;
        if end > self.sectors as u64 {
            return Err(Status::IO_DEVICE_ERROR);
        }
        Ok(())
    }

    pub fn read(&mut self, sector: u32, buffer: &mut [u8]) -> Result {
        self.check(sector, buffer.len())?;
        for (number, place) in (sector..).zip(buffer.as_chunks_mut().0) {
            *place = self.image.get(&number).copied().unwrap_or([0; SECTOR]);
        }
        Ok(())
    }

    pub fn write(&mut self, sector: u32, data: &[u8]) -> Result {
        self.check(sector, data.len())?;
        // The kernel would only refuse it, but it should not even try.
        let is_own = self.bounds.allow(sector, data.len().div_ceil(SECTOR));
        assert!(is_own, "se escribe en el sector {sector}");
        let mut events = self.events.borrow_mut();
        for (number, data) in (sector..).zip(data.as_chunks().0) {
            store(&mut self.image, number, data);
            events.push(Event::Write(number, Box::new(*data)));
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result {
        self.events.borrow_mut().push(Event::Flush);
        Ok(())
    }
}
