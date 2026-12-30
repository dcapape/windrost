//! DMA of the IDE controller: it moves the data between the disk and memory on its own and notifies
//! with an interrupt (specification "Programming Interface for Bus Master IDE Controller", revision
//! 1.0).
//!
//! The data goes through a dedicated buffer. Copying it costs little compared with the disk, and in
//! exchange buffers from anywhere will do, the controller only sees addresses it understands and,
//! if it gets stuck, it cannot write to memory that already belongs to someone else.

use super::ata::{TIMEOUT_TICKS, acknowledge, failed};
use super::disk::{MAX_SECTORS, SECTOR};
use crate::arch::pci::{self, Device};
use crate::arch::port::{inb, outb, outl};
use crate::arch::{cpu, processor};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler::{self, WaitFor};
use crate::sync::SpinLock;
use crate::time;
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU16, AtomicU32, AtomicUsize, Ordering};

const PAGE: usize = PAGE_SIZE as usize;
const PAGES: usize = MAX_SECTORS * SECTOR / PAGE;

// Registers of the primary channel, from its first port.
const COMMAND: u16 = 0;
const STATUS: u16 = 2;
const TABLE: u16 = 4;

const START: u8 = 1;
/// The direction, seen from the controller: it writes to memory.
const TO_MEMORY: u8 = 1 << 3;

const ACTIVE: u8 = 1;
const ERROR: u8 = 1 << 1;
const INTERRUPT: u8 = 1 << 2;
/// That both drives of the channel can do DMA. It is just a note from the firmware.
const CAPABLE: u8 = 0b11 << 5;

/// An entry of the table: physical address, bytes and whether it is the last.
type Entry = [u32; 2];
const LAST: u32 = 1 << 31;

/// Up to how many bytes a request is small.
const SMALL: usize = 8192;

/// First port of the controller, or zero if it is not used.
static PORTS: AtomicU16 = AtomicU16::new(0);
/// What the controller and the disk said in the last interrupt, or zero if it is being waited for.
static ANSWER: AtomicU32 = AtomicU32::new(0);
const ANSWERED: u32 = 1 << 16;
/// Taken by whoever reads the answer: if two processors read it at once, the second could accept it
/// as the answer to the next request.
static ANSWERING: SpinLock<()> = SpinLock::new(());
/// Processor from which the request was made.
static ASKED_FROM: AtomicUsize = AtomicUsize::new(0);

pub struct Dma {
    ports: u16,
    /// Pages of the buffer, and that of the table listing them.
    buffer: Vec<u64>,
    table: u64,
}

pub enum Outcome {
    Done,
    /// The disk could not handle those sectors.
    Refused,
    /// The controller has failed or does not answer.
    Broken,
}

/// The IDE controller, if it can do DMA and the primary channel uses the usual ports and interrupt.
fn controller() -> Option<(Device, u16)> {
    const IDE: u16 = 0x0101;
    const NATIVE_PORTS: u8 = 1;
    const BUS_MASTER: u8 = 1 << 7;
    let device = pci::devices().find(|device| device.class().0 == IDE)?;
    let (_, interface) = device.class();
    if interface & NATIVE_PORTS != 0 || interface & BUS_MASTER == 0 {
        return None;
    }
    Some((device, device.ports(4)?))
}

fn direction(to_disk: bool) -> u8 {
    if to_disk { 0 } else { TO_MEMORY }
}

/// Whether the disk can finish a command at any moment and this processor is going to have
/// something to do: handle the interrupt or go on with the waiting thread.
pub fn is_busy() -> bool {
    let index = processor::index();
    PORTS.load(Ordering::Relaxed) != 0
        && ANSWER.load(Ordering::Relaxed) == 0
        && (index == 0 || index == ASKED_FROM.load(Ordering::Relaxed))
}

impl Dma {
    pub fn new() -> Option<Self> {
        let (device, ports) = controller()?;
        // The table and the buffer go in separate pages: this way no entry crosses a 64 KiB
        // boundary, which is what the controller requires.
        let mut pages = Vec::new();
        for _ in 0..=PAGES {
            pages.push(frames::allocate().ok()?);
        }
        // Its addresses are 32-bit.
        if pages.iter().any(|page| page + PAGE_SIZE > 1 << 32) {
            // SAFETY: nobody else uses them.
            pages.iter().for_each(|&page| unsafe { frames::free(page) });
            return None;
        }
        let table = pages.pop()?;
        device.enable_ports();
        PORTS.store(ports, Ordering::Relaxed);
        Some(Self {
            ports,
            buffer: pages,
            table,
        })
    }

    /// Leaves the controller ready to move those bytes as soon as the disk asks for them.
    pub fn prepare(&self, length: usize, to_disk: bool) {
        assert!((1..=PAGES * PAGE).contains(&length));
        let count = length.div_ceil(PAGE);
        for (index, &page) in self.buffer[..count].iter().enumerate() {
            let size = (length - index * PAGE).min(PAGE) as u32;
            let last = if index == count - 1 { LAST } else { 0 };
            let entry: Entry = [page as u32, size | last];
            // SAFETY: the table is ours and they fit with room to spare.
            unsafe {
                phys_to_virt::<Entry>(self.table)
                    .add(index)
                    .write_volatile(entry)
            };
        }
        // SAFETY: the controller is stopped.
        unsafe {
            outb(self.ports + COMMAND, direction(to_disk));
            outl(self.ports + TABLE, self.table as u32);
        }
        self.expect();
    }

    /// Forgets the previous interrupts: the next one will be that of the following command.
    pub fn expect(&self) {
        // SAFETY: same as in `prepare`. The notifications are cleared by writing ones.
        unsafe {
            outb(self.ports + STATUS, CAPABLE | ERROR | INTERRUPT);
        }
        ASKED_FROM.store(processor::index(), Ordering::Relaxed);
        ANSWER.store(0, Ordering::Release);
    }

    /// Moves what was prepared. The disk already has the command.
    pub fn run(&self, length: usize, to_disk: bool) -> Outcome {
        // SAFETY: the table and the buffer are valid as long as `self` exists, and are never freed.
        unsafe {
            outb(self.ports + COMMAND, direction(to_disk) | START);
            if length <= SMALL {
                self.insist();
            }
            let answer = self.wait();
            outb(self.ports + COMMAND, direction(to_disk));
            match answer {
                Some((controller, _)) if controller & (ACTIVE | ERROR) != 0 => Outcome::Broken,
                Some((_, disk)) if failed(disk) => Outcome::Refused,
                Some(_) => Outcome::Done,
                None => Outcome::Broken,
            }
        }
    }

    /// Polls the controller for a moment, without waiting for the interrupt. Small requests usually
    /// take less time than giving up the CPU and getting it back.
    fn insist(&self) {
        const PATIENCE: i64 = 1000; // 100 µs
        let start = time::uptime();
        while ANSWER.load(Ordering::Acquire) == 0 && time::uptime() - start < PATIENCE {
            interrupt();
        }
    }

    /// Waits for the disk to finish the command, without using CPU. Returns the status of the
    /// controller and that of the disk, or `None` if it gives up.
    pub fn wait(&self) -> Option<(u8, u8)> {
        let until = scheduler::ticks() + TIMEOUT_TICKS;
        let key = &raw const ANSWER as usize;
        loop {
            let late = scheduler::ticks() > until;
            if late || !cpu::interrupts_enabled() {
                // Without interrupts nobody is going to notify: it is checked here.
                interrupt();
                spin_loop();
            }
            let answer = ANSWER.load(Ordering::Acquire);
            if answer & ANSWERED != 0 {
                return Some(((answer >> 8) as u8, answer as u8));
            }
            if late {
                return None;
            }
            if cpu::interrupts_enabled() {
                let waiting = || ANSWER.load(Ordering::Acquire) == 0;
                scheduler::block(WaitFor::Key(key), Some(until + 1), waiting);
            }
        }
    }

    /// The parts of the buffer those bytes take up.
    fn pieces(&self, length: usize) -> impl Iterator<Item = (*mut u8, usize)> {
        let sizes = (0..length)
            .step_by(PAGE)
            .map(move |at| (length - at).min(PAGE));
        self.buffer
            .iter()
            .map(|&page| phys_to_virt(page))
            .zip(sizes)
    }

    pub fn fill(&self, data: &[u8]) {
        for (index, (page, size)) in self.pieces(data.len()).enumerate() {
            let from = &data[index * PAGE..][..size];
            // SAFETY: the page is ours and the controller is stopped.
            unsafe { page.copy_from_nonoverlapping(from.as_ptr(), size) };
        }
    }

    pub fn copy_to(&self, data: &mut [u8]) {
        for (index, (page, size)) in self.pieces(data.len()).enumerate() {
            let to = &mut data[index * PAGE..][..size];
            // SAFETY: same as in `fill`.
            unsafe { page.copy_to_nonoverlapping(to.as_mut_ptr(), size) };
        }
    }

    /// Stops using it. The memory is not recovered: it may still be touching it.
    pub fn abandon(self) {
        PORTS.store(0, Ordering::Relaxed);
        // SAFETY: stopping the controller is always valid.
        unsafe { outb(self.ports + COMMAND, 0) };
    }
}

/// The disk has finished a command. Called by the interrupt.
pub fn interrupt() {
    let ports = PORTS.load(Ordering::Relaxed);
    if ports == 0 {
        return;
    }
    let answering = ANSWERING.lock();
    // SAFETY: they are the controller's ports. Reading the disk's status makes it stop requesting
    // attention, and the controller's notification is cleared by writing it.
    let (controller, disk) = unsafe {
        let controller = inb(ports + STATUS);
        if controller & INTERRUPT == 0 {
            return;
        }
        let disk = acknowledge();
        outb(ports + STATUS, controller);
        (controller, disk)
    };
    let answer = ANSWERED | (controller as u32) << 8 | disk as u32;
    ANSWER.store(answer, Ordering::Release);
    drop(answering);
    scheduler::wake(&raw const ANSWER as usize);
}
