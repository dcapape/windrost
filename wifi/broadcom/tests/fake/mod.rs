//! A made-up card of PCI Express: the bus of its parts, its memory, its rings and its program. It demands
//! the order in which the real one needs things.
#![allow(dead_code)]

pub mod program;
pub mod stick;
pub mod world;

use program::{How, OWN, Out, Program, half, word};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_broadcom::pci::{self, MEMORY};
use wifi_broadcom::{Board, Chip, Clock, Computer};

/// Where the card sees the memory of the computer.
const ADDRESS: u32 = 0x3000_0000;
const START: u32 = 0x1800_0000;
const LIST: u32 = 0x1810_F000;
const WRAPPER: u32 = 0x10_0000;
const LINK: u32 = 0x1011_0042;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Bcm4350,
    /// One that needs the file of its board.
    Tablet,
    Bcm4356,
    Bcm43602,
    Bcm4366,
    Bcm4371,
    Cyw54591,
}

/// What each one is like.
pub struct Traits {
    pub product: u16,
    pub chip: u32,
    pub revision: u32,
    pub pci: u32,
    common: u32,
    has_new_processor: bool,
    base: u32,
    size: u32,
    flags: u32,
    flows: u16,
    pub files: &'static [&'static str],
}

impl Kind {
    pub const ALL: [Self; 7] = [
        Self::Bcm4350,
        Self::Tablet,
        Self::Bcm4356,
        Self::Bcm43602,
        Self::Bcm4366,
        Self::Bcm4371,
        Self::Cyw54591,
    ];

    pub fn traits(self) -> Traits {
        const IN_COMPUTER: u32 = 1 << 16;
        const SHORT: u32 = 1 << 20;
        const WORDS: u32 = 1 << 25;
        const WAITS: u32 = 1 << 28;
        const BELLS: u32 = 1 << 31;
        let usual = Traits {
            product: 0x43A3,
            chip: 0x4350,
            revision: 8,
            pci: 7,
            common: 48,
            has_new_processor: false,
            base: 0x18_0000,
            size: 0xC_0000,
            flags: 5,
            flows: 42,
            files: &["brcm/brcmfmac4350-pcie.bin"],
        };
        match self {
            Self::Bcm4350 => usual,
            Self::Tablet | Self::Bcm4356 => Traits {
                product: 0x43EC,
                chip: 0x4356,
                revision: 2,
                flags: 5 | IN_COMPUTER,
                files: match self {
                    Self::Bcm4356 => &[
                        "cypress/cyfmac4356-pcie.bin",
                        "cypress/cyfmac4356-pcie.clm_blob",
                    ],
                    _ => &[
                        "cypress/cyfmac4356-pcie.bin",
                        "cypress/cyfmac4356-pcie.clm_blob",
                        "brcm/brcmfmac4356-pcie.Xiaomi Inc-Mipad2.txt",
                    ],
                },
                ..usual
            },
            Self::Bcm43602 => Traits {
                product: 0x43BA,
                chip: 43602,
                revision: 1,
                pci: 14,
                size: 0xF_0000,
                files: &["brcm/brcmfmac43602-pcie.bin"],
                ..usual
            },
            Self::Bcm4366 => Traits {
                product: 0x43C3,
                chip: 0x4366,
                revision: 4,
                pci: 15,
                has_new_processor: true,
                base: 0x20_0000,
                size: 0x24_0000,
                flags: 6 | IN_COMPUTER | SHORT | WORDS,
                files: &["brcm/brcmfmac4366c-pcie.bin"],
                ..usual
            },
            Self::Bcm4371 => Traits {
                product: 0x440D,
                chip: 0x4371,
                flags: 6,
                // Fewer than there are priorities.
                flows: 2,
                files: &["brcm/brcmfmac4371-pcie.bin"],
                ..usual
            },
            Self::Cyw54591 => Traits {
                product: 0x4417,
                chip: 0x4355,
                revision: 13,
                pci: 64,
                common: 65,
                base: 0x16_0000,
                size: 0x10_0000,
                flags: 7 | IN_COMPUTER | SHORT | WAITS | BELLS,
                files: &[
                    "cypress/cyfmac54591-pcie.bin",
                    "cypress/cyfmac54591-pcie.clm_blob",
                ],
                ..usual
            },
        }
    }

    fn how(self) -> How {
        let usual = How {
            mac: OWN,
            limits: None,
            is_old_dialect: false,
            scan_version: None,
            wireless_version: None,
            join_version: None,
            protects_orders: false,
            has_long_events: true,
            has_five: true,
            refuses: Vec::new(),
            is_mute: None,
            says: HashMap::new(),
        };
        let limits = Some([&b"BLOB"[..], &dice(5, 3500)].concat());
        match self {
            Self::Bcm4350 => How {
                is_old_dialect: true,
                has_long_events: false,
                ..usual
            },
            Self::Tablet => How {
                limits,
                scan_version: Some(2),
                ..usual
            },
            Self::Bcm4356 => How {
                limits,
                protects_orders: true,
                ..usual
            },
            Self::Bcm43602 => usual,
            Self::Bcm4366 => How {
                protects_orders: true,
                wireless_version: Some((10, 1)),
                ..usual
            },
            Self::Bcm4371 => How {
                has_five: false,
                scan_version: Some(4),
                ..usual
            },
            Self::Cyw54591 => How {
                limits,
                protects_orders: true,
                scan_version: Some(3),
                wireless_version: Some((17, 0)),
                ..usual
            },
        }
    }

    pub fn board(self) -> Board {
        let computer = match self {
            Self::Tablet => Computer {
                maker: "Xiaomi Inc".into(),
                product: "Mipad2".into(),
                ..Computer::default()
            },
            _ => Computer::default(),
        };
        Board {
            product: self.traits().product,
            maker: 0x14E4,
            model: 0x61,
            segment: 0,
            bus: 3,
            computer,
            spare: [2, 9, 9, 9, 9, 9],
        }
    }
}

/// Bytes that look like nothing.
pub fn dice(seed: u32, size: usize) -> Vec<u8> {
    let mut dice = Dice(seed);
    (0..size).map(|_| dice.next() as u8).collect()
}

pub struct Dice(pub u32);

impl Dice {
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 >> 3
    }
}

pub const SETTINGS: &[u8] =
    b"# of the board\r\nmanfid=0x2d0\r\n boardrev=0x1101\nccode=X2 # nowhere\nRAW1=1\n";
const OWN_SETTINGS: &[u8] = b"manfid=0x2d0\0boardrev=0x1101\0ccode=X2 \0";

/// A program that is not one, with the marks that the real ones have.
fn made_up(kind: Kind) -> Vec<u8> {
    let mut data = dice(kind as u32 + 1, 0x5003);
    data[..4].copy_from_slice(&0xB83E_F000_u32.to_le_bytes());
    if kind == Kind::Bcm4366 {
        data[0x6C..0x70].copy_from_slice(b"RAMS");
        data[0x70..0x74].copy_from_slice(&0x24_0000_u32.to_le_bytes());
    }
    let end = data.len() - 40;
    data[end..].fill(0);
    // Each maker writes it in its own way.
    let is_new = matches!(kind, Kind::Tablet | Kind::Bcm4356 | Kind::Cyw54591);
    let name = if is_new {
        b"FWID 01-deadbeef\0"
    } else {
        b"FWID: 01-deadbeef"
    };
    data[end..end + name.len()].copy_from_slice(name);
    data
}

#[derive(Clone, Copy, Default)]
struct Held {
    how: u32,
    is_reset: bool,
}

#[derive(Clone, Copy, Default)]
struct Ring {
    address: u32,
    count: u16,
    size: u16,
    /// How far each one has got, as it knows.
    own: u16,
}

pub struct Fake {
    pub kind: Kind,
    traits: Traits,
    pub now: u64,
    pub is_gone: bool,
    /// It is taken out when it has been touched so many times.
    pub goes_after: Option<u32>,
    pub files: Vec<Vec<u8>>,
    pub program: Program,
    /// How many times its program does not begin.
    pub fails_to_start: u32,
    /// The program says that what it says of itself is there.
    pub says_place: Option<u32>,
    pub says_flags: Option<u32>,
    pub says_rings: Option<Vec<u8>>,
    pub skip: u32,
    /// It does not say that it has finished sending.
    pub holds: bool,
    pub starts: u32,
    /// It does not look at its rings.
    pub is_deaf: bool,
    /// It has said things that are not so, and the computer has believed them.
    pub is_confused: bool,
    first_settings: Vec<u8>,
    config: HashMap<u32, u32>,
    /// What an old one has lost when it was reset.
    lost: HashSet<u32>,
    inner: u32,
    held: HashMap<u32, Held>,
    registers: HashMap<u32, u32>,
    tcm: Vec<u8>,
    pub memory: Vec<u8>,
    begins_at: Option<u64>,
    pub is_running: bool,
    events: u32,
    is_ready: bool,
    rings: Vec<Ring>,
    flows: HashMap<u16, Ring>,
    given: VecDeque<(u32, u32)>,
    answers: VecDeque<(u32, u32)>,
    news: VecDeque<(u32, u32)>,
    words: Vec<u32>,
    held_frames: Vec<(u32, u16)>,
    pub most_sent: usize,
}

const RADIO: u32 = START + 0x1000;
const PROCESSOR: u32 = START + 0x2000;
const PCI: u32 = START + 0x3000;
const RAM: u32 = START + 0x4000;
const RADIO_2: u32 = START + 0x5000;

impl Fake {
    pub fn new(kind: Kind) -> Self {
        let traits = kind.traits();
        let how = kind.how();
        let mut files = vec![made_up(kind)];
        files.extend(how.limits.clone());
        if kind == Kind::Tablet {
            files.push(SETTINGS.to_vec());
        }
        let end = (traits.base + traits.size) as usize;
        let mut fake = Self {
            kind,
            now: 1000,
            is_gone: false,
            goes_after: None,
            files,
            program: Program::new(how),
            fails_to_start: 0,
            says_place: None,
            says_flags: None,
            says_rings: None,
            skip: 0,
            holds: false,
            starts: 0,
            is_deaf: false,
            is_confused: false,
            first_settings: Vec::new(),
            config: HashMap::from([(0, u32::from(traits.product) << 16 | 0x14E4), (0xBC, LINK)]),
            lost: HashSet::new(),
            inner: 0,
            held: HashMap::new(),
            registers: HashMap::new(),
            tcm: vec![0xA5; end.next_power_of_two()],
            memory: vec![0x5A; MEMORY],
            begins_at: None,
            is_running: false,
            events: 0,
            is_ready: false,
            rings: Vec::new(),
            flows: HashMap::new(),
            given: VecDeque::new(),
            answers: VecDeque::new(),
            news: VecDeque::new(),
            words: Vec::new(),
            held_frames: Vec::new(),
            most_sent: 0,
            traits,
        };
        fake.turn_on();
        fake
    }

    /// As it is when it receives power: its processor does something of its own.
    fn turn_on(&mut self) {
        let on = Held {
            how: 1,
            is_reset: false,
        };
        self.held = [START, RADIO, RADIO_2, PROCESSOR, PCI, RAM]
            .map(|one| (one, on))
            .into();
        self.registers.clear();
        self.stop_program();
        if self.traits.has_new_processor {
            self.held.get_mut(&RAM).unwrap().is_reset = true;
        }
    }

    fn stop_program(&mut self) {
        (self.is_running, self.begins_at, self.is_ready) = (false, None, false);
        self.rings.clear();
        self.flows.clear();
        self.given.clear();
        self.answers.clear();
        self.news.clear();
        self.words.clear();
        self.held_frames.clear();
        self.events = 0;
        self.program.restart();
    }

    /// Its program stops on its own, and says so.
    pub fn fall(&mut self) {
        self.words.push(1 << 28);
        self.flush();
    }

    /// It asks to sleep. It has to be allowed.
    pub fn ask_to_sleep(&mut self) {
        self.words.push(2);
        self.flush();
    }

    fn end(&self) -> u32 {
        self.traits.base + self.traits.size
    }

    fn touch(&mut self) -> bool {
        if let Some(count) = &mut self.goes_after {
            if *count == 0 {
                self.is_gone = true;
            } else {
                *count -= 1;
            }
        }
        if self.is_gone {
            return false;
        }
        if self.begins_at.is_some_and(|time| self.now >= time) {
            self.begins_at = None;
            self.begin();
        }
        true
    }

    fn list(&self) -> Vec<u32> {
        let traits = &self.traits;
        let mut all = Vec::new();
        let mut add = |kind: u32, revision: u32, base: u32, commands: bool| {
            let (masters, slaves) = if commands { (1, 0) } else { (0, 1) };
            all.push(0x4BF << 20 | kind << 8 | 1);
            all.push(revision << 24 | slaves << 19 | masters << 14 | 1 << 9 | masters << 4 | 1);
            if commands {
                all.push(0x103);
            }
            all.push(base | 5);
            // A second place, that is not that of its registers.
            all.push(0x1900_0000 | 3 << 4 | 0x40 | 5);
            all.push(0x8_0000);
            all.push((base + WRAPPER) | if commands { 0xC0 } else { 0x80 } | 5);
        };
        add(0x800, traits.common, START, false);
        add(0x812, 42, RADIO, true);
        if self.kind == Kind::Bcm4371 {
            add(0x812, 42, RADIO_2, true);
        }
        add(
            if traits.has_new_processor {
                0x847
            } else {
                0x83E
            },
            7,
            PROCESSOR,
            true,
        );
        add(0x83C, traits.pci, PCI, true);
        if traits.has_new_processor {
            add(0x849, 11, RAM, false);
        } else {
            add(0x80E, 24, RAM, false);
        }
        all.push(0xF);
        all
    }

    fn page_and(&self, at: u32) -> u32 {
        match at {
            0..0x1000 => self.config.get(&0x80).copied().unwrap_or(0) + at,
            // The newest ones always have there the part that talks with the computer.
            0x2000..0x3000 if self.traits.pci >= 64 => PCI + at - 0x2000,
            _ => panic!("there is nothing in {at:x}"),
        }
    }

    fn read(&mut self, at: u32) -> u32 {
        if !self.touch() {
            return !0;
        }
        let address = self.page_and(at);
        if address >= LIST {
            return self.list()[((address - LIST) / 4) as usize];
        }
        let (base, at) = (address & !0xFFF, address & 0xFFF);
        if base >= START + WRAPPER {
            let held = self.held[&(base - WRAPPER)];
            return match at {
                0x408 => held.how,
                0x800 => held.is_reset.into(),
                _ => panic!("{address:x}"),
            };
        }
        let held = self.held[&base];
        assert!(
            !held.is_reset || base == PROCESSOR,
            "{address:x} is stopped"
        );
        let traits = &self.traits;
        let selected = |at| self.registers.get(&at).copied().unwrap_or(0);
        match (base, at) {
            (START, 0) => 1 << 28 | traits.revision << 16 | traits.chip,
            (START, 0xFC) => LIST,
            // Four banks and three more, of which the last one is counted finely.
            (PROCESSOR, 0x04) => 3 << 4 | 4,
            (PROCESSOR, 0x44) => {
                let (bank, unit) = (selected(PROCESSOR + 0x40), 0x2000);
                let last = traits.size - 6 * 0x1_C000;
                match bank {
                    0..6 => 0x1_C000 / unit - 1,
                    6 if last / 1024 <= 128 => 1 << 9 | (last / 1024 - 1),
                    6 => last / unit - 1,
                    _ => panic!("there is no such bank"),
                }
            }
            (RAM, 0) => 1 << 5 | 18,
            (RAM, 0x40) => {
                assert!((1..19).contains(&selected(RAM + 0x10)));
                0x2_0000 / 0x2000 - 1
            }
            (PCI, 0x124) => 0x1234_0000 | self.inner,
            (PCI, 0x48 | 0xC30) => {
                assert_eq!(at == 0xC30, traits.pci >= 64);
                self.events
            }
            _ => self.registers.get(&address).copied().unwrap_or(0),
        }
    }

    fn write(&mut self, at: u32, value: u32) {
        if !self.touch() {
            return;
        }
        let address = self.page_and(at);
        let (base, at) = (address & !0xFFF, address & 0xFFF);
        if base >= START + WRAPPER {
            return self.hold(base - WRAPPER, at, value);
        }
        let is_new = self.traits.pci >= 64;
        match (base, at) {
            (START, 0x80) => {
                assert_eq!(self.config[&0xBC] & 3, 0, "the bus would be left asleep");
                if self.traits.common >= 65 {
                    if value & 0x0FFF_FFFF == 0 {
                        return;
                    }
                    let which = if self.traits.pci < 66 { 0x9 } else { 1 };
                    assert_eq!(value >> 28, which);
                }
                self.reset();
            }
            (PCI, 0x120) => self.inner = value,
            (PCI, 0x124) => {
                if self.inner != 0x814 {
                    assert_eq!(value, 0x1234_0000 | self.inner);
                }
                self.lost.remove(&self.inner);
                self.registers.insert(PCI + 0x1000_0000 + self.inner, value);
            }
            (PCI, 0x48 | 0xC30) => self.events &= !value,
            (PCI, 0x4C | 0xC34) => {
                assert_eq!(
                    (at == 0xC34, value),
                    (is_new, 0),
                    "nobody attends to interruptions"
                );
            }
            (PCI, 0x140 | 0x144 | 0xA20 | 0xA24) => {
                let has_others = self.flags() >> 31 != 0;
                assert_eq!(at >= 0xA20, has_others);
                if at & 4 != 0 {
                    self.is_ready = true;
                }
                self.work();
            }
            (PCI, _) => panic!("{address:x}"),
            _ => {
                self.registers.insert(address, value);
                // The bank that is chosen, and that all of it is used.
                if (base, at) == (PROCESSOR, 0x4C) {
                    let bank = self.registers[&(PROCESSOR + 0x40)];
                    self.registers.insert(0x100 + bank, value);
                }
            }
        }
    }

    fn reset(&mut self) {
        self.turn_on();
        self.tcm.fill(0xA5);
        self.config.insert(0x80, START);
        if self.traits.pci <= 13 {
            let all = [
                0x4, 0x4C, 0x58, 0x5C, 0x60, 0x64, 0xDC, 0x228, 0x248, 0x4E0, 0x4F4,
            ];
            self.lost = all.into();
        }
        self.lost.insert(0x4E0);
    }

    fn hold(&mut self, base: u32, at: u32, value: u32) {
        let held = self.held.get_mut(&base).unwrap();
        match at {
            0x408 => held.how = value,
            0x800 => {
                // It only goes in and out with its clock forced.
                assert_eq!(held.how & 3, 3, "{base:x}");
                held.is_reset = value & 1 != 0;
            }
            _ => panic!("{base:x} {at:x}"),
        }
        let held = *held;
        if base == PROCESSOR {
            if held.is_reset || held.how & 0x20 != 0 {
                if self.is_running {
                    self.stop_program();
                }
            } else if held.how & 3 == 1 && !self.is_running && self.begins_at.is_none() {
                self.let_go();
            }
        }
    }

    fn is_halted(&self) -> bool {
        self.held[&PROCESSOR].how & 0x20 != 0
    }

    /// Its processor begins with what there is in its memory: it has to be what it needs.
    fn let_go(&mut self) {
        self.starts += 1;
        let base = self.traits.base as usize;
        let program = &self.files[0];
        assert!(
            self.tcm[base..].starts_with(program),
            "it is not its program"
        );
        assert_eq!(self.tcm[..4], program[..4]);
        assert!(self.lost.is_empty(), "{:x?}", self.lost);
        assert_eq!(self.config[&0xBC], LINK);
        if self.traits.chip == 43602 {
            assert_eq!([self.registers[&0x105], self.registers[&0x107]], [0, 0]);
            assert_eq!(self.held[&RAM].how, 1);
        }
        let end = self.end() as usize;
        if self.kind == Kind::Tablet && self.files[2] == SETTINGS {
            let words = OWN_SETTINGS.len() / 4 + 1;
            let mut expected = OWN_SETTINGS.to_vec();
            expected.resize(words * 4, 0);
            expected.extend(((!words << 16 | words) as u32).to_le_bytes());
            assert_eq!(self.tcm[end - expected.len()..end], expected);
        } else if self.kind != Kind::Tablet {
            assert_eq!(self.tcm[end - 4..end], [0; 4]);
        }
        let words = usize::from(half(&self.tcm, end - 4));
        if words > 0 {
            self.first_settings = self.tcm[end - 4 - words * 4..end - 4].to_vec();
        }
        if self.fails_to_start > 0 {
            self.fails_to_start -= 1;
            return;
        }
        self.begins_at = Some(self.now + 300);
    }

    fn flags(&self) -> u32 {
        self.says_flags.unwrap_or(self.traits.flags)
    }

    fn shared(&self) -> u32 {
        self.end() - 0x4000
    }

    fn begin(&mut self) {
        self.is_running = true;
        let at = self.shared();
        let end = self.end() as usize - 4;
        self.tcm[at as usize..end].fill(0);
        let is_new = self.flags() as u8 >= 6;
        self.put(at, self.flags());
        self.put(at + 32, 128 << 16);
        self.put(at + 36, self.skip);
        self.put(at + 40, at + 0x1000);
        self.put(at + 44, at + 0x1004);
        self.put(at + 48, at + 0x100);
        let rings = at + 0x100;
        self.put(rings, at + 0x200);
        // The marks, if they are here.
        for number in 0..4 {
            self.put(rings + 4 + 4 * number, at + 0x2000 + 0x400 * number);
        }
        let flows = self.traits.flows;
        let counts = if is_new {
            [flows, flows + 2, 3, 0]
        } else {
            [flows + 2, 0, 0, 0]
        };
        let counts: Vec<u8> = counts.into_iter().flat_map(u16::to_le_bytes).collect();
        self.tcm[rings as usize + 52..][..8].copy_from_slice(&counts);
        if let Some(said) = self.says_rings.clone() {
            self.tcm[rings as usize..][..said.len()].copy_from_slice(&said);
        }
        let place = self.says_place.unwrap_or(at);
        self.put(self.end() - 4, place);
    }

    fn put(&mut self, at: u32, value: u32) {
        self.tcm[at as usize..][..4].copy_from_slice(&value.to_le_bytes());
    }

    fn number(&self, at: u32) -> u32 {
        word(&self.tcm, at as usize)
    }

    /// The memory of the computer, as the card sees it.
    fn outside(&self, address: u32) -> usize {
        address.checked_sub(ADDRESS).expect("it is not of the card") as usize
    }

    /// Where how far a ring has got is: of the four kinds, that of its number.
    fn mark(&self, kind: u32, number: u32) -> (bool, usize, usize) {
        let rings = self.shared() + 0x100;
        let flags = self.flags();
        if flags >> 16 & 1 != 0 {
            let step = if flags >> 20 & 1 != 0 { 2 } else { 4 };
            let address = self.number(rings + 20 + 8 * kind);
            (true, self.outside(address) + step * number as usize, step)
        } else {
            (
                false,
                (self.number(rings + 4 + 4 * kind) + 4 * number) as usize,
                2,
            )
        }
    }

    fn get_mark(&self, kind: u32, number: u32) -> u16 {
        let (is_outside, at, _) = self.mark(kind, number);
        half(if is_outside { &self.memory } else { &self.tcm }, at)
    }

    fn set_mark(&mut self, kind: u32, number: u32, value: u16) {
        let (is_outside, at, step) = self.mark(kind, number);
        let all = if is_outside {
            &mut self.memory
        } else {
            &mut self.tcm
        };
        all[at..at + step].copy_from_slice(&u32::from(value).to_le_bytes()[..step]);
    }

    fn is_short(&self) -> bool {
        (self.flags() as u8) < 7
    }

    /// Learns where the rings are, the first time that it is called.
    fn learn_rings(&mut self) {
        if !self.rings.is_empty() {
            return;
        }
        let sizes = if self.is_short() {
            [40, 32, 24, 16, 32]
        } else {
            [40, 32, 24, 24, 40]
        };
        let start = self.shared() + 0x200;
        for number in 0..5 {
            let at = start + 16 * number;
            let ring = Ring {
                address: self.number(at + 8),
                count: half(&self.tcm, at as usize + 4),
                size: half(&self.tcm, at as usize + 6),
                own: 0,
            };
            assert_eq!(ring.size, sizes[number as usize]);
            let end = self.outside(ring.address) + usize::from(ring.count) * usize::from(ring.size);
            assert!(ring.count > 8 && end <= MEMORY);
            self.rings.push(ring);
        }
        let own = self.shared();
        for (at, size) in [(52, 8), (64, 1024)] {
            assert_eq!(self.number(own + at), size);
            assert!(self.outside(self.number(own + at + 4)) < MEMORY);
        }
        if self.flags() as u8 >= 6 {
            let can = self.number(own + 84);
            assert_eq!(can & 0xFF, self.flags() & 0xFF);
            assert_eq!(can >> 12 & 1, 1);
            assert_eq!(can >> 10 & 1, self.flags() >> 28 & 1);
            assert_eq!(can >> 16 & 1, self.flags() >> 31);
        }
    }

    /// What there is new in a ring that goes to the card.
    fn take(&mut self, mut ring: Ring, number: u16) -> (Ring, Vec<Vec<u8>>) {
        let write = self.get_mark(0, number.into());
        assert!(write < ring.count);
        let mut all = Vec::new();
        while ring.own != write {
            let at = self.outside(ring.address) + usize::from(ring.own) * usize::from(ring.size);
            all.push(self.memory[at..at + usize::from(ring.size)].to_vec());
            ring.own = (ring.own + 1) % ring.count;
        }
        self.set_mark(1, number.into(), ring.own);
        (ring, all)
    }

    fn work(&mut self) {
        assert!(self.is_running);
        if self.is_deaf {
            return;
        }
        self.learn_rings();
        for number in 0..2 {
            let (ring, all) = self.take(self.rings[usize::from(number)], number);
            self.rings[usize::from(number)] = ring;
            for one in all {
                self.obey(&one);
            }
        }
        let mut flows: Vec<u16> = self.flows.keys().copied().collect();
        flows.sort_unstable();
        for number in flows {
            let (ring, all) = self.take(self.flows[&number], number);
            self.flows.insert(number, ring);
            for one in all {
                self.send(&one, number);
            }
        }
        self.flush();
    }

    fn obey(&mut self, one: &[u8]) {
        assert_eq!(
            word(one, 24 + 4) & if one[0] == 9 || one[0] == 0x11 { !0 } else { 0 },
            0
        );
        match one[0] {
            0x11 => {
                let place = (word(one, 4), word(one, 24));
                assert_eq!(half(one, 10), 2048);
                assert!(self.is_confused || !self.given.contains(&place));
                self.given.push_back(place);
                assert!(self.is_confused || self.given.len() <= 128);
            }
            0x0B | 0x0D => {
                let place = (word(one, 4), word(one, 16));
                assert_eq!(half(one, 8), 8192);
                let list = if one[0] == 0x0B {
                    &mut self.answers
                } else {
                    &mut self.news
                };
                assert!(self.is_confused || !list.contains(&place));
                list.push_back(place);
            }
            0x09 => {
                let waits = self.flags() >> 28 & 1 != 0;
                assert!(self.is_ready || !waits);
                let (number, order) = (word(one, 8), half(one, 12));
                let (given, room) = (usize::from(half(one, 14)), usize::from(half(one, 16)));
                let at = self.outside(word(one, 24));
                let data = self.memory[at..at + given].to_vec();
                assert!(given <= 1518);
                // Its size is that of what is given, and what fills it up is nothing.
                let Some(answer) = self.program.order(number, &data, room.max(given)) else {
                    return;
                };
                let (status, data) = match answer {
                    Ok(data) => (0, data),
                    Err(status) => (status, Vec::new()),
                };
                let (id, address) = self
                    .answers
                    .pop_front()
                    .expect("there is no room to answer");
                let at = self.outside(address);
                self.memory[at..at + data.len()].copy_from_slice(&data);
                let mut message = start(0x0C, id, status as i16);
                message.extend((data.len() as u16).to_le_bytes());
                message.extend(order.to_le_bytes());
                message.extend(number.to_le_bytes());
                self.answer(2, message);
            }
            0x03 => {
                let number = half(one, 22);
                assert!((2..2 + self.traits.flows).contains(&number));
                assert_eq!(one[14..20], self.program.how.mac);
                assert_eq!((half(one, 28), half(one, 30)), (512, 48));
                let ring = Ring {
                    address: word(one, 32),
                    count: 512,
                    size: 48,
                    own: 0,
                };
                assert!(self.flows.insert(number, ring).is_none());
                self.set_mark(1, number.into(), 0);
                let mut message = start(0x04, 0, 0);
                message[10..12].copy_from_slice(&number.to_le_bytes());
                self.answer(2, message);
            }
            0x23 => self.words.push(word(one, 8) << 8),
            other => panic!("{other:x}"),
        }
    }

    fn send(&mut self, one: &[u8], flow: u16) {
        assert_eq!((one[0], one[22] & 1, one[23]), (0x0F, 1, 1));
        let size = usize::from(half(one, 42));
        let at = self.outside(word(one, 32));
        let frame = [&one[8..22], &self.memory[at..at + size]].concat();
        self.program.send(&frame);
        self.held_frames.push((word(one, 4), flow));
        self.most_sent = self.most_sent.max(self.held_frames.len());
        if !self.holds {
            self.release();
        }
    }

    /// Says that it has finished sending what it had.
    pub fn release(&mut self) {
        for (id, flow) in std::mem::take(&mut self.held_frames) {
            let mut message = start(0x10, id, 0);
            message[10..12].copy_from_slice(&flow.to_le_bytes());
            self.answer(3, message);
        }
    }

    /// Writes a message in one of the rings that the computer reads.
    pub fn answer(&mut self, ring: usize, mut message: Vec<u8>) {
        let one = self.rings[ring];
        message.splice(..0, vec![0; self.skip as usize]);
        message.resize(one.size.into(), 0);
        let next = (one.own + 1) % one.count;
        assert_ne!(
            next,
            self.get_mark(3, ring as u32 - 2),
            "it does not read what it is told"
        );
        let at = self.outside(one.address) + usize::from(one.own) * usize::from(one.size);
        self.memory[at..at + message.len()].copy_from_slice(&message);
        self.rings[ring].own = next;
        self.set_mark(2, ring as u32 - 2, next);
        self.events |= if self.traits.pci >= 64 { 1 } else { 1 << 16 };
    }

    /// Says what the program has to say, while there is where.
    pub fn flush(&mut self) {
        if !self.is_running || self.rings.is_empty() {
            return;
        }
        let uses_words = (self.flags() as u8) < 6 || self.flags() >> 25 & 1 != 0;
        let at = self.shared() + 0x1004;
        if let Some(word) = self
            .words
            .iter()
            .position(|one| one & 0xFF == *one || *one >= 1 << 28)
        {
            if !uses_words {
                let word = self.words.remove(word);
                let mut message = start(0x24, 0, 0);
                message.extend(word.to_le_bytes());
                self.answer(2, message);
            } else if self.number(at) == 0 {
                let word = self.words.remove(word);
                self.put(at, word);
                self.events |= 0x100;
            }
        }
        while let Some(out) = self.program.out.pop_front() {
            let list = match out {
                Out::News(_) => &mut self.news,
                Out::Frame(_) => &mut self.given,
            };
            let Some((id, address)) = list.pop_front() else {
                self.program.out.push_front(out);
                return;
            };
            let skip = self.skip as usize;
            let at = self.outside(address) + skip;
            let (Out::News(data) | Out::Frame(data)) = &out;
            self.memory[at..at + data.len()].copy_from_slice(data);
            let size = (data.len() as u16).to_le_bytes();
            match out {
                Out::News(_) => {
                    let mut message = start(0x0E, id, 0);
                    message.extend(size);
                    self.answer(2, message);
                }
                Out::Frame(_) => {
                    let mut message = start(0x12, id, 0);
                    message.extend([0; 2]);
                    message.extend(size);
                    self.answer(4, message);
                }
            }
        }
    }

    pub fn set_chip(&mut self, chip: u32, revision: u32) {
        (self.traits.chip, self.traits.revision) = (chip, revision);
    }

    /// The settings of its board, as they were brought to it.
    pub fn settings(&self) -> String {
        let end = self.end() as usize;
        let all = self.first_settings.clone();
        assert!(all.len() <= end);
        let all = String::from_utf8(all).unwrap();
        all.trim_end_matches('\0').replace('\0', "|")
    }

    /// Whether it has been allowed to sleep, and how many times.
    pub fn allowed(&self) -> usize {
        self.words.iter().filter(|one| **one == 2 << 8).count()
    }
}

fn start(kind: u8, id: u32, status: i16) -> Vec<u8> {
    let mut all = vec![kind, 0, 0, 0];
    all.extend(id.to_le_bytes());
    all.extend(status.to_le_bytes());
    all.extend([0; 2]);
    all
}

pub type Shared = Rc<RefCell<Fake>>;

/// The card, in its slot.
pub struct InSlot(pub Shared);

impl Clock for InSlot {
    fn now(&self) -> u64 {
        self.0.borrow().now
    }

    fn rest(&mut self, _: u64) {
        self.0.borrow_mut().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.0.borrow_mut().now += milliseconds;
    }
}

impl wifi_card::Slot for InSlot {
    fn read(&mut self, register: u32) -> u32 {
        self.0.borrow_mut().read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.0.borrow_mut().write(register, value);
    }

    fn address(&self) -> u32 {
        ADDRESS
    }

    fn word(&mut self, at: usize) -> u32 {
        assert_eq!(at % 4, 0);
        word(&self.0.borrow().memory, at)
    }

    fn set_word(&mut self, at: usize, value: u32) {
        self.store(at, &value.to_le_bytes());
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        target.copy_from_slice(&self.0.borrow().memory[at..at + target.len()]);
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        self.0.borrow_mut().memory[at..at + data.len()].copy_from_slice(data);
    }
}

impl pci::Slot for InSlot {
    fn configuration(&mut self, at: u32) -> u32 {
        let mut fake = self.0.borrow_mut();
        if !fake.touch() {
            return !0;
        }
        fake.config.get(&at).copied().unwrap_or(0)
    }

    fn set_configuration(&mut self, at: u32, value: u32) {
        let mut fake = self.0.borrow_mut();
        if !fake.touch() {
            return;
        }
        if at == 0x98 {
            // It takes what was left for it.
            let place = fake.shared() + 0x1000;
            let word = fake.number(place);
            fake.put(place, 0);
            if word != 0 {
                fake.words.push(word << 8);
            }
            return;
        }
        assert!(matches!(at, 0x80 | 0x94 | 0xBC), "{at:x}");
        fake.config.insert(at, value);
    }

    fn size(&self) -> u32 {
        self.0.borrow().tcm.len() as u32
    }

    fn half(&mut self, at: u32) -> u16 {
        assert_eq!(at % 2, 0);
        let mut fake = self.0.borrow_mut();
        if fake.touch() {
            half(&fake.tcm, at as usize)
        } else {
            !0
        }
    }

    fn set_half(&mut self, at: u32, value: u16) {
        assert_eq!(at % 2, 0);
        let mut fake = self.0.borrow_mut();
        if fake.touch() {
            fake.tcm[at as usize..][..2].copy_from_slice(&value.to_le_bytes());
        }
    }

    fn number(&mut self, at: u32) -> u32 {
        assert_eq!(at % 4, 0);
        let mut fake = self.0.borrow_mut();
        if fake.touch() { fake.number(at) } else { !0 }
    }

    fn set_number(&mut self, at: u32, value: u32) {
        assert_eq!(at % 4, 0);
        let mut fake = self.0.borrow_mut();
        if fake.touch() {
            assert!(fake.is_running || fake.is_halted());
            fake.put(at, value);
        }
    }

    fn bring(&mut self, at: u32, data: &[u8]) {
        assert_eq!(at % 4, 0);
        let mut fake = self.0.borrow_mut();
        if fake.touch() {
            assert!(
                fake.is_halted() && !fake.is_running,
                "its processor is using it"
            );
            let radio = fake.held[&RADIO];
            assert!(radio.is_reset, "its radio is using it");
            fake.tcm[at as usize..][..data.len()].copy_from_slice(data);
        }
    }
}

pub fn made(kind: Kind) -> (Chip<InSlot>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(kind)));
    let chip = Chip::new(InSlot(fake.clone()), kind.board()).unwrap();
    (chip, fake)
}

pub fn started(kind: Kind) -> (Chip<InSlot>, Shared) {
    let (mut chip, fake) = made(kind);
    let files = fake.borrow().files.clone();
    chip.start(&files).unwrap();
    (chip, fake)
}

impl world::Device for Chip<InSlot> {
    fn mac(&self) -> Mac {
        self.mac()
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.abilities()
    }

    fn skills(&self) -> wifi::security::Skills {
        self.skills()
    }

    fn hear(&mut self) -> Vec<Report> {
        self.receive().unwrap()
    }

    fn obey(&mut self, action: &Action) {
        self.perform(action).unwrap();
    }
}

impl world::Side for Fake {
    fn program(&mut self) -> &mut Program {
        &mut self.program
    }

    fn now(&self) -> u64 {
        self.now
    }

    fn flush(&mut self) {
        self.flush();
    }
}
