//! How the chip starts: its programs, one after another, and the conversations that go through the bus.

use super::{Fake, Kind, START, bytes, word};
use std::collections::VecDeque;

/// What it is doing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Stage {
    /// It is being restarted.
    #[default]
    Off,
    /// Its first program starts at that time.
    Starting(u64),
    First,
    Second,
    Last,
    Fallen,
}

const LISTS: u32 = 0x10;
const CONTROL: u32 = 0x38;
const STATUS: u32 = 0x48;
const ABOUT: [u32; 3] = [0x58, 0x60, 0x68];
const ORDER_BELL: u32 = 0x70;
const RESET: u32 = 0x3008;
/// Where it says that the others are.
const BELLS: u32 = 0x2000;
const NEWS_BELLS: u32 = 0x2800;
const FIRST: u32 = 0x5000;
const SECOND: u32 = 0x6000;

/// What is given in each step.
const PIECE: usize = 512 << 10;

/// The channels of the only conversation.
const OUT: u32 = 20;
const IN: u32 = 21;

const READY: u32 = 1;
const WORKING: u32 = 2;
const ASLEEP: u32 = 5;
const FAILED: u32 = 0xFF;

#[derive(Default)]
pub struct Start {
    pub stage: Stage,
    pub resets: u32,
    state: u32,
    is_ready: bool,
    /// When it will have finished restarting its conversations.
    calm: Option<u64>,
    /// It has been told not to sleep.
    pub is_woken: bool,
    is_open: [bool; 2],
    /// What it has to say.
    pub says: VecDeque<Vec<u8>>,
}

impl Fake {
    /// As when it is turned on.
    pub(super) fn reset(&mut self) {
        // Those of the bus itself stay.
        self.registers.retain(|one, _| one >> 20 == 0x1E);
        // Some of it was already there.
        self.registers.insert(LISTS, 0x0080_0080);
        self.start = Start {
            resets: self.start.resets + 1,
            ..Start::default()
        };
        self.rings.clear();
        self.program = super::program::Program::default();
    }

    /// Its last program is working.
    pub fn has_program(&self) -> bool {
        self.start.stage == Stage::Last
    }

    /// Its program breaks.
    pub fn fall(&mut self) {
        self.start.stage = Stage::Fallen;
        self.start.state = FAILED;
    }

    pub(super) fn go_on(&mut self) {
        if let Stage::Starting(when) = self.start.stage
            && self.now >= when
        {
            self.start.stage = Stage::First;
        }
        if self.start.calm.is_some_and(|when| self.now >= when) {
            self.start.calm = None;
        }
        self.talk();
        self.give();
    }

    pub(super) fn read_start(&mut self, register: u32) -> u32 {
        if register == RESET {
            return self.register(RESET);
        }
        assert_eq!(self.register(RESET) & 1, 0, "{register:#x} without power");
        let start = &self.start;
        match register {
            0x18 => BELLS,
            0x20 => NEWS_BELLS,
            0x28 => FIRST,
            0x2C => SECOND,
            CONTROL => {
                let state = self.register(CONTROL) & 0xFF00;
                state | u32::from(start.calm.is_some()) << 1
            }
            STATUS => {
                let has_failed = u32::from(start.state == FAILED) << 2;
                start.state << 8 | has_failed | u32::from(start.is_ready)
            }
            0x5028 => match start.stage {
                // There is nothing yet.
                Stage::Off | Stage::Starting(_) => 0xFFFF,
                Stage::First => 0,
                Stage::Second => 1,
                Stage::Last => 2,
                Stage::Fallen => 3,
            },
            _ => self.register(register),
        }
    }

    pub(super) fn write_start(&mut self, register: u32, value: u32) {
        let before = self.register(register);
        if register == RESET {
            if value & 1 != 0 {
                self.reset();
            } else if before & 1 != 0 {
                self.start.stage = Stage::Starting(self.now + 20);
            }
            self.registers.insert(RESET, value);
            return;
        }
        assert_eq!(self.register(RESET) & 1, 0, "{register:#x} without power");
        self.registers.insert(register, value);
        match register {
            CONTROL if value & 1 << 1 != 0 => {
                self.start.calm = Some(self.now + 2);
                self.start.state = 0;
                self.start.is_ready = false;
                self.start.is_open = [false; 2];
            }
            CONTROL => {
                assert!(self.start.calm.is_none());
                match value >> 8 & 0xFF {
                    WORKING => self.begin_talk(),
                    ASLEEP => self.start.state = ASLEEP,
                    other => panic!("{other}"),
                }
            }
            STATUS => self.start.is_ready = value & 1 != 0,
            0x5018 => self.take_start(),
            0x603C => self.take_rest(),
            ORDER_BELL => self.attend_orders(),
            BELLS..0x2400 => {
                let which = (register - BELLS) / 8;
                match which {
                    _ if register % 8 == 4 => assert_eq!(value, 0),
                    127 => {
                        assert!(value == 1 && self.start.state == WORKING);
                        self.start.is_woken = true;
                    }
                    OUT => self.hear_talk(),
                    IN => {}
                    _ => panic!("{which}"),
                }
            }
            _ => {}
        }
    }

    /// Its first program takes the start of the file.
    fn take_start(&mut self) {
        assert_eq!(self.start.stage, Stage::First);
        assert_ne!(self.register(0x5018), 0);
        // The bus has been prepared.
        assert_eq!(self.register(0x1E0_81B0), 0x111);
        let hot_reset = match self.kind {
            Kind::Last => 0x1E4_0304,
            _ => 0x1E4_02BC,
        };
        assert_eq!(self.register(hot_reset) & 1 << 4, 1 << 4);
        let [low, high, size] = [0x5008, 0x500C, 0x5010].map(|one| self.register(one));
        assert_eq!((high, size as usize), (0, PIECE));
        assert!(
            self.load(low, PIECE) == self.files.program[..PIECE],
            "it is another one"
        );
        if self.fails_to_start > 0 {
            self.fails_to_start -= 1;
            self.registers.insert(0x502C, 3 << 30);
            return;
        }
        self.registers.insert(0x502C, 2 << 30);
        self.start.stage = Stage::Second;
        (self.start.state, self.start.is_ready) = (READY, true);
    }

    /// And the second one takes all of it.
    fn take_rest(&mut self) {
        if self.start.stage != Stage::Second {
            return;
        }
        let [low, high, size] = [0x602C, 0x6030, 0x6034].map(|one| self.register(one));
        assert_eq!((high, size % 16), (0, 0));
        let mut whole = Vec::new();
        for at in (0..size).step_by(16) {
            let one = self.load(low + at, 16);
            assert_eq!((word(&one, 4), word(&one, 12)), (0, 0));
            whole.extend(self.load(word(&one, 0), word(&one, 8) as usize));
        }
        assert!(whole == self.files.program, "it is another one");
        self.registers.insert(0x6044, 2 << 30);
        self.start.stage = Stage::Last;
        if self.start.state == WORKING {
            self.say_event(0, [0, 0, 2 << 24, 0x40 << 16]);
        }
    }

    /// It can work: it has been told where everything is.
    fn begin_talk(&mut self) {
        assert_eq!(self.start.state, READY);
        assert!(!self.start.is_ready, "it has not been seen");
        assert_eq!(self.register(LISTS), 0x0002_0080);
        for register in ABOUT {
            assert_eq!(self.register(register + 4), 0);
            assert_eq!(self.register(register) % 4, 0);
        }
        let reach = [0x80, 0x98, 0x88, 0xA0].map(|one| self.register(one));
        assert_eq!(reach, [0, 0, !0, !0]);
        for which in 0..2 {
            // They have room before they are used.
            assert_ne!(self.register(NEWS_BELLS + which * 8), 0);
        }
        self.start.state = WORKING;
        self.say_event(0, [0, 0, WORKING << 24, 0x20 << 16]);
    }

    fn list(&self, which: usize, number: u32) -> u32 {
        self.register(ABOUT[which]) + number * 44
    }

    /// Something has happened.
    pub fn say_event(&mut self, list: u32, event: [u32; 4]) {
        let about = self.list(1, list);
        assert_eq!(self.known(about + 4), 1);
        let [start, size, own, theirs] = [12, 20, 28, 36].map(|at| self.known(about + at));
        assert!(size.is_power_of_two() && start % size == 0);
        assert_eq!(theirs, self.register(NEWS_BELLS + list * 8));
        let next = start + (own - start + 16) % size;
        assert_ne!(own, theirs, "there is no room for it");
        self.save(own, &bytes(&event));
        self.save(about + 28, &next.to_le_bytes());
    }

    /// The next thing that the computer has put in a list.
    fn next(&mut self, about: u32) -> Option<(u32, [u32; 4])> {
        let [start, size, own, theirs] = [12, 20, 28, 36].map(|at| self.known(about + at));
        assert!(size.is_power_of_two() && start % size == 0);
        if own == theirs {
            return None;
        }
        let next = start + (own - start + 16) % size;
        self.save(about + 28, &next.to_le_bytes());
        let element = [0, 4, 8, 12].map(|at| self.known(own + at));
        Some((own, element))
    }

    fn attend_orders(&mut self) {
        assert!(self.has_program() && self.start.is_woken);
        let about = self.list(2, 0);
        while let Some((own, element)) = self.next(about) {
            let (which, order) = (element[3] >> 24, element[3] >> 16 & 0xFF);
            assert_eq!(element[..3], [0; 3]);
            let conversation = self.list(0, which);
            let side = (which - OUT) as usize;
            match order {
                18 => {
                    // It works, one by one, in its direction and with the second list.
                    assert_eq!(self.known(conversation), 1 | 2 << 8);
                    assert_eq!(self.known(conversation + 4), which - OUT + 1);
                    assert_eq!(self.known(conversation + 8), 1);
                    self.start.is_open[side] = true;
                }
                17 => assert!(core::mem::take(&mut self.start.is_open[side])),
                _ => panic!("{order}"),
            }
            self.say_event(0, [own, 0, 1 << 24, 0x21 << 16 | which << 24]);
            if self.start.is_open == [true; 2] && order == 18 {
                self.greet();
            }
        }
    }

    /// Something has been said to it.
    fn hear_talk(&mut self) {
        const MORE: u32 = 1 << 4;
        assert!(self.start.is_open[0]);
        let about = self.list(0, OUT);
        while let Some((own, [low, high, size, how])) = self.next(about) {
            assert_eq!((high, how & !(1 << 10)), (0, 2 << 16 | 1 << 9));
            assert_eq!(how & MORE, 0);
            let heard = self.load(low, size as usize);
            self.say_event(1, [own, 0, 2 << 24 | size, 0x22 << 16 | OUT << 24]);
            self.hear_message(&heard);
        }
    }

    /// Says what it has to, if there is room for it.
    fn talk(&mut self) {
        if !self.start.is_open[1] || self.start.stage != Stage::Last {
            return;
        }
        while !self.start.says.is_empty() {
            let about = self.list(0, IN);
            // The bell is what counts.
            let theirs = self.register(BELLS + IN * 8);
            if theirs == 0 || theirs == self.known(about + 28) {
                return;
            }
            self.save(about + 36, &theirs.to_le_bytes());
            let (own, [low, high, size, how]) = self.next(about).unwrap();
            assert_eq!((high, how >> 16), (0, 2));
            assert!(low >= START);
            let says = self.start.says.pop_front().unwrap();
            assert!(says.len() <= size as usize);
            self.save(low, &says);
            let size = says.len() as u32;
            self.say_event(1, [own, 0, 2 << 24 | size, 0x22 << 16 | IN << 24]);
        }
    }
}
