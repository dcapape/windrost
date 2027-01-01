//! Turning the chip on: its program, what it has written inside and its registers.

mod fake;

use fake::board::Board;
use fake::{BY_USB, Card, OWN, Reach, Wire, file, off, started};
use std::fmt::Debug;
use wifi_ralink::pci::Pci;
use wifi_ralink::usb::{self, Usb};
use wifi_ralink::{Failure, Model, Step};

fn starts_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        assert_eq!(chip.identify().unwrap(), card.model);
        let fake = fake.borrow();
        assert_eq!(fake.times_on, 1, "{card:?}");
        assert_eq!(fake.channels, [2412]);
        // Who it is, and that nobody else is known.
        assert_eq!(fake.register(0x1008), 0x0000_0002);
        assert_eq!(fake.register(0x100C), 0x00FF_0100);
        assert_eq!(fake.register(0x1010), 0);
        assert!(
            (0x1800..0x2000)
                .step_by(4)
                .all(|at| fake.register(at) == !0)
        );
        assert!((0x6800..0x6C00).step_by(4).all(|at| fake.register(at) == 0));
        // What the card has of its own for the baseband, except the last one.
        let own = if card.kind() == 0x5592 { 0x55 } else { 0x21 };
        assert_eq!(fake.base[0x4A], if own == 0x55 { 0x0F } else { own });
        let abilities = chip.abilities();
        assert_eq!(abilities.len(), 1 + usize::from(card.has_five()));
        assert_eq!(abilities[0].1.is_empty(), card.is_slow());
        if !card.is_slow() {
            let element = &abilities[0].1;
            assert_eq!((element[0], element[1], element.len()), (45, 26, 28));
            assert_eq!(element[6], if card.hears == 2 { 0xFF } else { 0 });
            let sends = if card.sends == card.hears { 1 } else { 0b0011 };
            assert_eq!(element[17], sends);
        }
    }
}

#[test]
fn starts() {
    starts_by::<Usb<Wire>>();
    starts_by::<Pci<Board>>();
}

/// Some of the registers, as they have to be in each chip.
#[test]
fn registers_of_each_one() {
    for card in BY_USB {
        let (_, fake) = started::<Usb<Wire>>(card);
        let fake = fake.borrow();
        let first = [0x1330, 0x1334, 0x1338].map(|at| fake.register(at));
        let expected = match card.who {
            0x2860_0101 | 0x2872_0200 => [0, 0x0008_0606, 0],
            0x3070_0200 => [0x400, 0, 0x2C],
            0x3070_0201 | 0x3572_0221 => [0x400, 0x0008_0606, 0],
            0x3071_0210 => [0x400, 0, 0x0F],
            0x3071_0211 => [0x400, 0, 0],
            0x5592_0222 => [0x404, 0, 0],
            _ => [0x404, 0x0008_0606, 0],
        };
        assert_eq!(first, expected, "{card:x?}");
        for (at, mask, value) in [
            (0x1018, 0xF_FFFF, 0xA_BF00),
            (0x1350, 0xFFFF_FFFF, 0x0000_1020),
            (0x1348, 0xFF_FFF0, 0xA_2090),
            (0x1364, 0x07FF_FFFF, 0x0174_0003),
            (0x1340, 0xFFFF, 0x583F),
            (0x1344, 0x01FF_FFFF, 0x0109_3107),
            (0x1100, 0x3FFF_FFFF, 0x33A4_1010),
            (0x1354, !0, 0x6543_2100),
            (0x2A4, 0xFF, 30),
            (0x208, 0x7F, 0x75),
            (
                0x2A0,
                !0,
                0x00C0_0000 | (128 * 19 / 8 - 3) << 8 & 0xFF00 | 128,
            ),
        ] {
            assert_eq!(fake.register(at) & mask, value, "{at:#x} of {card:x?}");
        }
        // Its lights, at the end.
        let lights = fake
            .told
            .iter()
            .filter(|(order, _)| (0x52..0x55).contains(order));
        let lights: Vec<_> = lights.copied().collect();
        assert_eq!(
            lights,
            [
                (0x52, [0xFF, 0x55, 0x55]),
                (0x53, [0xFF, 0x21, 0x22]),
                (0x54, [0xFF, 0xF8, 0xA9]),
            ]
        );
    }
}

#[test]
fn starts_with_any_outputs() {
    for outputs in usb::OUTPUTS {
        for packet in [64, 512] {
            let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[4]);
            (fake.borrow_mut().outputs, fake.borrow_mut().packet) = (outputs, packet);
            chip.start(&file(Model::Rt2870)).unwrap();
        }
    }
}

fn failures_by<L: Reach>()
where
    L::Error: Debug + PartialEq,
{
    for &card in L::CARDS {
        let file = file(card.model);
        // Once it is tried again, and always it is not.
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().is_wrong = 1;
        chip.start(&file).unwrap();
        fake.borrow_mut().is_wrong = u32::MAX;
        assert_eq!(chip.start(&file), Err(Failure::Silent));
        assert_eq!(chip.step(), Step::Code);

        // A radio that is not known is not touched.
        let (mut chip, fake) = off::<L>(card);
        let place = match card.kind() {
            0x3290 | 0x5390 | 0x5392 => 0,
            0x5592 => continue,
            _ => 0x35,
        };
        fake.borrow_mut().inside[place] = 0x0D;
        let failure = chip.start(&file).unwrap_err();
        assert!(matches!(failure, Failure::Model(_)), "{failure:?}");
        assert_eq!((fake.borrow().times_on, chip.step()), (0, Step::FindOut));

        // Nor is a chip.
        let (mut chip, fake) = off::<L>(card);
        for at in [0, 0x1000] {
            fake.borrow_mut().registers.insert(at, 0x3593_0211);
        }
        assert_eq!(chip.start(&file), Err(Failure::Model(0x3593_0211)));
        assert_eq!(chip.step(), Step::Identify);
        assert!(fake.borrow().writes.is_empty());

        // The switch of the computer.
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().is_allowed = false;
        assert_eq!(chip.start(&file), Err(Failure::SwitchedOff));
        fake.borrow_mut().is_allowed = true;
        chip.start(&file).unwrap();
        fake.borrow_mut().is_allowed = false;
        fake.borrow_mut().wait(1100);
        assert_eq!(chip.receive().unwrap_err(), Failure::SwitchedOff);
        // The cards without it say nothing.
        fake.borrow_mut().inside[0x36] = 0;
        chip.start(&file).unwrap();
    }
}

#[test]
fn failures() {
    failures_by::<Usb<Wire>>();
    failures_by::<Pci<Board>>();
}

fn bad_files_by<L: Reach>()
where
    L::Error: Debug + PartialEq,
{
    for &card in L::CARDS {
        let file = file(card.model);
        let (mut chip, fake) = off::<L>(card);
        let mut longer = file.clone();
        longer.push(0);
        let mut other = file.clone();
        other[file.len() - 100] ^= 1;
        for one in [
            &[][..],
            &file[..1],
            &file[..file.len() - 1],
            &longer,
            &other,
        ] {
            assert_eq!(chip.start(one), Err(Failure::File));
        }
        assert_eq!(fake.borrow().times_on, 0);
    }
}

#[test]
fn bad_files() {
    bad_files_by::<Usb<Wire>>();
    bad_files_by::<Pci<Board>>();
}

fn turns_off_and_on_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
        chip.stop();
        {
            let fake = fake.borrow();
            assert_eq!(fake.register(0x1004) & 0b1100, 0);
            assert_eq!(fake.register(0x208) & 0b101, 0);
            assert_eq!(fake.told.last().unwrap().0, 0x30);
        }
        chip.start(&file(card.model)).unwrap();
        // And if somebody else left it on, too.
        chip.start(&file(card.model)).unwrap();
        assert_eq!(fake.borrow().times_on, 3);
    }
}

#[test]
fn turns_off_and_on() {
    turns_off_and_on_by::<Usb<Wire>>();
    turns_off_and_on_by::<Pci<Board>>();
}

#[test]
fn one_without_address() {
    let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[2]);
    fake.borrow_mut().inside[4..10].fill(0xFF);
    chip.start(&file(Model::Rt2870)).unwrap();
    assert_eq!(chip.mac(), [0x42, 1, 2, 3, 4, 5]);
}

/// Nothing of what is written inside can break it.
#[test]
fn anything_inside() {
    for card in BY_USB {
        for byte in [0x00, 0xFF, 0x7F, 0x80, 0xA5] {
            let (mut chip, fake) = off::<Usb<Wire>>(card);
            let known: Card = card;
            {
                let mut fake = fake.borrow_mut();
                let who: [u8; 4] = fake.inside[0x34..0x38].try_into().unwrap();
                let first: [u8; 2] = fake.inside[..2].try_into().unwrap();
                let powers: Vec<u8> = fake.inside[0xDE..0xF0].into();
                fake.inside.fill(byte);
                fake.inside[0x34..0x38].copy_from_slice(&who);
                fake.inside[..2].copy_from_slice(&first);
                fake.inside[0xDE..0xF0].copy_from_slice(&powers);
                // Whatever the baseband is told, the antennas are the same.
                fake.inside[0xF0..0x110].fill(0xFF);
                fake.inside[0x37] = 0x02;
            }
            // The crystal of the oldest ones is checked with the usual one.
            fake.borrow_mut().inside[0x3A] = 0x20;
            chip.start(&file(known.model)).unwrap();
            fake.borrow_mut().wait(20_000);
            chip.receive().unwrap();
        }
    }
}

#[test]
fn a_bad_cable() {
    let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[3]);
    fake.borrow_mut().is_deaf = 9;
    chip.start(&file(Model::Rt2870)).unwrap();
    fake.borrow_mut().is_gone = true;
    let failure = chip.start(&file(Model::Rt2870)).unwrap_err();
    assert_eq!(failure, Failure::Bus(fake::Broken));
    chip.stop();
}

#[test]
fn nobody_there() {
    for value in [0, !0] {
        let (mut chip, fake) = off::<Usb<Wire>>(BY_USB[3]);
        fake.borrow_mut().registers.insert(0x1000, value);
        assert_eq!(chip.start(&file(Model::Rt2870)), Err(Failure::Silent));
    }
}

#[test]
fn known_ones() {
    for (vendor, product) in [(0x148F, 0x2870), (0x148F, 0x5370), (0x148F, 0x5572)] {
        assert_eq!(usb::find(vendor, product), Some(Model::Rt2870));
    }
    assert_eq!(usb::find(0x148F, 0x7601), None);
    assert_eq!(Model::Rt2870.firmware(), "rt2870.bin");
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
fn the_real_files_by<L: Reach>(folder: &std::path::Path)
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let path = folder.join(card.model.firmware());
        let file = std::fs::read(&path).unwrap_or_else(|_| panic!("{path:?} is missing"));
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().file = file.clone();
        chip.start(&file).unwrap();
        assert_eq!(fake.borrow().times_on, 1);
    }
}

#[test]
fn the_real_files() {
    let Some(folder) = std::env::var_os("WIFI_FIRMWARE") else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    the_real_files_by::<Usb<Wire>>(folder);
    the_real_files_by::<Pci<Board>>(folder);
}
