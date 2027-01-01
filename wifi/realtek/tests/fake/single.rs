//! What is different in the RTL8723D: its radio is read in another way, the registers that it shares with
//! Bluetooth are somewhere else, and it is this computer that measures it, through each of its two ways
//! out.

use super::{Fake, PROGRAM, older};
use wifi_realtek::Model;

/// What it says that it has measured of each way out: of what is sent, and of what is heard.
pub const SENT: [[u32; 2]; 2] = [[0x104, 0x3F8], [0x0F9, 0x006]];
pub const HEARD: [[u32; 2]; 2] = [[0x101, 0x003], [0x0FE, 0x3FE]];
const RADIO: u16 = 0x824;
const DISTURBANCE: u16 = 0x808;

#[derive(Default)]
pub struct Single {
    /// What its radios have answered to the last thing that they were asked.
    answers: [u32; 2],
    /// How it was told to begin measuring.
    begins: u32,
    /// How many times it has measured what it sends, through the first way.
    pub rounds: usize,
    /// It cannot measure what it hears.
    pub is_deaf: bool,
    /// It hears its own clocks.
    pub is_disturbed: bool,
}

impl Fake {
    pub fn is_single(&self) -> bool {
        self.model == Model::Rtl8723d
    }

    pub fn wake_single(&mut self) {
        self.registers.insert(0xF5, 0);
        self.set(0x828, 1 << 8);
    }

    pub fn read_single(&mut self, register: u16, target: &mut [u8]) {
        let is_parallel = |radio: u16| self.register(0x820 + radio * 8) & 1 << 8 != 0;
        let word = match register {
            0x8A0 | 0x8A4 | 0x8B8 | 0x8BC => {
                let radio = register >> 2 & 1;
                match is_parallel(radio) == (register & 0x10 != 0) {
                    true => self.single.answers[usize::from(radio)],
                    false => 0xF_FFFF,
                }
            }
            0x8B4 => {
                assert_eq!(self.register(0x88C), 0xCCF0_00C0);
                assert_ne!(self.register(DISTURBANCE) & 1 << 22, 0);
                if self.single.is_disturbed { 0x16 } else { 0x15 }
            }
            0x1000..=0x1FFF => panic!("there is no {register:#x}"),
            _ => return,
        };
        let from = usize::from(register & 3);
        target.copy_from_slice(&word.to_le_bytes()[from..][..target.len()]);
    }

    /// Returns whether it is not for the usual registers.
    pub fn write_single(&mut self, register: u16, value: &[u8]) -> bool {
        const ASKS: u32 = 1 << 31;
        if (older::PAGE..older::PAGE * 2).contains(&register) {
            self.load_page(register, value);
            return true;
        }
        let whole = <[u8; 4]>::try_from(value).map_or(0, u32::from_le_bytes);
        if register == RADIO && whole & ASKS != 0 && self.register(RADIO) & ASKS == 0 {
            self.single.answers = [0, 1].map(|radio| {
                let at = match radio {
                    0 => whole,
                    _ => self.register(RADIO + 8),
                };
                let at = (at >> 23) as u8;
                self.radios[radio].get(&at).copied().unwrap_or(0)
            });
        }
        if register == 0xE48 {
            match whole {
                0xF800_0000 => self.measure(),
                begins => self.single.begins = begins,
            }
        }
        false
    }

    pub fn change_single(&mut self, register: u16) {
        const JOINS: u32 = 1 << 16;
        if register == 0x224 && self.register(0x224) & JOINS != 0 {
            assert_eq!(self.byte(0x209), 248);
            self.older.next.insert(247, 255);
            self.set(0x224, self.register(0x224) & !JOINS);
        }
    }

    fn measure(&mut self) {
        const IS_DONE: u32 = 1 << 26;
        const IS_DEAF: u32 = 1 << 27;
        assert_eq!(self.byte(PROGRAM), 0xC6);
        assert_eq!(self.register(0xE28) >> 8, 0x80_8000);
        // Nothing else goes out, and Bluetooth is quiet.
        assert_eq!(self.byte(0x522), 0xFF);
        assert_eq!(self.shared[&0x38] >> 8 & 0xFF, 0xFF);
        assert_ne!(self.register(0x70) & 1 << 26, 0);
        assert_ne!(self.register(0x64) & 1 << 31, 0);
        for at in [0x85C, 0xE6C, 0xE8C, 0xED0, 0xEDC, 0xEE0, 0xEEC] {
            assert_eq!(self.register(at), 0x03C0_0016);
        }
        let side = match self.register(0x948) {
            0x9900_0000 => 0,
            0x9900_0280 => 1,
            other => panic!("{other:#x}"),
        };
        // The other one rests, and the table of this one is closed.
        assert_eq!(self.radios[1 - side][&0x00], 0x1_0000);
        let inside = |at: u8| self.radios[0].get(&at).copied().unwrap_or(0);
        assert_eq!(inside([0xEF, 0xEE][side]) & !0x10, 0);
        assert_eq!(inside(0x01), [0xE0D, 0xE6D][side]);
        assert_eq!(inside(0x02), [0x60D, 0x66D][side]);
        assert_ne!(inside([0xDF, 0xDE][side]) & 1 << 11, 0);
        let row = [0x33, 0x3E, 0x3F].map(inside);
        let begins = self.single.begins;
        let [x, y] = SENT[side];
        match self.register(0xE4C) {
            0x0046_2911 => {
                assert_eq!(row, [4, 0x5D, 0xB_FFE0]);
                assert_eq!(begins, [0xFA00_0000, 0xF900_0000][side]);
                assert_eq!(self.register(0xE38), [0x8214_019F, 0x8214_018A][side]);
                self.single.rounds += 1 - side;
                self.say_sent(side);
            }
            0x0046_A911 => {
                assert_eq!((row, begins), ([6, 0x5F, 0xA_7FFB], 0xF900_0000));
                self.say_sent(side);
            }
            0x0046_A8D1 => {
                assert_eq!((row, begins), ([7, 0x5F, 0xB_3FDB], 0xF900_0000));
                assert_eq!(self.register(0xE40), 0x8000_7C00 | x << 16 | y);
                let [x, y] = HEARD[side];
                let fails = if self.single.is_deaf { IS_DEAF } else { 0 };
                self.set(0xEA4, x << 16);
                self.set(0xEAC, y << 16 | IS_DONE | fails);
            }
            other => panic!("{other:#x}"),
        }
    }

    fn say_sent(&mut self, side: usize) {
        self.set(0xE94, SENT[side][0] << 16);
        self.set(0xE9C, SENT[side][1] << 16);
        self.set(0xEAC, 1 << 26);
    }
}
