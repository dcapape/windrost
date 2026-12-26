//! Un disco en memoria que apunta todo lo que se le pide, para poder cortarle la
//! corriente en cualquier punto.

use comun::nt::Status;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const SECTOR: usize = 512;

/// Solo los sectores que no están a cero.
pub type Image = HashMap<u32, [u8; SECTOR]>;

pub enum Event {
    Write(u32, Box<[u8; SECTOR]>),
    /// Lo escrito hasta aquí ya no se pierde.
    Flush,
}

pub struct Disk {
    pub sectors: u32,
    image: Image,
    events: Rc<RefCell<Vec<Event>>>,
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
            image,
            events: Rc::clone(&events),
        };
        (disk, events)
    }

    fn check(&self, sector: u32, bytes: usize) -> Result<(), Status> {
        let end = sector as u64 + (bytes / SECTOR) as u64;
        if end > self.sectors as u64 {
            return Err(Status::IO_DEVICE_ERROR);
        }
        Ok(())
    }

    pub fn read(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Status> {
        self.check(sector, buffer.len())?;
        for (number, place) in (sector..).zip(buffer.as_chunks_mut().0) {
            *place = self.image.get(&number).copied().unwrap_or([0; SECTOR]);
        }
        Ok(())
    }

    pub fn write(&mut self, sector: u32, data: &[u8]) -> Result<(), Status> {
        self.check(sector, data.len())?;
        let mut events = self.events.borrow_mut();
        for (number, data) in (sector..).zip(data.as_chunks().0) {
            store(&mut self.image, number, data);
            events.push(Event::Write(number, Box::new(*data)));
        }
        Ok(())
    }

    pub fn flush(&mut self) -> Result<(), Status> {
        self.events.borrow_mut().push(Event::Flush);
        Ok(())
    }
}
