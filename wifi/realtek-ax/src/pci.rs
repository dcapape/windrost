//! The chip through PCI Express. Its registers are in the memory of the computer, and what goes and
//! comes is in memory that both share: it goes around in rings of notes, and each one says where
//! something is and how long it is.
//!
//! It never interrupts: whoever uses it looks now and then.

mod seven;

use crate::link::{Link, Queue, Way};
use crate::names::*;
use crate::{Failure, Model, Result, air};
use alloc::vec::Vec;
use wifi_card::Clock;
pub use wifi_card::Gone;

/// What it needs of the computer: some of its registers have to be written in pieces.
pub trait Slot: wifi_card::Slot {
    fn read_byte(&mut self, register: u32) -> u8;
    fn read_half(&mut self, register: u32) -> u16;
    fn write_byte(&mut self, register: u32, value: u8);
    fn write_half(&mut self, register: u32, value: u16);
    /// How fast its link goes now: 1 for 2.5 GT/s, 2 for 5. It is in the lower 4 bits of the byte 0x82
    /// of its configuration.
    fn speed(&mut self) -> u8;
}

/// Which of its windows has the registers, and how much there is of them.
pub const WINDOW: u8 = 2;
pub const REGISTERS: u64 = 0x8_0000;
/// How much memory is shared, in a row, and what its address has to be a multiple of.
pub const MEMORY: usize = REPORTS_DATA + REPORTS as usize * RECEIVED_EACH;
pub const ALIGNMENT: usize = 4096;

/// Which one a card with that maker and product is.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    match (vendor, product) {
        (0x10EC, 0xB851) => Some(Model::Rtl8851b),
        (0x10EC, 0x8852 | 0xA85A) => Some(Model::Rtl8852a),
        (0x10EC, 0xB852 | 0xB85B) => Some(Model::Rtl8852b),
        (0x10EC, 0xB520) => Some(Model::Rtl8852bt),
        (0x10EC, 0xC852) => Some(Model::Rtl8852c),
        (0x10EC, 0x8922 | 0x892B) => Some(Model::Rtl8922a),
        _ => None,
    }
}

const RINGS: usize = 13;
/// How many notes each ring of what is sent has.
const USUAL: u16 = 128;
const OTHERS: u16 = 32;
const NOTE: usize = 8;
/// What goes before each frame is apart from it.
const PAGE: usize = 128;
const EACH: usize = 2048;
/// The orders, and the pieces of the program, go in one piece.
const ORDER_EACH: usize = 2304;
const RECEIVED: u16 = 128;
const REPORTS: u16 = 32;
/// The longest thing that arrives, with what is before it.
const LONGEST: usize = 11454 + 40 + 4;
const RECEIVED_EACH: usize = 0x3000;

// How the memory is shared out: the notes, what goes before each frame, and the frames.
const RING_NOTES: usize = 0x400;
const RECEIVED_NOTES: usize = RINGS * RING_NOTES;
const REPORTS_NOTES: usize = RECEIVED_NOTES + RING_NOTES;
const PAGES: usize = 0x4000;
const FRAMES: usize = PAGES + SENDERS.len() * USUAL as usize * PAGE;
const ORDERS: usize = FRAMES + (USUAL as usize + 4 * OTHERS as usize) * EACH;
const RECEIVED_DATA: usize = ORDERS + OTHERS as usize * ORDER_EACH;
const REPORTS_DATA: usize = RECEIVED_DATA + RECEIVED as usize * RECEIVED_EACH;

/// Through which rings frames go, in the order in which they are in the memory.
const SENDERS: [u8; 5] = [0, 1, 2, 3, 8];
const FOR_ORDERS: u8 = Queue::Orders as u8;

/// The registers of a ring of what is sent.
struct Ring {
    count: u32,
    turn: u32,
    place: u32,
    share: u32,
}

const fn ring(count: u32, turn: u32, place: u32, share: u32) -> Ring {
    Ring {
        count,
        turn,
        place,
        share,
    }
}

#[rustfmt::skip]
const RING: [Ring; RINGS] = [
    ring(R_AX_ACH0_TXBD_NUM, R_AX_ACH0_TXBD_IDX, R_AX_ACH0_TXBD_DESA_L, R_AX_ACH0_BDRAM_CTRL),
    ring(R_AX_ACH1_TXBD_NUM, R_AX_ACH1_TXBD_IDX, R_AX_ACH1_TXBD_DESA_L, R_AX_ACH1_BDRAM_CTRL),
    ring(R_AX_ACH2_TXBD_NUM, R_AX_ACH2_TXBD_IDX, R_AX_ACH2_TXBD_DESA_L, R_AX_ACH2_BDRAM_CTRL),
    ring(R_AX_ACH3_TXBD_NUM, R_AX_ACH3_TXBD_IDX, R_AX_ACH3_TXBD_DESA_L, R_AX_ACH3_BDRAM_CTRL),
    ring(R_AX_ACH4_TXBD_NUM, R_AX_ACH4_TXBD_IDX, R_AX_ACH4_TXBD_DESA_L, R_AX_ACH4_BDRAM_CTRL),
    ring(R_AX_ACH5_TXBD_NUM, R_AX_ACH5_TXBD_IDX, R_AX_ACH5_TXBD_DESA_L, R_AX_ACH5_BDRAM_CTRL),
    ring(R_AX_ACH6_TXBD_NUM, R_AX_ACH6_TXBD_IDX, R_AX_ACH6_TXBD_DESA_L, R_AX_ACH6_BDRAM_CTRL),
    ring(R_AX_ACH7_TXBD_NUM, R_AX_ACH7_TXBD_IDX, R_AX_ACH7_TXBD_DESA_L, R_AX_ACH7_BDRAM_CTRL),
    ring(R_AX_CH8_TXBD_NUM, R_AX_CH8_TXBD_IDX, R_AX_CH8_TXBD_DESA_L, R_AX_CH8_BDRAM_CTRL),
    ring(R_AX_CH9_TXBD_NUM, R_AX_CH9_TXBD_IDX, R_AX_CH9_TXBD_DESA_L, R_AX_CH9_BDRAM_CTRL),
    ring(R_AX_CH10_TXBD_NUM, R_AX_CH10_TXBD_IDX, R_AX_CH10_TXBD_DESA_L, R_AX_CH10_BDRAM_CTRL),
    ring(R_AX_CH11_TXBD_NUM, R_AX_CH11_TXBD_IDX, R_AX_CH11_TXBD_DESA_L, R_AX_CH11_BDRAM_CTRL),
    ring(R_AX_CH12_TXBD_NUM, R_AX_CH12_TXBD_IDX, R_AX_CH12_TXBD_DESA_L, R_AX_CH12_BDRAM_CTRL),
];

#[rustfmt::skip]
const RING_NEWER: [Ring; RINGS] = [
    ring(R_AX_ACH0_TXBD_NUM, R_AX_ACH0_TXBD_IDX, R_AX_ACH0_TXBD_DESA_L_V1, R_AX_ACH0_BDRAM_CTRL_V1),
    ring(R_AX_ACH1_TXBD_NUM, R_AX_ACH1_TXBD_IDX, R_AX_ACH1_TXBD_DESA_L_V1, R_AX_ACH1_BDRAM_CTRL_V1),
    ring(R_AX_ACH2_TXBD_NUM, R_AX_ACH2_TXBD_IDX, R_AX_ACH2_TXBD_DESA_L_V1, R_AX_ACH2_BDRAM_CTRL_V1),
    ring(R_AX_ACH3_TXBD_NUM, R_AX_ACH3_TXBD_IDX, R_AX_ACH3_TXBD_DESA_L_V1, R_AX_ACH3_BDRAM_CTRL_V1),
    ring(R_AX_ACH4_TXBD_NUM, R_AX_ACH4_TXBD_IDX, R_AX_ACH4_TXBD_DESA_L_V1, R_AX_ACH4_BDRAM_CTRL_V1),
    ring(R_AX_ACH5_TXBD_NUM, R_AX_ACH5_TXBD_IDX, R_AX_ACH5_TXBD_DESA_L_V1, R_AX_ACH5_BDRAM_CTRL_V1),
    ring(R_AX_ACH6_TXBD_NUM, R_AX_ACH6_TXBD_IDX, R_AX_ACH6_TXBD_DESA_L_V1, R_AX_ACH6_BDRAM_CTRL_V1),
    ring(R_AX_ACH7_TXBD_NUM, R_AX_ACH7_TXBD_IDX, R_AX_ACH7_TXBD_DESA_L_V1, R_AX_ACH7_BDRAM_CTRL_V1),
    ring(R_AX_CH8_TXBD_NUM, R_AX_CH8_TXBD_IDX, R_AX_CH8_TXBD_DESA_L_V1, R_AX_CH8_BDRAM_CTRL_V1),
    ring(R_AX_CH9_TXBD_NUM, R_AX_CH9_TXBD_IDX, R_AX_CH9_TXBD_DESA_L_V1, R_AX_CH9_BDRAM_CTRL_V1),
    ring(R_AX_CH10_TXBD_NUM_V1, R_AX_CH10_TXBD_IDX_V1, R_AX_CH10_TXBD_DESA_L_V1, R_AX_CH10_BDRAM_CTRL_V1),
    ring(R_AX_CH11_TXBD_NUM_V1, R_AX_CH11_TXBD_IDX_V1, R_AX_CH11_TXBD_DESA_L_V1, R_AX_CH11_BDRAM_CTRL_V1),
    ring(R_AX_CH12_TXBD_NUM, R_AX_CH12_TXBD_IDX, R_AX_CH12_TXBD_DESA_L_V1, R_AX_CH12_BDRAM_CTRL_V1),
];

/// How the memory of the chip for notes is shared among the rings: where it starts, how many at most
/// and how many at least.
type Share = (u32, u32, u32);
const fn shares(has_all: bool) -> [Option<Share>; RINGS] {
    let mut shares = [None; RINGS];
    let mut at = 0;
    let mut start = 0;
    while at < RINGS {
        let is_short = !has_all && at >= 8 || at == 12;
        let most = if is_short { 4 } else { 5 };
        if has_all || !matches!(at, 4..=7 | 10 | 11) {
            shares[at] = Some((start, most, if at < 8 { 2 } else { 1 }));
            start += most;
        }
        at += 1;
    }
    shares
}

/// A ring of what arrives.
#[derive(Clone, Copy)]
struct Arrivals {
    count: u32,
    turn: u32,
    place: u32,
    size: u16,
    notes: usize,
    data: usize,
}

/// What changes with the model.
struct About {
    chip: u32,
    rings: &'static [Ring; RINGS],
    shares: [Option<Share>; RINGS],
    received: Arrivals,
    reports: Arrivals,
    /// The register that starts and stops everything, and with which bits.
    all: u32,
    all_bits: u32,
    /// Those that stop each ring.
    stop: u32,
    stop_bits: u32,
    second_stop: Option<u32>,
    stop_registers: (u32, u32),
    busy: (u32, u32),
    second_busy: Option<u32>,
    third_busy: u32,
}

impl About {
    fn new(model: Model) -> Self {
        let chip = model.chip().chip_id;
        if chip == RTL8922A {
            return Self::seven(chip);
        }
        let has_all = matches!(chip, RTL8852A | RTL8852C);
        let is_newer = chip == RTL8852C;
        let arrivals = |count, turn, place, size, notes, data| Arrivals {
            count,
            turn,
            place,
            size,
            notes,
            data,
        };
        let (stop_bits, busy_bits) = match has_all {
            true => (B_AX_TX_STOP1_MASK, DMA_BUSY1_CHECK),
            false => (B_AX_TX_STOP1_MASK_V1, DMA_BUSY1_CHECK_V1),
        };
        if is_newer {
            let (count, turn, place) = (
                R_AX_RXQ_RXBD_NUM_V1,
                R_AX_RXQ_RXBD_IDX_V1,
                R_AX_RXQ_RXBD_DESA_L_V1,
            );
            let reports = (
                R_AX_RPQ_RXBD_NUM_V1,
                R_AX_RPQ_RXBD_IDX_V1,
                R_AX_RPQ_RXBD_DESA_L_V1,
            );
            return Self {
                chip,
                rings: &RING_NEWER,
                shares: shares(true),
                received: arrivals(count, turn, place, RECEIVED, RECEIVED_NOTES, RECEIVED_DATA),
                reports: arrivals(
                    reports.0,
                    reports.1,
                    reports.2,
                    REPORTS,
                    REPORTS_NOTES,
                    REPORTS_DATA,
                ),
                all: R_AX_HAXI_INIT_CFG1,
                all_bits: B_AX_TXHCI_EN_V1 | B_AX_RXHCI_EN_V1,
                stop: R_AX_HAXI_DMA_STOP1,
                stop_bits,
                second_stop: Some(R_AX_HAXI_DMA_STOP2),
                stop_registers: (R_AX_HAXI_INIT_CFG1, B_AX_STOP_AXI_MST),
                busy: (R_AX_HAXI_DMA_BUSY1, busy_bits),
                second_busy: Some(R_AX_HAXI_DMA_BUSY2),
                third_busy: R_AX_HAXI_DMA_BUSY3,
            };
        }
        Self {
            chip,
            rings: &RING,
            shares: shares(has_all),
            received: arrivals(
                R_AX_RXQ_RXBD_NUM,
                R_AX_RXQ_RXBD_IDX,
                R_AX_RXQ_RXBD_DESA_L,
                RECEIVED,
                RECEIVED_NOTES,
                RECEIVED_DATA,
            ),
            reports: arrivals(
                R_AX_RPQ_RXBD_NUM,
                R_AX_RPQ_RXBD_IDX,
                R_AX_RPQ_RXBD_DESA_L,
                REPORTS,
                REPORTS_NOTES,
                REPORTS_DATA,
            ),
            all: R_AX_PCIE_INIT_CFG1,
            all_bits: B_AX_TXHCI_EN | B_AX_RXHCI_EN,
            stop: R_AX_PCIE_DMA_STOP1,
            stop_bits,
            second_stop: has_all.then_some(R_AX_PCIE_DMA_STOP2),
            stop_registers: (R_AX_PCIE_DMA_STOP1, B_AX_STOP_PCIEIO),
            busy: (R_AX_PCIE_DMA_BUSY1, busy_bits),
            second_busy: has_all.then_some(R_AX_PCIE_DMA_BUSY2),
            third_busy: R_AX_PCIE_DMA_BUSY1,
        }
    }
}

fn count_of(ring: u8) -> u16 {
    if ring == 0 { USUAL } else { OTHERS }
}

pub struct Pci<S> {
    slot: S,
    about: Option<About>,
    sent: [u16; RINGS],
    /// Which frames of each ring the chip still has.
    kept: [u128; RINGS],
    received: [u16; 2],
    /// When there was last room to send something.
    moved: u64,
}

/// A register that does not exist reads like this, and so does any of them if there is nobody there.
const NOTHING: u32 = !0;
/// Of where each ring is: the lower half, for this computer, and the upper one, for the chip.
const TURN: u32 = 0xFFF;

impl<S: Slot> Pci<S> {
    pub fn new(slot: S) -> Self {
        Self {
            slot,
            about: None,
            sent: [0; RINGS],
            kept: [0; RINGS],
            received: [0; 2],
            moved: 0,
        }
    }

    fn change(&mut self, at: u32, off: u32, on: u32) -> Result<(), Gone> {
        let old = self.read(at)?;
        self.write(at, old & !off | on)
    }

    fn put(&mut self, at: u32, mask: u32, value: u32) -> Result<(), Gone> {
        self.change(at, mask, value << mask.trailing_zeros() & mask)
    }

    /// Asks a few times until those bits are not there.
    fn until_off(&mut self, at: u32, bits: u32, every: u32, most: u32) -> Result<(), Gone> {
        for _ in 0..=most / every {
            if self.read(at)? & bits == 0 {
                return Ok(());
            }
            self.pause(every)?;
        }
        Err(Failure::Silent)
    }

    /// At which note of a ring the chip is.
    fn turn(&mut self, register: u32, count: u16) -> Result<u16, Gone> {
        let turn = self.slot.read(register) >> 16 & TURN;
        match u16::try_from(turn) {
            Ok(turn) if turn < count => Ok(turn),
            _ => Err(Gone.into()),
        }
    }

    /// Leaves a place for something to arrive.
    fn offer(&mut self, ring: &Arrivals, at: u16) {
        let data = ring.data + usize::from(at) * RECEIVED_EACH;
        let address = self.slot.address() + data as u32;
        self.slot.set_word(data, 0);
        let note = ring.notes + usize::from(at) * NOTE;
        self.slot.set_word(note, LONGEST as u32);
        self.slot.set_word(note + 4, address);
    }

    /// The next thing that has arrived at one of the two rings, without what goes before it.
    fn take(&mut self, is_report: bool) -> Result<Option<Vec<u8>>, Gone> {
        const TRIES: u64 = 10;
        const FIRST: u32 = 1 << 15;
        const LAST: u32 = 1 << 14;
        const START: usize = 4;
        let Some(about) = &self.about else {
            return Ok(None);
        };
        // Those of wifi 7 do not always say where something begins.
        let is_seven = about.chip == RTL8922A;
        let ring = match is_report {
            true => about.reports,
            false => about.received,
        };
        let at = self.received[usize::from(is_report)];
        if self.turn(ring.turn, ring.size)? == at {
            return Ok(None);
        }
        // The chip may have said that it is there a little before it is.
        let own = ring.data + usize::from(at) * RECEIVED_EACH;
        let mut first = 0;
        for _ in 0..TRIES {
            first = self.slot.word(own);
            if first != 0 {
                break;
            }
            self.rest(0);
        }
        let size = (first & 0x3FFF) as usize;
        let mut data = Vec::new();
        // Nothing is so long that it needs two.
        if (is_seven || first & FIRST != 0)
            && first & LAST != 0
            && (START..=LONGEST).contains(&size)
        {
            data.resize(size - START, 0);
            self.slot.load(own + START, &mut data);
        }
        self.offer(&ring, at);
        let next = (at + 1) % ring.size;
        self.received[usize::from(is_report)] = next;
        self.write_half(ring.turn, if is_seven { at } else { next })?;
        Ok(Some(data))
    }

    /// The chip says which frames it no longer needs.
    fn hear_reports(&mut self) -> Result<(), Gone> {
        let Some(chip) = self.about.as_ref().map(|about| about.chip) else {
            return Ok(());
        };
        for _ in 0..REPORTS {
            let Some(report) = self.take(true)? else {
                break;
            };
            let Some((arrived, _)) = air::read(chip, &report) else {
                continue;
            };
            for one in arrived.data.as_chunks::<4>().0 {
                let one = u32::from_le_bytes(*one);
                let which = one >> 16 & 0x7FFF;
                let ring: usize = match one >> 8 & 0x1F {
                    0..4 => 0,
                    4..8 => 1,
                    8..12 => 2,
                    12..16 => 3,
                    0x12 => 8,
                    _ => continue,
                };
                if which < 128 {
                    self.kept[ring] &= !(1 << which);
                }
            }
        }
        Ok(())
    }

    /// Whether there is room, or there is soon.
    fn has_room(&mut self, ring: usize, turn: u32) -> Result<bool, Gone> {
        const PATIENCE: u64 = 100;
        const TOO_LONG: u64 = 10_000;
        let count = count_of(ring as u8);
        let at = self.sent[ring];
        let start = self.now();
        loop {
            let now = self.now();
            let is_kept = self.kept[ring] & 1 << at != 0;
            if !is_kept && self.turn(turn, count)? != (at + 1) % count {
                self.moved = now;
                return Ok(true);
            }
            self.hear_reports()?;
            if now.saturating_sub(self.moved) >= TOO_LONG {
                return Err(Failure::Silent);
            }
            let waited = now.saturating_sub(start);
            if waited >= PATIENCE {
                return Ok(false);
            }
            self.rest(waited);
        }
    }

    /// The registers of what the card tells the computer of itself.
    fn read_about(&mut self, at: u32) -> Result<u8, Gone> {
        self.write_half(R_AX_DBI_FLAG, (at & B_AX_DBI_ADDR_MSK) as u16)?;
        self.write_byte(R_AX_DBI_FLAG + 2, (B_AX_DBI_RFLAG >> 16) as u8)?;
        self.until_off(R_AX_DBI_FLAG, 0xFF << 16, 10, 200)?;
        self.read_byte(R_AX_DBI_RDATA + (at & 3))
    }

    fn write_about(&mut self, at: u32, value: u8) -> Result<(), Gone> {
        let place = at & B_AX_DBI_ADDR_MSK | 1 << (at & 3) << 12;
        self.write_byte(R_AX_DBI_WDATA + (at & 3), value)?;
        self.write_half(R_AX_DBI_FLAG, place as u16)?;
        self.write_byte(R_AX_DBI_FLAG + 2, (B_AX_DBI_WFLAG >> 16) as u8)?;
        self.until_off(R_AX_DBI_FLAG, 0xFF << 16, 10, 200)
    }

    /// The adjustments of its link, for each of the two speeds that it can have.
    fn ask_part(&mut self, at: u8, is_second: bool, bit: u32) -> Result<(), Gone> {
        const NEXT_PAGE: u8 = 0x20;
        let page = u32::from(at >= NEXT_PAGE) + if is_second { 2 } else { 0 };
        self.write_byte(R_AX_MDIO_CFG, at & 0x1F)?;
        let old = u32::from(self.read_half(R_AX_MDIO_CFG)?);
        let new = old & !B_AX_MDIO_PHY_ADDR_MASK | page << 12;
        self.write_half(R_AX_MDIO_CFG, new as u16)?;
        let old = u32::from(self.read_half(R_AX_MDIO_CFG)?);
        self.write_half(R_AX_MDIO_CFG, (old | bit) as u16)?;
        self.until_off(R_AX_MDIO_CFG & !3, bit, 10, 2000)
    }

    fn change_part(&mut self, at: u8, is_second: bool, off: u32, on: u32) -> Result<(), Gone> {
        self.ask_part(at, is_second, B_AX_MDIO_RFLAG)?;
        let old = u32::from(self.read_half(R_AX_MDIO_RDATA)?);
        self.write_half(R_AX_MDIO_WDATA, (old & !off | on) as u16)?;
        self.ask_part(at, is_second, B_AX_MDIO_WFLAG)
    }

    /// Its clock is no longer adjusted by itself: it goes wrong if it does it while it is used.
    fn stop_adjusting(&mut self) -> Result<(), Gone> {
        const RATE: u32 = RTW89_PCIE_PHY_RATE;
        const SLEEPS: u8 = RTW89_PCIE_BIT_L1 as u8;
        let is_second = match self.read_about(RATE)? & RTW89_PCIE_PHY_RATE_MASK as u8 {
            1 => false,
            2 => true,
            _ => return Err(Failure::Nonsense),
        };
        let before = self.read_about(RTW89_PCIE_L1_CTRL)?;
        if before & SLEEPS != 0 {
            self.write_about(RTW89_PCIE_L1_CTRL, before & !SLEEPS)?;
        }
        let result = self.change_part(RAC_CTRL_PPR_V1 as u8, is_second, B_AX_CALIB_EN, 0);
        if before & SLEEPS != 0 {
            self.write_about(RTW89_PCIE_L1_CTRL, before)?;
        }
        result
    }

    fn change_half(&mut self, at: u32, off: u32, on: u32) -> Result<(), Gone> {
        let old = u32::from(self.read_half(at)?);
        self.write_half(at, (old & !off | on) as u16)
    }

    fn part_of_half(&mut self, at: u32, mask: u32) -> Result<u32, Gone> {
        Ok((u32::from(self.read_half(at)?) & mask) >> mask.trailing_zeros())
    }

    /// One of the models adjusts how it hears its link by itself, and does it badly: what it has found
    /// is written down, and it is told to stay there.
    fn keep_link(&mut self) -> Result<(), Gone> {
        const FIRST: u32 = R_RAC_DIRECT_OFFSET_G1;
        const SECOND: u32 = R_RAC_DIRECT_OFFSET_G2;
        const BOTH: [u32; 2] = [FIRST, SECOND];
        const fn part(at: u32) -> u32 {
            at * RAC_MULT
        }
        const fn shift(mask: u32) -> u32 {
            mask.trailing_zeros()
        }
        let own = match self.slot.speed() {
            1 => Some(FIRST),
            2 => Some(SECOND),
            _ => None,
        };
        let is_kept = BOTH.map(|start| self.part_of_half(start + part(RAC_ANA09), BAC_OOBS_SEL));
        let [first, second] = is_kept;
        if let Some(own) = own
            && (first? == 0 || second? == 0)
        {
            // It must not sleep meanwhile.
            let sleeps = self.read(R_AX_PCIE_MIX_CFG_V1)?;
            self.write(R_AX_PCIE_MIX_CFG_V1, sleeps & !B_AX_ASPM_CTRL_MASK)?;
            self.change_half(own + part(RAC_ANA0D), 0, BAC_RX_TEST_EN)?;
            self.write_half(own + part(RAC_ANA10), ADDR_SEL_PINOUT_DIS_VAL as u16)?;
            self.change_half(own + part(RAC_ANA19), 0, B_PCIE_BIT_RD_SEL)?;
            let level = self.part_of_half(own + part(RAC_ANA1F), OOBS_LEVEL_MASK)?;
            for start in BOTH {
                let level = level << shift(OOBS_SEN_MASK) & OOBS_SEN_MASK;
                self.change_half(start + part(RAC_ANA03), OOBS_SEN_MASK, level)?;
                self.change_half(start + part(RAC_ANA09), 0, BAC_OOBS_SEL)?;
            }
            for start in BOTH {
                self.change_half(start + part(RAC_ANA19), B_PCIE_BIT_RD_SEL, 0)?;
            }
            let away = self.part_of_half(FIRST + part(RAC_ANA1F), OFFSET_CAL_MASK)?;
            for start in BOTH {
                let away = away << shift(MANUAL_LVL_MASK) & MANUAL_LVL_MASK;
                self.change_half(start + part(RAC_ANA0B), MANUAL_LVL_MASK, away)?;
                self.change_half(start + part(RAC_ANA0D), OFFSET_CAL_MODE, 0)?;
            }
            self.write(R_AX_PCIE_MIX_CFG_V1, sleeps)?;
        }
        let Some(own) = own else {
            return Ok(());
        };
        if own == SECOND {
            let old = u32::from(self.read_half(own + part(RAC_ANA10))?);
            self.change_half(own + part(RAC_ANA10), 0, old | B_PCIE_BIT_PINOUT_DIS)?;
            self.change_half(own + part(RAC_ANA19), 0, old & !B_PCIE_BIT_RD_SEL)?;
            let gray = self.part_of_half(own + part(RAC_ANA1F), FILTER_OUT_EQ_MASK)?;
            let level = (1..5).fold(gray, |level, at| level ^ gray >> at);
            let level = level << shift(REG_FILTER_OUT_MASK) & REG_FILTER_OUT_MASK;
            self.change_half(own + part(RAC_ANA24), REG_FILTER_OUT_MASK, level)?;
            self.change_half(own + part(RAC_ANA0A), 0, B_BAC_EQ_SEL)?;
            self.change_half(FIRST + part(RAC_ANA0C), 0, B_PCIE_BIT_PSAVE)?;
        }
        self.change_half(own + part(RAC_ANA0C), 0, B_PCIE_BIT_PSAVE)
    }

    /// What each model needs of its link, which the electricity of each one asks for.
    fn adjust(&mut self, about: &About, cut: u8) -> Result<(), Gone> {
        const FIRST: u32 = CHIP_CAV;
        let chip = about.chip;
        if chip == RTL8852C {
            self.keep_link()?;
            for start in [R_RAC_DIRECT_OFFSET_G1, R_RAC_DIRECT_OFFSET_G2] {
                self.change_half(start + RAC_ANA24 * RAC_MULT, B_AX_DEGLITCH, 0)?;
            }
            self.change(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_DIS_L2_CTRL_LDO_HCI, 0)?;
            self.change(R_AX_HCI_OPT_CTRL, 0, BIT_WAKE_CTRL)?;
            self.change(R_AX_PCIE_BG_CLR, 0, B_AX_BG_CLR_ASYNC_M3)?;
            self.change(R_AX_PCIE_BG_CLR, B_AX_BG_CLR_ASYNC_M3, 0)?;
            if u32::from(cut) == FIRST {
                const UNLOCKED: u32 = B_AX_SYSON_DIS_PMCR_AX_WRMSK;
                self.change(R_AX_SYS_SDIO_CTRL, 0, B_AX_PCIE_FORCE_PWR_NGAT)?;
                self.change(R_AX_PMC_DBG_CTRL2, 0, UNLOCKED)?;
                self.change(R_AX_HCI_BG_CTRL, 0, B_AX_BG_CLR_ASYNC_M3)?;
                self.change(R_AX_PMC_DBG_CTRL2, UNLOCKED, 0)?;
            }
            self.change(R_AX_PCIE_PS_CTRL_V1, B_AX_SEL_REQ_ENTR_L1, 0)?;
            self.change(R_AX_PCIE_PS_CTRL_V1, 0, B_AX_DMAC0_EXIT_L1_EN)?;
            // If it does not answer in 6 ms, it is asked again.
            let time = MAC_AX_IO_RCY_ANA_TMR_6MS << B_AX_PCIE_WDT_TIMER_M1_MASK.trailing_zeros();
            for at in [
                R_AX_PCIE_WDT_TIMER_M1,
                R_AX_PCIE_WDT_TIMER_M2,
                R_AX_PCIE_WDT_TIMER_E0,
            ] {
                self.write(at, time)?;
            }
            for (at, bit) in [
                (R_AX_PCIE_IO_RCY_M1, B_AX_PCIE_IO_RCY_WDT_MODE_M1),
                (R_AX_PCIE_IO_RCY_M2, B_AX_PCIE_IO_RCY_WDT_MODE_M2),
                (R_AX_PCIE_IO_RCY_E0, B_AX_PCIE_IO_RCY_WDT_MODE_E0),
            ] {
                self.change(at, 0, bit)?;
            }
            return self.change(R_AX_PCIE_IO_RCY_S1, B_AX_PCIE_IO_RCY_WDT_MODE_S1, 0);
        }

        let is_a = chip == RTL8852A;
        if is_a {
            self.change(R_AX_PCIE_INIT_CFG1, 0, B_AX_DIS_RXDMA_PRE)?;
        }
        self.change(R_AX_PCIE_PS_CTRL, B_AX_L1OFF_PWR_OFF_EN, 0)?;
        if is_a {
            for (at, off) in [(RAC_ANA24, B_AX_DEGLITCH), (RAC_ANA26, B_AX_RXEN)] {
                for is_second in [false, true] {
                    self.change_part(at as u8, is_second, off, 0)?;
                }
            }
        }
        self.change(R_AX_SYS_PW_CTRL, B_AX_PSUS_OFF_CAPC_EN, 0)?;
        self.change(R_AX_SYS_SDIO_CTRL, 0, B_AX_PCIE_DIS_L2_CTRL_LDO_HCI)?;
        self.change(R_AX_SYS_SDIO_CTRL, B_AX_PCIE_DIS_WLSUS_AFT_PDN, 0)?;
        if !is_a {
            const DELAY: u32 = PCIE_DPHY_DLY_25US << 12;
            const SPEED: u32 = PCIE_AUTOK_4 << 2;
            self.change_part(RAC_REG_REV2 as u8, false, BAC_CMU_EN_DLY_MASK, DELAY)?;
            self.change_part(RAC_REG_FLD_0 as u8, false, BAC_AUTOK_N_MASK, SPEED)?;
            self.stop_adjusting()?;
        }
        self.change(R_AX_HCI_OPT_CTRL, 0, BIT_WAKE_CTRL)?;
        self.change(R_AX_PCIE_EXP_CTRL, B_AX_SIC_EN_FORCE_CLKREQ, 0)?;
        let watches = B_AX_LBC_FLAG | B_AX_LBC_EN;
        let time = MAC_AX_LBC_TMR_2MS << B_AX_LBC_TIMER.trailing_zeros();
        self.change(R_AX_LBC_WATCHDOG, B_AX_LBC_TIMER, time | watches)?;
        let stuck = B_AX_ASFF_FULL_NO_STK | B_AX_EN_STUCK_DBG;
        self.change(R_AX_PCIE_DBG_CTRL, 0, stuck)?;
        // The guide wants to leave one of the two, but moves it out of its place and leaves none.
        self.change(R_AX_PCIE_EXP_CTRL, stuck, 0)?;
        if is_a {
            self.change(R_AX_PCIE_EXP_CTRL, 0, B_AX_EN_CHKDSC_NO_RX_STUCK)?;
        }
        let keeps = B_AX_PCIE_TXRST_KEEP_REG | B_AX_PCIE_RXRST_KEEP_REG;
        self.change(R_AX_PCIE_INIT_CFG1, 0, keeps)
    }

    fn move_all(&mut self, about: &About, moves: bool) -> Result<(), Gone> {
        let (at, bits) = about.stop_registers;
        if moves {
            self.change(at, bits, 0)?;
            self.change(about.all, 0, about.all_bits)
        } else {
            self.change(at, 0, bits)?;
            self.change(about.all, about.all_bits, 0)
        }
    }

    fn wait_quiet(&mut self, about: &About) -> Result<(), Gone> {
        self.until_off(about.busy.0, about.busy.1, 10, 100)?;
        if let Some(second) = about.second_busy {
            self.until_off(second, B_AX_CH10_BUSY | B_AX_CH11_BUSY, 10, 100)?;
        }
        self.until_off(about.third_busy, B_AX_RXQ_BUSY | B_AX_RPQ_BUSY, 10, 100)
    }

    /// All the rings begin again.
    fn forget_turns(&mut self, about: &About) -> Result<(), Gone> {
        const FIRST: u32 = B_AX_CLR_ACH0_IDX
            | B_AX_CLR_ACH1_IDX
            | B_AX_CLR_ACH2_IDX
            | B_AX_CLR_ACH3_IDX
            | B_AX_CLR_CH8_IDX
            | B_AX_CLR_CH9_IDX
            | B_AX_CLR_CH12_IDX;
        const MORE: u32 =
            B_AX_CLR_ACH4_IDX | B_AX_CLR_ACH5_IDX | B_AX_CLR_ACH6_IDX | B_AX_CLR_ACH7_IDX;
        let has_all = about.second_stop.is_some();
        let first = if has_all { FIRST | MORE } else { FIRST };
        self.change(R_AX_TXBD_RWPTR_CLR1, 0, first)?;
        let is_newer = about.chip == RTL8852C;
        if has_all {
            let second = match is_newer {
                true => R_AX_TXBD_RWPTR_CLR2_V1,
                false => R_AX_TXBD_RWPTR_CLR2,
            };
            self.change(second, 0, B_AX_CLR_CH10_IDX | B_AX_CLR_CH11_IDX)?;
        }
        let received = match is_newer {
            true => R_AX_RXBD_RWPTR_CLR_V1,
            false => R_AX_RXBD_RWPTR_CLR,
        };
        self.change(received, 0, B_AX_CLR_RXQ_IDX | B_AX_CLR_RPQ_IDX)
    }

    /// How much goes at once, and how often it looks.
    fn set_ways(&mut self, about: &About, cut: u8) -> Result<(), Gone> {
        const WAIT: u32 = MAC_AX_WD_DMA_INTVL_256NS;
        const OPEN: u32 = MAC_AX_TAG_NUM_8;
        if about.chip == RTL8852C {
            const ALL: u32 = R_AX_HAXI_INIT_CFG1;
            self.change(ALL, B_AX_RXBD_MODE_V1, 0)?;
            self.put(ALL, B_AX_HAXI_MAX_TXDMA_MASK, MAC_AX_TX_BURST_V1_256B)?;
            self.put(ALL, B_AX_HAXI_MAX_RXDMA_MASK, MAC_AX_RX_BURST_V1_128B)?;
            self.put(R_AX_HAXI_EXP_CTRL, B_AX_MAX_TAG_NUM_V1_MASK, OPEN)?;
            self.put(ALL, B_AX_WD_ITVL_IDLE_V1_MASK, WAIT)?;
            self.put(ALL, B_AX_WD_ITVL_ACT_V1_MASK, WAIT)?;
        } else {
            const ALL: u32 = R_AX_PCIE_INIT_CFG1;
            if about.chip == RTL8852A && u32::from(cut) == CHIP_CBV {
                self.change(ALL, 0, B_AX_TX_TRUNC_MODE)?;
                self.change(ALL, 0, B_AX_RX_TRUNC_MODE)?;
            }
            self.change(ALL, B_AX_RXBD_MODE, 0)?;
            self.put(ALL, B_AX_PCIE_MAX_TXDMA_MASK, MAC_AX_TX_BURST_2048B)?;
            self.put(ALL, B_AX_PCIE_MAX_RXDMA_MASK, MAC_AX_RX_BURST_128B)?;
            self.change(ALL, 0, B_AX_LATENCY_CONTROL)?;
            self.put(R_AX_PCIE_EXP_CTRL, B_AX_MAX_TAG_NUM, OPEN)?;
            self.put(R_AX_PCIE_INIT_CFG2, B_AX_WD_ITVL_IDLE, WAIT)?;
            self.put(R_AX_PCIE_INIT_CFG2, B_AX_WD_ITVL_ACT, WAIT)?;
        }
        self.set_short_places()
    }

    /// Where each frame is goes in 8 bytes.
    fn set_short_places(&mut self) -> Result<(), Gone> {
        self.change(
            R_AX_TX_ADDRESS_INFO_MODE_SETTING,
            0,
            B_AX_HOST_ADDR_INFO_8B_SEL,
        )?;
        self.change(R_AX_PKTIN_SETTING, B_AX_WD_ADDR_INFO_LENGTH, 0)
    }

    fn set_rings(&mut self, about: &About) -> Result<(), Gone> {
        let address = self.slot.address();
        for (which, ring) in about.rings.iter().enumerate() {
            let share = about.shares[which];
            if share.is_none() && about.chip != RTL8922A {
                continue;
            }
            let notes = which * RING_NOTES;
            for at in (0..RING_NOTES).step_by(4) {
                self.slot.set_word(notes + at, 0);
            }
            self.write_half(ring.count, count_of(which as u8))?;
            if let Some((start, most, least)) = share {
                self.write(ring.share, start | most << 8 | least << 16)?;
            }
            self.write(ring.place, address + notes as u32)?;
            self.write(ring.place + 4, 0)?;
        }
        for ring in [about.received, about.reports] {
            for at in 0..ring.size {
                self.offer(&ring, at);
            }
            self.write_half(ring.count, ring.size)?;
            self.write(ring.place, address + ring.notes as u32)?;
            self.write(ring.place + 4, 0)?;
        }
        let parts = match about.chip {
            RTL8852C => Some(R_AX_WP_ADDR_H_SEL0_3),
            RTL8922A => {
                self.say_all_read(about)?;
                Some(R_BE_WP_ADDR_H_SEL0_3_V1)
            }
            _ => None,
        };
        if let Some(parts) = parts {
            for at in [0, 4, 8, 12] {
                let four = [at, at + 1, at + 2, at + 3];
                self.write(parts + u32::from(at), u32::from_le_bytes(four))?;
            }
        }
        (self.sent, self.kept, self.received) = Default::default();
        self.moved = self.now();
        Ok(())
    }

    fn let_send(&mut self, about: &About, can: bool) -> Result<(), Gone> {
        let bits = |bits: u32| if can { (bits, 0) } else { (0, bits) };
        let (off, on) = bits(about.stop_bits);
        self.change(about.stop, off, on)?;
        if let Some(second) = about.second_stop {
            let (off, on) = bits(B_AX_TX_STOP2_ALL);
            self.change(second, off, on)?;
        }
        Ok(())
    }

    fn start(&mut self, about: &About, cut: u8) -> Result<(), Gone> {
        if about.chip == RTL8922A {
            return self.start_seven(about, cut);
        }
        self.adjust(about, cut)?;
        self.change(about.stop, 0, B_AX_STOP_WPDMA)?;
        self.move_all(about, false)?;
        self.wait_quiet(about)?;
        self.forget_turns(about)?;
        self.set_ways(about, cut)?;
        self.set_rings(about)?;
        self.change(R_AX_PCIE_INIT_CFG1, 0, B_AX_RST_BDRAM)?;
        self.until_off(R_AX_PCIE_INIT_CFG1, B_AX_RST_BDRAM, 1, 100)?;
        // Until its program works, only that one.
        self.let_send(about, false)?;
        self.change(about.stop, B_AX_STOP_CH12, 0)?;
        self.move_all(about, true)
    }

    /// The registers of the part that speaks can lose their clock, and then they read a known number.
    fn read_awake(&mut self, register: u32) -> Result<u32, Gone> {
        const ASLEEP: u32 = 0xDEAD_BEEF;
        const TRIES: u32 = MAC_REG_POOL_COUNT;
        let mut value = self.slot.read(register);
        for _ in 0..TRIES {
            if value != ASLEEP {
                break;
            }
            self.slot.write(R_AX_CK_EN, B_AX_CMAC_ALLCKEN);
            value = self.slot.read(register);
        }
        Ok(value)
    }
}

impl<S: Slot> Link for Pci<S> {
    type Error = Gone;
    const WAY: Way = Way::Pci;

    fn read_byte(&mut self, register: u32) -> Result<u8, Gone> {
        if air::is_speaker(register) {
            let word = self.read_awake(register & !3)?;
            return Ok((word >> ((register & 3) * 8)) as u8);
        }
        Ok(self.slot.read_byte(register))
    }

    fn read_half(&mut self, register: u32) -> Result<u16, Gone> {
        if air::is_speaker(register) {
            let word = self.read_awake(register & !3)?;
            return Ok((word >> ((register & 3) * 8)) as u16);
        }
        Ok(self.slot.read_half(register))
    }

    fn read(&mut self, register: u32) -> Result<u32, Gone> {
        if air::is_speaker(register) {
            return self.read_awake(register);
        }
        Ok(self.slot.read(register))
    }

    fn write_byte(&mut self, register: u32, value: u8) -> Result<(), Gone> {
        self.slot.write_byte(register, value);
        Ok(())
    }

    fn write_half(&mut self, register: u32, value: u16) -> Result<(), Gone> {
        self.slot.write_half(register, value);
        Ok(())
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), Gone> {
        self.slot.write(register, value);
        Ok(())
    }

    fn prepare(&mut self, model: Model, cut: u8) -> Result<(), Gone> {
        let about = About::new(model);
        let result = self.start(&about, cut);
        self.about = Some(about);
        result
    }

    fn open(&mut self, _model: Model) -> Result<(), Gone> {
        let Some(about) = self.about.take() else {
            return Err(Failure::SwitchedOff);
        };
        // The computer does not say that the card may sleep, so it is not told how long it takes to
        // wake up.
        let result = (|| {
            if about.chip == RTL8922A {
                return self.open_seven(&about);
            }
            if about.chip == RTL8852A {
                self.change(R_AX_LTR_CTRL_0, 0, B_AX_APP_LTR_ACT)?;
            }
            if about.chip != RTL8852C {
                self.set_short_places()?;
            }
            self.let_send(&about, true)?;
            self.change(about.stop, B_AX_STOP_WPDMA | B_AX_STOP_PCIEIO, 0)
        })();
        self.about = Some(about);
        result
    }

    fn close(&mut self) -> Result<(), Gone> {
        let Some(about) = self.about.take() else {
            return Ok(());
        };
        if about.chip == RTL8922A {
            return self.close_seven(&about);
        }
        self.change(R_AX_HCI_OPT_CTRL, BIT_WAKE_CTRL, 0)?;
        if about.chip == RTL8852A {
            self.change(R_AX_LTR_CTRL_0, 0, B_AX_APP_LTR_IDLE)?;
        }
        self.move_all(&about, false)?;
        // It may still be ending something.
        match self.wait_quiet(&about) {
            Err(Failure::Silent) => {}
            result => result?,
        }
        self.forget_turns(&about)
    }

    fn send(&mut self, queue: Queue, before: &[u8], data: &[u8]) -> Result<(), Gone> {
        const LAST: u32 = 1 << 14 << 16;
        let Some(about) = &self.about else {
            return Err(Failure::SwitchedOff);
        };
        let chip = about.chip;
        let which = queue as usize;
        let turn = about.rings[which].turn;
        let is_order = which == usize::from(FOR_ORDERS);
        let most = if is_order {
            ORDER_EACH - before.len()
        } else {
            EACH
        };
        // No frame is so long: it would be a mistake of whoever writes it.
        if data.len() > most || !self.has_room(which, turn)? {
            return Ok(());
        }
        let at = self.sent[which];
        let place = usize::from(at);
        let address = self.slot.address();
        let (own, size) = if is_order {
            let own = ORDERS + place * ORDER_EACH;
            self.slot.store(own, before);
            self.slot.store(own + before.len(), data);
            (own, before.len() + data.len())
        } else {
            let Some(sender) = SENDERS.iter().position(|&one| usize::from(one) == which) else {
                return Ok(());
            };
            let others = usize::from(USUAL) + (sender.max(1) - 1) * usize::from(OTHERS);
            let first = if sender == 0 { 0 } else { others };
            let frame = FRAMES + (first + place) * EACH;
            self.slot.store(frame, data);
            let own = PAGES + (sender * usize::from(USUAL) + place) * PAGE;
            let page = page(chip, before, at, address + frame as u32, data.len());
            self.slot.store(own, &page);
            self.kept[which] |= 1 << at;
            (own, page.len())
        };
        let note = which * RING_NOTES + place * NOTE;
        self.slot.set_word(note, size as u32 | LAST);
        self.slot.set_word(note + 4, address + own as u32);
        self.sent[which] = (at + 1) % count_of(which as u8);
        self.write_half(turn, self.sent[which])
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Gone> {
        self.hear_reports()?;
        self.take(false)
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), Gone> {
        const VERSION: u32 = R_AX_SYS_CFG1;
        const LONG: u32 = 1000;
        if microseconds >= LONG {
            self.sleep(microseconds.div_ceil(LONG).into());
            return Ok(());
        }
        // Each one goes to the card and comes back, which takes about half of one.
        for _ in 0..microseconds * 2 {
            if self.slot.read(VERSION) == NOTHING {
                return Err(Gone.into());
            }
        }
        Ok(())
    }
}

/// What goes before a frame, its number and where it is.
fn page(chip: u32, before: &[u8], number: u16, address: u32, size: usize) -> Vec<u8> {
    const IS_VALID: u16 = 1 << 15;
    let mut page = Vec::from(before);
    let mut put = |halves: &[u16]| {
        page.extend(halves.iter().flat_map(|half| half.to_le_bytes()));
    };
    put(&[number | IS_VALID, 0, 0, 0]);
    let halves = |address: u32| [address as u16, (address >> 16) as u16];
    if !matches!(chip, RTL8852C | RTL8922A) {
        const LAST: u16 = 1 << 15;
        const ONE: u16 = 1;
        let [low, high] = halves(address);
        put(&[size as u16, LAST | ONE, low, high]);
        return page;
    }
    // Its pieces are shorter, and it has to be said how many there are.
    const MOST: usize = 2044;
    const LAST: u16 = 1 << 15;
    let mut count = 0;
    let mut at = 0;
    while at < size {
        let piece = (size - at).min(MOST);
        let is_last = at + piece == size;
        let [low, high] = halves(address + at as u32);
        put(&[piece as u16 | if is_last { LAST } else { 0 }, low, high]);
        at += piece;
        count += 1;
    }
    page[7] |= count << 2;
    page
}

impl<S: Slot> Clock for Pci<S> {
    fn now(&self) -> u64 {
        self.slot.now()
    }

    fn rest(&mut self, waited: u64) {
        self.slot.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.slot.sleep(milliseconds);
    }
}
