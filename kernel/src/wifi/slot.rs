//! The wifi cards that go inside the computer, by PCI Express or by PCI. Which ones they are, the library
//! of each maker says it.

use super::now;
use super::real::{self, Starting};
use crate::arch::pci::{self, Device};
use crate::device::{Registers, Shared};
use crate::inventory;
use crate::memory::OutOfMemory;
use crate::{computer, println, scheduler};
use alloc::string::String;
use core::sync::atomic::{Ordering, fence};
use wifi_atheros::pci as atheros;
use wifi_broadcom::{Computer, pci as broadcom};
use wifi_card::{Clock, Slot};
use wifi_marvell::pci as marvell;
use wifi_mediatek::pci as mediatek;
use wifi_mediatek_old::pci as mediatek_old;
use wifi_qualcomm::pci as qualcomm;
use wifi_qualcomm_ax::pci as qualcomm_ax;
use wifi_ralink::pci as ralink;
use wifi_realtek::{Model, pci as realtek};
use wifi_realtek_ax::pci as realtek_ax;

/// What they say that they are: something of a network that is not Ethernet.
const CLASS: u16 = 0x0280;
const DRIVER: &str = "wifi";

#[derive(Clone, Copy)]
enum Maker {
    MediaTek { registers: u64 },
    MediaTekOld,
    Intel,
    Realtek(Model),
    RealtekAx(wifi_realtek_ax::Model),
    Qualcomm,
    QualcommAx,
    Broadcom,
    Atheros(wifi_atheros::Model),
    Ralink(wifi_ralink::Model),
    Marvell(marvell::Model),
}

fn maker(device: Device) -> Option<Maker> {
    let (vendor, product) = device.id();
    if let Some(registers) = mediatek::registers(vendor, product) {
        Some(Maker::MediaTek { registers })
    } else if mediatek_old::is_one(vendor, product) {
        Some(Maker::MediaTekOld)
    } else if wifi_intel::is_one(vendor, product) {
        Some(Maker::Intel)
    } else if qualcomm::is_one(vendor, product) {
        Some(Maker::Qualcomm)
    } else if qualcomm_ax::is_one(vendor, product) {
        Some(Maker::QualcommAx)
    } else if broadcom::is_one(vendor, product) {
        Some(Maker::Broadcom)
    } else if let Some(model) = atheros::find(vendor, product) {
        Some(Maker::Atheros(model))
    } else if let Some(model) = marvell::find(vendor, product) {
        Some(Maker::Marvell(model))
    } else if let Some(model) = ralink::find(vendor, product) {
        Some(Maker::Ralink(model))
    } else if let Some(model) = realtek_ax::find(vendor, product) {
        Some(Maker::RealtekAx(model))
    } else {
        realtek::find(vendor, product).map(Maker::Realtek)
    }
}

struct Board {
    device: Device,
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
        Ok(Some(Self {
            device,
            registers,
            memory,
        }))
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

impl realtek_ax::Slot for Board {
    fn read_byte(&mut self, register: u32) -> u8 {
        realtek::Slot::read_byte(self, register)
    }

    fn read_half(&mut self, register: u32) -> u16 {
        realtek::Slot::read_half(self, register)
    }

    fn write_byte(&mut self, register: u32, value: u8) {
        realtek::Slot::write_byte(self, register, value);
    }

    fn write_half(&mut self, register: u32, value: u16) {
        realtek::Slot::write_half(self, register, value);
    }

    fn speed(&mut self) -> u8 {
        (self.device.read(0x80) >> 16 & 0xF) as u8
    }
}

impl marvell::Slot for Board {
    fn configuration(&mut self, at: u32) -> u32 {
        u8::try_from(at).map_or(!0, |at| self.device.read(at))
    }

    fn set_configuration(&mut self, at: u32, value: u32) {
        if let Ok(at) = u8::try_from(at) {
            self.device.set(at, value);
        }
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

/// One whose memory is also seen, through its second window.
struct Window {
    board: Board,
    device: Device,
    memory: Registers,
    size: u32,
}

impl Window {
    fn new(device: Device, board: Board, size: u32) -> Result<Option<Self>, OutOfMemory> {
        let memory = Registers::map(device, broadcom::WINDOW, 0, size.into())?;
        Ok(memory.map(|memory| Self {
            board,
            device,
            memory,
            size,
        }))
    }
}

impl Slot for Window {
    fn read(&mut self, register: u32) -> u32 {
        self.board.read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.board.write(register, value);
    }

    fn address(&self) -> u32 {
        self.board.address()
    }

    fn word(&mut self, at: usize) -> u32 {
        self.board.word(at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.board.set_word(at, value);
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        self.board.load(at, target);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.board.store(at, data);
    }
}

impl Clock for Window {
    fn now(&self) -> u64 {
        self.board.now()
    }

    fn rest(&mut self, waited: u64) {
        self.board.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.board.sleep(milliseconds);
    }
}

impl wifi_broadcom::Slot for Window {
    fn configuration(&mut self, at: u32) -> u32 {
        // It does not ask for anything of the extended part.
        u8::try_from(at).map_or(!0, |at| self.device.read(at))
    }

    fn set_configuration(&mut self, at: u32, value: u32) {
        if let Ok(at) = u8::try_from(at) {
            self.device.set(at, value);
        }
    }

    fn size(&self) -> u32 {
        self.size
    }

    fn half(&mut self, at: u32) -> u16 {
        self.memory.read(at.into())
    }

    fn set_half(&mut self, at: u32, value: u16) {
        fence(Ordering::SeqCst);
        self.memory.write(at.into(), value);
    }

    fn number(&mut self, at: u32) -> u32 {
        self.memory.read(at.into())
    }

    fn set_number(&mut self, at: u32, value: u32) {
        fence(Ordering::SeqCst);
        self.memory.write(at.into(), value);
    }

    fn bring(&mut self, at: u32, data: &[u8]) {
        fence(Ordering::SeqCst);
        let (words, rest) = data.as_chunks();
        let end = at + 4 * words.len() as u32;
        for (at, &word) in (at..).step_by(4).zip(words) {
            self.memory.write(at.into(), u32::from_le_bytes(word));
        }
        for (at, &byte) in (end..).zip(rest) {
            self.memory.write(at.into(), byte);
        }
    }
}

/// What the computer calls the board of a card of Qualcomm, if it does: some need numbers for the radio
/// that are only good with its own antennas.
fn variant() -> String {
    const OWN: u8 = 0xF8;
    const START: &str = "BDF_";
    let all = computer::structures();
    let own = all.iter().find(|one| one.kind == OWN);
    let text = own.and_then(|one| one.texts().first());
    let name = text.and_then(|text| text.strip_prefix(START));
    name.map_or(String::new(), String::from)
}

fn attend(device: Device, maker: Maker, starting: Starting) {
    let (memory, window, registers) = match maker {
        Maker::MediaTek { registers } => (mediatek::MEMORY, 0, registers),
        Maker::MediaTekOld => (mediatek_old::MEMORY, 0, mediatek_old::REGISTERS),
        Maker::Intel => (wifi_intel::MEMORY, 0, wifi_intel::registers(device.id().1)),
        Maker::Qualcomm => (qualcomm::MEMORY, 0, qualcomm::REGISTERS),
        Maker::QualcommAx => (qualcomm_ax::MEMORY, 0, qualcomm_ax::REGISTERS),
        Maker::Atheros(model) => (atheros::MEMORY, atheros::WINDOW, atheros::registers(model)),
        Maker::Ralink(model) => (ralink::memory(model), 0, ralink::registers(model)),
        Maker::Marvell(_) => (marvell::MEMORY, marvell::WINDOW, marvell::REGISTERS),
        Maker::Broadcom => (broadcom::MEMORY, 0, broadcom::REGISTERS),
        Maker::RealtekAx(_) => (
            realtek_ax::MEMORY,
            realtek_ax::WINDOW,
            realtek_ax::REGISTERS,
        ),
        Maker::Realtek(_) => (realtek::MEMORY, realtek::WINDOW, realtek::REGISTERS),
    };
    // It has to be asked before it is being used.
    let size = match maker {
        Maker::Broadcom => device.size(broadcom::WINDOW).unwrap_or_default(),
        _ => 0,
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
        Maker::MediaTek { .. } => {
            /// The MT7927, which gets lost if its connection sleeps.
            const RESTLESS: [u16; 3] = [0x7927, 0x6639, 0x0738];
            let (_, product) = device.id();
            if RESTLESS.contains(&product) {
                device.keep_link_awake();
            }
            let make = || Some(wifi_mediatek::Chip::new(mediatek::Pci::of(board, product)));
            real::attend(make, None, starting)
        }
        Maker::MediaTekOld => {
            device.keep_link_awake();
            let make = || Some(wifi_mediatek_old::Chip::new(mediatek_old::Pci::new(board)));
            real::attend(make, None, starting)
        }
        Maker::Intel => {
            let (_, product) = device.id();
            let make = || {
                Some(wifi_intel::Chip::new(
                    board,
                    product,
                    device.tells_latency(),
                ))
            };
            real::attend(make, None, starting)
        }
        Maker::Qualcomm => {
            // While it starts, it does not always wake it up.
            device.keep_link_awake();
            let (maker, model) = device.card();
            let about = qualcomm::Board {
                product: device.id().1,
                maker,
                model,
                variant: variant(),
            };
            real::attend(|| wifi_qualcomm::Chip::new(board, about), None, starting)
        }
        Maker::QualcommAx => {
            // Its program does not always arrive whole if it sleeps meanwhile.
            device.keep_link_awake();
            let (maker, model) = device.card();
            let about = qualcomm_ax::Board {
                product: device.id().1,
                maker,
                model,
                variant: variant(),
            };
            real::attend(|| wifi_qualcomm_ax::Chip::new(board, about), None, starting)
        }
        Maker::Atheros(model) => {
            if !device.is_express() {
                device.prepare_turns();
            }
            let make = || {
                Some(wifi_atheros::Chip::new(
                    atheros::Pci::new(board),
                    model,
                    real::random_mac(),
                ))
            };
            real::attend(make, None, starting)
        }
        Maker::Ralink(model) => {
            let link = ralink::Pci::new(board, device.is_express());
            let make = || Some(wifi_ralink::Chip::new(link, model, real::random_mac()));
            real::attend(make, None, starting)
        }
        Maker::Marvell(model) => {
            // It may not be able to wake it up again.
            device.keep_link_awake();
            let make = || Some(wifi_marvell::Chip::new(board, model));
            real::attend(make, None, starting)
        }
        Maker::Broadcom => {
            let window = match Window::new(device, board, size as u32) {
                Ok(Some(window)) => window,
                _ => {
                    println!("Wifi: no se llega a la memoria de la tarjeta");
                    inventory::fail(device, DRIVER);
                    return;
                }
            };
            let (maker, model) = device.card();
            let names = computer::names(&computer::structures());
            let about = broadcom::Board {
                product: device.id().1,
                maker,
                model,
                segment: 0,
                bus: device.bus(),
                computer: Computer {
                    maker: names.maker,
                    product: names.product,
                    board_maker: names.board_maker,
                    board: names.board,
                    board_serial: names.board_serial,
                },
                spare: real::random_mac(),
            };
            real::attend(|| wifi_broadcom::Chip::new(window, about), None, starting)
        }
        Maker::RealtekAx(model) => {
            let link = realtek_ax::Pci::new(board);
            let make = || Some(wifi_realtek_ax::Chip::new(link, model, real::random_mac()));
            real::attend(make, None, starting)
        }
        Maker::Realtek(model) => {
            if model == Model::Rtl8821c {
                // It gets stuck if it gives up.
                device.wait_for_memory();
            }
            let make = || {
                Some(wifi_realtek::Chip::new(
                    realtek::Pci::new(board),
                    model,
                    real::random_mac(),
                ))
            };
            real::attend(make, None, starting)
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
