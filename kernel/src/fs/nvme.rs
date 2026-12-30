//! NVMe disks (NVM Express Base Specification 1.4). One request at a time.

use super::disk::{Drive, MAX_SECTORS, Result, SECTOR};
use crate::arch::pci;
use crate::device::{Bell, Registers, Shared, wait};
use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::println;
use comun::nt::Status;
use core::sync::atomic::{Ordering, fence};

const CLASS: (u16, u8) = (0x0108, 0x02);
const PAGE: usize = PAGE_SIZE as usize;

const CAPABILITIES: u64 = 0x00;
/// They stop the interrupts and let them through again.
const SILENCE: u64 = 0x0C;
const SPEAK: u64 = 0x10;
const CONFIGURATION: u64 = 0x14;
const STATUS: u64 = 0x1C;
const ADMIN_SIZES: u64 = 0x24;
const ADMIN_REQUESTS: u64 = 0x28;
const ADMIN_ANSWERS: u64 = 0x30;
const DOORBELLS: u64 = 0x1000;

const ENABLE: u32 = 1;
/// The sizes of what goes in the queues, as powers of two: 64 and 16 bytes.
const ENTRY_SIZES: u32 = 6 << 16 | 4 << 20;
const READY: u32 = 1;

const REQUEST: usize = 64;
const ANSWER: usize = 16;
/// How many fit in the queues, which take a page each.
const QUEUE: usize = 16;

// Of the queue that manages the others.
const CREATE_REQUESTS: u32 = 0x01;
const CREATE_ANSWERS: u32 = 0x05;
const IDENTIFY: u32 = 0x06;
// Of the queue of the data.
const FLUSH: u32 = 0x00;
const WRITE: u32 = 0x01;
const READ: u32 = 0x02;

const PATIENCE_MS: u64 = 30_000;

/// A queue of requests with that of its answers.
struct Queue {
    number: u32,
    requests: Shared,
    answers: Shared,
    next: usize,
    /// It changes each time that the answers go back to the beginning: that is how a new one is
    /// known.
    phase: u16,
}

impl Queue {
    fn new(number: u32) -> core::result::Result<Self, OutOfMemory> {
        Ok(Self {
            number,
            requests: Shared::new(PAGE)?,
            answers: Shared::new(PAGE)?,
            next: 0,
            phase: 1,
        })
    }
}

pub struct Nvme {
    bell: Option<Bell>,
    registers: Registers,
    /// Bytes from one doorbell to the next one.
    stride: u64,
    admin: Queue,
    queue: Queue,
    data: Shared,
    /// The pages of the data from the second one on, which is what each request needs.
    list: Shared,
    sectors: u64,
    /// The most that it moves at once.
    most: usize,
}

impl Nvme {
    pub fn detect() -> Option<Self> {
        let mut found = pci::devices().filter(|device| device.class() == CLASS);
        found.find_map(|device| {
            device.enable();
            match Self::start(device) {
                Ok(disk) => disk,
                Err(error) => {
                    println!("NVMe: error {:#x}", error.0);
                    None
                }
            }
        })
    }

    fn start(device: pci::Device) -> Result<Option<Self>> {
        let memory = |_: OutOfMemory| Status::NO_MEMORY;
        let size = DOORBELLS + PAGE_SIZE;
        let Some(registers) = Registers::map(device, 0, 0, size).map_err(memory)? else {
            return Ok(None);
        };
        let high: u32 = registers.read(CAPABILITIES + 4);
        let mut disk = Self {
            bell: None,
            registers,
            stride: 4 << (high & 0xF),
            admin: Queue::new(0).map_err(memory)?,
            queue: Queue::new(1).map_err(memory)?,
            data: Shared::new(MAX_SECTORS * SECTOR).map_err(memory)?,
            list: Shared::new(PAGE).map_err(memory)?,
            sectors: 0,
            most: MAX_SECTORS,
        };
        for page in 1..MAX_SECTORS * SECTOR / PAGE {
            let address = disk.data.address + (page * PAGE) as u64;
            disk.list.write((page - 1) * 8, address);
        }
        disk.reset()?;
        disk.create_queue()?;
        disk.identify()?;
        if disk.sectors != 0 {
            let attend = move || {
                // It does not say whether it has called, only whether it could.
                let is_own = registers.read::<u32>(SILENCE) & 1 == 0;
                registers.write(SILENCE, 1_u32);
                is_own
            };
            disk.bell = Some(Bell::new(device, attend));
        }
        Ok((disk.sectors != 0).then_some(disk))
    }

    fn become_ready(&self, ready: u32) -> Result {
        let is_so = || self.registers.read::<u32>(STATUS) & READY == ready;
        match wait(PATIENCE_MS, is_so) {
            true => Ok(()),
            false => Err(Status::IO_DEVICE_ERROR),
        }
    }

    /// The firmware may have been using it.
    fn reset(&self) -> Result {
        let registers = self.registers;
        let old: u32 = registers.read(CONFIGURATION);
        registers.write(CONFIGURATION, old & !ENABLE);
        self.become_ready(0)?;
        let last = QUEUE as u32 - 1;
        registers.write(ADMIN_SIZES, last << 16 | last);
        registers.write_long(ADMIN_REQUESTS, self.admin.requests.address);
        registers.write_long(ADMIN_ANSWERS, self.admin.answers.address);
        registers.write(CONFIGURATION, ENTRY_SIZES | ENABLE);
        self.become_ready(READY)?;
        registers.write(SILENCE, 1_u32);
        Ok(())
    }

    /// Hands over a request and waits for its answer.
    fn run(&mut self, is_admin: bool, request: [u32; 16]) -> Result {
        let queue = if is_admin {
            &mut self.admin
        } else {
            &mut self.queue
        };
        let doorbell = |answers: u32| DOORBELLS + (queue.number * 2 + answers) as u64 * self.stride;
        let (requests_bell, answers_bell) = (doorbell(0), doorbell(1));
        queue.requests.write(queue.next * REQUEST, request);
        fence(Ordering::SeqCst);
        let at = queue.next * ANSWER;
        let next = (queue.next + 1) % QUEUE;
        self.registers.write(requests_bell, next as u32);
        let status = || queue.answers.read::<u16>(at + 14);
        let is_done = || status() & 1 == queue.phase;
        let ask = || self.registers.write(SPEAK, 1_u32);
        let has_ended = match &self.bell {
            Some(bell) => bell.wait(PATIENCE_MS, ask, is_done),
            None => wait(PATIENCE_MS, is_done),
        };
        if !has_ended {
            return Err(Status::IO_DEVICE_ERROR);
        }
        fence(Ordering::SeqCst);
        let status = status() >> 1;
        queue.next = next;
        if next == 0 {
            queue.phase ^= 1;
        }
        self.registers.write(answers_bell, next as u32);
        match status & 0x7FF {
            0 => Ok(()),
            _ => Err(Status::IO_DEVICE_ERROR),
        }
    }

    fn create_queue(&mut self) -> Result {
        const TOGETHER: u32 = 1;
        const WITH_INTERRUPTS: u32 = 1 << 1;
        let size = (QUEUE as u32 - 1) << 16 | self.queue.number;
        let kinds = [
            (
                CREATE_ANSWERS,
                self.queue.answers.address,
                TOGETHER | WITH_INTERRUPTS,
            ),
            // It says which queue the answers go to.
            (
                CREATE_REQUESTS,
                self.queue.requests.address,
                self.queue.number << 16 | TOGETHER,
            ),
        ];
        for (command, address, flags) in kinds {
            let mut request = [0; 16];
            request[0] = command;
            request[6..8].copy_from_slice(&[address as u32, (address >> 32) as u32]);
            request[10..12].copy_from_slice(&[size, flags]);
            self.run(true, request)?;
        }
        Ok(())
    }

    /// Asks for a page about the controller or about its first disk.
    fn ask(&mut self, what: u32) -> Result {
        const CONTROLLER: u32 = 1;
        let mut request = [0; 16];
        request[0] = IDENTIFY;
        request[1] = (what != CONTROLLER) as u32;
        let address = self.data.address;
        request[6..8].copy_from_slice(&[address as u32, (address >> 32) as u32]);
        request[10] = what;
        self.run(true, request)
    }

    fn identify(&mut self) -> Result {
        const MOST: usize = 77;
        const FORMAT: usize = 26;
        const FORMATS: usize = 128;
        self.ask(1)?;
        // A power of two, in pages, or zero if it has no limit.
        let most = self.data.read::<u8>(MOST) as u32;
        if most != 0 {
            let sectors = (PAGE / SECTOR).checked_shl(most).unwrap_or(MAX_SECTORS);
            self.most = sectors.min(MAX_SECTORS);
        }
        self.ask(0)?;
        let format = self.data.read::<u8>(FORMAT) & 0xF;
        let size = self.data.read::<u8>(FORMATS + format as usize * 4 + 2);
        if 1_usize.checked_shl(size as u32) != Some(SECTOR) {
            println!("NVMe: sus bloques no son de {SECTOR} bytes");
            return Ok(());
        }
        self.sectors = self.data.read(0);
        Ok(())
    }

    fn transfer(&mut self, command: u32, sector: u32, count: usize) -> Result {
        let bytes = count * SECTOR;
        let first = self.data.address;
        let second = match bytes.div_ceil(PAGE) {
            0 | 1 => 0,
            2 => first + PAGE_SIZE,
            _ => self.list.address,
        };
        let halves = |address: u64| [address as u32, (address >> 32) as u32];
        let mut request = [0; 16];
        request[0] = command;
        request[1] = 1;
        if count != 0 {
            request[6..8].copy_from_slice(&halves(first));
            request[8..10].copy_from_slice(&halves(second));
            request[10] = sector;
            request[12] = count as u32 - 1;
        }
        self.run(false, request)
    }
}

impl Drive for Nvme {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, mut sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        for part in buffer.chunks_mut(self.most) {
            self.transfer(READ, sector, part.len())?;
            self.data.copy_to(0, part.as_flattened_mut());
            sector += part.len() as u32;
        }
        Ok(())
    }

    fn write(&mut self, mut sector: u32, data: &[[u8; SECTOR]]) -> Result {
        for part in data.chunks(self.most) {
            self.data.fill(0, part.as_flattened());
            self.transfer(WRITE, sector, part.len())?;
            sector += part.len() as u32;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result {
        self.transfer(FLUSH, 0, 0)
    }
}
