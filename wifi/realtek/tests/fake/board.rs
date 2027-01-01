//! The same chip in a slot: its registers seen from the computer, and the memory that both share.

use super::{Fake, Reach, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_realtek::Clock;
use wifi_realtek::Model;
use wifi_realtek::pci::{MEMORY, Pci, Slot};

/// Where the memory is, for the chip.
const START: u32 = 0x1234_5000;
const RECEIVED: u16 = 0x338;
const RECEIVED_TURN: u16 = 0x3B4;
/// Each ring: where it says that it starts, how many it has, and by where it goes.
const RINGS: [(u16, u16, u16); 7] = [
    (0x1320, 0x1328, 0x132C),
    (0x310, 0x380, 0x3B0),
    (0x318, 0x384, 0x3A0),
    (0x320, 0x386, 0x3A4),
    (0x330, 0x38A, 0x3AC),
    (0x328, 0x388, 0x3A8),
    (0x340, 0x38C, 0x3B8),
];

#[derive(Default)]
pub struct Extra {
    /// Nobody is there any more.
    pub is_gone: bool,
    /// It takes nothing of what it is given.
    pub holds: bool,
    number: u16,
    /// Each thing that it leaves arrives a little after it says it.
    pub is_late: bool,
    late: Option<(usize, u32)>,
}

pub struct Board {
    fake: Rc<RefCell<Fake>>,
    pub extra: Rc<RefCell<Extra>>,
    memory: Vec<u8>,
}

impl Board {
    pub fn new(fake: Rc<RefCell<Fake>>) -> (Self, Rc<RefCell<Extra>>) {
        let extra = Rc::new(RefCell::new(Extra::default()));
        let board = Self {
            fake,
            extra: extra.clone(),
            memory: vec![0xEE; MEMORY],
        };
        (board, extra)
    }

    fn at(address: u32) -> usize {
        let at = address.checked_sub(START).expect("that is not shared");
        assert!((at as usize) < MEMORY, "that is not shared");
        at as usize
    }

    /// Takes what one of the notes says.
    fn carry(&mut self, note: usize) {
        let first = word(&self.memory, note);
        let start = self.fake.borrow().before();
        assert_eq!(first & 0xFFFF, start as u32);
        let size = word(&self.memory, note + 8) as usize;
        let pages = first >> 16 & 0x7FFF;
        assert_eq!(pages as usize, (start + size - 1) / 128 + 1);
        let before = Self::at(word(&self.memory, note + 4));
        assert_eq!(Self::at(word(&self.memory, note + 12)), before + start);
        let whole = self.memory[before..before + start + size].to_vec();
        self.fake.borrow_mut().take(0, &whole);
    }

    fn follow(&mut self, (start, count, turn): (u16, u16, u16)) {
        if self.extra.borrow().holds {
            return;
        }
        loop {
            let fake = self.fake.borrow();
            let (host, own) = (fake.half(turn), fake.half(turn + 2));
            let (start, count) = (fake.register(start), fake.half(count));
            drop(fake);
            assert!(host < count);
            if host == own {
                return;
            }
            self.carry(Self::at(start) + usize::from(own) * 16);
            let next = u32::from((own + 1) % count);
            self.fake
                .borrow_mut()
                .set(turn, next << 16 | u32::from(host));
        }
    }

    /// Puts what it has to say where there is room for it.
    fn give(&mut self) {
        loop {
            let mut fake = self.fake.borrow_mut();
            let (host, own) = (fake.half(RECEIVED_TURN), fake.half(RECEIVED_TURN + 2));
            let count = fake.half(0x382);
            if count == 0 || (own + 1) % count == host {
                return;
            }
            let Some(packet) = fake.out.pop_front() else {
                return;
            };
            let note = Self::at(fake.register(RECEIVED)) + usize::from(own) * 8;
            assert_eq!(word(&self.memory, note), 11478, "it is not free");
            let place = Self::at(word(&self.memory, note + 4));
            self.memory[place..place + packet.len()].copy_from_slice(&packet);
            let mut extra = self.extra.borrow_mut();
            let about = u32::from(extra.number) << 16 | 11478;
            extra.number = (extra.number + 1) % 8192;
            match extra.is_late {
                true => {
                    // The one before stays there for a while.
                    let before = u32::from(extra.number.wrapping_sub(2)) << 16;
                    self.memory[note..note + 4].copy_from_slice(&before.to_le_bytes());
                    extra.late = Some((note, about));
                }
                false => self.memory[note..note + 4].copy_from_slice(&about.to_le_bytes()),
            }
            let next = u32::from((own + 1) % count);
            fake.set(RECEIVED_TURN, next << 16 | u32::from(host));
            if extra.is_late {
                return;
            }
        }
    }

    fn change(&mut self, register: u32, value: &[u8]) {
        if self.extra.borrow().is_gone {
            return;
        }
        let register = u16::try_from(register).unwrap();
        let mut fake = self.fake.borrow_mut();
        fake.write(register, value);
        let touches = |one: u16| (register..register + value.len() as u16).contains(&one);
        if register == 0x39C {
            // Everything goes back to the start.
            for (_, _, turn) in RINGS {
                fake.set(turn, 0);
            }
            fake.set(RECEIVED_TURN, 0);
        }
        if touches(0x302) && fake.byte(0x302) & 1 << 4 != 0 {
            let how = fake.byte(0x302) & !(1 << 4);
            fake.registers.insert(0x302, how);
            self.extra.borrow_mut().number = 0;
        }
        if touches(0x3F8) && fake.byte(0x3F8) & 1 << 5 != 0 {
            let done = fake.byte(0x3F8) & !(1 << 5);
            fake.registers.insert(0x3F8, done);
        }
        let start = fake.register(0x308);
        let is_memory = touches(0x383) && fake.byte(0x383) & 1 << 4 != 0;
        if is_memory {
            let done = fake.byte(0x383) & !(1 << 4);
            fake.registers.insert(0x383, done);
        }
        drop(fake);
        if is_memory {
            assert_ne!(word(&self.memory, Self::at(start)) & 1 << 31, 0);
            self.carry(Self::at(start));
        }
        // An RTL8723D has its program there, and no ring of long orders.
        if self.fake.borrow().is_small() && register >= 0x1000 {
            return;
        }
        if let Some(ring) = RINGS.into_iter().find(|ring| ring.2 == register) {
            self.follow(ring);
        }
    }

    fn look<const N: usize>(&mut self, register: u32) -> [u8; N] {
        let mut value = [0xFF; N];
        if self.extra.borrow().is_gone {
            return value;
        }
        let register = u16::try_from(register).unwrap();
        if register == RECEIVED_TURN {
            self.give();
        }
        self.fake.borrow_mut().read(register, &mut value);
        value
    }
}

impl wifi_card::Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        u32::from_le_bytes(self.look(register))
    }

    fn write(&mut self, register: u32, value: u32) {
        self.change(register, &value.to_le_bytes());
    }

    fn address(&self) -> u32 {
        START
    }

    fn word(&mut self, at: usize) -> u32 {
        word(&self.memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl Slot for Board {
    fn read_byte(&mut self, register: u32) -> u8 {
        u8::from_le_bytes(self.look(register))
    }

    fn read_half(&mut self, register: u32) -> u16 {
        u16::from_le_bytes(self.look(register))
    }

    fn write_byte(&mut self, register: u32, value: u8) {
        self.change(register, &[value]);
    }

    fn write_half(&mut self, register: u32, value: u16) {
        self.change(register, &value.to_le_bytes());
    }
}

impl Clock for Board {
    fn now(&self) -> u64 {
        self.fake.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.fake.borrow_mut().now += 1;
        if let Some((note, about)) = self.extra.borrow_mut().late.take() {
            self.memory[note..note + 4].copy_from_slice(&about.to_le_bytes());
        }
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().now += milliseconds;
    }
}

impl Reach for Pci<Board> {
    const MODELS: &[Model] = &[
        Model::Rtl8821c,
        Model::Rtl8822b,
        Model::Rtl8822c,
        Model::Rtl8723d,
        Model::Rtl8814a,
    ];

    fn new(fake: Rc<RefCell<Fake>>) -> Self {
        Pci::new(Board::new(fake).0)
    }
}
