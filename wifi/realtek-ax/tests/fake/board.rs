//! The made-up chip in a slot of PCI Express: its registers, and the rings of the memory that it
//! shares.

use super::names::*;
use super::{Fake, Reach, Sent, Shared, word};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wifi_card::Clock;
use wifi_realtek_ax::Model;
use wifi_realtek_ax::pci::{MEMORY, Pci, Slot};

const ADDRESS: u32 = 0x1000_0000;

/// What can be asked of the slot.
#[derive(Default)]
pub struct Extra {
    pub is_gone: bool,
    /// It takes nothing of what it is given.
    pub holds: bool,
    /// It says that something is there before it is.
    pub is_late: bool,
    /// How fast its link goes.
    pub speed: u8,
}

pub struct Board {
    fake: Shared,
    memory: Vec<u8>,
    extra: Rc<RefCell<Extra>>,
    /// The other registers of the slot, which are asked for one by one.
    about: HashMap<u32, u8>,
    parts: HashMap<(u32, u32), u16>,
    late: Option<(usize, u32)>,
}

/// The rings that there are, each one with how many it has, where it goes and where it is.
#[rustfmt::skip]
fn rings(fake: &Fake) -> [(usize, [u32; 3]); 7] {
    if fake.is_seven() {
        return [0, 1, 2, 3, 8, 9, 12].map(|ring| {
            let at = ring as u32;
            let turn = R_BE_CH0_TXBD_IDX_V1 + 4 * at;
            let place = R_BE_CH0_TXBD_DESA_L_V1 + 8 * at;
            (ring, [R_BE_CH0_TXBD_NUM_V1 + 2 * at, turn, place])
        });
    }
    if fake.is_newer() {
        return [
            (0, [R_AX_ACH0_TXBD_NUM, R_AX_ACH0_TXBD_IDX, R_AX_ACH0_TXBD_DESA_L_V1]),
            (1, [R_AX_ACH1_TXBD_NUM, R_AX_ACH1_TXBD_IDX, R_AX_ACH1_TXBD_DESA_L_V1]),
            (2, [R_AX_ACH2_TXBD_NUM, R_AX_ACH2_TXBD_IDX, R_AX_ACH2_TXBD_DESA_L_V1]),
            (3, [R_AX_ACH3_TXBD_NUM, R_AX_ACH3_TXBD_IDX, R_AX_ACH3_TXBD_DESA_L_V1]),
            (8, [R_AX_CH8_TXBD_NUM, R_AX_CH8_TXBD_IDX, R_AX_CH8_TXBD_DESA_L_V1]),
            (9, [R_AX_CH9_TXBD_NUM, R_AX_CH9_TXBD_IDX, R_AX_CH9_TXBD_DESA_L_V1]),
            (12, [R_AX_CH12_TXBD_NUM, R_AX_CH12_TXBD_IDX, R_AX_CH12_TXBD_DESA_L_V1]),
        ];
    }
    [
        (0, [R_AX_ACH0_TXBD_NUM, R_AX_ACH0_TXBD_IDX, R_AX_ACH0_TXBD_DESA_L]),
        (1, [R_AX_ACH1_TXBD_NUM, R_AX_ACH1_TXBD_IDX, R_AX_ACH1_TXBD_DESA_L]),
        (2, [R_AX_ACH2_TXBD_NUM, R_AX_ACH2_TXBD_IDX, R_AX_ACH2_TXBD_DESA_L]),
        (3, [R_AX_ACH3_TXBD_NUM, R_AX_ACH3_TXBD_IDX, R_AX_ACH3_TXBD_DESA_L]),
        (8, [R_AX_CH8_TXBD_NUM, R_AX_CH8_TXBD_IDX, R_AX_CH8_TXBD_DESA_L]),
        (9, [R_AX_CH9_TXBD_NUM, R_AX_CH9_TXBD_IDX, R_AX_CH9_TXBD_DESA_L]),
        (12, [R_AX_CH12_TXBD_NUM, R_AX_CH12_TXBD_IDX, R_AX_CH12_TXBD_DESA_L]),
    ]
}

const ARRIVES: [u32; 3] = [R_AX_RXQ_RXBD_NUM, R_AX_RXQ_RXBD_IDX, R_AX_RXQ_RXBD_DESA_L];
const REPORTS: [u32; 3] = [R_AX_RPQ_RXBD_NUM, R_AX_RPQ_RXBD_IDX, R_AX_RPQ_RXBD_DESA_L];
#[rustfmt::skip]
const NEWER_ARRIVES: [u32; 3] = [R_AX_RXQ_RXBD_NUM_V1, R_AX_RXQ_RXBD_IDX_V1, R_AX_RXQ_RXBD_DESA_L_V1];
#[rustfmt::skip]
const NEWER_REPORTS: [u32; 3] = [R_AX_RPQ_RXBD_NUM_V1, R_AX_RPQ_RXBD_IDX_V1, R_AX_RPQ_RXBD_DESA_L_V1];

#[rustfmt::skip]
const SEVEN_ARRIVES: [u32; 3] = [R_BE_RXQ0_RXBD_NUM_V1, R_BE_RXQ0_RXBD_IDX_V1, R_BE_RXQ0_RXBD_DESA_L_V1];
#[rustfmt::skip]
const SEVEN_REPORTS: [u32; 3] = [R_BE_RPQ0_RXBD_NUM_V1, R_BE_RPQ0_RXBD_IDX_V1, R_BE_RPQ0_RXBD_DESA_L_V1];

/// The two rings of what the chip gives: the frames, and what it says of those that it has sent.
fn arrivals(fake: &Fake) -> [[u32; 3]; 2] {
    if fake.is_seven() {
        return [SEVEN_ARRIVES, SEVEN_REPORTS];
    }
    match fake.is_newer() {
        true => [NEWER_ARRIVES, NEWER_REPORTS],
        false => [ARRIVES, REPORTS],
    }
}

impl Board {
    pub fn new(fake: Shared) -> (Self, Rc<RefCell<Extra>>) {
        let extra = Rc::new(RefCell::new(Extra {
            speed: 1,
            ..Extra::default()
        }));
        let board = Self {
            fake,
            memory: vec![0; MEMORY],
            extra: extra.clone(),
            // Its link goes at the first speed, and it may sleep.
            about: HashMap::from([(RTW89_PCIE_PHY_RATE, 1), (RTW89_PCIE_L1_CTRL, 0x2)]),
            parts: HashMap::new(),
            late: None,
        };
        (board, extra)
    }

    fn at(&self, address: u32, size: usize) -> usize {
        let at = address
            .checked_sub(ADDRESS)
            .expect("it is not of this memory") as usize;
        assert!(at + size <= self.memory.len());
        at
    }

    fn bytes(&self, address: u32, size: usize) -> Vec<u8> {
        let at = self.at(address, size);
        self.memory[at..at + size].to_vec()
    }

    /// It does nothing with the rings while it is stopped.
    fn moves(&self, fake: &Fake) -> bool {
        if fake.is_seven() {
            const ALL: u32 = B_BE_TXDMA_EN | B_BE_RXDMA_EN;
            let how = fake.register(R_BE_HAXI_INIT_CFG1);
            return how & ALL == ALL && how & B_BE_STOP_AXI_MST == 0;
        }
        if fake.is_newer() {
            const ALL: u32 = B_AX_TXHCI_EN_V1 | B_AX_RXHCI_EN_V1;
            let how = fake.register(R_AX_HAXI_INIT_CFG1);
            return how & ALL == ALL && how & B_AX_STOP_AXI_MST == 0;
        }
        const ALL: u32 = B_AX_TXHCI_EN | B_AX_RXHCI_EN;
        let is_stopped = fake.register(R_AX_PCIE_DMA_STOP1) & (B_AX_STOP_PCIEIO | B_AX_STOP_WPDMA);
        fake.register(R_AX_PCIE_INIT_CFG1) & ALL == ALL && is_stopped & B_AX_STOP_PCIEIO == 0
    }

    fn work(&mut self) {
        let shared = self.fake.clone();
        let mut fake = shared.borrow_mut();
        if !fake.is_on() || !self.moves(&fake) || self.extra.borrow().holds {
            return;
        }
        let is_newer = fake.is_newer();
        let (stopped, first_bit) = match (fake.is_seven(), is_newer) {
            (true, _) => (fake.register(R_BE_HAXI_DMA_STOP1), 0),
            (_, true) => (fake.register(R_AX_HAXI_DMA_STOP1), 8),
            _ => (fake.register(R_AX_PCIE_DMA_STOP1), 8),
        };
        let (before, before_frame) = (fake.before_order(), fake.before_frame());
        let [arrives, reports] = arrivals(&fake);
        let mut taken = Vec::new();
        for (ring, [count, turn, place]) in rings(&fake) {
            let count = half(&fake, count);
            let turns = fake.register(turn);
            let (host, mut own) = (turns & 0xFFF, turns >> 16 & 0xFFF);
            if own == host {
                continue;
            }
            assert!(host < count);
            let bit = first_bit + ring;
            assert_eq!(stopped & 1 << bit, 0, "that ring is stopped: {ring}");
            while own != host {
                let note = self.bytes(fake.register(place) + own * 8, 8);
                let size = word(&note, 0) as usize;
                assert_eq!(size >> 16, 1 << 14);
                let data = self.bytes(word(&note, 4), size & 0xFFFF);
                if ring == 12 {
                    let (before, order) = data.split_at(before);
                    fake.take_order(before, order);
                } else {
                    let (sent, number) = self.frame(before_frame, ring, &data);
                    assert!(fake.speakers().0, "the antennas are not its own");
                    fake.sent.push(sent);
                    let queue = match ring {
                        8 => 0x12,
                        ring => ring as u32 * 4,
                    };
                    taken.push(number << 16 | queue << 8);
                }
                own = (own + 1) % count;
            }
            fake.set(turn, own << 16 | host);
        }
        if !taken.is_empty() {
            let mut report = Vec::new();
            let start = if fake.is_seven() { 6 } else { 4 };
            for one in [(taken.len() as u32 * 4) | 5 << 24, 0, 0, 0, 0, 0]
                .into_iter()
                .take(start)
            {
                report.extend(one.to_le_bytes());
            }
            report.extend(taken.iter().flat_map(|one| one.to_le_bytes()));
            assert!(self.deliver(&mut fake, reports, &report));
        }
        while let Some(next) = fake.out.pop_front() {
            if !self.deliver(&mut fake, arrives, &next) {
                fake.out.push_front(next);
                break;
            }
        }
    }

    /// What goes before a frame, and the frame, which is in another place.
    fn frame(&self, before: usize, ring: usize, page: &[u8]) -> (Sent, u32) {
        if before > 48 {
            return self.newer_frame(before, ring, page);
        }
        const BEFORE: usize = 48;
        assert_eq!(page.len(), BEFORE + 16);
        let half = |at: usize| u32::from(u16::from_le_bytes([page[at], page[at + 1]]));
        let number = half(BEFORE);
        assert_ne!(number & 1 << 15, 0);
        let size = half(BEFORE + 8) as usize;
        assert_eq!(half(BEFORE + 10), 1 << 15 | 1);
        let words: Vec<u32> = (0..12).map(|at| word(page, at * 4)).collect();
        assert_eq!(words[0] >> 16 & 0xF, ring as u32);
        assert_eq!(words[2] as usize & 0x3FFF, size);
        let frame = self.bytes(word(page, BEFORE + 12), size);
        (Sent { ring, words, frame }, number & 0x7FFF)
    }

    /// The same in the newer one, which has the frame in pieces.
    fn newer_frame(&self, before: usize, ring: usize, page: &[u8]) -> (Sent, u32) {
        const EACH: usize = 6;
        const MOST: usize = 2044;
        let half = |at: usize| u32::from(u16::from_le_bytes([page[at], page[at + 1]]));
        let number = half(before);
        assert_ne!(number & 1 << 15, 0);
        let words: Vec<u32> = (0..before / 4).map(|at| word(page, at * 4)).collect();
        assert_eq!(words[0] >> 16 & 0xF, ring as u32);
        let count = (words[1] >> 26) as usize;
        assert_eq!(page.len(), before + 8 + count * EACH);
        let mut frame = Vec::new();
        for piece in 0..count {
            let at = before + 8 + piece * EACH;
            let size = half(at) as usize & 0x7FF;
            assert!(size <= MOST);
            assert_eq!(half(at) >> 15 == 1, piece + 1 == count);
            frame.extend(self.bytes(word(page, at + 2), size));
        }
        assert_eq!(words[2] as usize & 0x3FFF, frame.len());
        (Sent { ring, words, frame }, number & 0x7FFF)
    }

    /// False if there is no place for it.
    fn deliver(&mut self, fake: &mut Fake, ring: [u32; 3], data: &[u8]) -> bool {
        let count = half(fake, ring[0]);
        let turns = fake.register(ring[1]);
        let (host, own) = (turns & 0xFFF, turns >> 16 & 0xFFF);
        let next = (own + 1) % count;
        // Those of wifi 7 count up to the last one that has been read.
        let end = if fake.is_seven() { own } else { next };
        if end == host || self.late.is_some() {
            return false;
        }
        let note = self.bytes(fake.register(ring[2]) + own * 8, 8);
        let (room, address) = (word(&note, 0) as usize & 0xFFFF, word(&note, 4));
        assert!(data.len() + 4 <= room);
        let at = self.at(address, room);
        let first = (data.len() + 4) as u32 | 1 << 14;
        // And they do not always say that something begins.
        let first = first | if fake.is_seven() { 0 } else { 1 << 15 };
        self.memory[at + 4..at + 4 + data.len()].copy_from_slice(data);
        if self.extra.borrow().is_late {
            self.late = Some((at, first));
        } else {
            self.memory[at..at + 4].copy_from_slice(&first.to_le_bytes());
        }
        fake.set(ring[1], next << 16 | host);
        true
    }

    fn arrive(&mut self) {
        if let Some((at, first)) = self.late.take() {
            self.memory[at..at + 4].copy_from_slice(&first.to_le_bytes());
        }
    }

    fn is_gone(&self) -> bool {
        let mut fake = self.fake.borrow_mut();
        fake.left = fake.left.saturating_sub(1);
        self.extra.borrow().is_gone || fake.left == 0
    }

    fn read_any(&mut self, at: u32, size: usize) -> u32 {
        if self.is_gone() {
            return !0 >> (32 - size * 8);
        }
        let mut fake = self.fake.borrow_mut();
        fake.read(at, size)
    }

    fn write_any(&mut self, at: u32, value: u32, size: usize) {
        if self.is_gone() {
            return;
        }
        // Where the chip is in each ring, only the chip says it.
        let turns = rings(&self.fake.borrow()).map(|(_, ring)| ring[1]);
        let arrivals = arrivals(&self.fake.borrow());
        let is_turn = turns.contains(&at) || arrivals.iter().any(|ring| ring[1] == at);
        assert!(!is_turn || size == 2);
        self.fake.borrow_mut().write(at, value, size);
        self.obey(at & !3);
        self.work();
    }

    fn obey(&mut self, at: u32) {
        let shared = self.fake.clone();
        let mut fake = shared.borrow_mut();
        let value = fake.register(at);
        const ABOUT: u32 = R_AX_DBI_FLAG & !3;
        const PARTS: u32 = R_AX_MDIO_CFG & !3;
        const DATA: u32 = R_AX_MDIO_WDATA & !3;
        if fake.is_seven() {
            match at {
                R_BE_HAXI_INIT_CFG1 => fake.set(at, value & !B_BE_SET_BDRAM_BOUND),
                R_BE_TXBD_RWPTR_CLR1 => {
                    for (_, [_, turn, _]) in rings(&fake) {
                        fake.set(turn, 0);
                    }
                }
                R_BE_RXBD_RWPTR_CLR1_V1 => {
                    for [_, turn, _] in arrivals(&fake) {
                        fake.set(turn, 0);
                    }
                }
                _ => {}
            }
            return;
        }
        match at {
            ABOUT => {
                let place = value & 0xFFC;
                if value & B_AX_DBI_WFLAG != 0 {
                    let which = value >> 12 & 0xF;
                    let new = fake.register(R_AX_DBI_WDATA).to_le_bytes();
                    for lane in (0..4).filter(|lane| which & 1 << lane != 0) {
                        self.about.insert(place + lane, new[lane as usize]);
                    }
                } else if value & B_AX_DBI_RFLAG != 0 {
                    let lanes = [0, 1, 2, 3].map(|lane| self.about.get(&(place + lane)));
                    let word = lanes.map(|byte| byte.copied().unwrap_or(0));
                    fake.set(R_AX_DBI_RDATA, u32::from_le_bytes(word));
                }
                fake.set(at, value & 0xFFFF);
            }
            PARTS => {
                let shift = (R_AX_MDIO_CFG & 3) * 8;
                let how = value >> shift & 0xFFFF;
                let place = (how >> 12 & 3, how & 0x1F);
                const WRITES: u32 = B_AX_MDIO_WFLAG;
                const READS: u32 = B_AX_MDIO_RFLAG;
                if how & WRITES != 0 {
                    let new = fake.register(DATA) >> ((R_AX_MDIO_WDATA & 3) * 8);
                    self.parts.insert(place, new as u16);
                } else if how & READS != 0 {
                    let own = u32::from(self.parts.get(&place).copied().unwrap_or(0xFFFF));
                    let shift = (R_AX_MDIO_RDATA & 3) * 8;
                    let old = fake.register(R_AX_MDIO_RDATA) & !(0xFFFF << shift);
                    fake.set(R_AX_MDIO_RDATA & !3, old | own << shift);
                }
                let value = fake.register(at);
                fake.set(at, value & !((WRITES | READS) << shift));
            }
            R_AX_PCIE_INIT_CFG1 => fake.set(at, value & !B_AX_RST_BDRAM),
            R_AX_TXBD_RWPTR_CLR1 => {
                for (_, [_, turn, _]) in rings(&fake) {
                    fake.set(turn, 0);
                }
            }
            R_AX_RXBD_RWPTR_CLR | R_AX_RXBD_RWPTR_CLR_V1 => {
                for [_, turn, _] in arrivals(&fake) {
                    fake.set(turn, 0);
                }
            }
            _ => {}
        }
    }

    pub fn part(&self, page: u32, at: u32) -> Option<u16> {
        self.parts.get(&(page, at)).copied()
    }
}

fn half(fake: &Fake, at: u32) -> u32 {
    fake.register(at) >> ((at & 3) * 8) & 0xFFFF
}

impl Clock for Board {
    fn now(&self) -> u64 {
        self.fake.borrow().now
    }

    fn rest(&mut self, _waited: u64) {
        self.arrive();
        self.fake.borrow_mut().now += 1;
        self.work();
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.arrive();
        self.fake.borrow_mut().now += milliseconds;
    }
}

impl wifi_card::Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        let turn = arrivals(&self.fake.borrow())[0][1];
        if register == turn && !self.extra.borrow().is_gone {
            self.work();
        }
        self.read_any(register, 4)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.write_any(register, value, 4);
    }

    fn address(&self) -> u32 {
        ADDRESS
    }

    fn word(&mut self, at: usize) -> u32 {
        word(&self.memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.memory[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Slot for Board {
    fn speed(&mut self) -> u8 {
        self.extra.borrow().speed
    }

    fn read_byte(&mut self, register: u32) -> u8 {
        self.read_any(register, 1) as u8
    }

    fn read_half(&mut self, register: u32) -> u16 {
        self.read_any(register, 2) as u16
    }

    fn write_byte(&mut self, register: u32, value: u8) {
        self.write_any(register, value.into(), 1);
    }

    fn write_half(&mut self, register: u32, value: u16) {
        self.write_any(register, value.into(), 2);
    }
}

impl Reach for Pci<Board> {
    fn to(fake: Shared) -> Self {
        Pci::new(Board::new(fake).0)
    }
}

pub fn slot(model: Model) -> (Board, Rc<RefCell<Extra>>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    let (board, extra) = Board::new(fake.clone());
    (board, extra, fake)
}
