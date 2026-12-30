//! The wifi cards that go inside the computer, by PCI Express. For now, those of MediaTek with an
//! MT7921 or an MT7922.

use super::{mediatek, now};
use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared};
use crate::memory::OutOfMemory;
use crate::{println, scheduler};
use core::sync::atomic::{AtomicUsize, Ordering, fence};
use wifi_mediatek::Clock;
use wifi_mediatek::pci::{MEMORY, Pci, REGISTERS, Slot, is_one};

/// What they say that they are: something of a network that is not Ethernet.
const CLASS: u16 = 0x0280;

/// How many are being started.
static STARTING: AtomicUsize = AtomicUsize::new(0);

/// All those that there were at power-on have started or failed and, with `C:` in memory, have looked
/// around.
pub fn has_looked() -> bool {
    STARTING.load(Ordering::Relaxed) == 0
}

struct Board {
    registers: Registers,
    memory: Shared,
}

impl Board {
    fn new(device: Device) -> Result<Option<Self>, OutOfMemory> {
        // First the memory: without it, the card is left as it was.
        let memory = Shared::new(MEMORY)?;
        if !memory.is_low() {
            return Err(OutOfMemory);
        }
        // Asleep, it may have forgotten where its registers are.
        device.wake();
        let Some(registers) = Registers::map(device, 0, 0, REGISTERS)? else {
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
        mediatek::rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }
}

/// Looks for one, and starts it without anyone having to wait for it: it takes a while.
pub fn init() {
    let is_wireless = |device: &Device| {
        let (vendor, product) = device.id();
        device.class().0 == CLASS || is_one(vendor, product)
    };
    for device in pci::devices().filter(is_wireless) {
        let (vendor, product) = device.id();
        if !is_one(vendor, product) {
            println!("Wifi: la tarjeta {vendor:04x}:{product:04x} no se admite todavía");
            continue;
        }
        STARTING.fetch_add(1, Ordering::Relaxed);
        let start = scheduler::spawn("wifi PCI", scheduler::NORMAL, move || {
            match Board::new(device) {
                Ok(Some(board)) => mediatek::attend(Pci::new(board), None),
                Ok(None) => println!("Wifi: la tarjeta no dice dónde están sus registros"),
                Err(_) => println!("Wifi: no hay memoria para la tarjeta"),
            }
            STARTING.fetch_sub(1, Ordering::Relaxed);
        });
        // Without memory for it, it is as if it were not there.
        if start.is_err() {
            STARTING.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
