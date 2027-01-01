//! What the RTL8814A has that the others do not: four radios, whose powers are all written in the same
//! register, and a part that measures them when it is asked to.

use super::{Fake, Model, word};
use std::collections::HashMap;

/// Where the numbers of each radio are read and written.
pub const READ: [u16; 4] = [0x2800, 0x2C00, 0x3800, 0x3C00];
pub const WRITTEN: [u16; 4] = [0xC90, 0xE90, 0x1890, 0x1A90];
const MEASURES: u16 = 0x1B00;
/// What the measurement of what is sent finds in each radio, without the radio.
pub const SENT: u32 = 0x0123_4500;
/// What it says of the leak: with this, both halves are 3.
pub const LEAK: u32 = 8 << 17 | 8 << 1;

#[derive(Default)]
pub struct Four {
    /// With how much power each radio sends each speed.
    pub powers: HashMap<(u8, u8), u8>,
    /// What it has been asked to measure, by radio.
    pub shots: Vec<(u32, u32)>,
    /// What corrects what each radio sends.
    pub corrections: HashMap<u8, u32>,
    /// No measurement comes out right, or none of them ends.
    pub is_wrong: bool,
    pub is_stuck: bool,
}

impl Fake {
    pub fn has_four(&self) -> bool {
        self.model == Model::Rtl8814a
    }

    pub fn wake_four(&mut self) {
        for at in [0x1850, 0x1A50] {
            self.registers.insert(at, 0x20);
        }
    }

    /// What it does not have.
    fn check_four(register: u16) {
        assert!(
            !matches!(register, 0x1700..=0x17FF | 0xF5 | 0x4E0 | 0xAA),
            "{register:#x} is not there"
        );
    }

    pub fn read_four(&self, register: u16, target: &mut [u8]) {
        Self::check_four(register);
        let value = match register {
            0x1A0 => panic!("it does not say it"),
            0x33 => {
                assert_eq!(self.byte(0xCF), 0x69, "nobody may read what it has written");
                return;
            }
            0x1B38 => SENT | u32::from(self.byte(MEASURES) >> 1 & 0b11),
            0x1BFC => {
                assert_eq!(self.register(0x1BD4), 0x3F_0001);
                LEAK
            }
            _ => return,
        };
        target.copy_from_slice(&value.to_le_bytes());
    }

    pub fn write_four(&mut self, register: u16, value: &[u8]) {
        Self::check_four(register);
        match register {
            0x1998 => {
                let order = word(value, 0);
                assert_eq!(order & 0xC0FF_FC80, 0x0080_1000);
                let which = ((order >> 8 & 0b11) as u8, order as u8);
                self.four.powers.insert(which, (order >> 24) as u8);
            }
            0x1B38 => {
                let radio = self.byte(MEASURES) >> 1 & 0b11;
                self.four.corrections.insert(radio, word(value, 0));
            }
            MEASURES if value[0] & 1 != 0 => self.measure_four(word(value, 0)),
            _ => {}
        }
    }

    fn measure_four(&mut self, order: u32) {
        assert_eq!(order >> 12, 0xF8000);
        assert_eq!(self.byte(0x522), 0x3F, "something could go out");
        assert_eq!(self.byte(0x808), 0, "it is still listening");
        assert_eq!(self.byte(0x550) & 1 << 3, 0);
        for at in [0xC60, 0xE60, 0x1860, 0x1A60] {
            assert_eq!(self.register(at), 0x0E80_8003);
        }
        let which = order >> 8 & 0xF;
        let radios = order >> 4 & 0xF;
        if radios == 0xF {
            // Only which band it is.
            let is_five = self.byte(0x454) & 1 << 7 != 0;
            assert_eq!(which, if is_five { 0xF } else { 0xE });
        } else {
            let radio = self.register(0x9A4) >> 20 & 0b11;
            assert_eq!(radios, 1 << radio);
            self.four.shots.push((radio, which));
            let failed = if self.four.is_wrong { 1 << 26 } else { 0 };
            self.set(0x1B08, failed);
            if self.four.is_stuck {
                return;
            }
        }
        self.registers.insert(MEASURES, order as u8 & !1);
    }
}
