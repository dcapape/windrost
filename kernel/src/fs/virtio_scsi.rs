//! The disks of a VirtIO controller, which are asked with SCSI commands. One request at a time, also
//! among all of them.

use super::disk::{self, Drive, Label, MAX_SECTORS, Result, SECTOR};
use crate::device::{Bell, Shared, wait};
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::println;
use crate::sync::Mutex;
use crate::virtio::{Queue, Virtio};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

const MODELS: [u16; 2] = [0x1048, 0x1004];
/// The first two queues are for other things.
const REQUESTS: u16 = 2;

// Its registers.
const SENSE_SIZE: u64 = 20;
const COMMAND_SIZE: u64 = 24;
const LAST_TARGET: u64 = 30;

const COMMAND: usize = 32;
const SENSE: usize = 96;
/// Whom it is for, its number and how urgent it is, before the command.
const REQUEST: usize = 19 + COMMAND;
const ANSWER: usize = 12 + SENSE;
const ANSWER_AT: usize = 256;

const INQUIRY: u8 = 0x12;
const READ_CAPACITY: u8 = 0x25;
const READ: u8 = 0x28;
const WRITE: u8 = 0x2A;
const FLUSH: u8 = 0x35;

const PATIENCE_MS: u64 = 30_000;

/// A disk of the controller.
pub struct VirtioScsi {
    controller: Arc<Mutex<Controller>>,
    target: u8,
    sectors: u64,
    /// Who makes it and what it is called.
    name: [u8; 24],
}

struct Controller {
    device: Virtio,
    bell: Option<Bell>,
    queue: Queue,
    work: Shared,
    data: Shared,
}

impl VirtioScsi {
    /// The first one.
    pub fn detect() -> Option<Self> {
        Self::find(1).pop()
    }

    pub fn all() -> Vec<Self> {
        Self::find(usize::MAX)
    }

    fn find(most: usize) -> Vec<Self> {
        let Ok(Some((mut controller, last))) = Controller::find() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for target in 0..=last {
            if let Ok(Some((sectors, name))) = controller.identify(target) {
                inventory::add_disk(Some(controller.device.device), &name, sectors);
                found.push((target, sectors, name));
                if found.len() == most {
                    break;
                }
            }
        }
        if !found.is_empty() {
            controller.listen();
        }
        let controller = Arc::new(Mutex::new(controller));
        let disk = |(target, sectors, name)| Self {
            controller: controller.clone(),
            target,
            sectors,
            name,
        };
        found.into_iter().map(disk).collect()
    }
}

impl Controller {
    /// With the number of the last disk that it can have.
    fn find() -> core::result::Result<Option<(Self, u8)>, OutOfMemory> {
        let Some(device) = Virtio::find(&MODELS, 0)? else {
            return Ok(None);
        };
        device.own.write(SENSE_SIZE, SENSE as u32);
        device.own.write(COMMAND_SIZE, COMMAND as u32);
        // It expects all of them, even if they are not used.
        for other in 0..REQUESTS {
            if let Some(other) = device.queue(other)? {
                other.set_notices(false);
            }
        }
        let Some(queue) = device.queue(REQUESTS)? else {
            return Ok(None);
        };
        let last: u16 = device.own.read(LAST_TARGET);
        device.run();
        inventory::attach(device.device, "virtio-scsi");
        let controller = Self {
            device,
            bell: None,
            queue,
            work: Shared::new(ANSWER_AT + ANSWER)?,
            data: Shared::new(MAX_SECTORS * SECTOR)?,
        };
        Ok(Some((controller, last.min(255) as u8)))
    }

    /// From now on it is not asked all the time: it calls.
    fn listen(&mut self) {
        let notices = self.queue.notices();
        notices.set(false);
        self.bell = self.device.cause.map(|cause| {
            let attend = move || {
                let is_own = cause.read::<u8>(0) != 0;
                if is_own {
                    notices.set(false);
                }
                is_own
            };
            Bell::new(self.device.device, attend)
        });
    }

    /// Gives a command and waits for it. The data is in our memory.
    fn run(&mut self, target: u8, command: &[u8], bytes: usize, to_disk: bool) -> Result {
        const PLAIN: u8 = 0x40;
        let mut request = [0; REQUEST];
        request[..4].copy_from_slice(&[1, target, PLAIN, 0]);
        request[19..19 + command.len()].copy_from_slice(command);
        self.work.fill(0, &request);
        // As if it had failed, in case it writes nothing.
        self.work.fill(ANSWER_AT, &[0xFF; ANSWER]);
        let ask = (self.work.address, REQUEST as u32, false);
        let answer = (self.work.address + ANSWER_AT as u64, ANSWER as u32, true);
        let data = (self.data.address, bytes as u32, !to_disk);
        let offered = match (bytes, to_disk) {
            (0, _) => self.queue.offer(&[ask, answer]),
            (_, true) => self.queue.offer(&[ask, data, answer]),
            (_, false) => self.queue.offer(&[ask, answer, data]),
        };
        offered.ok_or(Status::IO_DEVICE_ERROR)?;
        self.queue.ring();
        let notices = self.queue.notices();
        let is_done = || self.queue.take().is_some();
        let has_ended = match &self.bell {
            Some(bell) => bell.wait(PATIENCE_MS, || notices.set(true), is_done),
            None => wait(PATIENCE_MS, is_done),
        };
        notices.set(false);
        if !has_ended {
            return Err(Status::IO_DEVICE_ERROR);
        }
        // What the disk says, and what the controller does.
        match self.work.read::<[u8; 2]>(ANSWER_AT + 10) {
            [0, 0] => Ok(()),
            _ => Err(Status::IO_DEVICE_ERROR),
        }
    }

    /// The first time after switching it on, a disk may answer that it has just been switched on.
    fn insist(&mut self, target: u8, command: &[u8], bytes: usize) -> Result {
        const TIMES: usize = 3;
        let mut result = Ok(());
        for _ in 0..TIMES {
            result = self.run(target, command, bytes, false);
            if result.is_ok() {
                break;
            }
        }
        result
    }

    /// The sectors and the name of a disk, if it is one that can be used.
    fn identify(&mut self, target: u8) -> Result<Option<(u64, [u8; 24])>> {
        const LENGTH: u8 = 36;
        const NOT_A_DISK: u8 = 0x1F;
        let inquiry = [INQUIRY, 0, 0, 0, LENGTH, 0];
        self.run(target, &inquiry, LENGTH as usize, false)?;
        if self.data.read::<u8>(0) & NOT_A_DISK != 0 {
            return Ok(None);
        }
        let mut name = [0; 24];
        self.data.copy_to(8, &mut name);
        self.insist(target, &[READ_CAPACITY, 0, 0, 0, 0, 0, 0, 0, 0, 0], 8)?;
        let [last, size] = self.data.read::<[u32; 2]>(0).map(u32::from_be);
        if size as usize != SECTOR {
            println!("VirtIO: los bloques del disco no son de {SECTOR} bytes");
            return Ok(None);
        }
        // With more than 2 TB it says the highest number, which is enough.
        Ok(Some((last as u64 + 1, name)))
    }

    fn transfer(&mut self, target: u8, command: u8, sector: u32, count: usize) -> Result {
        let [a, b, c, d] = sector.to_be_bytes();
        let [high, low] = (count as u16).to_be_bytes();
        let command = [command, 0, a, b, c, d, 0, high, low, 0];
        self.run(target, &command, count * SECTOR, command[0] == WRITE)
    }
}

impl Drive for VirtioScsi {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        let mut controller = self.controller.lock();
        controller.transfer(self.target, READ, sector, buffer.len())?;
        controller.data.copy_to(0, buffer.as_flattened_mut());
        Ok(())
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result {
        let mut controller = self.controller.lock();
        controller.data.fill(0, data.as_flattened());
        controller.transfer(self.target, WRITE, sector, data.len())
    }

    fn flush(&mut self) -> Result {
        let mut controller = self.controller.lock();
        controller.transfer(self.target, FLUSH, 0, 0)
    }

    fn label(&self) -> Label {
        Label {
            place: alloc::format!("VirtIO {}", self.target),
            model: disk::text(&self.name),
            ..Label::default()
        }
    }
}
