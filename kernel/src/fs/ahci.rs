//! SATA disks, through a controller with the AHCI interface (Serial ATA AHCI 1.3.1 specification).
//! One request at a time.

use super::disk::{self, Drive, Label, MAX_SECTORS, Result, SECTOR};
use crate::arch::pci::{self, Device};
use crate::device::{Bell, Registers, Shared, wait};
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::sync::atomic::{AtomicU32, Ordering, fence};

/// Mass storage, SATA, and with this interface.
const CLASS: (u16, u8) = (0x0106, 0x01);
const REGIONS: u8 = 5;

const CAPABILITIES: u64 = 0x00;
const CONTROL: u64 = 0x04;
/// Which ports want attention. It is cleared by writing ones.
const CALLING: u64 = 0x08;
const PORTS_PRESENT: u64 = 0x0C;
const LONG_ADDRESSES: u32 = 1 << 31;
const CONTROL_ON: u32 = 1 << 31;
const CONTROL_INTERRUPTS: u32 = 1 << 1;

const FIRST_PORT: u64 = 0x100;
const PORT_SIZE: u64 = 0x80;
const PORTS: u64 = 32;

// Within a port.
const LIST: u64 = 0x00;
const RECEIVED: u64 = 0x08;
const INTERRUPTS: u64 = 0x10;
const INTERRUPTS_WANTED: u64 = 0x14;
const COMMAND: u64 = 0x18;
const TASK: u64 = 0x20;
const SIGNATURE: u64 = 0x24;
const LINK: u64 = 0x28;
const ERRORS: u64 = 0x30;
const ISSUED: u64 = 0x38;

const START: u32 = 1 << 0;
const SPIN_UP: u32 = 1 << 1;
const POWER_UP: u32 = 1 << 2;
const RECEIVE: u32 = 1 << 4;
const RECEIVING: u32 = 1 << 14;
const RUNNING: u32 = 1 << 15;

const LINK_READY: u32 = 3;
const HARD_DISK: u32 = 0x0000_0101;
const TASK_BUSY: u32 = 0x88;
const TASK_ERROR: u32 = 0x01;
/// The disk has refused the command, or the controller has had a problem of its own.
const FAILED: u32 = 0x7800_0000;
/// The disk has finished, whether it moved data or not.
const FINISHED: u32 = 0b1111;

const IDENTIFY: u8 = 0xEC;
/// Where it says what it is called.
const NAME: usize = 27 * 2;
const SERIAL: usize = 10 * 2;
const READ: u8 = 0x25;
const WRITE: u8 = 0x35;
const FLUSH: u8 = 0xEA;

// Where each thing is in the memory for the controller.
const LIST_AT: usize = 0;
const RECEIVED_AT: usize = 0x400;
const TABLE_AT: usize = 0x800;
const PIECES_AT: usize = TABLE_AT + 0x80;

const PATIENCE_MS: u64 = 5000;
/// The disk may have to save all it had, or belong to a virtual machine whose computer is busy.
const DATA_PATIENCE_MS: u64 = 30_000;

/// Turning the interrupts on or off, and clearing what they were for, is done by only one at a time: if
/// not, that of a command could be taken for that of the previous one, and go on calling.
static CHANGING: SpinLock<()> = SpinLock::new(());

pub struct Ahci {
    registers: Registers,
    index: u64,
    port: Registers,
    bell: Option<Bell>,
    /// What the port had in `INTERRUPTS` when it was attended, which clears it.
    attended: Arc<AtomicU32>,
    work: Shared,
    data: Shared,
    sectors: u64,
    label: Label,
}

impl Ahci {
    /// The first one.
    pub fn detect() -> Option<Self> {
        Self::find(1).pop()
    }

    pub fn all() -> Vec<Self> {
        Self::find(usize::MAX)
    }

    fn find(most: usize) -> Vec<Self> {
        let mut found = Vec::new();
        // Without memory for the rest, those that there are.
        _ = Self::find_into(&mut found, most);
        found
    }

    fn find_into(found: &mut Vec<Self>, most: usize) -> core::result::Result<(), OutOfMemory> {
        for device in pci::devices().filter(|device| device.class() == CLASS) {
            device.enable();
            inventory::attach(device, "ahci");
            let size = FIRST_PORT + PORTS * PORT_SIZE;
            let Some(registers) = Registers::map(device, REGIONS, 0, size)? else {
                continue;
            };
            let control: u32 = registers.read(CONTROL);
            registers.write(CONTROL, (control | CONTROL_ON) & !CONTROL_INTERRUPTS);
            let present: u32 = registers.read(PORTS_PRESENT);
            let reaches_all = registers.read::<u32>(CAPABILITIES) & LONG_ADDRESSES != 0;
            for index in (0..PORTS).filter(|index| present >> index & 1 != 0) {
                let port = registers.from(FIRST_PORT + index * PORT_SIZE);
                let is_ready = port.read::<u32>(LINK) & 0xF == LINK_READY;
                if !is_ready || port.read::<u32>(SIGNATURE) != HARD_DISK {
                    continue;
                }
                let work = Shared::new(TABLE_AT + 0x100)?;
                let data = Shared::new(MAX_SECTORS * SECTOR)?;
                if !reaches_all && !(work.is_low() && data.is_low()) {
                    continue;
                }
                let mut disk = Self {
                    registers,
                    index,
                    port,
                    bell: None,
                    attended: Arc::default(),
                    work,
                    data,
                    sectors: 0,
                    label: Label::default(),
                };
                if disk.start().is_ok() && disk.identify().is_ok() && disk.sectors != 0 {
                    // As in IDE, with the letters of each pair the other way round.
                    let turn = |letters: &mut [u8]| {
                        let pairs = letters.as_chunks_mut::<2>().0;
                        pairs.iter_mut().for_each(|pair| pair.reverse());
                    };
                    let (mut name, mut serial) = ([0; 40], [0; 20]);
                    disk.data.copy_to(NAME, &mut name);
                    disk.data.copy_to(SERIAL, &mut serial);
                    turn(&mut name);
                    turn(&mut serial);
                    disk.label = Label {
                        place: alloc::format!("SATA {index}"),
                        model: disk::text(&name),
                        serial: disk::text(&serial),
                    };
                    inventory::add_disk(Some(device), &name, disk.sectors);
                    disk.listen(device);
                    found.push(disk);
                    if found.len() == most {
                        return Ok(());
                    }
                }
            }
        }
        Ok(())
    }

    /// From now on it is not asked all the time: it calls.
    fn listen(&mut self, device: Device) {
        let (registers, index, port) = (self.registers, self.index, self.port);
        let attended = self.attended.clone();
        let attend = move || {
            let _changing = CHANGING.lock();
            let is_own = registers.read::<u32>(CALLING) >> index & 1 != 0;
            if is_own {
                let control: u32 = registers.read(CONTROL);
                registers.write(CONTROL, control & !CONTROL_INTERRUPTS);
                // That alone may not lower the line, as in VirtualBox: it goes on calling until this is
                // cleared, first in the port and then in the controller.
                let causes: u32 = port.read(INTERRUPTS);
                attended.fetch_or(causes, Ordering::SeqCst);
                port.write(INTERRUPTS, causes);
                registers.write(CALLING, 1_u32 << index);
            }
            is_own
        };
        self.port.write(INTERRUPTS_WANTED, FINISHED | FAILED);
        self.bell = Some(Bell::new(device, attend));
    }

    fn command(&self) -> u32 {
        self.port.read(COMMAND)
    }

    /// Stops the port, which the firmware may have been using, and starts it with our memory.
    fn start(&self) -> Result {
        let port = self.port;
        port.write(COMMAND, self.command() & !START);
        let is_stopped = wait(PATIENCE_MS, || self.command() & RUNNING == 0);
        port.write(COMMAND, self.command() & !RECEIVE);
        if !is_stopped || !wait(PATIENCE_MS, || self.command() & RECEIVING == 0) {
            return Err(Status::IO_DEVICE_ERROR);
        }
        port.write_long(LIST, self.work.address + LIST_AT as u64);
        port.write_long(RECEIVED, self.work.address + RECEIVED_AT as u64);
        // These are cleared by writing ones.
        port.write(ERRORS, u32::MAX);
        port.write(INTERRUPTS, u32::MAX);
        port.write(COMMAND, self.command() | RECEIVE | SPIN_UP | POWER_UP);
        if !wait(PATIENCE_MS, || port.read::<u32>(TASK) & TASK_BUSY == 0) {
            return Err(Status::IO_DEVICE_ERROR);
        }
        port.write(COMMAND, self.command() | START);
        Ok(())
    }

    /// Gives a command to the disk and waits for it. The data is in our memory.
    fn run(&mut self, command: u8, sector: u32, count: usize, to_disk: bool) -> Result {
        const FROM_HOST: u8 = 0x27;
        const IS_COMMAND: u8 = 0x80;
        const BY_SECTOR: u8 = 0x40;
        const WORDS: u32 = 5;
        const TO_DISK: u32 = 1 << 6;
        let [a, b, c, d] = sector.to_le_bytes();
        let [low, high] = (count as u16).to_le_bytes();
        let has_sectors = matches!(command, READ | WRITE);
        let [low, high] = if has_sectors { [low, high] } else { [0; 2] };
        let request = [
            FROM_HOST, IS_COMMAND, command, 0, a, b, c, BY_SECTOR, d, 0, 0, 0, low, high, 0, 0, 0,
            0, 0, 0,
        ];
        self.work.fill(TABLE_AT, &request);
        let bytes = count * SECTOR;
        let pieces = (bytes != 0) as u32;
        if bytes != 0 {
            let address = self.data.address;
            let piece = [address as u32, (address >> 32) as u32, 0, bytes as u32 - 1];
            self.work.write(PIECES_AT, piece);
        }
        let direction = if to_disk { TO_DISK } else { 0 };
        let table = self.work.address + TABLE_AT as u64;
        let header = [
            WORDS | direction | pieces << 16,
            0,
            table as u32,
            (table >> 32) as u32,
        ];
        self.work.write(LIST_AT, header);
        fence(Ordering::SeqCst);

        let port = self.port;
        {
            let _changing = CHANGING.lock();
            port.write(INTERRUPTS, u32::MAX);
            self.registers.write(CALLING, 1_u32 << self.index);
            self.attended.store(0, Ordering::SeqCst);
        }
        port.write(ISSUED, 1_u32);
        // In this order: when it is attended, it is noted down before being cleared.
        let has_failed = || {
            let causes = port.read::<u32>(INTERRUPTS) | self.attended.load(Ordering::SeqCst);
            causes & FAILED != 0
        };
        let patience = match command {
            IDENTIFY => PATIENCE_MS,
            _ => DATA_PATIENCE_MS,
        };
        let is_done = || port.read::<u32>(ISSUED) & 1 == 0 || has_failed();
        let ask = || {
            let _changing = CHANGING.lock();
            let control: u32 = self.registers.read(CONTROL);
            self.registers.write(CONTROL, control | CONTROL_INTERRUPTS);
        };
        let has_ended = match &self.bell {
            Some(bell) => bell.wait(patience, ask, is_done),
            None => wait(patience, is_done),
        };
        fence(Ordering::SeqCst);
        if !has_ended || has_failed() || port.read::<u32>(TASK) & TASK_ERROR != 0 {
            // After a failure, the port does nothing more until it is started again.
            _ = self.start();
            return Err(Status::IO_DEVICE_ERROR);
        }
        Ok(())
    }

    fn identify(&mut self) -> Result {
        /// The words where it says how many sectors it has.
        const LONG_COUNT: usize = 100 * 2;
        self.run(IDENTIFY, 0, 1, false)?;
        self.sectors = self.data.read(LONG_COUNT);
        Ok(())
    }
}

impl Drive for Ahci {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        self.run(READ, sector, buffer.len(), false)?;
        self.data.copy_to(0, buffer.as_flattened_mut());
        Ok(())
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result {
        self.data.fill(0, data.as_flattened());
        self.run(WRITE, sector, data.len(), true)
    }

    fn flush(&mut self) -> Result {
        self.run(FLUSH, 0, 0, false)
    }

    fn label(&self) -> Label {
        self.label.clone()
    }
}
