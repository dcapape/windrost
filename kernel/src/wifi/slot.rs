//! The wifi cards that go inside the computer, by PCI Express. For now, those of MediaTek with an
//! MT7921 or an MT7922, and those of Intel from the 7260 to the AX211.

use super::now;
use super::real::{self, Starting};
use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared};
use crate::memory::OutOfMemory;
use crate::{println, scheduler};
use core::sync::atomic::{Ordering, fence};
use wifi_card::{Clock, Slot};
use wifi_mediatek::pci::{self as mediatek, Pci};

/// What they say that they are: something of a network that is not Ethernet.
const CLASS: u16 = 0x0280;

#[derive(Clone, Copy)]
enum Maker {
    MediaTek,
    Intel,
}

fn maker(device: Device) -> Option<Maker> {
    let (vendor, product) = device.id();
    if mediatek::is_one(vendor, product) {
        Some(Maker::MediaTek)
    } else if wifi_intel::is_one(vendor, product) {
        Some(Maker::Intel)
    } else {
        None
    }
}

struct Board {
    registers: Registers,
    memory: Shared,
}

impl Board {
    /// With what it shares with the card, and with so many of its registers.
    fn new(device: Device, memory: usize, registers: u64) -> Result<Option<Self>, OutOfMemory> {
        // First the memory: without it, the card is left as it was.
        let memory = Shared::new(memory)?;
        if !memory.is_low() {
            return Err(OutOfMemory);
        }
        // Asleep, it may have forgotten where its registers are.
        device.wake();
        let Some(registers) = Registers::map(device, 0, 0, registers)? else {
            return Ok(None);
        };
        device.enable();
        // Nobody would attend to it.
        device.silence();
        Ok(Some(Self { registers, memory }))
    }
}

impl Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        self.registers.read(register.into())
    }

    fn write(&mut self, register: u32, value: u32) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
    }

    fn address(&self) -> u32 {
        // It is among the first four gigabytes.
        self.memory.address as u32
    }

    fn word(&mut self, at: usize) -> u32 {
        let value = self.memory.read(at);
        fence(Ordering::SeqCst);
        value
    }

    fn set_word(&mut self, at: usize, value: u32) {
        fence(Ordering::SeqCst);
        self.memory.write(at, value);
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        self.memory.copy_to(at, target);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory.fill(at, data);
    }
}

impl Clock for Board {
    fn now(&self) -> u64 {
        now()
    }

    fn rest(&mut self, waited: u64) {
        real::rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }
}

fn attend(device: Device, maker: Maker, starting: Starting) {
    let (memory, registers) = match maker {
        Maker::MediaTek => (mediatek::MEMORY, mediatek::REGISTERS),
        Maker::Intel => (wifi_intel::MEMORY, wifi_intel::registers(device.id().1)),
    };
    let board = match Board::new(device, memory, registers) {
        Ok(Some(board)) => board,
        Ok(None) => {
            println!("Wifi: la tarjeta no dice dónde están sus registros");
            return;
        }
        Err(_) => {
            println!("Wifi: no hay memoria para la tarjeta");
            return;
        }
    };
    let starting = Some(starting);
    match maker {
        Maker::MediaTek => {
            let chip = wifi_mediatek::Chip::new(Pci::new(board));
            real::attend(chip, None, starting);
        }
        Maker::Intel => {
            let (_, product) = device.id();
            let chip = wifi_intel::Chip::new(board, product, device.tells_latency());
            real::attend(chip, None, starting);
        }
    }
}

/// Looks for one, and starts it without anyone having to wait for it: it takes a while.
pub fn init() {
    for device in pci::devices() {
        let Some(maker) = maker(device) else {
            if device.class().0 == CLASS {
                let (vendor, product) = device.id();
                println!("Wifi: la tarjeta {vendor:04x}:{product:04x} no se admite todavía");
            }
            continue;
        };
        let starting = Starting::new();
        // Without memory for it, it is as if it were not there.
        _ = scheduler::spawn("wifi PCI", scheduler::NORMAL, move || {
            attend(device, maker, starting);
        });
    }
}
