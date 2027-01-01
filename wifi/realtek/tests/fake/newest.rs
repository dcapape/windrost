//! What the RTL8822C has that the others do not: registers of its radios that are read and written as
//! they are, and parts of it that have to be measured before they are used.

use super::{Fake, word};
use std::collections::HashMap;

/// What its converters hear and say when there is nothing.
pub const HEARS: [[i32; 2]; 2] = [[30, -12], [-25, 40]];
pub const SAYS: [[i32; 2]; 2] = [[-20, 33], [15, -8]];
const BASES: [u16; 2] = [0x1800, 0x4100];
const RADIOS: [u16; 2] = [0x3C00, 0x4C00];
const READ: [u16; 2] = [0x2800, 0x4500];
/// What the tables of a made-up chip leave for each step of its amplifiers.
pub const STEP: u32 = 0x135;

#[derive(Default)]
pub struct Newest {
    /// Of which of the two radios the converters are being measured.
    radio: usize,
    /// What each step of the amplifiers has been told, by radio and place.
    pub steps: HashMap<(usize, u32), u32>,
    /// Which numbers of the curve have been asked for.
    pub shots: Vec<u32>,
}

/// What was measured when it was made, which goes apart.
pub fn write_trims(fuse: &mut [u8]) {
    (fuse[0x1EF], fuse[0x1B0]) = (0b0101, 0b1100);
    (fuse[0x1D4], fuse[0x1EC], fuse[0x1DB]) = (0x53, 0x07, 0x11);
    (fuse[0x1D6], fuse[0x1D5], fuse[0x1D8], fuse[0x1D7]) = (0xF4, 0xF5, 0xF6, 0xF7);
}

impl Fake {
    pub fn wake_newest(&mut self) {
        for radio in &mut self.radios {
            radio.insert(0x5F, STEP);
        }
    }

    /// With what each half of what goes out is being corrected.
    pub fn told(&self, radio: usize) -> [u32; 2] {
        [0xBC, 0xD8].map(|at| {
            let base = BASES[radio] + at;
            self.register(base) >> 28 | (self.register(base + 4) & 0xF) << 4
        })
    }

    fn sample(&self) -> u32 {
        const IS_SAYING: u32 = 0x02D5_08C5;
        let radio = self.newest.radio;
        let base = BASES[radio];
        let added = self.register(base + 0x68);
        let signed = |ten: u32| ((ten & 0x3FF) << 22) as i32 >> 22;
        let mut halves = [signed(added), signed(added >> 10)];
        for (half, own) in halves.iter_mut().zip(HEARS[radio]) {
            *half += own;
        }
        if self.register(base + 0x10) == IS_SAYING {
            let told = self.told(radio);
            for ((half, own), told) in halves.iter_mut().zip(SAYS[radio]).zip(told) {
                *half += own + (told as i32 - 0x80) * 5 / 12;
            }
        }
        (halves[0] as u32 & 0x3FF) << 12 | halves[1] as u32 & 0x3FF
    }

    /// What the part that measures the curve answers, by what it is asked for.
    fn measured(&self) -> u32 {
        let how = self.register(0x1BD4);
        let radio = usize::from(self.byte(0x1B00) >> 1 & 1);
        match how & 0x3F_0000 {
            0 => 1 << 31 | 0x400 << 16 | 50,
            // What it hears of itself is stronger with each step.
            0x6_0000 if how & 1 != 0 => {
                let step = self.radios[radio].get(&0x56).copied().unwrap_or(0) & 0x1F;
                (3000 + step * 700) * 0x1_0001
            }
            0x4_0000 => {
                let which = how >> 24;
                (0x100 + which) << 16 | (0x20 + which)
            }
            // A half less in the first step, and one more in the fourth.
            0x32_0000 if self.register(0x1B9C) >> 8 & 0xF == 3 => 0x0000_100F,
            _ => 0,
        }
    }

    pub fn read_newest(&mut self, register: u16, target: &mut [u8]) {
        let value = match register {
            0x2DBC => self.sample(),
            0x1BFC => self.measured(),
            _ if let Some(radio) = READ
                .iter()
                .position(|&at| (at..at + 0x54).contains(&register)) =>
            {
                let told = self.told(radio);
                match register - READ[radio] {
                    0x08 | 0x34 => 0xFFFF << 7,
                    0x24 => told[0] << 19,
                    0x50 => told[1] << 19,
                    _ => 0,
                }
            }
            _ => {
                let Some((radio, at)) = place(register) else {
                    return;
                };
                self.radios[radio].get(&at).copied().unwrap_or(0)
            }
        };
        assert_eq!(target.len(), 4);
        target.copy_from_slice(&value.to_le_bytes());
    }

    pub fn write_newest(&mut self, register: u16, value: &[u8]) {
        if let Some((radio, at)) = place(register) {
            assert_eq!(value.len(), 4);
            assert_ne!(at, 0, "that one does not go this way");
            let value = word(value, 0);
            assert_eq!(value >> 20, 0);
            self.change_radio(radio, at, value);
            if at == 0x3F && self.radios[radio].get(&0xEE) == Some(&0x1_0000) {
                let place = self.radios[radio][&0x33];
                self.newest.steps.insert((radio, place), value);
            }
        }
        if let Some(radio) = BASES.iter().position(|base| base + 0x10 == register) {
            self.newest.radio = radio;
        }
        match register {
            // It is asked for something when it is told it for the second time.
            0x1B00 if value.len() == 4 && word(value, 0) & 1 != 0 && word(value, 0) > 0xFF => {
                self.newest.shots.push(word(value, 0) >> 8);
                self.registers.insert(0x2D9C, 0x55);
            }
            0x1B10 => {
                self.registers.insert(0x2D9C, 0);
            }
            _ => {}
        }
    }
}

/// Of which radio a register is, and where it goes in it.
fn place(register: u16) -> Option<(usize, u8)> {
    let radio = RADIOS
        .iter()
        .position(|&at| (at..at + 0x400).contains(&register))?;
    Some((radio, ((register - RADIOS[radio]) / 4) as u8))
}
