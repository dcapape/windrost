//! Primary IDE disk. The data is moved by the controller (see `dma.rs`), which notifies on
//! finishing, and meanwhile other threads work.
//!
//! If the controller cannot do it, or fails, PIO mode is used: the CPU moves the data and waits for
//! the disk. It is simple and needs no interrupts. Each wait costs much more than moving a sector,
//! especially in a virtual machine, so many are moved per wait.

use super::disk::{self, Drive, Label, Result, SECTOR};
use super::dma::{Dma, Outcome};
use crate::arch::pci;
use crate::arch::port::{inb, outb};
use crate::inventory;
use crate::{println, scheduler};
use comun::nt::Status;
use core::arch::asm;

const DATA: u16 = 0x1F0;
const SECTOR_COUNT: u16 = 0x1F2;
const LBA_LOW: u16 = 0x1F3;
const DRIVE: u16 = 0x1F6;
const COMMAND: u16 = 0x1F7;
const CONTROL: u16 = 0x3F6;

const READ: u8 = 0x20;
const WRITE: u8 = 0x30;
const READ_MULTIPLE: u8 = 0xC4;
const WRITE_MULTIPLE: u8 = 0xC5;
const SET_MULTIPLE: u8 = 0xC6;
const READ_DMA: u8 = 0xC8;
const WRITE_DMA: u8 = 0xCA;
const FLUSH: u8 = 0xE7;
const IDENTIFY: u8 = 0xEC;

const BUSY: u8 = 0x80;
const FAULT: u8 = 0x20;
const DATA_READY: u8 = 0x08;
const ERROR: u8 = 0x01;

/// Bits of the control register.
const NO_INTERRUPTS: u8 = 1 << 1;
const RESET: u8 = 1 << 2;

/// As on Linux. In a virtual machine, a busy computer may take many seconds.
pub const TIMEOUT_TICKS: u64 = 30 * scheduler::TICKS_PER_SECOND;
/// To find out whether there is a disk, which does not have to move anything.
const DETECTION_TICKS: u64 = 5 * scheduler::TICKS_PER_SECOND;

pub struct Ide {
    sectors: u32,
    /// Sectors it moves at once, without having to wait for it in between.
    block: usize,
    /// `None` if the CPU moves the data.
    dma: Option<Dma>,
    label: Label,
}

fn wait(required: u8) -> Result {
    if failed(wait_idle(required)?) {
        return Err(Status::IO_DEVICE_ERROR);
    }
    Ok(())
}

/// Whether that status says the command has failed.
pub fn failed(status: u8) -> bool {
    status & (ERROR | FAULT) != 0
}

/// The disk's status. Reading it acknowledges the interrupt.
pub fn acknowledge() -> u8 {
    // SAFETY: reading the status register does not affect the transfer.
    unsafe { inb(COMMAND) }
}

/// Like `wait`, but returns the status even if the command has failed.
fn wait_idle(required: u8) -> Result<u8> {
    // After a command, the disk may take 400 ns to update its status.
    for _ in 0..4 {
        // SAFETY: reading the status register does not affect the transfer.
        unsafe { inb(CONTROL) };
    }
    poll(required, TIMEOUT_TICKS)
}

fn poll(required: u8, ticks: u64) -> Result<u8> {
    let start = scheduler::ticks();
    // SAFETY: same as above.
    unsafe {
        loop {
            let status = inb(COMMAND);
            if status & BUSY == 0 && (failed(status) || status & required == required) {
                return Ok(status);
            }
            if scheduler::ticks() - start > ticks {
                return Err(Status::IO_DEVICE_ERROR);
            }
            core::hint::spin_loop();
        }
    }
}

fn read_block(buffer: &mut [[u8; SECTOR]]) {
    // SAFETY: the disk has those sectors ready.
    unsafe {
        asm!("rep insw", in("dx") DATA, inout("rdi") buffer.as_mut_ptr() => _,
            inout("rcx") buffer.len() * SECTOR / 2 => _, options(nostack, preserves_flags))
    };
}

fn write_block(buffer: &[[u8; SECTOR]]) {
    // SAFETY: the disk expects those sectors.
    unsafe {
        asm!("rep outsw", in("dx") DATA, inout("rsi") buffer.as_ptr() => _,
            inout("rcx") buffer.len() * SECTOR / 2 => _, options(nostack, preserves_flags))
    };
}

impl Ide {
    /// Looks for a hard disk on the primary channel.
    pub fn detect() -> Option<Self> {
        // SAFETY: they are the fixed ports of the primary channel.
        unsafe {
            outb(CONTROL, NO_INTERRUPTS);
            outb(DRIVE, 0xE0);
            if inb(COMMAND) == 0xFF {
                return None; // there is no controller
            }
            poll(0, DETECTION_TICKS)
                .ok()
                .filter(|status| !failed(*status))?;
            for port in SECTOR_COUNT..DRIVE {
                outb(port, 0);
            }
            outb(COMMAND, IDENTIFY);
            // A CD drive rejects the command; one that does not exist gives zero.
            if inb(COMMAND) == 0 {
                return None;
            }
        }
        wait(DATA_READY).ok()?;
        let mut data = [[0; SECTOR]];
        read_block(&mut data);
        let [data] = data;
        let sectors = u32::from_le_bytes([data[120], data[121], data[122], data[123]]);
        if sectors == 0 {
            return None;
        }
        let mut disk = Self {
            sectors,
            block: 1,
            dma: None,
            label: Label::default(),
        };
        disk.enlarge_block(data[94]);
        // Which DMA modes the firmware has selected: the multiword ones and the Ultra ones. Each
        // one is a bit.
        if data[127] & 0b111 != 0 || data[177] != 0 {
            disk.start_dma();
        }
        const IDE: u16 = 0x0101;
        const NAME: usize = 27 * 2;
        let controller = pci::devices().find(|device| device.class().0 == IDE);
        if let Some(controller) = controller {
            inventory::attach(controller, "ide");
        }
        // The letters of each pair come the other way round.
        let mut name = [0; 40];
        name.copy_from_slice(&data[NAME..][..40]);
        name.as_chunks_mut::<2>()
            .0
            .iter_mut()
            .for_each(|pair| pair.reverse());
        disk.label = Label {
            place: "IDE".into(),
            model: disk::text(&name),
            serial: alloc::string::String::new(),
        };
        inventory::add_disk(controller, &name, sectors.into());
        Some(disk)
    }

    /// Switches to DMA, if a trial reads the same as with the CPU.
    fn start_dma(&mut self) {
        let (mut expected, mut found) = ([[0; SECTOR]], [[0; SECTOR]]);
        if self.read(0, &mut expected).is_err() {
            return;
        }
        self.dma = Dma::new();
        if self.dma.is_none() {
            return;
        }
        // SAFETY: the disk is idle and there is someone to handle its interrupts.
        unsafe { outb(CONTROL, 0) };
        if self.read(0, &mut found).is_err() || found != expected {
            self.stop_dma();
        }
        if self.dma.is_some() {
            println!("Disco: con DMA");
        }
    }

    /// Moves sectors between the disk and the controller's buffer. Returns whether it has done so:
    /// if not, it is up to the CPU.
    fn transfer(&mut self, command: u8, sector: u32, count: usize) -> Result<bool> {
        let Some(dma) = &self.dma else {
            return Ok(false);
        };
        let to_disk = command == WRITE_DMA;
        dma.prepare(count * SECTOR, to_disk);
        self.start(command, sector, count)?;
        match dma.run(count * SECTOR, to_disk) {
            Outcome::Done => return Ok(true),
            // It may work the second time; if not, the CPU will say what error it is.
            Outcome::Refused => {}
            Outcome::Broken => self.stop_dma(),
        }
        Ok(false)
    }

    /// Asks the disk to move several sectors at once: what takes longest is asking it whether it is
    /// ready. If it cannot, it stays at one.
    fn enlarge_block(&mut self, sectors: u8) {
        if sectors < 2 || wait(0).is_err() {
            return;
        }
        // SAFETY: the disk is idle and supports that number of sectors.
        unsafe {
            outb(SECTOR_COUNT, sectors);
            outb(COMMAND, SET_MULTIPLE);
        }
        if wait(0).is_ok() {
            self.block = sectors as usize;
        }
    }

    fn start(&self, command: u8, sector: u32, count: usize) -> Result {
        let end = sector as u64 + count as u64;
        if end > self.sectors as u64 {
            return Err(Status::IO_DEVICE_ERROR);
        }
        // The previous command's error remains recorded until another is issued.
        poll(0, TIMEOUT_TICKS)?;
        // SAFETY: the disk is idle and the range exists.
        unsafe {
            outb(DRIVE, 0xE0 | (sector >> 24) as u8 & 0xF);
            outb(SECTOR_COUNT, count as u8); // 256 is written as zero
            for (port, shift) in (LBA_LOW..).zip([0, 8, 16]) {
                outb(port, (sector >> shift) as u8);
            }
            outb(COMMAND, command);
        }
        Ok(())
    }

    /// Reads sectors with the CPU.
    fn receive(&self, sector: u32, chunk: &mut [[u8; SECTOR]]) -> Result {
        let command = if self.block > 1 { READ_MULTIPLE } else { READ };
        self.start(command, sector, chunk.len())?;
        for block in chunk.chunks_mut(self.block) {
            wait(DATA_READY)?;
            read_block(block);
        }
        Ok(())
    }

    /// Writes sectors with the CPU.
    fn send(&self, sector: u32, chunk: &[[u8; SECTOR]]) -> Result {
        let command = if self.block > 1 {
            WRITE_MULTIPLE
        } else {
            WRITE
        };
        self.start(command, sector, chunk.len())?;
        for block in chunk.chunks(self.block) {
            wait(DATA_READY)?;
            write_block(block);
        }
        wait(0)
    }
}

impl Drive for Ide {
    fn label(&self) -> Label {
        self.label.clone()
    }

    fn sectors(&self) -> u64 {
        self.sectors as u64
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> Result {
        let moved = self.transfer(READ_DMA, sector, buffer.len())?;
        match &self.dma {
            Some(dma) if moved => dma.copy_to(buffer.as_flattened_mut()),
            _ => self.receive(sector, buffer)?,
        }
        Ok(())
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> Result {
        if let Some(dma) = &self.dma {
            dma.fill(data.as_flattened());
        }
        if !self.transfer(WRITE_DMA, sector, data.len())? {
            self.send(sector, data)?;
        }
        Ok(())
    }

    /// Returns to PIO mode for good, and leaves the disk as if just powered on.
    fn stop_dma(&mut self) {
        let Some(dma) = self.dma.take() else { return };
        dma.abandon();
        println!("Disco: sin DMA");
        // SAFETY: it is the reset sequence, and nobody expects anything from the disk.
        unsafe {
            outb(CONTROL, NO_INTERRUPTS | RESET);
            scheduler::sleep_ms(1);
            outb(CONTROL, NO_INTERRUPTS);
        }
        scheduler::sleep_ms(2);
        let block = core::mem::replace(&mut self.block, 1);
        self.enlarge_block(block as u8);
    }

    /// Makes the disk stop notifying, as if it broke: the next request must notice and go on
    /// without DMA. For the tests.
    fn silence(&mut self) {
        // SAFETY: the disk is idle.
        unsafe { outb(CONTROL, NO_INTERRUPTS) };
    }

    fn flush(&mut self) -> Result {
        wait(0)?;
        if let Some(dma) = &self.dma {
            dma.expect();
        }
        // SAFETY: the disk is idle.
        unsafe { outb(COMMAND, FLUSH) };
        if let Some(dma) = &self.dma {
            // It is what takes longest. If it does not notify, it is asked below.
            dma.wait();
        }
        wait(0)
    }
}
