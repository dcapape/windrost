//! What is another way in the chips that came before the AR9300: how the frames go and come, and what the
//! board has written.

use super::{Fake, is_7010, is_usb};
use wifi_atheros::Model;

const OWN: [u8; 6] = super::OWN;

/// What a chip has in its hands.
#[derive(Default)]
pub struct Rings {
    /// The description that it uses for what arrives, and whether it has already finished with it.
    heard: Option<(usize, bool)>,
    /// The same of each queue.
    sent: [Option<(usize, bool)>; 10],
    /// How many times it has not said that it has finished with one.
    pub forgets: u32,
    /// What the radio of the first ones has been told since it was emptied.
    pub told: Vec<(u32, u32)>,
    /// Whether the rest of the next frame does not get to it in time.
    pub runs_out: bool,
}

pub fn is_old(model: Model) -> bool {
    matches!(
        model,
        Model::Ar9280 | Model::Ar9285 | Model::Ar2427 | Model::Ar9287 | Model::Ar9271
    ) || is_outside(model)
        || is_7010(model)
}

/// Those with the radio in another chip.
pub fn is_outside(model: Model) -> bool {
    matches!(model, Model::Ar5416 | Model::Ar5418 | Model::Ar9160)
}

impl Fake {
    /// One of the registers of these. `None` if it is like the others.
    pub fn read_old(&mut self, register: u32) -> Option<u32> {
        Some(match register {
            0x2000..0x4000 => {
                let at = (register - 0x2000) as usize / 2;
                let word = u16::from_le_bytes([self.beside[at], self.beside[at + 1]]);
                self.registers.insert(0x407C, word.into());
                0
            }
            0x08 => {
                let is_told = self.register(0x08) & 0x20 != 0;
                self.register(0x08) & if is_told { 0 } else { 4 }
            }
            0x9800.. => self.register(register),
            _ => return None,
        })
    }

    /// Returns what stays written. `None` if it is like the others.
    pub fn write_old(&mut self, register: u32, value: u32) -> Option<u32> {
        let is_active = self.register(0x981C) & 1 != 0;
        let is_inside = !is_usb(self.model);
        match register {
            // Among what is written at the start.
            0x0C if value == 0 => self.old.heard = None,
            0x0C => {
                assert!(is_inside);
                let at = self.place(value, 64);
                self.old.heard = Some((at, false));
            }
            0x08 if value & 4 != 0 && is_inside => {
                assert!(self.old.heard.is_some(), "it has nowhere to leave it");
            }
            0x74 | 0x78 | 0x60 | 0x830 | 0x834 | 0xA44 => panic!("{register:x} is of the others"),
            0x800..0x828 if value == 0 => {}
            0x800..0x828 => {
                let queue = (register - 0x800) as usize / 4;
                assert!(self.old.sent[queue].is_none(), "it already had some");
                self.old.sent[queue] = Some((self.place(value, 128), false));
            }
            0x840 => {
                for queue in (0..10).filter(|queue| value >> queue & 1 != 0) {
                    self.go_on(queue);
                }
            }
            0x9860 => {
                if value & 1 != 0 {
                    assert!(is_active, "found out while it rests");
                    self.calibrations += 1;
                }
                return Some(if self.is_noisy { value } else { value & !3 });
            }
            // The two halves of what is heard are measured at once.
            0x9920 => return Some(value & !0x1_0000),
            // What goes to the other chip, one after another.
            0x989C | 0x98B0 | 0x98C4 | 0x98CC | 0x98D0 | 0x98E0 | 0x98EC | 0x98F0
                if is_outside(self.model) =>
            {
                assert!(!is_active, "it changes while it listens");
                self.old.told.push((register, value));
            }
            0x98DC if is_outside(self.model) => {
                assert!(!is_active, "it moves while it listens");
                assert_eq!(value & 0x21, 0x21);
                let select = u32::from((value >> 8) as u8).reverse_bits() >> 24;
                let is_two = self.register(0xA200) & 2 != 0;
                let frequency = if is_two {
                    2192 + (value >> 1 & 1) * 32 + (select >> 2) * 5
                } else {
                    4800 + select * 5
                };
                if self.channels.last() != Some(&frequency) {
                    self.channels.push(frequency);
                }
            }
            0x9874 => {
                assert!(!is_outside(self.model), "it has nothing there");
                assert!(!is_active, "it moves while it listens");
                let part = |first: u32, count: u32| value >> first & ((1 << count) - 1);
                let frequency = if part(29, 1) != 0 {
                    ((u64::from(part(0, 26)) * 15 + 0x8000) >> 16) as u32
                } else if part(28, 1) != 0 {
                    ((u64::from(part(0, 26)) * 15 + 0x4000) >> 15) as u32
                } else {
                    let whole = part(17, 9) + (part(0, 17) >> 1);
                    whole * 60 / (24 >> part(26, 2))
                };
                let is_one = (2400..6000).contains(&frequency);
                if is_one && self.channels.last() != Some(&frequency) {
                    self.channels.push(frequency);
                }
            }
            // There the others have other things.
            0x9800.. => {}
            _ => return None,
        }
        Some(value)
    }

    pub fn empty_old(&mut self) {
        self.old.heard = None;
        self.old.sent = Default::default();
        self.old.told.clear();
        let noise = if is_outside(self.model) {
            0x1A1 << 19
        } else {
            0x192 << 20
        };
        for chain in 0..3 {
            self.registers.insert(0x9864 + chain * 0x1000, noise);
        }
    }

    /// It looks for what comes after the last one that it did.
    fn go_on(&mut self, queue: usize) {
        assert_eq!(self.register(0x1000 + 4 * queue as u32), 1 << queue);
        assert_ne!(self.register(0x1040 + 4 * queue as u32), 0);
        assert_eq!(self.register(0x981C), 1, "it rests");
        if self.is_stuck {
            self.stuck[queue] = 1;
            return;
        }
        let mut count = 0;
        loop {
            let Some((at, is_done)) = self.old.sent[queue] else {
                panic!("it does not know where they are");
            };
            let mut at = at;
            if is_done {
                let next = self.word(at);
                if next == 0 {
                    return;
                }
                at = self.place(next, 128);
            }
            count += 1;
            assert!(count < 100, "without end");
            let last = self.send_old(queue, at);
            self.old.sent[queue] = Some((last, true));
        }
    }

    /// Returns the last one of those that went together.
    fn send_old(&mut self, queue: usize, at: usize) -> usize {
        let mut at = at;
        let mut row = Vec::new();
        loop {
            let own: [u32; 32] = std::array::from_fn(|word| self.word(at + word * 4));
            assert_eq!(own[14..24], [0; 10], "what it says is not empty");
            assert_eq!(own[3] >> 20 & 0xF, 0, "a usual frame");
            let length = own[3] as usize & 0xFFF;
            let from = self.place(own[1], length);
            let frame = self.memory[from..from + length].to_vec();
            // As the new ones say it.
            let mut words = [0; 32];
            words[11..20].copy_from_slice(&own[2..11]);
            words[12] &= 1 << 24 | 3 << 29;
            row.push((words, frame));
            if own[3] >> 29 & 1 == 0 {
                break;
            }
            assert_ne!(own[0], 0, "the rest of them are not there");
            at = self.place(own[0], 128);
        }
        let ended = self.fly_all(queue, row);
        let runs_out = std::mem::take(&mut self.old.runs_out);
        let how = if runs_out { 1 << 2 } else { 2 };
        let is_sent = ended.is_sent && !runs_out;
        let how = if is_sent { 1 } else { how };
        self.set_word(at + 14 * 4, ended.says);
        self.set_word(at + 15 * 4, ended.failures << 8 | how | ended.more);
        self.set_word(at + 17 * 4, ended.which as u32);
        self.set_word(at + 18 * 4, (ended.which >> 32) as u32);
        self.set_word(at + 23 * 4, ended.end | ended.way << 21 | 1);
        at
    }

    /// `false` if there was no place.
    pub fn leave_old(&mut self, whole: &[u8], strength: i8, end: u32, more: u32) -> bool {
        if self.register(0x08) & 4 == 0 {
            return false;
        }
        let Some((mut at, is_done)) = self.old.heard else {
            return false;
        };
        if is_done {
            let next = self.word(at);
            if next == 0 {
                // It stops until it is told that there are more.
                self.registers.insert(0x08, 0);
                return false;
            }
            at = self.place(next, 64);
        }
        self.old.heard = Some((at, true));
        assert_eq!(self.word(at + 48), 0, "what it says is not empty");
        let size = self.word(at + 12) as usize;
        assert!(size & 3 == 0 && whole.len() <= size && size < 4096);
        let to = self.place(self.word(at + 4), size);
        self.memory[to..to + whole.len()].copy_from_slice(whole);
        self.set_word(at + 5 * 4, whole.len() as u32 | more);
        self.set_word(at + 8 * 4, u32::from(strength as u8) << 24);
        if self.old.forgets > 0 {
            self.old.forgets -= 1;
        } else {
            self.set_word(at + 12 * 4, end);
        }
        true
    }

    /// Writes all that a board of these says.
    pub fn write_old_board(&mut self, change: impl Fn(&mut [u8])) {
        let mut own = old_board(self.model);
        change(&mut own);
        own[2..4].fill(0);
        let size = usize::from(u16::from_le_bytes([own[0], own[1]])).min(own.len());
        let words = own[..size].as_chunks::<2>().0.iter();
        let sum = words.fold(0xFFFF, |sum, word| {
            sum ^ u16::from_le_bytes([word[0], word[1]])
        });
        own[2..4].copy_from_slice(&sum.to_le_bytes());
        self.beside.fill(0xFF);
        self.beside[..2].copy_from_slice(&0xA55A_u16.to_le_bytes());
        let start = old_start(self.model) * 2;
        self.beside[start..start + own.len()].copy_from_slice(&own);
    }
}

pub fn old_start(model: Model) -> usize {
    match model {
        Model::Ar9280 | Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => 256,
        Model::Ar9280Usb | Model::Ar9287Usb => 256,
        Model::Ar9287 => 128,
        _ => 64,
    }
}

fn old_board(model: Model) -> Vec<u8> {
    let (size, antennas, bands) = match model {
        Model::Ar9280 | Model::Ar9280Usb => (3256, 0b11, 3),
        Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => (3256, 0b111, 3),
        Model::Ar9287 | Model::Ar9287Usb => (726, 0b11, 2),
        _ => (376, 0b01, 2),
    };
    let mut own = vec![0; size];
    let mut put = |at: usize, data: &[u8]| own[at..at + data.len()].copy_from_slice(data);
    put(0, &(size as u16).to_le_bytes());
    put(4, &[0x16, 0xE0, bands, 0]);
    put(12, &OWN);
    put(18, &[antennas, antennas]);
    let bins = |all: [u32; 3]| all.map(|frequency| (frequency - 2300) as u8);
    let two = bins([2412, 2437, 2472]);
    // How it was measured with each amplification: with how much power, and what was seen.
    let first = [20, 30, 40, 50, 60, 50, 60, 70, 80, 90];
    let seen = [10, 25, 50, 80, 110, 20, 40, 70, 100, 130];
    let targets = |put: &mut dyn FnMut(usize, &[u8]), at: usize, bins: &[u8], all: &[u8]| {
        for (which, &bin) in bins.iter().enumerate() {
            put(at + which * (all.len() + 1), &[&[bin], all].concat());
        }
    };
    const LEGACY: [u8; 4] = [40, 38, 34, 32];
    const SLOW: [u8; 4] = [40, 40, 38, 38];
    const FASTER: [u8; 8] = [40, 38, 36, 34, 32, 30, 28, 26];
    const NO_TONE: [u8; 2] = [0, 0x80];
    match model {
        Model::Ar9280 | Model::Ar9280Usb | Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => {
            put(34, &[0, 0, 0, 0, 0, 0, 0, 0xFB]);
            for (start, own) in [(128, 0x30), (232, 0x60)] {
                put(start, &[1, 2, 3, 4, 5, 6, 7, 8]);
                put(start + 19, &[45, 23, 23, 0, 18, 18, 0, 0xE0, 0xDC]);
                put(start + 31, &[0, 2, 14, 28]);
                put(start + 38, &[0b0110]);
                put(start + 46, &[6, 3, 3, 3, 6, 10, 14, 14]);
                put(start + 84, &NO_TONE);
                put(start + 12, &[own]);
            }
            put(344, &two);
            put(347, &[0xFF]);
            put(336, &[80, 96, 128, 160, 205, 0xFF, 0xFF, 0xFF]);
            for chain in 0..antennas.count_ones() as usize {
                for (at, piers, count) in [(1308, 3, 4), (348, 5, 8)] {
                    for pier in 0..piers {
                        let at = at + (chain * count + pier) * 40;
                        put(at, &first.map(|own| own + pier as u8));
                        put(at + 20, &seen.map(|own| own + 2 * pier as u8));
                    }
                }
            }
            targets(&mut put, 1972, &two, &SLOW);
            targets(&mut put, 1987, &[two[0], two[1], two[2], 0xFF], &LEGACY);
            targets(&mut put, 2007, &[two[0], two[1], two[2], 0xFF], &FASTER);
            targets(&mut put, 1788, &[72, 160, 205, 0xFF], &LEGACY);
            targets(&mut put, 1828, &[72, 160, 205, 0xFF], &FASTER);
            put(2079, &[0x11, 0x12, 0x15, 0x10, 0x16]);
            for country in 0..5 {
                for chain in 0..3 {
                    let at = 2103 + (country * 3 + chain) * 16;
                    put(at, &[&[0xFF; 16][..]].concat());
                    if country < 3 {
                        put(at, &[two[0], 32, 117, 0x40 | 44, two[2], 24]);
                    } else {
                        put(at, &[76, 0x40 | 38, 160, 0x40 | 40, 205, 28]);
                    }
                }
            }
        }
        Model::Ar9287 | Model::Ar9287Usb => {
            // It does not look at how much goes out, and it is known how it changes with the heat.
            put(31, &[1, 0xFB, 20]);
            put(96, &[1, 0, 0, 0, 2, 0, 0, 0, 0x20, 1, 0, 0]);
            put(96 + 14, &[45, 23, 23, 18, 18, 0xE0, 0, 2, 14, 28]);
            put(96 + 26, &[0b0001]);
            put(96 + 32, &[6, 3, 14, 14]);
            put(96 + 43, &[1, 2, 3, 4, 5, 6]);
            put(96 + 79, &NO_TONE);
            put(195, &two);
            for chain in 0..2 {
                for pier in 0..3 {
                    let at = 198 + (chain * 3 + pier) * 40;
                    put(at, &[(-4_i8) as u8 | pier as u8]);
                    put(at + 10, &[120]);
                }
            }
            targets(&mut put, 438, &two, &SLOW);
            targets(&mut put, 453, &two, &LEGACY);
            targets(&mut put, 468, &two, &FASTER);
            put(522, &[0x11, 0x12, 0x15]);
            for group in 0..6 {
                put(534 + group * 8, &[two[0], 32, 117, 0x40 | 44, two[2], 24]);
                put(534 + group * 8 + 6, &[0xFF]);
            }
        }
        _ => {
            put(52, &[1, 0, 0, 0, 0x10, 1, 0, 0, 0]);
            put(52 + 9, &[45, 23, 18, 0xE0, 0, 0, 0, 2, 14, 28]);
            put(52 + 20, &[0b0110]);
            put(52 + 24, &[6, 0x34, 0x34, 0, 14, 14]);
            put(52 + 36, &[0x34, 2, 0x33, 0x03, 0x44, 0x04, 0x44, 0x04]);
            put(52 + 48, &NO_TONE);
            put(120, &two);
            for pier in 0..3 {
                put(123 + pier * 20, &first.map(|own| own + pier as u8));
                put(133 + pier * 20, &seen.map(|own| own + 2 * pier as u8));
            }
            targets(&mut put, 183, &two, &SLOW);
            targets(&mut put, 198, &two, &LEGACY);
            targets(&mut put, 213, &two, &FASTER);
            put(267, &[0x11, 0x12, 0x15]);
            for country in 0..3 {
                put(279 + country * 8, &[two[0], 32, 117, 0x40 | 44, two[2], 24]);
                put(279 + country * 8 + 6, &[0xFF]);
            }
        }
    }
    own
}
