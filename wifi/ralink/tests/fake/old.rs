//! A made-up RT73, and what the RT61 has like it. It shares with the others where it keeps
//! what goes out and what arrives.

use super::{Broken, Card, Fake, OWN, Reach, Sent, card, frequency};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_ralink::usb::{Bus, Usb};
use wifi_ralink::{Clock, Model};

#[path = "../../src/rt73/tables.rs"]
#[allow(dead_code)]
mod tables;

/// Each radio, by its number.
pub const OLD: [Card; 4] = [
    card(Model::Rt73, 0x2_5731, 1, 1, 1),
    card(Model::Rt73, 0x2_573A, 2, 1, 1),
    card(Model::Rt73, 0x2_573A, 3, 1, 1),
    card(Model::Rt73, 0x2_573A, 4, 1, 1),
];

/// And by PCI, each radio and each program.
pub const OLD_BY_PCI: [Card; 6] = [
    card(Model::Rt2561, 0x2_561C, 1, 2, 2),
    card(Model::Rt2561s, 0x2_561C, 3, 2, 2),
    card(Model::Rt2661, 0x2_661D, 2, 2, 2),
    card(Model::Rt2661, 0x2_661D, 4, 2, 2),
    card(Model::Rt2561, 0x2_561C, 4, 1, 1),
    // Its channels are written in the other way.
    card(Model::Rt2561, 0x2_561C, 1, 1, 1),
];

const PROGRAM: u16 = 0x800;
const IS_DEAF: u32 = 1 << 16;
/// The powers of the channels in 2.4 GHz go from this one up, and those of 5 GHz too.
pub const POWER: u8 = 10;

/// What was measured in each channel.
pub fn measured(place: usize) -> u8 {
    POWER + place as u8 % 20
}

pub fn inside(card: Card) -> [u8; 512] {
    let mut all = [0xFF; 512];
    all[4..10].copy_from_slice(&OWN);
    // The second antenna, and a switch.
    let antennas = card.radio << 11 | 1 << 10 | 2 << 4 | 2 << 2 | u16::from(card.sends);
    all[0x20..0x22].copy_from_slice(&antennas.to_le_bytes());
    all[0x22..0x24].copy_from_slice(&[0, 0]);
    // One of its own for the baseband.
    all[0x26..0x28].copy_from_slice(&[0x21, 0x4A]);
    for (place, power) in all[0x46..0x54].iter_mut().enumerate() {
        *power = measured(place);
    }
    all[0x5E] = 0x2B;
    all[0x5F] = u8::from(card.is_61() && card.radio == 1 && card.sends == 1);
    all[0x60..0x62].copy_from_slice(&[0b101, 0]);
    for (place, power) in all[0x62..0x7A].iter_mut().enumerate() {
        *power = measured(place + 14);
    }
    (all[0x9A], all[0x9C]) = (0xFC, 0x02);
    all
}

pub fn file() -> Vec<u8> {
    file_of(2048)
}

pub fn file_of(size: usize) -> Vec<u8> {
    let mut part: Vec<u8> = (0..size - 2).map(|at| (at * 5 + 3) as u8).collect();
    let mut sum = 0_u16;
    for byte in part.iter().copied().chain([0, 0]) {
        for bit in (0..8).rev() {
            let is_out = (sum >> 15) as u8 ^ (byte >> bit & 1) != 0;
            sum = sum << 1 ^ if is_out { 0x1021 } else { 0 };
        }
    }
    part.extend(sum.to_be_bytes());
    part
}

/// The speed, from what is said in the air before a frame of that size.
pub fn said_speed(air: [u8; 4], is_new: bool, size: usize) -> u16 {
    let [signal, service, low, high] = air;
    let all = size + 4;
    if is_new {
        assert_eq!(
            (service, usize::from(high) << 6 | usize::from(low)),
            (4, all)
        );
        const SIGNALS: [u8; 8] = [0xB, 0xF, 0xA, 0xE, 9, 0xD, 8, 0xC];
        let number = SIGNALS.iter().position(|&own| own == signal).unwrap();
        1 << 14 | number as u16
    } else {
        let lasts = usize::from(high) << 8 | usize::from(low);
        // How many fit in what it says that it lasts.
        let each = [2, 4, 11, 22][usize::from(signal & 3)];
        let fits = lasts * each / 16;
        let less = usize::from(service >> 7);
        assert_eq!((fits - less, service & 0x7F), (all, 4));
        u16::from(signal)
    }
}

impl Fake {
    pub(super) fn is_61(&self) -> bool {
        self.card.is_61()
    }

    /// Whether there is an amplifier outside for that band.
    fn has_outside(&self, is_five: bool) -> bool {
        let bit = if self.is_61() && is_five { 0x40 } else { 0x10 };
        self.inside[0x22] & bit != 0
    }

    pub(super) fn has_program(&self) -> bool {
        self.is_working
    }

    /// The channel, from what the radio was told last.
    fn place_old(&self) -> Option<usize> {
        let [first, second, third, fourth, ..] = self.old_radio;
        let table = match self.card.radio {
            _ if self.is_61() && self.inside[0x5F] & 3 != 0 => &tables::CHANNELS_61_OTHER,
            _ if self.is_61() => &tables::CHANNELS,
            1 | 2 => &tables::CHANNELS_OLD,
            _ => &tables::CHANNELS,
        };
        let is_it = |own: &[u32; 4]| {
            own[0] == first
                && own[1] == second
                && (own[2] ^ third) & !0x3E04 == 0
                && (own[3] ^ fourth) & !0x3_F000 == 0
        };
        let place = table.iter().position(|(_, own)| is_it(own))?;
        assert_eq!(fourth >> 12 & 0x3F, 0x2B, "its crystal");
        Some(place)
    }

    fn write_radio_old(&mut self, value: u32) {
        let is_long = self.is_61() || [3, 4].contains(&self.card.radio);
        assert_eq!(value >> 24, 0x80 | if is_long { 21 } else { 20 });
        assert!(self.is_deaf_old(), "it hears while it is tuned");
        // Its last bits say which of the four it is.
        let value = value & 0xFF_FFFF;
        let at = [0, 2, 1, 3][value as usize & 3];
        self.old_radio[at] = value;
        self.needs_tuning = true;
        if at == 3 {
            self.old_steps.push(self.old_radio[2] & 4 != 0);
            self.needs_tuning = self.old_steps.last_chunk() != Some(&[false, true, false]);
        }
    }

    /// The power that the radio has been told.
    pub fn power(&self) -> u8 {
        (self.old_radio[2] >> 9 & 0x1F) as u8
    }

    fn is_deaf_old(&self) -> bool {
        self.register(0x3040) & IS_DEAF != 0
    }

    fn is_ready_old(&self) {
        assert!(self.has_program());
        assert_eq!(self.register(0x3004) & 0b111, 0b100);
        assert_eq!(self.register(0x3030) & 0b1000, 0b1000, "it sleeps");
    }

    /// Everything has to agree with the channel when it begins to hear.
    fn check_old(&mut self) {
        let Some(place) = self.place_old() else {
            return;
        };
        assert!(!self.needs_tuning, "it has not been tuned");
        let is_five = place >= 14;
        assert!(self.card.has_five() || !is_five);
        let band = self.register(0x3080) >> 16 & 0b11;
        assert_eq!(band, if is_five { 0b10 } else { 0b01 });
        let outside = self.has_outside(is_five);
        let [a, b, c, d] = match (is_five, outside) {
            (false, false) => [0x48, 0x2C, 0xFE, 0x50],
            (false, true) => [0x68, 0x3C, 0x80, 0x50],
            (true, false) => [0x58, 0x38, 0xFE, 0x60],
            (true, true) => [0x78, 0x48, 0x80, 0x60],
        };
        let own = [96, 104, 75, 86, 88, 35, 97, 98].map(|at: usize| self.base[at]);
        assert_eq!(own, [a, b, c, c, c, d, d - 8, d - 8]);
        assert_eq!(
            (self.base[94], self.base[17], self.base[3] & 1),
            (
                6,
                0x20,
                u8::from(self.is_61() && [2, 4].contains(&self.card.radio))
            )
        );
        if self.is_61() && self.card.radio == 4 && self.inside[0x20] & 3 != 2 {
            // It only has one, and two pins choose it.
            let is_second = self.inside[0x22] & 0b101 != 0;
            assert_eq!(self.base[4] & 3, 1);
            assert_eq!(self.base[77] & 3, if is_second { 3 } else { 0 });
            let pins = self.register(0x3034) & 0x1818;
            assert_eq!(pins, if is_second { 1 << 4 } else { 1 << 3 });
            self.told_well(place);
            return;
        }
        // It hears with the first one, with the second one or with any of them.
        let antenna = match self.inside[0x20..0x22] {
            [0xFF, 0xFF] => 2,
            [low, _] => low >> 4 & 3,
            _ => unreachable!(),
        };
        assert_eq!(self.base[4] & 3, if antenna == 3 { 2 } else { 1 });
        if antenna != 3 {
            let is_first = antenna == 1;
            let bits = if is_first != is_five { 3 } else { 0 };
            assert_eq!(self.base[77] & 3, bits);
        }
        self.told_well(place);
    }

    fn told_well(&mut self, place: usize) {
        assert_eq!(self.base[0x4A], 0x21);
        assert_eq!(self.power(), measured(place).min(20));
        self.channels.push(frequency(tables::CHANNELS[place].0));
    }

    pub(super) fn write_old(&mut self, at: u16, value: u32) {
        const BUSY: u32 = 1 << 16;
        self.writes.push(at);
        match at {
            0x308C => {
                self.is_ready_old();
                assert!(value & BUSY != 0);
                let which = (value >> 8 & 0x7F) as usize;
                if value & 1 << 15 != 0 {
                    let read = if which == 0 { 0x25 } else { self.base[which] };
                    let whole = value & !BUSY & !0xFF | u32::from(read);
                    self.registers.insert(at, whole);
                } else {
                    self.base[which] = value as u8;
                }
            }
            0x3090 => {
                self.is_ready_old();
                self.write_radio_old(value);
            }
            0x3030 => {
                assert!(self.has_program(), "nobody wakes it");
                assert_eq!(value & 0b110, 0b100);
                self.registers.insert(at, value | 1 << 3);
            }
            0x3040 => {
                let was_deaf = self.is_deaf_old();
                self.registers.insert(at, value);
                if was_deaf && value & IS_DEAF == 0 {
                    self.check_old();
                }
            }
            0x30A0..=0x30B4 => assert_eq!(value, 0, "it would encrypt"),
            _ => {
                self.registers.insert(at, value);
            }
        }
    }

    pub(super) fn read_old(&mut self, at: u16) -> u32 {
        match at {
            0x3034 if self.is_61() => {
                let own = self.register(at);
                // Until it is told that it is read, that pin does not say anything.
                let is_read = own >> 13 & 1 != 0;
                own & !0x20 | u32::from(self.is_allowed && is_read) << 5
            }
            0x3034 => self.register(at) & !0x80 | u32::from(self.is_allowed) << 7,
            0x30D0 if self.is_61() => self.news.pop_front().unwrap_or(0),
            // What it counts begins again.
            0x30C0..=0x30D4 => self.registers.remove(&at).unwrap_or(0),
            _ => self.register(at),
        }
    }

    fn start_old(&mut self) {
        self.start_from(PROGRAM, 2048);
    }

    pub(super) fn start_from(&mut self, start: u16, size: usize) {
        let memory = |at: usize| self.memory.get(&(start + at as u16)).copied();
        assert_eq!(self.file.len(), size);
        assert!((0..size).all(|at| memory(at) == Some(self.file[at])));
        self.times_on += 1;
        self.is_working = true;
        let kept = [0x3000, 0x3034].map(|at| (at, self.register(at)));
        self.registers = kept.into_iter().collect();
        (self.base, self.old_radio) = ([0x55; 256], [0; 8]);
    }

    /// `heard` is the same as with the others: with 40 it is heard with -56 dBm.
    pub(super) fn hear_old(&mut self, heard: u8, frame: &[u8], more: u32) {
        if self.is_deaf_old() || self.place_old().is_none() {
            return;
        }
        // The broken ones, those of control, for others, for the network and of another version, and
        // the answers.
        assert_eq!(self.register(0x3040) >> 16 & 0x3FF, 0b10_0111_1110);
        let is_control = frame.first().is_some_and(|first| first & 0x0C == 4);
        if is_control {
            return;
        }
        let is_five = self.place_old().unwrap() >= 14;
        let own = i32::from(self.inside[if is_five { 0x9C } else { 0x9A }] as i8);
        let outside = self.has_outside(is_five);
        let gain = match (is_five, outside) {
            (true, _) if self.is_61() => 10 + if outside { 14 } else { 0 },
            (true, true) => 10,
            (true, false) => 6,
            (false, true) => 14,
            (false, false) => 0,
        };
        let level = (90 + gain - own - 16 - i32::from(heard)) / 2;
        let second = 3 << 13 | (level.clamp(0, 31) as u32) << 8;
        let broken = if more != 0 { 1 << 6 } else { 0 };
        let first = (frame.len() as u32 & 0xFFF) << 16 | broken | 1;
        let mut packet: Vec<u8> = [first, second, 0, 0, 0, 0]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        packet.extend(frame);
        self.arrivals.push_back(packet);
    }

    pub(super) fn send_old(&mut self, output: usize, data: &[u8]) {
        self.is_ready_old();
        let word = |at: usize| u32::from_le_bytes(*data[at * 4..].first_chunk().unwrap());
        let [first, second, third] = [0, 1, 2].map(word);
        let size = (first >> 16 & 0xFFF) as usize;
        let frame = &data[24..24 + size];
        // It has to know where it ends.
        if self.is_61() {
            assert_eq!(data.len(), 24 + size);
        } else {
            assert!(data.len() % 4 == 0 && !data.len().is_multiple_of(self.packet));
            assert!(data.len() - 24 - size < 8);
        }
        assert_eq!(first & !0x0FFF_0028, 0b10);
        assert_eq!(first >> 3 & 1, u32::from(frame[4] & 1 == 0));
        assert_eq!((word(3), word(4)), (0, 0));
        let place = self.place_old().unwrap();
        assert_eq!(word(5), u32::from(measured(place).min(20)) << 16 | 1 << 24);
        let queue = second & 0xF;
        assert_eq!(output, (queue as usize).min(self.outputs - 1));
        let said = match self.is_61() {
            true => [0x3420, 0x3424, 0x3428],
            false => [0x400, 0x404, 0x408],
        };
        let said = said.map(|at| self.register(at) >> (queue * 4) & 0xF);
        let waits = [4, 8, 12].map(|at| second >> at & 0xF);
        assert_eq!(waits, said);
        let has_priority = frame[0] == 0x88;
        assert_eq!(second >> 16, if has_priority { 0 } else { 1 << 12 });

        let is_new = first & 1 << 5 != 0;
        assert!(is_new || place < 14, "802.11b in 5 GHz");
        let speed = said_speed(third.to_le_bytes(), is_new, size);
        // It tries again with the one before, if it is not one of the oldest ones.
        assert_eq!(self.register(0x3050) >> 19, 0xE81);
        let mut tries = 0;
        let mut now = speed & !8;
        let mut is_heard = first & 1 << 3 == 0 || (self.hears)(now);
        while !is_heard && tries < 7 {
            tries += 1;
            if now >> 14 != 0 && now & 7 != 0 {
                now -= 1;
            }
            is_heard = (self.hears)(now);
        }
        if self.is_61() {
            /// It does not keep more.
            const MOST: usize = 16;
            let how = if is_heard { 0 } else { 6 };
            assert!(self.news.len() < MOST, "it has not been asked");
            self.news
                .push_back(1 | how << 1 | tries << 4 | self.tag << 8);
        }
        let (at, more) = match (is_heard, tries) {
            _ if self.is_61() => (0x30D4, 0),
            (false, _) => (0x30D4, 1 << 16),
            (true, 0) => (0x30D0, 1),
            (true, 1) => (0x30D0, 1 << 16),
            (true, _) => (0x30D4, 1),
        };
        *self.registers.entry(at).or_insert(0) += more;
        self.sent.push(Sent {
            frame: frame.into(),
            queue: queue as usize,
            first: u32::from(speed) << 16,
            second: first >> 3 & 1,
            at: frequency(tables::CHANNELS[place].0),
        });
    }
}

pub struct OldWire(pub Rc<RefCell<Fake>>);

impl Clock for OldWire {
    fn now(&self) -> u64 {
        self.0.borrow().now()
    }

    fn rest(&mut self, waited: u64) {
        assert!(waited < 60_000);
        self.0.borrow_mut().wait(1);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().wait(milliseconds);
    }
}

impl Bus for OldWire {
    type Error = Broken;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        if fake.is_deaf > 0 {
            fake.is_deaf -= 1;
            return Err(Broken);
        }
        let [kind, order, a, b, c, d, low, high] = request;
        let (value, at) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        assert!(data.len() <= 64);
        match (kind, order, value) {
            (0x40, 1, 8) => fake.start_old(),
            (0x40, 1, 9) => assert!(fake.has_program()),
            (0x40, 10, _) => fake.told.push((10, [a, b, 0])),
            (0x40, 12, 0) => fake.arrivals.clear(),
            (0x40, 6, 0) => {
                for (at, four) in (at..).step_by(4).zip(data.as_chunks().0) {
                    if (PROGRAM..PROGRAM + 0x800).contains(&at) {
                        assert!(fake.register(0x3000) != 0);
                        fake.memory.extend((at..).zip(*four));
                    } else {
                        fake.write_old(at, u32::from_le_bytes(*four));
                    }
                }
            }
            // Someone wants to know if it is an RT2570.
            (0xC0, 7, 0) if at == 0x400 && data.len() == 2 => data.fill(0),
            (0xC0, 7, 0) => data.copy_from_slice(&fake.read_old(at).to_le_bytes()),
            (0xC0, 9, 0) => {
                let at = usize::from(at);
                assert!(at + data.len() <= 256, "there is no more");
                data.copy_from_slice(&fake.inside[at..at + data.len()]);
            }
            _ => panic!("{request:?}"),
        }
        Ok(data.len())
    }

    fn outputs(&self) -> usize {
        self.0.borrow().outputs
    }

    fn packet(&self) -> usize {
        self.0.borrow().packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        fake.send_old(output, data);
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Broken> {
        let mut fake = self.0.borrow_mut();
        if fake.is_gone {
            return Err(Broken);
        }
        Ok(fake.arrivals.pop_front())
    }
}

impl Reach for Usb<OldWire> {
    const CARDS: &[Card] = &OLD;

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Usb::new(OldWire(fake))
    }
}
