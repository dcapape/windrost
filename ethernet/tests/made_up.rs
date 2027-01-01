//! Made-up cards, with the registers and the rings as the real ones have them.

use ethernet::{Card, MEMORY, Slot, intel, realtek};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Above the first four gigabytes, so as to see whether both halves are used.
const ADDRESS: u64 = 0x2_3456_7000;
const MAC: [u8; 6] = [0x00, 0x1B, 0x21, 0x0A, 0x0B, 0x0C];

#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// Of Intel, with the old rings or with the new ones.
    Old,
    New,
    /// Of Realtek, of a gigabit or faster.
    Gigabit,
    Fast,
}

struct Chip {
    style: Style,
    version: u32,
    registers: Vec<u8>,
    memory: Vec<u8>,
    /// Those that are reached through another register.
    inside: BTreeMap<u32, u16>,
    receive_next: usize,
    transmit_next: usize,
    sent: Vec<Vec<u8>>,
    resets: usize,
}

#[derive(Clone)]
struct Board(Rc<RefCell<Chip>>);

impl Chip {
    fn get(&self, at: u32) -> u32 {
        let at = at as usize;
        u32::from_le_bytes(self.registers[at..at + 4].try_into().unwrap())
    }

    fn set(&mut self, at: u32, value: u32) {
        self.registers[at as usize..at as usize + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Four bytes of the memory, where the card sees them.
    fn word(&self, address: u64) -> u32 {
        let at = address.checked_sub(ADDRESS).expect("before the memory") as usize;
        u32::from_le_bytes(self.memory[at..at + 4].try_into().unwrap())
    }

    fn set_word(&mut self, address: u64, value: u32) {
        let at = (address - ADDRESS) as usize;
        self.memory[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn long(&self, address: u64) -> u64 {
        u64::from(self.word(address)) | u64::from(self.word(address + 4)) << 32
    }

    fn ring(&self, register: u32) -> u64 {
        u64::from(self.get(register)) | u64::from(self.get(register + 4)) << 32
    }

    fn is_intel(&self) -> bool {
        matches!(self.style, Style::Old | Style::New)
    }

    /// Where why it interrupts is.
    fn cause(&self) -> u32 {
        match self.style {
            Style::Old => 0xC0,
            // Only those of 2.5 gigabits, which say so, have moved it.
            Style::New if self.version == 0 => 0xC0,
            Style::New => 0x1500,
            Style::Gigabit => 0x3E,
            Style::Fast => 0x3C,
        }
    }

    fn piece(&self, address: u64, length: usize) -> Vec<u8> {
        let at = (address - ADDRESS) as usize;
        self.memory[at..at + length].to_vec()
    }

    fn transmit(&mut self) {
        if self.is_intel() {
            let (ring, count) = (self.ring(0x3800), self.get(0x3808) as usize / 16);
            while self.transmit_next != self.get(0x3818) as usize {
                let entry = ring + self.transmit_next as u64 * 16;
                let order = self.word(entry + 8);
                assert_eq!(order >> 24 & 0b1011, 0b1011);
                let length = (order & 0xFFFF) as usize;
                if self.style == Style::New {
                    assert_eq!(order >> 20 & 0x23F, 0x203 | order >> 20 & 0x3C);
                    assert_eq!(self.word(entry + 12) >> 14, length as u32);
                }
                let frame = self.piece(self.long(entry), length);
                self.sent.push(frame);
                self.set_word(entry + 12, 1);
                self.transmit_next = (self.transmit_next + 1) % count;
            }
        } else {
            let ring = self.ring(0x20);
            loop {
                let entry = ring + self.transmit_next as u64 * 16;
                let order = self.word(entry);
                if order >> 31 == 0 {
                    break;
                }
                assert_eq!(order >> 28 & 0b11, 0b11);
                let frame = self.piece(self.long(entry + 8), (order & 0xFFFF) as usize);
                self.sent.push(frame);
                self.set_word(entry, order & 0x7FFF_FFFF);
                let is_last = order >> 30 & 1 != 0;
                self.transmit_next = if is_last { 0 } else { self.transmit_next + 1 };
            }
        }
    }

    /// Something arrives by the cable. Returns whether it has come in.
    fn arrive(&mut self, frame: &[u8], is_right: bool) -> bool {
        if self.is_intel() {
            let (ring, count) = (self.ring(0x2800), self.get(0x2808) as usize / 16);
            let is_on = self.style == Style::Old || self.get(0x2828) >> 25 & 1 != 0;
            let is_full = self.receive_next == self.get(0x2818) as usize;
            if self.get(0x100) & 2 == 0 || !is_on || is_full {
                return false;
            }
            let entry = ring + self.receive_next as u64 * 16;
            self.put(self.long(entry), frame);
            let length = frame.len() as u32;
            if self.style == Style::New {
                self.set_word(entry + 8, 0b11 | (!is_right as u32) << 31);
                self.set_word(entry + 12, length);
            } else {
                self.set_word(entry + 8, length);
                self.set_word(entry + 12, 0b11 | (!is_right as u32) << 8);
            }
            self.receive_next = (self.receive_next + 1) % count;
            self.interrupt(1 << 7);
        } else {
            let entry = self.ring(0xE4) + self.receive_next as u64 * 16;
            let order = self.word(entry);
            let accepts = self.get(0x44) & 0b1110 == 0b1110 && self.get(8) == u32::MAX;
            let is_open = self.get(0xF0) >> 19 & 1 == 0;
            let is_on = self.registers[0x37] & 0b1000 != 0;
            if order >> 31 == 0 || !accepts || !is_open || !is_on {
                return false;
            }
            assert!(frame.len() + 4 <= (order & 0x3FFF) as usize);
            self.put(self.long(entry + 8), frame);
            let state = 0b11 << 28 | (!is_right as u32) << 21 | (frame.len() as u32 + 4);
            self.set_word(entry, order & 1 << 30 | state);
            let is_last = order >> 30 & 1 != 0;
            self.receive_next = if is_last { 0 } else { self.receive_next + 1 };
            self.interrupt(1);
        }
        true
    }

    fn put(&mut self, address: u64, data: &[u8]) {
        let at = (address - ADDRESS) as usize;
        self.memory[at..at + data.len()].copy_from_slice(data);
    }

    fn interrupt(&mut self, why: u32) {
        let at = self.cause();
        self.set(at, self.get(at) | why);
    }

    fn read(&mut self, at: u32) -> u32 {
        match (self.is_intel(), at) {
            (false, 0x40) => self.get(at) & !0x7CF0_0000 | self.version,
            (false, 0xB0) => self
                .inside
                .get(&(self.get(at) >> 15))
                .copied()
                .unwrap_or(0)
                .into(),
            (false, 0xB8) if self.get(at) != 0 => {
                let value = match self.get(at) >> 15 {
                    // Turned on.
                    0xA420 => 3,
                    other => self.inside.get(&other).copied().unwrap_or(0),
                };
                1 << 31 | u32::from(value)
            }
            _ => self.get(at),
        }
    }

    fn write(&mut self, at: u32, value: u32) {
        if at == self.cause() {
            return self.set(at, self.get(at) & !value);
        }
        if self.is_intel() {
            return match at {
                0x0000 => {
                    let is_reset = value & (1 << 26 | 1 << 29) != 0;
                    self.resets += is_reset as usize;
                    self.set(0, value & !(1 << 26 | 1 << 29));
                    // The link, and the memory that it is still waiting for.
                    self.set(8, (value >> 6 & 1) << 1);
                }
                0x0020 => {
                    let (number, is_write) = (value >> 16 & 0x1F, value >> 26 & 1 != 0);
                    if is_write {
                        self.inside.insert(number, value as u16);
                    }
                    let now = self.inside.get(&number).copied().unwrap_or(0);
                    self.set(at, 1 << 28 | u32::from(now));
                }
                0x3818 => {
                    self.set(at, value);
                    if self.get(0x400) & 2 != 0 {
                        self.transmit();
                    }
                }
                _ => self.set(at, value),
            };
        }
        match at {
            // It has nothing else to do.
            0x60 => {
                self.inside.insert(value >> 16 & 0x1F, value as u16);
                self.set(at, value & !(1 << 31));
            }
            0xB0 | 0xB8 if value >> 31 != 0 => {
                self.inside.insert(value << 1 >> 16 & !1, value as u16);
                self.set(at, 0);
            }
            _ => self.set(at, value),
        }
    }
}

impl Slot for Board {
    fn read_byte(&self, register: u32) -> u8 {
        let chip = self.0.borrow();
        match register {
            // Empty queues, and the cable plugged in.
            0xD3 => chip.registers[0xD3] | 0x30,
            0x6C => 0x12,
            _ => chip.registers[register as usize],
        }
    }

    fn read_half(&self, register: u32) -> u16 {
        match register {
            0xD2 => 0x0200,
            0xE2 => 0x0103,
            _ => {
                let chip = self.0.borrow();
                let at = register as usize;
                u16::from_le_bytes([chip.registers[at], chip.registers[at + 1]])
            }
        }
    }

    fn read(&self, register: u32) -> u32 {
        self.0.borrow_mut().read(register)
    }

    fn write_byte(&self, register: u32, value: u8) {
        let mut chip = self.0.borrow_mut();
        let is_reset = register == 0x37 && value & 1 << 4 != 0;
        chip.resets += is_reset as usize;
        chip.registers[register as usize] = if is_reset { 0 } else { value };
        if chip.style == Style::Gigabit && register == 0x38 {
            assert_eq!(value, 0x40);
            chip.transmit();
        }
    }

    fn write_half(&self, register: u32, value: u16) {
        let mut chip = self.0.borrow_mut();
        let at = register as usize;
        let value = match register == chip.cause() {
            true => u16::from_le_bytes([chip.registers[at], chip.registers[at + 1]]) & !value,
            false => value,
        };
        chip.registers[at..at + 2].copy_from_slice(&value.to_le_bytes());
        if chip.style == Style::Fast && register == 0x90 {
            chip.transmit();
        }
    }

    fn write(&self, register: u32, value: u32) {
        self.0.borrow_mut().write(register, value);
    }

    fn config(&self, _: u8) -> u32 {
        0
    }

    fn pause(&self, _: u64) {}

    fn address(&self) -> u64 {
        ADDRESS
    }

    fn word(&self, at: usize) -> u32 {
        self.0.borrow().word(ADDRESS + at as u64)
    }

    fn set_word(&self, at: usize, value: u32) {
        self.0.borrow_mut().set_word(ADDRESS + at as u64, value);
    }

    fn load(&self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.0.borrow().memory[at..at + target.len()]);
    }

    fn store(&self, at: usize, data: &[u8]) {
        self.0.borrow_mut().memory[at..at + data.len()].copy_from_slice(data);
    }
}

fn board(style: Style, version: u32) -> Board {
    let mut registers = vec![0; 128 * 1024];
    let places: &[usize] = match style {
        Style::Old | Style::New => &[0x5400],
        Style::Gigabit => &[0],
        Style::Fast => &[0, 0x19E0],
    };
    for &at in places {
        registers[at..at + 6].copy_from_slice(&MAC);
    }
    Board(Rc::new(RefCell::new(Chip {
        style,
        version,
        registers,
        memory: vec![0; MEMORY],
        inside: BTreeMap::new(),
        receive_next: 0,
        transmit_next: 0,
        sent: Vec::new(),
        resets: 0,
    })))
}

/// What is asked of any of them.
fn try_out(board: &Board, card: &mut dyn Card, attend: &dyn Fn() -> bool) {
    assert_eq!(card.mac(), MAC);
    assert!(card.is_up());
    assert!(board.0.borrow().resets > 0);
    assert!(!attend());
    let mut target = Vec::new();
    assert!(!card.receive(&mut target));
    // Several turns of the rings, with lengths that change.
    for turn in 0..700usize {
        let frame: Vec<u8> = (0..14 + turn * 7 % 1500)
            .map(|at| (at + turn) as u8)
            .collect();
        assert!(card.send(&frame));
        let sent = board.0.borrow_mut().sent.pop().expect("nothing was sent");
        assert_eq!(sent.len(), frame.len().max(60));
        assert_eq!(sent[..frame.len()], frame);
        assert!(sent[frame.len()..].iter().all(|&byte| byte == 0));
        // One that is wrong is not noticed.
        assert!(board.0.borrow_mut().arrive(&[7; 99], turn % 3 != 0));
        assert!(board.0.borrow_mut().arrive(&frame, true));
        assert!(attend() && !attend());
        if turn % 3 != 0 {
            assert!(card.receive(&mut target));
            assert_eq!(target, [7; 99]);
        }
        assert!(card.receive(&mut target));
        assert_eq!(target, frame);
        assert!(!card.receive(&mut target));
        card.rearm();
    }
    // Without anyone collecting it, it stops coming in, and then it goes on.
    let mut count = 0;
    while board.0.borrow_mut().arrive(&[count as u8; 64], true) {
        count += 1;
    }
    assert!((255..=256).contains(&count));
    for index in 0..count {
        assert!(card.receive(&mut target));
        assert_eq!(target, [index as u8; 64]);
    }
    assert!(board.0.borrow_mut().arrive(&[9; 64], true) && card.receive(&mut target));
    assert!(!card.send(&[0; 4000]));
    card.stop();
    assert!(!board.0.borrow_mut().arrive(&[1; 64], true));
}

#[test]
fn intel_cards() {
    for (product, style) in [
        (0x100E, Style::Old),
        (0x10D3, Style::Old),
        (0x1502, Style::Old),
        (0x15A1, Style::Old),
        (0x1570, Style::Old),
        (0x15BC, Style::Old),
        (0x1539, Style::New),
        (0x15F3, Style::New),
        (0x125C, Style::New),
    ] {
        let family = intel::find(0x8086, product).expect("it is not known");
        let board = board(style, (family == intel::Family::Fast) as u32);
        // As another system leaves it: with the part of the cable off.
        board.0.borrow_mut().inside.insert(0, 1 << 11 | 1 << 8);
        let mut card = intel::Intel::start(board.clone(), family).expect("it does not start");
        let control = board.0.borrow().inside[&0];
        let is_classic = family == intel::Family::Classic;
        assert_eq!(control & 1 << 11 != 0, is_classic, "{product:x}");
        try_out(&board, &mut card, &|| intel::attend(&board, family));
    }
    assert_eq!(intel::find(0x8086, 0x1234), None);
    assert_eq!(intel::find(0x10EC, 0x100E), None);
}

#[test]
fn realtek_cards() {
    for (product, style, version) in [
        (0x8169, Style::Gigabit, 0x1000_0000),
        (0x8168, Style::Gigabit, 0x3800_0000),
        (0x8168, Style::Gigabit, 0x2C80_0000),
        (0x8168, Style::Gigabit, 0x5400_0000),
        (0x8136, Style::Gigabit, 0x4480_0000),
        (0x8125, Style::Fast, 0x6090_0000),
        (0x8125, Style::Fast, 0x6410_0000),
        (0x8125, Style::Fast, 0x6880_0000),
        (0x8126, Style::Fast, 0x64A0_0000),
    ] {
        assert!(realtek::is_one(0x10EC, product));
        let board = board(style, version);
        // What arrives is stopped until the card is ready.
        board.0.borrow_mut().set(0xF0, 1 << 19);
        if matches!(
            version,
            0x1000_0000 | 0x3800_0000 | 0x2C80_0000 | 0x4480_0000
        ) {
            board.0.borrow_mut().set(0xF0, 0);
        }
        let card = realtek::Realtek::start(board.clone(), product);
        let mut card = card.unwrap_or_else(|| panic!("{version:x} does not start"));
        // It has been asked to agree on a speed, and a slow one does not offer a gigabit.
        let inside = board.0.borrow().inside.clone();
        let (control, gigabit) = match style {
            Style::Fast => (0xA400, 0xA412),
            _ => (0, 9),
        };
        assert_eq!(inside[&control] & 0x1200, 0x1200);
        assert_eq!(inside.contains_key(&gigabit), product != 0x8136);
        let how = card.how();
        try_out(&board, &mut card, &|| realtek::attend(&board, how));
    }
}

/// One that is not known is left alone, and so is one that has no address.
#[test]
fn strange_cards() {
    let unknown = board(Style::Gigabit, 0x7000_0000);
    assert!(realtek::Realtek::start(unknown.clone(), 0x8168).is_none());
    assert_eq!(unknown.0.borrow().resets, 0);
    let empty = board(Style::Old, 0);
    empty.0.borrow_mut().set(0x5400, 0);
    empty.0.borrow_mut().set(0x5404, 0);
    let family = intel::find(0x8086, 0x100E).unwrap();
    assert!(intel::Intel::start(empty, family).is_none());
    assert!(!realtek::is_one(0x10EC, 0x8139) && !realtek::is_one(0x8086, 0x8168));
}
