//! AC'97 cards of Intel's ICH controllers, which is the old one that VirtualBox emulates. Based on
//! Intel's public documents (the programmer's reference of the ICH family and Audio Codec '97,
//! revision 2.3).
//!
//! It does not use interrupts either: whoever fills the buffer looks at how far the card has got.

use super::card::{Card, FRAMES, Failure, Frame, PAGES, Result, wait};
use crate::arch::pci;
use crate::arch::port::{inb, inl, inw, outb, outl, outw};
use crate::device::Shared;
use crate::inventory;
use crate::memory::PAGE_SIZE;

const CLASS: u16 = 0x0401;
const INTEL: u16 = 0x8086;

// Of the codec, in the first region.
const RESET: u16 = 0x00;
const MASTER_VOLUME: u16 = 0x02;
const HEADPHONES_VOLUME: u16 = 0x04;
const SOUND_VOLUME: u16 = 0x18;
const RECORD_SOURCE: u16 = 0x1A;
const RECORD_VOLUME: u16 = 0x1C;
/// Neither louder nor quieter, for the ones that can also make it louder.
const PLAIN: u16 = 0x0808;

// Of the controller, in the second one.
const INPUT: u16 = 0x00;
const OUTPUT: u16 = 0x10;
const CONTROL: u16 = 0x2C;
const STATUS: u16 = 0x30;
const OUT_OF_RESET: u32 = 1 << 1;
const CODEC_READY: u32 = 1 << 8;

// Within each of its two ways.
const LIST: u16 = 0x00;
const CURRENT: u16 = 0x04;
const LAST: u16 = 0x05;
const NOTICES: u16 = 0x06;
const LEFT: u16 = 0x08;
const COMMAND: u16 = 0x0B;
const RUN: u8 = 1 << 0;
const START_OVER: u8 = 1 << 1;
/// The ones that are cleared by writing them.
const ALL_NOTICES: u16 = 0b1_1100;

/// Pieces of the list, which has the buffer several times: it cannot be shorter.
const PIECES: usize = 32;
const SAMPLES_PER_PAGE: usize = PAGE_SIZE as usize / size_of::<i16>();
const FRAMES_PER_PAGE: usize = FRAMES / PAGES;

/// One of the ways of the sound, with its buffer.
struct Line {
    ports: u16,
    buffer: Shared,
    list: Shared,
}

impl Line {
    fn new(ports: u16) -> Result<Self> {
        let line = Self {
            ports,
            buffer: Shared::new(PAGES * PAGE_SIZE as usize)?,
            list: Shared::new(PIECES * 8)?,
        };
        if !line.buffer.is_low() || !line.list.is_low() {
            return Err(Failure::NoMemory);
        }
        for index in 0..PIECES {
            let page = line.buffer.address as u32 + (index % PAGES) as u32 * PAGE_SIZE as u32;
            line.list.write(index * 8, [page, SAMPLES_PER_PAGE as u32]);
        }
        Ok(line)
    }

    fn start(&self) -> Result {
        self.stop();
        // SAFETY: they are the ports of the card, and the list and the buffer last as long as this.
        unsafe {
            outb(self.ports + COMMAND, START_OVER);
            wait("la tarjeta no se reinicia", || {
                inb(self.ports + COMMAND) & START_OVER == 0
            })?;
            outl(self.ports + LIST, self.list.address as u32);
            outb(self.ports + LAST, PIECES as u8 - 1);
            outw(self.ports + NOTICES, ALL_NOTICES);
            outb(self.ports + COMMAND, RUN);
        }
        Ok(())
    }

    fn stop(&self) {
        // SAFETY: as in `start`.
        unsafe { outb(self.ports + COMMAND, 0) };
    }

    /// The frame of the buffer where it is. It stops at the last piece, so it is always moved
    /// further on: whoever sounds or records asks for this all the time.
    fn position(&self) -> usize {
        // SAFETY: as in `start`.
        let (piece, left) = unsafe {
            loop {
                let piece = inb(self.ports + CURRENT);
                let left = inw(self.ports + LEFT) as usize;
                if inb(self.ports + CURRENT) == piece {
                    let piece = piece as usize % PIECES;
                    outb(self.ports + LAST, ((piece + PIECES - 1) % PIECES) as u8);
                    break (piece, left);
                }
            }
        };
        let within = (SAMPLES_PER_PAGE - left.min(SAMPLES_PER_PAGE)) / 2;
        (piece % PAGES * FRAMES_PER_PAGE + within) % FRAMES
    }
}

pub struct Ac97 {
    device: pci::Device,
    output: Line,
    input: Line,
}

impl Ac97 {
    /// Finds a card and starts it.
    pub fn find() -> Result<Option<Self>> {
        let is_known = |device: &pci::Device| {
            device.class().0 == CLASS && device.id().0 == INTEL && inventory::is_usable(device)
        };
        let Some(device) = pci::devices().find(is_known) else {
            return Ok(None);
        };
        let (Some(codec), Some(controller)) = (device.ports(0), device.ports(1)) else {
            return Ok(None);
        };
        device.enable_ports();
        // SAFETY: they are the ports of the card, which nobody else uses.
        unsafe {
            outl(controller + CONTROL, OUT_OF_RESET);
            wait("el códec no está listo", || {
                inl(controller + STATUS) & CODEC_READY != 0
            })?;
            outw(codec + RESET, 0);
            for volume in [MASTER_VOLUME, HEADPHONES_VOLUME, RECORD_VOLUME] {
                outw(codec + volume, 0);
            }
            outw(codec + SOUND_VOLUME, PLAIN);
            // The microphone, on both sides.
            outw(codec + RECORD_SOURCE, 0);
        }
        inventory::attach(device, "ac97");
        Ok(Some(Self {
            device,
            output: Line::new(controller + OUTPUT)?,
            input: Line::new(controller + INPUT)?,
        }))
    }
}

impl Drop for Ac97 {
    fn drop(&mut self) {
        for line in [&self.output, &self.input] {
            line.stop();
        }
        self.device.disable();
        for line in [&self.output, &self.input] {
            // SAFETY: the card can no longer reach them, and nobody else has them.
            unsafe {
                line.buffer.free();
                line.list.free();
            }
        }
    }
}

impl Card for Ac97 {
    fn name(&self) -> &'static str {
        "AC'97"
    }

    fn device(&self) -> Option<u32> {
        Some(self.device.number())
    }

    fn play(&self) -> Result {
        self.output.start()
    }

    fn stop(&self) {
        self.output.stop();
    }

    fn position(&self) -> usize {
        self.output.position()
    }

    fn put(&self, index: usize, frame: Frame) {
        let place = index % FRAMES * size_of::<Frame>();
        self.output.buffer.write(place, frame);
    }

    fn can_record(&self) -> bool {
        true
    }

    fn record(&self) -> Result {
        self.input.start()
    }

    fn stop_recording(&self) {
        self.input.stop();
    }

    fn recorded(&self) -> usize {
        self.input.position()
    }

    fn take(&self, index: usize) -> Frame {
        self.input.buffer.read(index % FRAMES * size_of::<Frame>())
    }
}
