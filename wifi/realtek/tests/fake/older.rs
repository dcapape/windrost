//! What is different in the older ones: their program is given in pages, their memory is joined page by
//! page, the radio is read in another way, and it is this computer that measures it.

use super::{Fake, PROGRAM};
use std::collections::HashMap;
use wifi_realtek::Model;

pub const PAGE: u16 = 0x1000;
/// Which part of the registers of the radio is seen.
const VIEW: u16 = 0x82C;
/// What it says that it has measured: of what is sent, and of what is heard.
pub const SENT: [u32; 2] = [0x210, 0x7F5];
pub const HEARD: [u32; 2] = [0x1F8, 0x00A];

#[derive(Default)]
pub struct Older {
    program: Vec<u8>,
    /// The other registers that there are in the same place.
    other: HashMap<u16, u8>,
    /// Which page goes after each one.
    pub next: HashMap<u8, u8>,
    pub measured: usize,
    begun: usize,
    /// It cannot measure what is heard.
    pub is_deaf: bool,
}

impl Older {
    pub fn other(&self, register: u16) -> u32 {
        let byte = |at| self.other.get(&(register + at)).copied().unwrap_or(0);
        u32::from_le_bytes([0, 1, 2, 3].map(byte))
    }
}

impl Fake {
    pub fn is_older(&self) -> bool {
        matches!(self.model, Model::Rtl8812a | Model::Rtl8821a)
    }

    /// Those whose program is given in pages.
    pub fn is_small(&self) -> bool {
        self.is_older() || self.is_single()
    }

    pub fn has_one_radio(&self) -> bool {
        matches!(
            self.model,
            Model::Rtl8821c | Model::Rtl8821a | Model::Rtl8723d
        )
    }

    pub fn wake_older(&mut self) {
        self.registers.insert(0xF5, 0);
        self.registers.insert(0x41A, 0x30);
        // In parallel, and the other way.
        self.set(0xC00, 1 << 2);
        self.older = Older {
            measured: self.older.measured,
            is_deaf: self.older.is_deaf,
            ..Default::default()
        };
    }

    /// The other registers are the ones that are being used.
    fn sees_other(&self, register: u16) -> bool {
        self.byte(VIEW + 3) & 1 << 7 != 0 && matches!(register, 0xC00..=0xCFF | 0xE00..=0xEFF)
    }

    pub fn write_page(&mut self, register: u16, data: &[u8]) {
        let most = if self.is_single() { 254 } else { 196 };
        assert!([most, 8, 1].contains(&data.len()));
        self.load_page(register, data);
    }

    pub fn load_page(&mut self, register: u16, data: &[u8]) {
        assert!(self.is_on);
        assert_eq!(self.byte(PROGRAM) & 1, 1, "it does not load anything");
        let which = usize::from(self.byte(PROGRAM + 2) & 0b111);
        let at = which * 0x1000 + usize::from(register - PAGE);
        assert_eq!(at, self.older.program.len(), "a hole");
        assert!(usize::from(register - PAGE) + data.len() <= 0x1000);
        self.older.program.extend(data);
    }

    pub fn read_older(&mut self, register: u16, target: &mut [u8]) {
        const SUM: u8 = 1 << 2;
        let word = match register {
            _ if self.is_older() && self.sees_other(register) => self.older.other(register & !3),
            PROGRAM => {
                let has_any = !self.older.program.is_empty() || !self.parts.is_empty();
                if has_any && self.is_wrong == 0 {
                    let state = self.byte(PROGRAM) | SUM;
                    self.registers.insert(PROGRAM, state);
                }
                self.register(PROGRAM)
            }
            0xD00.. if !self.is_older() => return,
            0xD00 | 0xD40 => self.found(register == 0xD40),
            0xD04 | 0xD08 | 0xD44 | 0xD48 => {
                let radio = usize::from(register >> 6 & 1);
                let at = self.byte(0x8B0);
                assert!(!self.sees_other(0xC00));
                let is_third = self.register(0xF0) >> 12 & 0xF == 1;
                if self.model == Model::Rtl8812a && !is_third && at != 0 {
                    assert_eq!(self.byte(0x838) & 1 << 3, 1 << 3);
                }
                let is_parallel = self.byte([0xC00, 0xE00][radio]) & 1 << 2 != 0;
                match is_parallel == (register & 0xF == 4) {
                    true => self.radios[radio].get(&at).copied().unwrap_or(0),
                    false => 0xF_FFFF,
                }
            }
            0x33 => {
                assert_eq!(self.byte(0xCF), 0x69, "nobody may read what it has written");
                return;
            }
            _ => return,
        };
        let from = usize::from(register & 3);
        target.copy_from_slice(&word.to_le_bytes()[from..][..target.len()]);
    }

    /// Returns whether it is not for the usual registers.
    pub fn write_older(&mut self, register: u16, value: &[u8]) -> bool {
        if self.sees_other(register) {
            if register == 0xC90 || register == 0xE90 {
                assert!(value.len() == 4 && value[3] == 0, "it is not the radio");
            }
            for (at, byte) in (register..).zip(value) {
                self.older.other.insert(at, *byte);
            }
            return true;
        }
        if register == 0x980 && value == 0xF800_0000_u32.to_le_bytes() {
            assert_eq!(self.register(0x980), 0xFA00_0000);
            self.older.begun += 1;
        }
        if register == 0x522 && value == [0x3F] {
            self.older.measured += 1;
        }
        false
    }

    fn found(&self, is_second: bool) -> u32 {
        const IS_READY: u32 = 1 << 10;
        const HAS_FAILED: u32 = 1 << 11;
        assert!(self.older.begun > 0);
        let which = self.older.other(if is_second { 0xEB8 } else { 0xCB8 }) >> 24;
        let value = match which {
            0 => 0,
            2 => SENT[0],
            4 => SENT[1],
            6 => HEARD[0],
            8 => HEARD[1],
            other => panic!("{other}"),
        };
        let fails = if self.older.is_deaf { HAS_FAILED } else { 0 };
        value << 16 | IS_READY | fails
    }

    pub fn change_older(&mut self, register: u16) {
        const JOINS: u16 = 0x1E0;
        const THINKS: u8 = 1 << 2;
        const LOADS: u8 = 1 << 0;
        const READY: u8 = 1 << 1;
        const SUM: u8 = 1 << 2;
        if self.is_older() && register == JOINS {
            let order = self.register(JOINS);
            assert_eq!(order >> 30, 1);
            self.older.next.insert((order >> 8) as u8, order as u8);
            self.set(JOINS, order & 0xFFFF);
        }
        if register == PROGRAM {
            // Writing it takes it away, until everything is added up again.
            let state = self.byte(PROGRAM) & !SUM;
            self.registers.insert(PROGRAM, state);
        }
        if register == 0x1CC {
            self.registers.insert(0x1CC, 0);
        }
        let state = self.byte(PROGRAM);
        if register == PROGRAM && state & LOADS == 0 && !self.older.program.is_empty() {
            if self.is_wrong > 0 {
                self.is_wrong -= 1;
                self.older.program.clear();
            } else {
                self.parts = vec![(0, std::mem::take(&mut self.older.program))];
            }
        }
        // It begins when it is let think again.
        if register == 0x03 && self.byte(0x03) & THINKS != 0 && state & (READY | LOADS) == READY {
            assert!(!self.parts.is_empty(), "it has not arrived well");
            assert_eq!(self.byte(0x1D) & 1, 1);
            self.registers.insert(PROGRAM, READY | SUM | 0xC0);
            self.say_abilities();
        }
    }
}

/// Its file, and what there is of it in the chip.
pub fn file(model: Model) -> (Vec<u8>, Vec<(u32, Vec<u8>)>) {
    let program: Vec<u8> = (0..9013_u32).map(|at| (at * 7 / 8) as u8).collect();
    let mut file = vec![0; 32];
    let kind = match model {
        Model::Rtl8812a => 0x9501_u16,
        Model::Rtl8723d => 0x23D1,
        _ => 0x2101,
    };
    file[..2].copy_from_slice(&kind.to_le_bytes());
    file[0x0C..0x0E].copy_from_slice(&(program.len() as u16).to_le_bytes());
    file.extend(&program);
    (file, vec![(0, program)])
}
