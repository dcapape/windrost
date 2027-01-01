//! The cards with a cable of Intel and of Realtek. How they work is in the `ethernet` library: here they
//! are found and given what they need of the computer.

use super::packet::{Mac, Nic};
use crate::arch::lines::Attend;
use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared};
use crate::memory::OutOfMemory;
use crate::sync::Mutex;
use crate::{inventory, scheduler, time};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::Traffic;
use core::sync::atomic::{Ordering, fence};
use ethernet::intel::{self, Family, Intel};
use ethernet::realtek::{self, Realtek};
use ethernet::{Card, MEMORY, Slot};

/// What is shared with a card, and its registers.
#[derive(Clone, Copy)]
struct Board {
    device: Device,
    registers: Registers,
    memory: Shared,
}

impl Slot for Board {
    fn read_byte(&self, register: u32) -> u8 {
        self.registers.read(register.into())
    }

    fn read_half(&self, register: u32) -> u16 {
        self.registers.read(register.into())
    }

    fn read(&self, register: u32) -> u32 {
        self.registers.read(register.into())
    }

    fn write_byte(&self, register: u32, value: u8) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
    }

    fn write_half(&self, register: u32, value: u16) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
    }

    fn write(&self, register: u32, value: u32) {
        fence(Ordering::SeqCst);
        self.registers.write(register.into(), value);
    }

    fn config(&self, at: u8) -> u32 {
        self.device.read(at)
    }

    fn pause(&self, microseconds: u64) {
        /// Less than that, giving up the CPU takes longer.
        const SHORT: u64 = 1000;
        const UNITS: u64 = 10;
        if microseconds >= SHORT {
            return scheduler::sleep_ms(microseconds.div_ceil(1000));
        }
        let end = time::uptime() + (microseconds * UNITS) as i64;
        while time::uptime() < end {
            core::hint::spin_loop();
        }
    }

    fn address(&self) -> u64 {
        self.memory.address
    }

    fn word(&self, at: usize) -> u32 {
        let value = self.memory.read(at);
        fence(Ordering::SeqCst);
        value
    }

    fn set_word(&self, at: usize, value: u32) {
        fence(Ordering::SeqCst);
        self.memory.write(at, value);
    }

    fn load(&self, at: usize, target: &mut [u8]) {
        self.memory.copy_to(at, target);
    }

    fn store(&self, at: usize, data: &[u8]) {
        self.memory.fill(at, data);
    }
}

#[derive(Clone, Copy)]
enum Model {
    Intel(Family),
    Realtek(u16),
}

impl Model {
    fn of(device: &Device) -> Option<Self> {
        let (vendor, product) = device.id();
        if let Some(family) = intel::find(vendor, product) {
            return Some(Self::Intel(family));
        }
        realtek::is_one(vendor, product).then_some(Self::Realtek(product))
    }

    /// As the services of their drivers in Linux are called, which is how they are known.
    fn driver(self) -> &'static str {
        match self {
            Self::Intel(_) => "e1000",
            Self::Realtek(_) => "rtl8169",
        }
    }

    fn registers(self) -> u64 {
        match self {
            Self::Intel(_) => intel::REGISTERS,
            Self::Realtek(product) => realtek::registers(product),
        }
    }
}

/// Those that there are in the computer, whoever uses them. They do not come and go.
static KNOWN: Mutex<Option<Vec<Device>>> = Mutex::new(None);
/// Where the registers of each one are: they are mapped for good.
static MAPPED: Mutex<Vec<(u32, Registers)>> = Mutex::new(Vec::new());

/// Those that can be used, starting after that one.
pub fn free(after: Option<u32>) -> Vec<Device> {
    let mut known = KNOWN.lock();
    let known = known.get_or_insert_with(|| {
        let is_known = |device: &Device| Model::of(device).is_some();
        pci::devices().filter(is_known).collect()
    });
    let is_free = |device: &Device| {
        // That of a driver of Windows is its own.
        let is_ours = inventory::find(device.number())
            .is_none_or(|one| one.driver().is_empty() || inventory::group(&one).is_some());
        is_ours && inventory::is_usable(device)
    };
    let mut all: Vec<Device> = known.iter().copied().filter(is_free).collect();
    let past = all.iter().position(|one| Some(one.number()) == after);
    if let Some(at) = past {
        all.rotate_left(at);
        all.remove(0);
    }
    all
}

fn map(device: Device, size: u64) -> Result<Option<Registers>, OutOfMemory> {
    let mut mapped = MAPPED.lock();
    if let Some((_, registers)) = mapped.iter().find(|(one, _)| *one == device.number()) {
        return Ok(Some(*registers));
    }
    // Those of Realtek also have them in ports, before.
    let Some(window) = (0..6).find(|&window| device.memory(window).is_some()) else {
        return Ok(None);
    };
    let registers = Registers::map(device, window, 0, size)?;
    mapped.extend(registers.map(|registers| (device.number(), registers)));
    Ok(registers)
}

pub struct Cabled {
    device: Device,
    card: Box<dyn Card + Send>,
    /// Another way to reach it, for the interrupts.
    board: Board,
    how: How,
    traffic: Traffic,
}

#[derive(Clone, Copy)]
enum How {
    Intel(Family),
    Realtek(realtek::How),
}

impl Cabled {
    /// Starts the first one that works, starting after that one.
    pub fn find(after: Option<u32>) -> Result<Option<Self>, OutOfMemory> {
        for device in free(after) {
            let Some(model) = Model::of(&device) else {
                continue;
            };
            if let Some(card) = Self::start(device, model)? {
                inventory::attach(device, model.driver());
                return Ok(Some(card));
            }
            inventory::fail(device, model.driver());
        }
        Ok(None)
    }

    /// The one that no driver is given, to try out the rings of the others with it.
    pub fn oldest(device: Device) -> Result<Option<Self>, OutOfMemory> {
        let (vendor, product) = device.id();
        let model = match (vendor, product) == realtek::OLDEST {
            true => Some(Model::Realtek(product)),
            false => Model::of(&device),
        };
        model.map_or(Ok(None), |model| Self::start(device, model))
    }

    fn start(device: Device, model: Model) -> Result<Option<Self>, OutOfMemory> {
        // First the memory: without it, the card is left as it was.
        let memory = Shared::new(MEMORY)?;
        let card = Self::start_with(device, model, memory);
        if !matches!(card, Ok(Some(_))) {
            device.disable();
            // SAFETY: the card can no longer reach it, and nobody else has it.
            unsafe { memory.free() };
        }
        card
    }

    fn start_with(
        device: Device,
        model: Model,
        memory: Shared,
    ) -> Result<Option<Self>, OutOfMemory> {
        if matches!(model, Model::Realtek(_)) && !memory.is_low() {
            // Not all of them reach the rest.
            return Err(OutOfMemory);
        }
        // Asleep, it may have forgotten where its registers are.
        device.wake();
        let Some(registers) = map(device, model.registers())? else {
            return Ok(None);
        };
        device.enable();
        // Some lose what arrives while they come back.
        device.stay_awake();
        let board = Board {
            device,
            registers,
            memory,
        };
        let started: Option<(Box<dyn Card + Send>, How)> = match model {
            Model::Intel(family) => Intel::start(board, family)
                .map(|card| (Box::new(card) as Box<_>, How::Intel(family))),
            Model::Realtek(product) => Realtek::start(board, product).map(|card| {
                let how = How::Realtek(card.how());
                (Box::new(card) as Box<_>, how)
            }),
        };
        Ok(started.map(|(card, how)| Self {
            device,
            card,
            board,
            how,
            traffic: Traffic::default(),
        }))
    }
}

impl Drop for Cabled {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: the card can no longer reach it, and nobody else has it.
        unsafe { self.board.memory.free() };
    }
}

impl Nic for Cabled {
    fn mac(&self) -> Mac {
        self.card.mac()
    }

    fn traffic(&self) -> Traffic {
        self.traffic
    }

    fn is_up(&self) -> bool {
        self.card.is_up()
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        let has_arrived = self.card.receive(target);
        if has_arrived {
            self.traffic.received += 1;
            self.traffic.received_bytes += target.len() as u64;
        }
        has_arrived
    }

    /// Sends a frame. If there is no room left it is lost, as on any network: whoever needs it to
    /// arrive will repeat it.
    fn send(&mut self, frame: &[u8]) {
        if self.card.send(frame) {
            self.traffic.sent += 1;
            self.traffic.sent_bytes += frame.len() as u64;
        }
    }

    fn device(&self) -> Option<Device> {
        Some(self.device)
    }

    fn stop(&mut self) {
        // The second time it no longer answers.
        if self.device.is_enabled() {
            self.card.stop();
            self.device.disable();
        }
    }

    fn interrupts(&self) -> Option<(Device, Attend)> {
        let (board, how) = (self.board, self.how);
        let attend = move || match how {
            How::Intel(family) => intel::attend(&board, family),
            How::Realtek(how) => realtek::attend(&board, how),
        };
        Some((self.device, Box::new(attend)))
    }

    /// If something has arrived since the last interrupt, it calls right away.
    fn rearm(&mut self) -> bool {
        self.card.rearm();
        true
    }
}
