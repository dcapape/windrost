//! The first ones, with the radio in another chip: what it is told, against what the maker's way of working
//! it out gives. That was done apart, line by line as it is in the guide.

mod fake;

use fake::{Card, Fake, off};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::{Band, Channel};
use wifi_atheros::Model;
use wifi_atheros::Model::{Ar5416, Ar5418, Ar9160};

/// Where the board has what there is of each band.
const FIVE: usize = 128;
const TWO: usize = 232;

fn goes(model: Model, number: u8, change: impl Fn(&mut Fake)) -> (Card, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(model);
    change(&mut fake.borrow_mut());
    chip.start().unwrap();
    let band = if number > 14 { Band::Five } else { Band::Two };
    let network = Network {
        mac: [2, 0, 0, 0, 0, 9],
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind: Kind::Open,
        abilities: 1,
        interval: 100,
        elements: vec![1, 2, 0x82, 0x84],
        seen: 0,
    };
    chip.perform(&Action::Join(network)).unwrap();
    (chip, fake)
}

fn sum(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xCBF2_9CE4_8422_2325, |sum, byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

/// With one current in each step of the amplifier.
fn currents(fake: &mut Fake) {
    fake.write_old_board(|own| {
        for band in [FIVE, TWO] {
            own[band + 47..band + 49].copy_from_slice(&[3, 5]);
        }
    });
}

#[test]
fn what_the_radio_is_told() {
    const BANK: usize = 33;
    let of_bank = |rows: &[(u32, u32)]| sum(rows.iter().flat_map(|row| row.1.to_le_bytes()));
    for (model, number, expected, later) in [
        (Ar5416, 36, 0x7627_C3F9_5512_C5F2, None),
        (
            Ar5418,
            6,
            0x8FF7_D1E5_CD01_2AD6,
            Some(0x8FF7_D1E5_CD01_2AD6),
        ),
        (Ar5416, 1, 0x8FF7_D1E5_CD01_2AD6, Some(BIASED)),
        (Ar9160, 36, 0x77B6_87E5_E5C2_39B3, None),
        (Ar9160, 6, 0x5818_B7E6_A76D_7757, None),
    ] {
        let (_chip, fake) = goes(model, number, currents);
        let own = fake.borrow();
        let first = if model == Ar9160 { 32 } else { 37 };
        let (converter, told) = own.old.told.split_at(first);
        let last = if model == Ar9160 { 0x98CC } else { 0x98C4 };
        assert_eq!(converter[first - 1].0, last);
        let banks = [0x98B0, 0x98E0, 0x98B0, 0x98EC, 0x98B0, 0x98E0, 0x98F0];
        assert_eq!(told[..7].iter().map(|row| row.0).collect::<Vec<_>>(), banks);
        let third = if number > 14 {
            0x0140_0018
        } else {
            0x01C0_0018
        };
        assert_eq!(told[6].1, third);
        assert_eq!(told[7 + BANK - 1].0, 0x98D0);
        assert_eq!(of_bank(&told[7..7 + BANK]), expected, "{model:?} {number}");
        let end = &told[7 + BANK..];
        let usual = [(0x989C, 0x500), (0x989C, 0x800), (0x98CC, 0xE)];
        assert_eq!(end[..3], usual);
        let again = (end.len() > 3).then(|| of_bank(&end[3..]));
        assert_eq!(again, later, "{model:?} {number}");
    }
}
/// The sixth bank again, with the bias of the first channel.
const BIASED: u64 = 0xAEBB_99E8_57B7_7BE6;

#[test]
fn each_channel() {
    for (model, number, word) in [
        (Ar5416, 1, 0xD21),
        (Ar9160, 6, 0x2321),
        (Ar5418, 14, 0xB23),
        (Ar9160, 36, 0x3229),
        (Ar5416, 149, 0xBD29),
    ] {
        let (_chip, fake) = goes(model, number, |_| {});
        let own = fake.borrow();
        assert_eq!(own.register(0x98DC), word, "{model:?} {number}");
        assert_eq!(own.register(0xA204) >> 4 & 1, u32::from(number == 14));
        let is_five = number > 14;
        assert_eq!(own.register(0xA200), if is_five { 0 } else { 4 | 2 });
        let clock = match (model, is_five) {
            (Ar9160, false) => 0x1458,
            (Ar9160, true) => 0x1450,
            (_, false) => 0xEB,
            (_, true) => 0xEA,
        };
        assert_eq!(own.register(0x7014), clock);
        // The time that it waits between two turns: nine microseconds.
        assert_eq!(own.register(0x1070), 9 * if is_five { 40 } else { 44 });
    }
}

/// How much its amplifier is pushed, and the clock of the first ones of all.
#[test]
fn what_converts_the_signal() {
    let told = |model, number, change: &dyn Fn(&mut Fake)| {
        let (_chip, fake) = goes(model, number, change);
        let own = fake.borrow();
        [6, 7, 31].map(|at| own.old.told[at].1)
    };
    let levels = |usual: u8, all: [u16; 3]| {
        move |fake: &mut Fake| {
            fake.write_old_board(|own| {
                for band in [FIVE, TWO] {
                    own[band + 49] = usual;
                    for (at, level) in all.into_iter().enumerate() {
                        own[band + 72 + at * 2..][..2].copy_from_slice(&level.to_le_bytes());
                    }
                }
            });
        }
    };
    assert_eq!(told(Ar9160, 6, &levels(2, [0; 3]))[1] & 0x18, 2 << 3);
    assert_eq!(told(Ar9160, 36, &levels(1, [0; 3]))[0] & 0xC0, 1 << 6);
    // The first one up to the bin 130, and then others.
    let all = [1 << 14 | 100, 2 << 14 | 130, 3 << 14 | 150];
    assert_eq!(told(Ar9160, 1, &levels(0xFF, all))[1] & 0x18, 1 << 3);
    assert_eq!(told(Ar9160, 6, &levels(0xFF, all))[1] & 0x18, 2 << 3);
    assert_eq!(told(Ar9160, 11, &levels(0xFF, all))[1] & 0x18, 3 << 3);
    let is_first = |fake: &mut Fake| fake.version = 0xD1;
    assert_eq!(told(Ar5416, 6, &is_first)[2], 0);
    assert_eq!(told(Ar5416, 6, &|_| {})[2], 0x58);
}

/// Some have two antennas, the first one and the last one.
#[test]
fn without_the_second_antenna() {
    let (_chip, fake) = goes(Ar5416, 6, |fake| {
        fake.write_old_board(|own| own[18..20].fill(0b101));
    });
    let own = fake.borrow();
    assert_ne!(own.register(0xA268) & 0x40, 0);
    assert_eq!((own.register(0x99A4), own.register(0x832C)), (5, 5));
    // What is written of the second one goes to the place of the last one, and the other way round.
    let switches = [0x9960, 0xA960, 0xB960].map(|at| own.register(at));
    let written = [[1, 2, 3, 4], [0; 4], [5, 6, 7, 8]].map(u32::from_le_bytes);
    assert_eq!(switches, written);
    let (_chip, fake) = goes(Ar5416, 6, |_| {});
    let own = fake.borrow();
    assert_eq!(own.register(0xA268) & 0x40, 0);
    assert_eq!(own.register(0x99A4), 7);

    // Those with only 2.4 GHz say in a pin how many they have.
    for (model, pins, chains) in [(Ar5416, 1 << 14, 5), (Ar5416, 0, 7), (Ar5418, 1 << 14, 7)] {
        let (_chip, fake) = goes(model, 6, |fake| {
            fake.registers.insert(0x4048, pins);
            fake.write_old_board(|own| own[6] = 2);
        });
        assert_eq!(fake.borrow().register(0x99A4), chains);
    }
}

/// Only those that go by PCI Express have something to say of it.
#[test]
fn the_link_with_the_computer() {
    let last = |model: Model, change: &dyn Fn(&mut Fake)| {
        let (_chip, fake) = goes(model, 6, change);
        let own = fake.borrow();
        let known = [0x4040, 0x4004, 0x4014, 0x7894].map(|at| own.registers.get(&at).copied());
        assert_eq!(known[1].is_some(), known[2].is_some());
        known
    };
    let nothing = |_: &mut Fake| {};
    assert_eq!(last(Ar5416, &nothing)[..2], [Some(0x000E_1007), None]);
    assert_eq!(
        last(Ar5418, &nothing)[..2],
        [Some(0x000E_3007), Some(0x73F)]
    );
    assert_eq!(last(Ar9160, &nothing)[..2], [None, None]);
    let is_express = |fake: &mut Fake| fake.version &= !0x2000;
    let known = last(Ar9160, &is_express);
    assert_eq!(known[..2], [Some(0x000E_3007), Some(0x73F)]);

    // The AR9280 also comes for the old one, with a clock from another place if its board says so.
    const FROM_THERE: u32 = 1 << 22;
    let express = last(Model::Ar9280, &nothing);
    assert_eq!(express[1], Some(0x0040_073B & !0x4000));
    let is_pci = |fake: &mut Fake| fake.version |= 0x2000;
    let known = last(Model::Ar9280, &is_pci);
    assert_eq!(known[..2], [None, None]);
    assert_eq!(known[3].unwrap() & FROM_THERE, 0);
    let has_clock = |fake: &mut Fake| {
        is_pci(fake);
        fake.write_old_board(|own| own[31] = 1);
    };
    let known = last(Model::Ar9280, &has_clock);
    assert_eq!(
        known[3].unwrap() & FROM_THERE,
        express[3].unwrap() & FROM_THERE
    );
}

/// What it has to see for each power, and how much each speed has.
#[test]
fn how_loud() {
    for (model, number, limits, table) in [
        (Ar5416, 6, 0x0B6D_B5C6, 0x958A_BB69_BFB8_7406),
        (Ar9160, 36, 0x0B6D_B5B6, 0x29A4_E820_25FA_2054),
        (Ar5418, 132, 0x0BAE_B9D6, 0x742F_0BF4_EAA3_6231),
    ] {
        let (_chip, fake) = goes(model, number, |_| {});
        let own = fake.borrow();
        for chain in 0..3 {
            let far = chain * 0x1000;
            assert_eq!(own.register(0xA26C + far), limits, "{model:?}");
            let words = (0..32).map(|word| own.register(0xA280 + far + word * 4));
            assert_eq!(sum(words.flat_map(u32::to_le_bytes)), table, "{model:?}");
        }
        // With three antennas each one has a third, and they do not count from below.
        assert_eq!(own.register(0x9934), 0x1E1E_1E1E, "{model:?}");
        assert_eq!(own.register(0xA3C8), 10 << 6 | 6);
    }
}

/// A tone of the board, 4 MHz above the middle, written as it is.
#[test]
fn a_tone_of_the_board() {
    let (_chip, fake) = goes(Ar5418, 6, |fake| {
        fake.write_old_board(|own| {
            own[TWO + 84..TWO + 86].copy_from_slice(&24_410_u16.to_le_bytes());
            own[TWO + 88..TWO + 90].copy_from_slice(&0x8000_u16.to_le_bytes());
        });
    });
    let own = fake.borrow();
    assert_eq!(own.register(0x99A0), 1 << 30 | 186 << 20 | 209_715);
    assert_eq!(own.register(0xA3B0), 0b11 << 11);
}

/// The two halves of what is heard: the AR9160 measures them many times, and those before it never.
#[test]
fn the_two_halves() {
    let look = |model: Model| {
        let (mut chip, fake) = goes(model, 6, |_| {});
        let correction = |own: &Fake| [0, 1, 2].map(|at| own.register(0x9920 + at * 0x1000));
        for chain in 0..3 {
            let mut own = fake.borrow_mut();
            for (register, value) in [(0x9C10, 1 << 20), (0x9C14, 1 << 20), (0x9C18, 1 << 15)] {
                own.registers.insert(register + chain * 0x1000, value);
            }
        }
        let before = correction(&fake.borrow());
        let mut seconds = 0;
        while correction(&fake.borrow()) == before && seconds < 20 {
            seconds += 1;
            fake.borrow_mut().wait(1001);
            let beacon = [&[0x80, 0, 0, 0][..], &[0xFF; 6], &[2, 0, 0, 0, 0, 9]].concat();
            let beacon = [&beacon[..], &[2, 0, 0, 0, 0, 9], &[0; 14]].concat();
            fake.borrow_mut().hear(30, &beacon);
            chip.receive().unwrap();
        }
        let after = correction(&fake.borrow());
        (seconds, after, before)
    };
    let (seconds, after, _) = look(Ar9160);
    assert_eq!(seconds, 8);
    // 64 * 2^15 / (64 * 2^20 / 128) is 4, and the two are as strong.
    for own in after {
        assert_eq!(own & 0x7FF, (0x40 - 4) << 5);
    }
    assert_ne!(after[0] & 1 << 11, 0);
    let (_, after, before) = look(Ar5416);
    assert_eq!(after, before);
}

/// In those of USB, the bias of the amplifier in 5 GHz is not what the board says.
#[test]
fn the_bias_by_usb() {
    let bias = |model, number| {
        let (_chip, fake) = goes(model, number, |fake| {
            fake.write_old_board(|own| (own[FIVE + 49], own[TWO + 49]) = (2, 3));
        });
        fake.borrow().register(0x7894) >> 30
    };
    let all = |model| (bias(model, 6), bias(model, 36));
    assert_eq!(all(Model::Ar9280), (3, 2));
    assert_eq!(all(Model::Ar9280Usb), (3, 0));
}
