//! NVMe disks (NVM Express Base Specification 1.4). One request at a time, except for the reads of
//! contents, which have their own queue.

use super::disk::{self, Drive, Label, MAX_SECTORS, Result, SECTOR};
use super::flight::Reads;
use crate::arch::pci;
use crate::device::{Bell, Registers, Shared, wait};
use crate::inventory;
use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::println;
use crate::scheduler;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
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
    bell: Option<Arc<Bell>>,
    reader: Option<Arc<Reader>>,
    registers: Registers,
    /// Bytes from one doorbell to the next one.
    stride: u64,
    admin: Queue,
    queue: Queue,
    data: Shared,
    /// The pages of the data from the second one on, which is what each request needs.
    list: Shared,
    sectors: u64,
    name: [u8; 40],
    label: Label,
    /// The most that it moves at once.
    most: usize,
}

impl Nvme {
    /// The first one.
    pub fn detect() -> Option<Self> {
        Self::find().next()
    }

    pub fn all() -> Vec<Self> {
        Self::find().collect()
    }

    fn find() -> impl Iterator<Item = Self> {
        let found = pci::devices().filter(|device| device.class() == CLASS);
        found.filter_map(|device| {
            device.enable();
            match Self::start(device) {
                Ok(disk) => {
                    if let Some(disk) = &disk {
                        inventory::attach(device, "nvme");
                        inventory::add_disk(Some(device), &disk.name, disk.sectors);
                    }
                    disk
                }
                Err(error) => {
                    inventory::fail(device, "nvme");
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
            reader: None,
            registers,
            stride: 4 << (high & 0xF),
            admin: Queue::new(0).map_err(memory)?,
            queue: Queue::new(1).map_err(memory)?,
            data: Shared::new(MAX_SECTORS * SECTOR).map_err(memory)?,
            list: Shared::new(PAGE).map_err(memory)?,
            sectors: 0,
            name: [0; 40],
            label: Label::default(),
            most: MAX_SECTORS,
        };
        fill_list(&disk.data, &disk.list);
        disk.reset()?;
        disk.create_queue()?;
        disk.identify()?;
        disk.label.place = alloc::format!("NVMe {}", device.place());
        if disk.sectors != 0 {
            let attend = move || {
                // It does not say whether it has called, only whether it could.
                let is_own = registers.read::<u32>(SILENCE) & 1 == 0;
                registers.write(SILENCE, 1_u32);
                is_own
            };
            let bell = Arc::new(Bell::new(device, attend));
            disk.bell = Some(bell.clone());
            // Without it, they wait for each other like the rest.
            disk.reader = disk.create_reader(bell).ok().map(Arc::new);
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

    fn create_reader(&mut self, bell: Arc<Bell>) -> Result<Reader> {
        const SET_FEATURES: u32 = 0x09;
        const QUEUES: u32 = 7;
        let memory = |_: OutOfMemory| Status::NO_MEMORY;
        // Two of each kind, counting from zero. Some have them without being asked.
        let mut request = [0; 16];
        request[0] = SET_FEATURES;
        request[10..12].copy_from_slice(&[QUEUES, 1 << 16 | 1]);
        _ = self.run(true, request);
        let queue = Queue::new(2).map_err(memory)?;
        self.create(&queue)?;
        let slot = |_| Ok((Shared::new(MAX_SECTORS * SECTOR)?, Shared::new(PAGE)?));
        let slots: core::result::Result<Vec<_>, _> = (0..SLOTS).map(slot).collect();
        let slots = slots.map_err(memory)?;
        for (data, list) in &slots {
            fill_list(data, list);
        }
        Ok(Reader {
            bell,
            registers: self.registers,
            doorbells: [0, 1].map(|answers| self.doorbell(queue.number, answers)),
            most: self.most,
            slots,
            progress: SpinLock::new(Progress {
                queue,
                last: 0,
                free: (0..SLOTS).collect(),
                ended: [None; SLOTS],
                is_broken: false,
            }),
        })
    }

    fn doorbell(&self, queue: u32, answers: u32) -> u64 {
        DOORBELLS + (queue * 2 + answers) as u64 * self.stride
    }

    fn create_queue(&mut self) -> Result {
        let queue = Queue { ..self.queue };
        self.create(&queue)
    }

    fn create(&mut self, queue: &Queue) -> Result {
        const TOGETHER: u32 = 1;
        const WITH_INTERRUPTS: u32 = 1 << 1;
        let size = (QUEUE as u32 - 1) << 16 | queue.number;
        let kinds = [
            (
                CREATE_ANSWERS,
                queue.answers.address,
                TOGETHER | WITH_INTERRUPTS,
            ),
            // It says which queue the answers go to.
            (
                CREATE_REQUESTS,
                queue.requests.address,
                queue.number << 16 | TOGETHER,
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
        const NAME: usize = 24;
        const SERIAL: usize = 4;
        const FORMAT: usize = 26;
        const FORMATS: usize = 128;
        self.ask(1)?;
        self.data.copy_to(NAME, &mut self.name);
        let mut serial = [0; 20];
        self.data.copy_to(SERIAL, &mut serial);
        self.label.model = disk::text(&self.name);
        self.label.serial = disk::text(&serial);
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
        let request = request(command, sector, count, &self.data, &self.list);
        self.run(false, request)
    }
}

/// The pages of the data from the second one on.
fn fill_list(data: &Shared, list: &Shared) {
    for page in 1..MAX_SECTORS * SECTOR / PAGE {
        list.write((page - 1) * 8, data.address + (page * PAGE) as u64);
    }
}

/// Moving some sectors between the disk and that memory.
fn request(command: u32, sector: u32, count: usize, data: &Shared, list: &Shared) -> [u32; 16] {
    let second = match (count * SECTOR).div_ceil(PAGE) {
        0 | 1 => 0,
        2 => data.address + PAGE_SIZE,
        _ => list.address,
    };
    let halves = |address: u64| [address as u32, (address >> 32) as u32];
    let mut request = [0; 16];
    request[0] = command;
    request[1] = 1;
    if count != 0 {
        request[6..8].copy_from_slice(&halves(data.address));
        request[8..10].copy_from_slice(&halves(second));
        request[10] = sector;
        request[12] = count as u32 - 1;
    }
    request
}

/// How many reads there can be under way. They fit in the queue.
const SLOTS: usize = 8;

/// The queue of the reads of contents. Whoever looks at it takes note of all that has ended, also of
/// what others are waiting for.
struct Reader {
    bell: Arc<Bell>,
    registers: Registers,
    /// That of the requests and that of the answers.
    doorbells: [u64; 2],
    most: usize,
    /// The data of each one, and its list of pages.
    slots: Vec<(Shared, Shared)>,
    progress: SpinLock<Progress>,
}

struct Progress {
    /// Its `next` is that of the answers.
    queue: Queue,
    /// Where the next request goes.
    last: usize,
    free: Vec<usize>,
    /// How each one has ended.
    ended: [Option<u16>; SLOTS],
    /// One has never ended, and its memory cannot be used again. No more are started.
    is_broken: bool,
}

impl Reader {
    /// The key of whoever waits for a slot.
    fn key(&self) -> usize {
        &raw const self.progress as usize
    }

    fn take_slot(&self) -> Result<usize> {
        loop {
            {
                let mut progress = self.progress.lock();
                if progress.is_broken {
                    return Err(Status::IO_DEVICE_ERROR);
                }
                if let Some(slot) = progress.free.pop() {
                    return Ok(slot);
                }
            }
            scheduler::block_while(self.key(), || {
                let progress = self.progress.lock();
                progress.free.is_empty() && !progress.is_broken
            });
        }
    }

    fn give_back(&self, slot: usize) {
        self.progress.lock().free.push(slot);
        scheduler::wake_one(self.key());
    }

    fn hand_over(&self, slot: usize, mut request: [u32; 16]) {
        request[0] |= (slot as u32) << 16;
        let mut progress = self.progress.lock();
        progress.ended[slot] = None;
        let at = progress.last * REQUEST;
        progress.queue.requests.write(at, request);
        fence(Ordering::SeqCst);
        progress.last = (progress.last + 1) % QUEUE;
        self.registers
            .write(self.doorbells[0], progress.last as u32);
    }

    /// Whether that one has ended.
    fn look(&self, slot: usize) -> bool {
        let mut others = false;
        let has_ended = {
            let mut progress = self.progress.lock();
            let mut is_any = false;
            loop {
                let queue = &progress.queue;
                let at = queue.next * ANSWER;
                let status: u16 = queue.answers.read(at + 14);
                if status & 1 != queue.phase {
                    break;
                }
                fence(Ordering::SeqCst);
                let which = queue.answers.read::<u16>(at + 12) as usize;
                if let Some(ended) = progress.ended.get_mut(which) {
                    *ended = Some(status >> 1);
                }
                others |= which != slot;
                is_any = true;
                let queue = &mut progress.queue;
                queue.next = (queue.next + 1) % QUEUE;
                queue.phase ^= (queue.next == 0) as u16;
            }
            if is_any {
                let next = progress.queue.next as u32;
                self.registers.write(self.doorbells[1], next);
            }
            progress.ended[slot].is_some()
        };
        if others {
            // The disk does not call for them any more.
            self.bell.ring();
        }
        has_ended
    }

    fn read_part(&self, slot: usize, sector: u32, part: &mut [[u8; SECTOR]]) -> Result {
        let (data, list) = &self.slots[slot];
        self.hand_over(slot, request(READ, sector, part.len(), data, list));
        let ask = || self.registers.write(SPEAK, 1_u32);
        self.bell.wait(PATIENCE_MS, ask, || self.look(slot));
        fence(Ordering::SeqCst);
        match self.progress.lock().ended[slot] {
            Some(status) if status & 0x7FF == 0 => {}
            _ => return Err(Status::IO_DEVICE_ERROR),
        }
        data.copy_to(0, part.as_flattened_mut());
        Ok(())
    }
}

impl Reads for Reader {
    fn read(&self, mut sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        let slot = self.take_slot()?;
        let mut result = Ok(());
        for part in buffer.chunks_mut(self.most) {
            result = self.read_part(slot, sector, part);
            if result.is_err() {
                break;
            }
            sector += part.len() as u32;
        }
        if self.progress.lock().ended[slot].is_some() {
            self.give_back(slot);
        } else {
            self.progress.lock().is_broken = true;
            scheduler::wake(self.key());
        }
        result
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

    fn reads(&self) -> Option<Arc<dyn Reads>> {
        let reader = self.reader.clone()?;
        Some(reader)
    }

    fn flush(&mut self) -> Result {
        self.transfer(FLUSH, 0, 0)
    }

    fn label(&self) -> Label {
        self.label.clone()
    }
}
