//! What only the first ones have, which are started without a file: the RT2570, the RT2560 and the
//! RT2460.

mod fake;

use fake::first::{FIRST_BY_PCI, FIRST_BY_USB, FirstSlots, FirstWire, measured};
use fake::slots::More;
use fake::{Broken, Card, Fake, OWN, RANDOM, Reach, off};
use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_ralink::pci::{self, Gone, MEMORY, Pci, memory, registers};
use wifi_ralink::usb::{self, Usb};
use wifi_ralink::{Chip, Failure, Link, Model, Step};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const NEW: u16 = 1 << 14;

type ByUsb = Usb<FirstWire>;
type ByPci = Pci<FirstSlots>;
type Own<L> = (Chip<L>, Rc<RefCell<Fake>>);

fn started<L: Reach>(card: Card, change: impl FnOnce(&mut Fake)) -> Own<L>
where
    L::Error: Debug,
{
    let (mut chip, fake) = off::<L>(card);
    change(&mut fake.borrow_mut());
    chip.start(&[]).unwrap();
    (chip, fake)
}

fn network(number: u8) -> Network {
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel {
            band: Band::Two,
            number,
        },
        signal: -50,
        kind: Kind::Open,
        abilities: 1 << 10 | 1 << 5 | 1,
        interval: 100,
        elements: vec![
            1, 8, 0x82, 0x84, 11, 22, 12, 24, 48, 108, 50, 4, 18, 36, 72, 96,
        ],
        seen: 0,
    }
}

fn join<L: Link>(chip: &mut Chip<L>, number: u8)
where
    L::Error: Debug,
{
    chip.perform(&Action::Join(network(number))).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
}

fn enter<L: Reach>(card: Card, number: u8) -> Own<L>
where
    L::Error: Debug,
{
    let (mut chip, fake) = started::<L>(card, |_| {});
    join(&mut chip, number);
    (chip, fake)
}

fn data(priority: u8, size: usize) -> Vec<u8> {
    let start = [
        &[0x88, 1, 0, 0][..],
        &NETWORK,
        &OWN,
        &NETWORK,
        &[0, 0, priority, 0],
    ]
    .concat();
    [start, vec![0xAA; size]].concat()
}

fn beacon() -> Vec<u8> {
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    [&start[..], &[0; 14]].concat()
}

fn send<L: Link>(chip: &mut Chip<L>, frame: Vec<u8>) -> Result<(), Failure<L::Error>> {
    chip.perform(&Action::Send {
        frame,
        is_protected: false,
    })
}

fn expect(fake: &Fake, all: &[(u16, u32)]) {
    for &(at, value) in all {
        assert_eq!(fake.register(at), value, "{:?} {at:#x}", fake.card);
    }
}

#[test]
fn registers_by_usb() {
    for card in FIRST_BY_USB {
        let (chip, fake) = started::<ByUsb>(card, |_| {});
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        assert_eq!(chip.abilities().len(), 1);
        let fake = fake.borrow();
        assert_eq!(fake.channels, [2412]);
        assert_eq!(fake.told, [(1, [4, 0, 0]), (2, [0xF0, 0, 0])]);
        expect(
            &fake,
            &[
                (0x402, 4),
                (0x410, 2432),
                (0x412, 0xFF1D),
                (0x414, 20),
                (0x416, 10),
                (0x418, 364),
                (0x41A, 0x1111),
                (0x41C, 0x1E11),
                (0x41E, 0x1EE),
                (0x420, 0),
                (0x422, 0x1FF),
                (0x424, 90),
                (0x428, 2),
                (0x42C, 0x53),
                (0x440, 24 << 3),
                (0x442, 1 << 15),
                (0x444, 0x7E),
                (0x44A, 0x8C8D),
                (0x44C, 0x8B8A),
                (0x44E, 0x8687),
                (0x450, 0x0085),
                (0x454, 0),
                (0x456, 0xF),
                (0x464, 0),
                (0x466, 2),
                (0x468, 3),
                (0x46A, 0xE78F),
                (0x4C4, if card.who < 3 { 0x3002 } else { 0 }),
                (0x4C8, 1),
            ],
        );
        for (at, value) in [(3, 0x02), (31, 0x2B), (75, 0xFF)] {
            assert_eq!(fake.base[at], value, "{at}");
        }
    }
}

#[test]
fn registers_by_pci() {
    for card in FIRST_BY_PCI {
        let (chip, fake) = started::<ByPci>(card, |_| {});
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        assert_eq!(chip.abilities().len(), 1);
        let fake = fake.borrow();
        assert_eq!(fake.channels, [2412]);
        expect(
            &fake,
            &[
                (0x04, 4),
                (0x20, 0x79),
                (0x24, 0x980),
                (0x30, 0),
                (0x38, 2),
                (0x48, 0x001E_000A),
                (0x4C, 0x016C_0032),
                (0x50, 0),
                (0x80, 0x7E),
                (0x9C, 0xF),
                (0xC4, 0x3F3B_3100),
                (0xC8, 0x0002_0002),
                (0xCC, 2),
                (0xD4, 2),
                (0xD8, 0x1FF),
                (0xDC, 0x3F21),
                (0xE4, 0x0023_5518),
                (0xE8, 0x9A00_9A11),
                (0xF8, 1 << 16),
                (0x134, 64),
                (0x13C, 0x0070_0400),
                (0x140, 0x0038_0401),
                (0x144, 0x0014_0402),
                (0x148, 0x000A_8403),
            ],
        );
        if card.model == Model::Rt2460 {
            expect(
                &fake,
                &[
                    (0x2C, 0x0704_14A4),
                    (0x64, 0x0162_75FF),
                    (0x84, 0x4020),
                    (0x90, 0x00A4_A083),
                    (0x98, 0x8788_8685),
                    (0xD0, 0x0002_3F20),
                    (0xE0, 0x0021_7223),
                    (0x120, 0x100),
                    (0x130, 0xF0),
                ],
            );
            continue;
        }
        expect(
            &fake,
            &[
                (0x2C, 0x0704_1400),
                (0x64, 0x0161_4562),
                (0x84, 0x402C),
                (0x8C, 0x3B8),
                (0x90, 0xB3AA_B3AF),
                (0x98, 0x8C8D_8B8A),
                (0xD0, 0x0002_0002),
                (0xE0, 0x0021_3223),
                (0x110, 0x20),
                (0x120, 0xFF00),
                (0x130, 0x0005_00F0),
                (0x138, 0xF0),
                (0x14C, 0x7038_140A),
                (0x150, 0x1D21_252D),
                (0x154, 0x1919_191D),
            ],
        );
    }
}

/// All the channels, with each antenna. The made-up chip checks what it is told of each one.
fn everywhere_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        for antennas in 0..16 {
            let is_oldest = card.model == Model::Rt2460;
            let (mut chip, fake) = started::<L>(card, |fake| {
                let at = if card.model == Model::Rt2560 {
                    0x20
                } else {
                    0x16
                };
                if !is_oldest {
                    fake.inside[at] = antennas << 2;
                }
            });
            for number in 1..=14 {
                fake.borrow_mut().channels.clear();
                chip.perform(&Action::Join(network(number))).unwrap();
                let there = fake::frequency(number);
                assert_eq!(fake.borrow().channels.last(), Some(&there));
                send(&mut chip, data(0, 9)).unwrap();
                assert_eq!(fake.borrow().sent.last().unwrap().at, there);
                let kept = fake.borrow().old_radio[2] >> 9 & 0x1F;
                if !is_oldest {
                    let own = measured(card, usize::from(number) - 1).min(20);
                    assert_eq!(kept, own.into());
                }
            }
        }
    }
}

#[test]
fn everywhere() {
    everywhere_by::<ByUsb>();
    everywhere_by::<ByPci>();
}

/// What was written wrong does not make it speak louder.
#[test]
fn a_strange_power() {
    let (_, fake) = started::<ByUsb>(FIRST_BY_USB[1], |fake| fake.inside[0x3C] = 9);
    assert_eq!(fake.borrow().old_radio[2] >> 9 & 0x1F, 9);
    let (_, fake) = started::<ByUsb>(FIRST_BY_USB[1], |fake| fake.inside[0x3C] = 0xFF);
    assert_eq!(fake.borrow().old_radio[2] >> 9 & 0x1F, 20);
    let (mut chip, fake) = started::<ByPci>(FIRST_BY_PCI[7], |_| {});
    chip.perform(&Action::Join(network(3))).unwrap();
    assert_eq!(fake.borrow().base[3], 35);
}

#[test]
fn failures() {
    fn fails<L: Reach>(card: Card, change: impl FnOnce(&mut Fake)) -> Failure<L::Error>
    where
        L::Error: Debug,
    {
        let (mut chip, fake) = off::<L>(card);
        change(&mut fake.borrow_mut());
        chip.start(&[]).unwrap_err()
    }
    fn both_by<L: Reach>()
    where
        L::Error: Debug + PartialEq,
    {
        for &card in L::CARDS {
            let refused = fails::<L>(card, |fake| fake.is_allowed = false);
            assert_eq!(refused, Failure::SwitchedOff);
            let at = if card.model == Model::Rt2570 {
                0x400
            } else {
                0
            };
            let silent = fails::<L>(card, |fake| {
                fake.registers.insert(at, 0);
            });
            assert_eq!(silent, Failure::Silent);
            if card.model != Model::Rt2460 {
                let other = fails::<L>(card, |fake| {
                    fake.registers.insert(at, 0x19);
                });
                assert_eq!(other, Failure::Model(0x19));
                let radio = fails::<L>(card, |fake| {
                    let at = if card.model == Model::Rt2570 {
                        0x17
                    } else {
                        0x21
                    };
                    fake.inside[at] = 9 << 3;
                });
                assert_eq!(radio, Failure::Model(9));
            }
            // It does not wake up the first time.
            let (_, fake) = started::<L>(card, |fake| fake.is_wrong = 1);
            assert_eq!(fake.borrow().times_on, 1);
            assert_eq!(fails::<L>(card, |fake| fake.is_wrong = 9), Failure::Silent);
        }
    }
    both_by::<ByUsb>();
    both_by::<ByPci>();
    let gone = fails::<ByPci>(FIRST_BY_PCI[0], |fake| fake.is_gone = true);
    assert_eq!(gone, Failure::Silent);
    let gone = fails::<ByUsb>(FIRST_BY_USB[0], |fake| fake.is_gone = true);
    assert_eq!(gone, Failure::Bus(Broken));
}

#[test]
fn one_without_anything_inside() {
    for card in [FIRST_BY_USB[0], FIRST_BY_PCI[0]] {
        let empty = |fake: &mut Fake| fake.inside.fill(0xFF);
        let mac = match card.model {
            // The made-up chips look for what was written: only this one is checked.
            Model::Rt2570 => {
                let (mut chip, fake) = off::<ByUsb>(card);
                empty(&mut fake.borrow_mut());
                fake.borrow_mut().inside[0x1C..0x1E].copy_from_slice(&[0x21, 0x3F]);
                fake.borrow_mut().inside[0x3C..0x4A].copy_from_slice(&[10; 14]);
                fake.borrow_mut().inside[0x62..0x6A]
                    .copy_from_slice(&[0x41, 0, 0x42, 0, 0x63, 0, 0x44, 0]);
                chip.start(&[]).unwrap();
                chip.mac()
            }
            _ => {
                let (mut chip, fake) = off::<ByPci>(card);
                empty(&mut fake.borrow_mut());
                fake.borrow_mut().inside[0x26..0x28].copy_from_slice(&[0x21, 0x3F]);
                fake.borrow_mut().inside[0x46..0x54].copy_from_slice(&[10; 14]);
                chip.start(&[]).unwrap();
                chip.mac()
            }
        };
        assert_eq!(mac, [RANDOM[0] & !1 | 2, 1, 2, 3, 4, 5]);
    }
    // Of the oldest one nothing is known then.
    let (mut chip, fake) = off::<ByPci>(FIRST_BY_PCI[6]);
    fake.borrow_mut().inside.fill(0xFF);
    assert_eq!(chip.start(&[]), Err(Failure::Model(0xFFFF)));
}

fn turns_off_and_on_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card, |_| {});
        chip.stop();
        {
            let fake = fake.borrow();
            match card.model {
                Model::Rt2570 => expect(
                    &fake,
                    &[(0x41A, 0x2121), (0x41C, 0x2121), (0x466, 0), (0x428, 0)],
                ),
                _ => expect(&fake, &[(0xC4, 0), (0x60, 0), (0xF8, 0)]),
            }
        }
        chip.start(&[]).unwrap();
        chip.start(&[]).unwrap();
        assert_eq!(fake.borrow().times_on, 3);
        fake.borrow_mut().hear(40, &beacon());
        let reports = chip.receive().unwrap();
        let [Report::Frame(frame, heard)] = &reports[..] else {
            panic!("{reports:?}");
        };
        assert_eq!((&frame[..], heard.signal), (&beacon()[..], -56));
        // One that arrived broken.
        fake.borrow_mut().hear_with(40, &beacon(), 1);
        assert!(chip.receive().unwrap().is_empty());
        fake.borrow_mut().is_gone = true;
        chip.stop();
    }
}

#[test]
fn turns_off_and_on() {
    turns_off_and_on_by::<ByUsb>();
    turns_off_and_on_by::<ByPci>();
}

#[test]
fn what_it_is_told_of_a_network() {
    let (_, fake) = enter::<ByUsb>(FIRST_BY_USB[0], 6);
    expect(
        &fake.borrow(),
        &[
            (0x40A, 2),
            (0x40C, 0),
            (0x40E, 0x0900),
            (0x414, 9),
            (0x418, 342),
            (0x454, 4),
            (0x456, 0b11),
            (0x464, 400 << 4),
        ],
    );
    for card in [FIRST_BY_PCI[0], FIRST_BY_PCI[7]] {
        let (_, fake) = enter::<ByPci>(card, 6);
        expect(
            &fake.borrow(),
            &[
                (0x14, 2),
                (0x18, 0x0900),
                (0x30, 1600 << 16 | 1600),
                (0x9C, 0b11),
                (0x140, 0x0038_0409),
                (0x13C, 0x0070_0400),
            ],
        );
        let own = |at: u16| fake.borrow().register(at);
        assert_eq!(own(0x2C) >> 8 & 0x1F, 9, "{card:?}");
        assert_eq!(own(0x48), 19 << 16 | 10);
        assert_eq!(own(0x4C), 342 << 16 | 28);
    }
}

/// All the sizes and speeds: the made-up chips check what they are told of each one.
fn what_goes_out_by<L: Reach>(card: Card)
where
    L::Error: Debug,
{
    let (mut chip, fake) = enter::<L>(card, 6);
    let mut speeds = Vec::new();
    for size in (0..1500).chain(2000..2374) {
        let priority = (size % 8) as u8;
        send(&mut chip, data(priority, size)).unwrap();
        fake.borrow_mut().wait(20);
        fake.borrow_mut().hear(40, &beacon());
        chip.receive().unwrap();
        let sent = fake.borrow_mut().sent.pop().unwrap();
        assert_eq!(sent.frame.len(), 26 + size);
        // Only three slots can be said, and the exponents.
        if card.model != Model::Rt2460 {
            let waits = [0x293, 0x10E, 0x0CA];
            assert!(waits.contains(&(sent.second & 0xFFF)), "{:#x}", sent.second);
        }
        speeds.push(sent.speed() & !8);
    }
    speeds.sort();
    speeds.dedup();
    let fastest = if card.model == Model::Rt2460 {
        3
    } else {
        NEW | 7
    };
    assert_eq!(speeds.last(), Some(&fastest));
    send(&mut chip, data(0, 2400)).unwrap();
    assert!(fake.borrow().sent.is_empty());
}

#[test]
fn what_goes_out() {
    what_goes_out_by::<ByUsb>(FIRST_BY_USB[0]);
    what_goes_out_by::<ByPci>(FIRST_BY_PCI[0]);
    what_goes_out_by::<ByPci>(FIRST_BY_PCI[6]);
}

/// It finds the fastest one that is heard.
fn it_learns_by<L: Reach>(card: Card)
where
    L::Error: Debug,
{
    let (mut chip, fake) = enter::<L>(card, 6);
    let mut common = |hears: fn(u16) -> bool| {
        fake.borrow_mut().hears = hears;
        for _ in 0..6000 {
            send(&mut chip, data(0, 100)).unwrap();
            fake.borrow_mut().wait(5);
            fake.borrow_mut().hear(40, &beacon());
            chip.receive().unwrap();
        }
        let sent = std::mem::take(&mut fake.borrow_mut().sent);
        let last = sent.iter().rev().take(2000);
        let mut all: Vec<u16> = last.map(|one| one.speed() & !8).collect();
        all.sort();
        all[1000]
    };
    let is_oldest = card.model == Model::Rt2460;
    let fastest = if is_oldest { 3 } else { NEW | 7 };
    assert_eq!(common(|_| true), fastest);
    if !is_oldest {
        assert_eq!(common(|speed| speed <= NEW | 4), NEW | 4);
        assert_eq!(common(|_| true), fastest);
    }
    assert_eq!(common(|speed| speed <= 1), 1);
    assert_eq!(common(|_| false), 0);
    assert_eq!(common(|_| true), fastest);
}

#[test]
fn it_learns() {
    it_learns_by::<ByUsb>(FIRST_BY_USB[0]);
    it_learns_by::<ByPci>(FIRST_BY_PCI[0]);
    it_learns_by::<ByPci>(FIRST_BY_PCI[6]);
}

/// If it does not count anything, the strength decides.
#[test]
fn one_that_does_not_count() {
    let (mut chip, fake) = enter::<ByUsb>(FIRST_BY_USB[0], 6);
    fake.borrow_mut().is_wrong = u32::MAX;
    for (heard, fastest) in [(40, NEW | 7), (62, NEW | 3), (74, 1), (30, NEW | 7)] {
        for _ in 0..600 {
            send(&mut chip, data(0, 100)).unwrap();
            fake.borrow_mut().wait(5);
            fake.borrow_mut().hear(heard, &beacon());
            chip.receive().unwrap();
        }
        let sent = std::mem::take(&mut fake.borrow_mut().sent);
        for one in &sent[500..] {
            assert_eq!(one.speed() & !8, fastest, "{heard}");
        }
    }
}

fn with_more(card: Card) -> (Chip<ByPci>, Rc<RefCell<Fake>>, Rc<RefCell<More>>) {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    let slots = FirstSlots::new(fake.clone());
    let more = slots.more.clone();
    let mut chip = Chip::new(Pci::new(slots, false), card.model, RANDOM);
    chip.start(&[]).unwrap();
    join(&mut chip, 6);
    (chip, fake, more)
}

#[test]
fn a_full_ring() {
    for card in [FIRST_BY_PCI[0], FIRST_BY_PCI[6]] {
        let (mut chip, fake, more) = with_more(card);
        more.borrow_mut().holds = true;
        for _ in 0..31 {
            send(&mut chip, data(0, 9)).unwrap();
        }
        let failed = (0..300).find_map(|_| send(&mut chip, data(0, 9)).err());
        assert_eq!(failed, Some(Failure::Silent));
        assert!(fake.borrow().sent.is_empty());
        more.borrow_mut().holds = false;
        chip.start(&[]).unwrap();
        join(&mut chip, 6);
        for _ in 0..500 {
            send(&mut chip, data(0, 9)).unwrap();
        }
        assert_eq!(fake.borrow().sent.len(), 500);
    }
}

#[test]
fn it_goes_around() {
    for card in [FIRST_BY_PCI[0], FIRST_BY_PCI[6]] {
        let (mut chip, fake, _) = with_more(card);
        for _ in 0..500 {
            fake.borrow_mut().hear(40, &beacon());
        }
        let heard: usize = (0..12).map(|_| chip.receive().unwrap().len()).sum();
        assert_eq!(heard, 500);
    }
}

fn garbage_by<L: Reach>()
where
    L::Error: Debug,
{
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    for &card in L::CARDS {
        let (mut chip, fake) = enter::<L>(card, 6);
        for _ in 0..3000 {
            let size = random() as usize % 200;
            let least = if card.model == Model::Rt2570 { 0 } else { 24 };
            let packet = (0..least + size).map(|_| random() as u8).collect();
            fake.borrow_mut().arrivals.push_back(packet);
            for at in [0x4EE, 0x4F0, 0x4F2, 0xB8] {
                fake.borrow_mut().registers.insert(at, random() & 0xFFFF);
            }
            fake.borrow_mut().wait(u64::from(random() % 90));
            chip.receive().unwrap();
            send(&mut chip, data(random() as u8 % 8, random() as usize % 90)).unwrap();
        }
        for size in 0..60 {
            for first in [0x88, 0xB0, 0x40, 0x00, 0x20] {
                send(&mut chip, vec![first; size]).unwrap();
            }
        }
    }
}

#[test]
fn garbage() {
    garbage_by::<ByUsb>();
    garbage_by::<ByPci>();
}

#[test]
fn it_is_taken_out() {
    for card in [FIRST_BY_PCI[0], FIRST_BY_PCI[6]] {
        let (mut chip, fake) = enter::<ByPci>(card, 6);
        fake.borrow_mut().is_gone = true;
        assert_eq!(chip.receive().unwrap_err(), Failure::Bus(Gone));
        assert_eq!(send(&mut chip, data(0, 9)), Err(Failure::Bus(Gone)));
        assert_eq!(chip.start(&[]), Err(Failure::Silent));
    }
    let (mut chip, fake) = enter::<ByUsb>(FIRST_BY_USB[0], 6);
    fake.borrow_mut().is_gone = true;
    assert_eq!(chip.receive().unwrap_err(), Failure::Bus(Broken));
    assert_eq!(send(&mut chip, data(0, 9)), Err(Failure::Bus(Broken)));
}

/// The network goes near and far, and somebody switches it off.
#[test]
fn it_looks_after_the_radio() {
    let look = |card: Card, all: &[(u8, u32, u8)], is_fixed: bool| {
        let (mut chip, fake) = started::<ByPci>(card, |fake| {
            fake.inside[0x22] = if is_fixed { 2 } else { 0 };
        });
        join(&mut chip, 6);
        for &(heard, noise, level) in all {
            for _ in 0..200 {
                fake.borrow_mut().wait(1000);
                fake.borrow_mut().hear(heard, &beacon());
                fake.borrow_mut().registers.insert(0xB8, noise);
                chip.receive().unwrap();
            }
            assert_eq!(fake.borrow().base[17], level, "{card:?} {heard} {noise}");
        }
        fake.borrow_mut().is_allowed = false;
        fake.borrow_mut().wait(1000);
        assert_eq!(chip.receive().unwrap_err(), Failure::SwitchedOff);
    };
    let last = FIRST_BY_PCI[2];
    let near_and_far = [
        (40, 0, 0x50),
        (50, 0, 0x41),
        (62, 0, 0x32),
        (62, 900, 0x40),
        (62, 300, 0x40),
        (50, 300, 0x41),
        (74, 300, 0x40),
    ];
    look(last, &near_and_far, false);
    look(last, &[(40, 0, 0x48), (62, 0, 0x48)], true);
    // The first versions stay as they were after a while.
    let first = FIRST_BY_PCI[0];
    look(first, &[(40, 0, 0x34), (62, 900, 0x34)], false);
    look(FIRST_BY_PCI[6], &[], false);
}

#[test]
fn known_ones() {
    for (product, model, size) in [
        (0x0101, Model::Rt2460, 0x1000),
        (0x0201, Model::Rt2560, 0x2000),
    ] {
        assert_eq!(pci::find(0x1814, product), Some(model));
        assert_eq!(registers(model), size);
        assert!(memory(model) <= MEMORY);
        assert!(!model.needs_firmware() && model.firmware().is_empty());
    }
    assert_eq!(usb::find(0x148F, 0x2570), Some(Model::Rt2570));
    assert!(!Model::Rt2570.needs_firmware() && Model::Rt73.needs_firmware());
}

/// The same adapter was sold with two chips.
#[test]
fn one_that_seemed_another() {
    assert_eq!(usb::find(0x050D, 0x7050), Some(Model::Rt73));
    let fake = Rc::new(RefCell::new(Fake::new(FIRST_BY_USB[0])));
    let link = Usb::new(FirstWire(fake.clone()));
    let mut chip = Chip::new(link, Model::Rt73, RANDOM);
    assert_eq!(chip.identify(), Ok(Model::Rt2570));
    chip.start(&[]).unwrap();
    assert_eq!(chip.mac(), OWN);
    join(&mut chip, 6);
    send(&mut chip, data(0, 9)).unwrap();
    assert_eq!(fake.borrow().sent.len(), 1);
}
