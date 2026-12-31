//! The wifi cards that go inside the computer, by PCI Express. For now, those of MediaTek with an
//! MT7921 or an MT7922, those of Intel from the 7260 to the AX211, and those of Realtek with an RTL8821C
//! or an RTL8822B.

use super::now;
use super::real::{self, Starting};
use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared};
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::{println, scheduler};
use core::sync::atomic::{Ordering, fence};
use wifi_card::{Clock, Slot};
use wifi_mediatek::pci as mediatek;
use wifi_realtek::{Model, pci as realtek};

/// What they say that they are: something of a network that is not Ethernet.
const CLASS: u16 = 0x0280;
const DRIVER: &str = "wifi";

#[derive(Clone, Copy)]
enum Maker {
    MediaTek,
    Intel,
    Realtek(Model),
}

fn maker(device: Device) -> Option<Maker> {
    let (vendor, product) = device.id();
    if mediatek::is_one(vendor, product) {
        Some(Maker::MediaTek)
    } else if wifi_intel::is_one(vendor, product) {
        Some(Maker::Intel)
    } else {
        realtek::find(vendor, product).map(Maker::Realtek)
    }
}

struct Board {
    registers: Registers,
    memory: Shared,
}

impl Board {
    /// With what it shares with the card, and with so many of its registers, which are in one of its
    /// windows.
    fn new(
        device: Device,
        memory: usize,
        window: u8,
        registers: u64,
    ) -> Result<Option<Self>, OutOfMemory> {
        // First the memory: without it, the card is left as it was.
        let memory = Shared::new(memory)?;
        if !memory.is_low() {
            return Err(OutOfMemory);
        }
        // Asleep, it may have forgotten where its registers are.
        device.wake();
        let Some(registers) = Registers::map(device, window, 0, registers)? else {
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

impl realtek::Slot for Board {
    fn read_byte(&mut self, register: u32) -> u8 {
        self.registers.read(register.into())
    }

    fn read_half(&mut self, register: u32) -> u16 {
        self.registers.read(register.into())
    }

    fn write_byte(&mut self, register: u32, value: u8) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
    }

    fn write_half(&mut self, register: u32, value: u16) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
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
    let (memory, window, registers) = match maker {
        Maker::MediaTek => (mediatek::MEMORY, 0, mediatek::REGISTERS),
        Maker::Intel => (wifi_intel::MEMORY, 0, wifi_intel::registers(device.id().1)),
        Maker::Realtek(_) => (realtek::MEMORY, realtek::WINDOW, realtek::REGISTERS),
    };
    let board = match Board::new(device, memory, window, registers) {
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
    // While it is switched off, it is also its own.
    inventory::attach(device, DRIVER);
    let works = match maker {
        Maker::MediaTek => {
            let chip = wifi_mediatek::Chip::new(mediatek::Pci::new(board));
            real::attend(chip, None, starting)
        }
        Maker::Intel => {
            let (_, product) = device.id();
            let chip = wifi_intel::Chip::new(board, product, device.tells_latency());
            real::attend(chip, None, starting)
        }
        Maker::Realtek(model) => {
            if model == Model::Rtl8821c {
                // It gets stuck if it gives up.
                device.wait_for_memory();
            }
            let chip = wifi_realtek::Chip::new(realtek::Pci::new(board), model);
            real::attend(chip, None, starting)
        }
    };
    if !works {
        inventory::fail(device, DRIVER);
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
