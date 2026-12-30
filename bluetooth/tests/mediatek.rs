//! The loading of the firmware against a made-up chip, which checks each step.

use bluetooth::mediatek::{Bus, Chip, Failure, is_one, prepare, reset};
use std::collections::HashMap;

/// What a request to a real one could give.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Stall;

#[derive(Default)]
struct Fake {
    registers: HashMap<u32, u32>,
    /// What it has to be told about each section, and what it has received of it.
    sections: Vec<(Vec<u8>, Vec<u8>)>,
    current: Option<usize>,
    /// The flags of the pieces of the current one.
    flags: Vec<u8>,
    answer: Option<Vec<u8>>,
    /// How many times it is asked before it answers.
    delay: u32,
    /// How many times it says that it is busy.
    busy: u32,
    is_loaded: bool,
    is_on: bool,
    is_mute: bool,
    slept: u64,
}

impl Fake {
    fn new(model: u32) -> Self {
        let registers = [(0x7001_0200, model), (0x8002_1004, 0x8A10_8A00)];
        Self {
            registers: registers.into(),
            ..Self::default()
        }
    }

    fn reply(&mut self, order: u8, state: u8) {
        if !self.is_mute {
            self.answer = Some(vec![0xE4, 5, 2, order, 1, 0, state]);
        }
    }

    fn order(&mut self, message: &[u8]) {
        assert!(self.answer.is_none(), "nobody has read the last answer");
        let [0x6F, 0xFC, size, 1, order, low, high, flag, data @ ..] = message else {
            panic!("{message:x?}");
        };
        assert_eq!(usize::from(*size), 5 + data.len());
        assert_eq!(
            usize::from(u16::from_le_bytes([*low, *high])),
            1 + data.len()
        );
        match (order, flag) {
            (1, 0) => {
                assert_eq!((data.len(), data[0]), (53, 0));
                if self.busy > 0 {
                    self.busy -= 1;
                    return self.reply(1, 1);
                }
                if self.is_loaded {
                    return self.reply(1, 2);
                }
                self.sections.push((data[1..].into(), Vec::new()));
                self.current = Some(self.sections.len() - 1);
                self.flags.clear();
                self.reply(1, 0);
            }
            (1, 1..=3) => {
                assert!(!data.is_empty() && data.len() <= 250);
                assert_eq!(*flag == 1, self.flags.is_empty());
                assert_ne!(self.flags.last(), Some(&3), "after the last one");
                self.flags.push(*flag);
                let current = self.current.expect("without saying which section");
                self.sections[current].1.extend(data);
                self.reply(1, 2);
            }
            (6, 0) => {
                assert_eq!(data, [1]);
                assert_eq!(self.registers.get(&0x7401_1890), Some(&0x0001_0001));
                self.is_on = true;
                self.reply(6, 0);
            }
            _ => panic!("{order} {flag}"),
        }
    }
}

impl Bus for Fake {
    type Error = Stall;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Stall> {
        let [kind, number, c, d, a, b, low, high] = request;
        assert_eq!(usize::from(u16::from_le_bytes([low, high])), data.len());
        let register = u32::from_le_bytes([a, b, c, d]);
        match (kind, number) {
            (0x20, 0) => self.order(data),
            (0xC0, 1) => {
                assert_eq!((register, data.len()), (48 << 16, 64));
                if self.delay > 0 {
                    self.delay -= 1;
                    return Ok(0);
                }
                let Some(answer) = self.answer.take() else {
                    return Ok(0);
                };
                data[..answer.len()].copy_from_slice(&answer);
                return Ok(answer.len());
            }
            (0xC0, 0x63) | (0xDE, 1) => {
                let value = self.registers.get(&register).copied().unwrap_or(0);
                data.copy_from_slice(&value.to_le_bytes());
            }
            (0x5E, 2) => {
                let value = u32::from_le_bytes(data.try_into().unwrap());
                self.registers.insert(register, value);
                if register == 0x7000_2610 && value & 1 != 0 {
                    self.is_loaded = false;
                    self.registers.insert(0x7000_2510, 0x100);
                }
            }
            _ => return Err(Stall),
        }
        Ok(data.len())
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.slept += milliseconds;
    }

    fn rest(&mut self) {}
}

/// A file like the real ones, with sections of those sizes.
fn file(sizes: &[usize]) -> Vec<u8> {
    let mut file = vec![0; 32 + 64];
    file[32 + 12..][..4].copy_from_slice(&(sizes.len() as u32).to_le_bytes());
    let mut start = file.len() + 64 * sizes.len();
    for (at, &size) in sizes.iter().enumerate() {
        let mut entry = [at as u8 + 1; 64];
        entry[4..8].copy_from_slice(&(start as u32).to_le_bytes());
        entry[16..20].copy_from_slice(&(size as u32).to_le_bytes());
        file.extend(entry);
        start += size;
    }
    for (at, &size) in sizes.iter().enumerate() {
        file.extend((0..size).map(|byte| (byte * 7 + at) as u8));
    }
    file
}

fn data(at: usize, size: usize) -> Vec<u8> {
    (0..size).map(|byte| (byte * 7 + at) as u8).collect()
}

#[test]
fn names_of_the_files() {
    let name = |model, flavor| {
        let mut chip = Fake::new(model);
        chip.registers.insert(0x7001_0020, flavor);
        if model == 0x7961 {
            chip.registers.insert(0x8002_1004, 0x8A10_8A01);
        }
        Chip::find(&mut chip).unwrap().file()
    };
    assert_eq!(name(0x7922, 0), "BT_RAM_CODE_MT7922_1_1_hdr.bin");
    assert_eq!(name(0x7961, 0), "BT_RAM_CODE_MT7961_1_2_hdr.bin");
    assert_eq!(name(0x7961, 0x80), "BT_RAM_CODE_MT7961_1a_2_hdr.bin");
    assert_eq!(name(0x7925, 0), "BT_RAM_CODE_MT7925_1_1_hdr.bin");
    assert_eq!(name(0x7902, 0), "BT_RAM_CODE_MT7902_1_1_hdr.bin");
    // The old ones, whose firmware goes in another way.
    let old = Chip::find(&mut Fake::new(0x7663));
    assert_eq!(old, Err(Failure::Model(0x7663)));
}

#[test]
fn who_is_one() {
    assert!(is_one(0x0489, 0xE0D8) && is_one(0x0E8D, 0x7961));
    assert!(!is_one(0x0489, 0xE0D7) && !is_one(0x8087, 0x0032));
}

#[test]
fn everything_arrives() {
    let mut chip = Fake::new(0x7922);
    chip.delay = 5;
    chip.busy = 3;
    // Exact multiples, one that fits in a single order and an empty one.
    prepare(&mut chip, &file(&[1000, 251, 0, 10])).unwrap();
    assert!(chip.is_on && chip.slept >= 400);
    let sections = &chip.sections;
    assert_eq!(sections.len(), 3);
    for (section, (at, size)) in sections.iter().zip([(0, 1000), (1, 251), (3, 10)]) {
        assert!(section.1 == data(at, size), "{at}");
        let mark = at as u8 + 1;
        assert_eq!(section.0.len(), 52);
        assert_eq!(section.0[4..8], (size as u32).to_le_bytes());
        assert!([&section.0[..4], &section.0[8..]].concat() == [mark; 48]);
    }
}

#[test]
fn it_was_already_there() {
    let mut chip = Fake::new(0x7922);
    chip.is_loaded = true;
    assert_eq!(prepare(&mut chip, &file(&[1000])), Ok(false));
    assert!(chip.is_on && chip.sections.is_empty());
    // And with a reset, it goes again.
    let model = Chip::find(&mut chip).unwrap();
    reset(&mut chip, model).unwrap();
    assert_eq!(prepare(&mut chip, &file(&[1000])), Ok(true));
    assert_eq!(chip.sections.len(), 1);
}

#[test]
fn what_goes_wrong_is_said() {
    let whole = file(&[1000, 20]);
    let mut chip = Fake::new(0x7922);
    for size in 0..whole.len() {
        let result = prepare(&mut chip, &whole[..size]);
        assert_eq!(result, Err(Failure::File), "{size}");
    }
    let mut strange = whole.clone();
    strange[32 + 12..][..4].fill(0xFF);
    assert_eq!(prepare(&mut chip, &strange), Err(Failure::File));
    assert!(chip.sections.is_empty(), "nothing is sent of a wrong file");
    chip.busy = u32::MAX;
    assert_eq!(prepare(&mut chip, &whole), Err(Failure::Refused));
    chip.is_mute = true;
    assert_eq!(prepare(&mut chip, &whole), Err(Failure::Silent));
}

/// With the real files, if they have been downloaded.
#[test]
fn the_real_ones_are_understood() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../third_party/linux-firmware");
    let names = [
        "mediatek/BT_RAM_CODE_MT7902_1_1_hdr.bin",
        "mediatek/BT_RAM_CODE_MT7922_1_1_hdr.bin",
        "mediatek/BT_RAM_CODE_MT7961_1_2_hdr.bin",
        "mediatek/BT_RAM_CODE_MT7961_1a_2_hdr.bin",
        "mediatek/mt7925/BT_RAM_CODE_MT7925_1_1_hdr.bin",
    ];
    for name in names {
        let Ok(file) = std::fs::read(format!("{folder}/{name}")) else {
            println!("{name} is not there");
            continue;
        };
        let mut chip = Fake::new(0x7922);
        prepare(&mut chip, &file).unwrap();
        let sizes: Vec<_> = chip
            .sections
            .iter()
            .map(|section| section.1.len())
            .collect();
        println!(
            "{name}: {} of {}, {sizes:?}",
            sizes.iter().sum::<usize>(),
            file.len()
        );
        assert!(!sizes.is_empty());
    }
}
