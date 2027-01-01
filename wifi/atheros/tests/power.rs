//! With how much power the older ones speak, against what the maker's way of working it out gives. That
//! was done apart, line by line as it is in the guide, with the numbers of these made-up boards.

mod fake;

use fake::{Card, Fake, off};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::{Band, Channel};
use wifi_atheros::Model;

fn goes(model: Model, number: u8, change: impl Fn(&mut [u8])) -> (Card, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(model);
    fake.borrow_mut().write_old_board(change);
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

/// The table of an antenna, all in one number.
fn table(fake: &Fake, chain: u32) -> u64 {
    let words = (0..32).map(|word| fake.register(0xA280 + chain * 0x1000 + word * 4));
    words
        .flat_map(u32::to_le_bytes)
        .fold(0xCBF2_9CE4_8422_2325, |sum, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        })
}

#[test]
fn what_it_has_to_see_for_each_power() {
    const SIX: u64 = 0x9360_A339_3301_4C36;
    for (model, number, limits, sum) in [
        (Model::Ar9285, 6, 0x0EBA_B5C6, SIX),
        (Model::Ar9271, 6, 0x0EBA_B5C6, SIX),
        (Model::Ar9285, 4, 0x0EBA_B5B6, 0xAD32_0909_FCB7_3394),
        (Model::Ar9280, 6, 0x0B6D_B5C6, SIX),
        (Model::Ar9280, 36, 0x0B6D_B5B6, 0xDC92_A666_88ED_81E6),
        (Model::Ar9280, 132, 0x0BAE_B9D6, 0x8E28_79DF_2015_8EA7),
    ] {
        let (_chip, fake) = goes(model, number, |_| {});
        let own = fake.borrow();
        let chains = if model == Model::Ar9280 { 2 } else { 1 };
        for chain in 0..chains {
            assert_eq!(own.register(0xA26C + chain * 0x1000), limits, "{model:?}");
            assert_eq!(table(&own, chain), sum, "{model:?} {number}");
        }
        // Two amplifications, the second one and the first.
        assert_eq!(own.register(0xA258) >> 14 & 0x3F, 1 | 2 << 2 | 1 << 4);
    }
}

#[test]
fn how_much_each_speed_has() {
    let bytes = |all: [u8; 4]| u32::from_le_bytes(all.map(|own| own + 10));
    for (model, number, usual, last) in [
        (Model::Ar9285, 6, [40, 38, 34, 32], [32, 30, 28, 26]),
        (Model::Ar9271, 6, [40, 38, 34, 32], [32, 30, 28, 26]),
        // It is the first channel, where less is allowed.
        (Model::Ar9285, 1, [32, 32, 32, 32], [32, 30, 28, 26]),
        // With two antennas, each one has half.
        (Model::Ar9280, 6, [34, 34, 34, 32], [32, 30, 28, 26]),
        (Model::Ar9280, 36, [34, 34, 34, 32], [32, 30, 28, 26]),
        (Model::Ar9280, 132, [34, 34, 34, 32], [32, 30, 28, 26]),
        (Model::Ar9287, 6, [34, 34, 34, 32], [32, 30, 28, 26]),
    ] {
        let (_chip, fake) = goes(model, number, |_| {});
        let own = fake.borrow();
        assert_eq!(own.register(0x9934), bytes([usual[0]; 4]), "{model:?}");
        assert_eq!(own.register(0x9938), bytes(usual), "{model:?}");
        assert_eq!(own.register(0xA390), bytes(last));
        assert_eq!(own.register(0x993C), 63);
        if model == Model::Ar9280 {
            assert_eq!(own.register(0xA3C8), 10 << 6 | 6);
        }
        if (number, usual[0]) == (6, 40) {
            assert_eq!(own.register(0xA234), bytes([40; 4]));
            assert_eq!(own.register(0xA238), bytes([38; 4]));
        }
    }
}

/// Those that do not look at how much goes out make up for the heat.
#[test]
fn those_that_do_not_look() {
    let (mut chip, fake) = goes(Model::Ar9287, 6, |_| {});
    for chain in [0, 0x1000] {
        let own = fake.borrow();
        assert_eq!(own.register(0xA270 + chain) >> 24 & 3, 3);
        assert_eq!(own.register(0xA398 + chain) >> 16 & 0xFF, 0xFD);
    }
    let heat = |chip: &mut Card, value: u32| {
        let register = fake.borrow().register(0xA264) & !0x1FE | value << 1;
        fake.borrow_mut().registers.insert(0xA264, register);
        fake.borrow_mut().is_deaf = false;
        // Something has to be heard for it not to be emptied.
        for _ in 0..32 {
            fake.borrow_mut().wait(1000);
            let beacon = [&[0x80, 0, 0, 0][..], &[0xFF; 6], &[2, 0, 0, 0, 0, 9]].concat();
            let beacon = [&beacon[..], &[2, 0, 0, 0, 0, 9], &[0; 14]].concat();
            fake.borrow_mut().hear(30, &beacon);
            chip.receive().unwrap();
        }
    };
    heat(&mut chip, 130);
    // (130 - 120) * 4 / 20
    for chain in [0, 0x1000] {
        assert_eq!(fake.borrow().register(0xA398 + chain) >> 10 & 0x3F, 2);
    }

    let (_chip, fake) = goes(Model::Ar9280, 6, |own| own[36] = 1);
    let own = fake.borrow();
    for chain in 0..2 {
        assert_eq!(own.register(0xA26C + chain * 0x1000), 0x0E38_E386);
        let seen = |word: u32| own.register(0xA280 + chain * 0x1000 + word * 4);
        let seen = [seen(0), seen(1), seen(2), seen(3), seen(31)];
        assert_eq!(seen, [0, 0, 0xFFFF_0000, !0, !0]);
    }
    let gain = |at: u32| own.register(0xA300 + at * 4) >> 12 & 0x7F;
    let first = (0..22).find(|&at| gain(at) >= 12).unwrap_or(21);
    assert_eq!(own.register(0xA274) >> 19 & 0x3F, first);
}

/// It is not understood how these are, so nothing goes out.
#[test]
fn boards_without_sense() {
    use wifi_atheros::Failure;
    let fails = |model: Model, change: fn(&mut [u8])| {
        let (mut chip, fake) = off(model);
        fake.borrow_mut().write_old_board(change);
        matches!(chip.start(), Err(Failure::Model(_)))
    };
    assert!(!fails(Model::Ar9285, |_| {}));
    // Another version, no amplification, three where two fit, and one that measures but was not looked at.
    assert!(fails(Model::Ar9285, |own| own[5] = 0xD0));
    assert!(fails(Model::Ar9285, |own| own[52 + 20] = 0));
    assert!(fails(Model::Ar9271, |own| own[52 + 20] = 7));
    assert!(fails(Model::Ar9287, |own| own[31] = 0));
    // The most is the least.
    assert!(fails(Model::Ar9280, |own| own[1308..1348].fill(7)));
    // It has no band.
    assert!(fails(Model::Ar9280, |own| own[6] = 0));
}

/// One tone in the channel, 4 MHz above the middle.
#[test]
fn a_tone_of_the_board() {
    let tone = |own: &mut [u8]| {
        own[52 + 48..52 + 50].copy_from_slice(&1410_u16.to_le_bytes());
        own[52 + 52..52 + 54].copy_from_slice(&0x8000_u16.to_le_bytes());
    };
    let (_chip, fake) = goes(Model::Ar9285, 6, tone);
    let own = fake.borrow();
    // 4 * 320 = 1280: twelve and thirteen carriers above.
    assert_eq!(own.register(0x99A0), 1 << 30 | 186 << 20 | 209_715);
    assert_eq!(
        own.register(0x994C),
        0xFF << 18 | 1 << 17 | 0xFF << 9 | 1 << 8 | 40
    );
    assert_eq!(own.register(0xA3B0), 0b11 << 11);
    assert_eq!(own.register(0x99D4), 0b11 << 11);
    assert_eq!((own.register(0x9980), own.register(0xA3B4)), (0, 0));
    // From the fifteenth down, two bits for each one, and only the one that is very near.
    assert_eq!(own.register(0xA3B8), 1 << 24);
    assert_eq!(own.register(0x9988), own.register(0xA3B8));
    let (_chip, fake) = goes(Model::Ar9285, 11, tone);
    // Too far away to be heard there.
    assert_eq!(fake.borrow().register(0x994C) & 1 << 8, 0);
}
