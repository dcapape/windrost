//! What only the RT61 has: its rings, its registers and what it says of each frame.

mod fake;

use fake::old::{OLD_BY_PCI, file_of, measured};
use fake::slots::{More, Slots};
use fake::{Card, Fake, OWN, RANDOM, off};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_ralink::pci::{Gone, MEMORY, Pci, REGISTERS, find, is_one, memory, registers};
use wifi_ralink::{Chip, Failure, Model, Step};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

type Own = (Chip<Pci<Slots>>, Rc<RefCell<Fake>>, Rc<RefCell<More>>);

fn made(card: Card, change: impl FnOnce(&mut Fake)) -> Own {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    change(&mut fake.borrow_mut());
    let slots = Slots::new(fake.clone());
    let more = slots.more.clone();
    let chip = Chip::new(Pci::new(slots, false), card.model, RANDOM);
    (chip, fake, more)
}

fn started(card: Card, change: impl FnOnce(&mut Fake)) -> Own {
    let (mut chip, fake, more) = made(card, change);
    chip.start(&file_of(8192)).unwrap();
    (chip, fake, more)
}

fn network(band: Band, number: u8) -> Network {
    let elements = match band {
        Band::Two => vec![
            1, 8, 0x82, 0x84, 11, 22, 12, 24, 48, 108, 50, 4, 18, 36, 72, 96,
        ],
        _ => vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108],
    };
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind: Kind::Open,
        abilities: 1 << 10 | 1 << 5 | 1,
        interval: 100,
        elements,
        seen: 0,
    }
}

fn enter(card: Card, network: &Network) -> Own {
    let (mut chip, fake, more) = started(card, |_| {});
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    (chip, fake, more)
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

fn send(chip: &mut Chip<Pci<Slots>>, frame: Vec<u8>) -> Result<(), Failure<Gone>> {
    chip.perform(&Action::Send {
        frame,
        is_protected: false,
    })
}

#[test]
fn registers_of_each_one() {
    for card in OLD_BY_PCI {
        let (chip, fake, _) = started(card, |_| {});
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        assert_eq!(chip.abilities().len(), if card.has_five() { 2 } else { 1 });
        let fake = fake.borrow();
        assert_eq!(fake.channels, [2412]);
        let is_single = card.radio == 4 && card.sends == 1;
        for (at, value) in [
            (0x0010, 7),
            (0x0018, 0x1FF),
            (0x001C, 0x20),
            (0x2104, !0),
            (0x2C00, 0),
            (0x2F00, 0),
            (0x3008, 0x0000_0002),
            (0x300C, 0x00FF_0100),
            (0x3014, 0x0003_0000),
            (0x3018, 0xFFF),
            (0x3020, 364 << 16 | 0x030A),
            (0x3024, 20),
            (0x3028, 0x71C),
            (0x302C, 0),
            (0x3034, if is_single { 0xE028 } else { 0xE000 }),
            (0x3040, 0x027E_B032),
            (0x3044, 0x9EAA_9EAF),
            (0x3048, 0x8A8B_8C8D),
            (0x304C, 0x0085_8687),
            (0x3050, 0x740A_0000),
            (0x3054, 0xF),
            (0x305C, 0x2E31_353B),
            (0x3060, 0x2A2A_2A2C),
            (0x3064, 0x0002_0000),
            (0x307C, 0xF),
            (0x3084, 0x23B0),
            (0x3094, 0x060A_100C),
            (0x3098, 0x0008_0606),
            (0x309C, 0x0A08),
            (0x3418, 0x2020_2020),
            (0x341C, 0x0010_0000),
            (0x3420, 0x2222),
            (0x3424, 0x4444),
            (0x3428, 0xAAAA),
            (0x342C, 0xAA),
            (0x3454, 0x0004_1040),
            (0x3458, 3),
            (0x3460, 0x28CA_4404),
            (0x346C, 0xFF87),
            (0x3484, 0x200),
            (0x3498, 0x18),
        ] {
            assert_eq!(fake.register(at), value, "{at:#x}");
        }
        for (at, value) in [(15, 0x30), (21, 0xC8), (32, 0x55), (62, 4), (107, 4)] {
            assert_eq!(fake.base[at], value);
        }
        assert!(fake.told.contains(&(0x31, [0, 0, 0])));
        assert_eq!(fake.told.last(), Some(&(0x50, [0x20, 0x60, 0])));
    }
}

/// Amplifiers outside in each band, and each antenna. The made-up chip checks it in each channel.
#[test]
fn with_other_parts() {
    for card in OLD_BY_PCI {
        for antenna in [1, 2, 3] {
            for parts in [0, 0x10, 0x40, 0x51, 0x14] {
                let (mut chip, fake, _) = started(card, |fake| {
                    fake.inside[0x22] = parts;
                    fake.inside[0x20] = fake.inside[0x20] & !0x30 | antenna << 4;
                });
                if card.has_five() {
                    let ends = u8::from(antenna == 3);
                    assert_eq!(fake.borrow().base[4] >> 5 & 1, ends);
                    chip.perform(&Action::Join(network(Band::Five, 64)))
                        .unwrap();
                    assert_eq!(fake.borrow().channels.last(), Some(&5320));
                    assert_eq!(fake.borrow().base[4] >> 5 & 1, 0);
                }
                // It is heard with the same strength.
                fake.borrow_mut().hear(44, &beacon());
                let reports = chip.receive().unwrap();
                let [Report::Frame(_, heard)] = &reports[..] else {
                    panic!("{reports:?}");
                };
                assert_eq!(heard.signal, -60, "{card:?} {parts:#x}");
            }
        }
    }
}

#[test]
fn failures() {
    let fails = |change: fn(&mut Fake)| {
        let (mut chip, ..) = made(OLD_BY_PCI[0], change);
        chip.start(&file_of(8192)).unwrap_err()
    };
    let who = |fake: &mut Fake, value| {
        fake.registers.insert(0x3000, value);
    };
    assert_eq!(fails(|fake| fake.is_allowed = false), Failure::SwitchedOff);
    assert_eq!(fails(|fake| fake.is_gone = true), Failure::Silent);
    assert_eq!(fails(|fake| fake.inside[0x21] = 9 << 3), Failure::Model(9));
    assert_eq!(fails(|fake| fake.is_wrong = 3), Failure::Silent);
    for (value, failure) in [
        (0, Failure::Silent),
        (0x2_5731, Failure::Model(0x2_5731)),
        (0x2_5610, Failure::Model(0x2_5610)),
    ] {
        let (mut chip, fake, _) = made(OLD_BY_PCI[0], |_| {});
        who(&mut fake.borrow_mut(), value);
        assert_eq!(chip.start(&file_of(8192)), Err(failure));
    }
    // It does not start the first time.
    let (mut chip, fake, _) = made(OLD_BY_PCI[0], |fake| fake.is_wrong = 2);
    chip.start(&file_of(8192)).unwrap();
    assert_eq!(fake.borrow().times_on, 3);
}

#[test]
fn bad_files() {
    let (mut chip, ..) = made(OLD_BY_PCI[0], |_| {});
    let good = file_of(8192);
    let mut changed = good.clone();
    changed[7] ^= 1;
    for bad in [&[][..], &good[1..], &changed, &file_of(2048)] {
        assert_eq!(chip.start(bad), Err(Failure::File));
    }
    chip.start(&good).unwrap();
}

#[test]
fn one_without_anything_inside() {
    let (chip, fake, _) = started(OLD_BY_PCI[0], |fake| {
        let own = fake.inside;
        fake.inside.fill(0xFF);
        // These are checked.
        fake.inside[0x46..0x54].copy_from_slice(&own[0x46..0x54]);
        fake.inside[0x26..0x46].copy_from_slice(&own[0x26..0x46]);
        fake.inside[0x5E..0x60].copy_from_slice(&own[0x5E..0x60]);
        fake.inside[0x22..0x24].copy_from_slice(&own[0x22..0x24]);
    });
    assert_eq!(chip.mac(), [RANDOM[0] & !1 | 2, 1, 2, 3, 4, 5]);
    // As if it had an RF5225.
    assert_eq!(chip.abilities().len(), 2);
    assert_eq!(fake.borrow().channels, [2412]);
}

#[test]
fn turns_off_and_on() {
    let (mut chip, fake, more) = started(OLD_BY_PCI[0], |_| {});
    chip.stop();
    {
        let fake = fake.borrow();
        assert_eq!((fake.register(0x3028), fake.register(0x3064)), (0x1818, 0));
        assert_eq!(fake.register(0x3040) >> 16 & 1, 1);
        assert_eq!(fake.told.last(), Some(&(0x50, [0, 0x60, 0])));
        // It does not touch the memory any more.
        assert_eq!(fake.register(0x3458) & 1, 0);
    }
    fake.borrow_mut().arrivals.push_back(vec![1; 90]);
    let _ = chip.receive();
    assert_eq!(more.borrow().given, 0);
    fake.borrow_mut().arrivals.clear();
    chip.start(&file_of(8192)).unwrap();
    chip.start(&file_of(8192)).unwrap();
    assert_eq!(fake.borrow().times_on, 3);
    fake.borrow_mut().hear(40, &beacon());
    assert_eq!(chip.receive().unwrap().len(), 1);
    fake.borrow_mut().is_gone = true;
    chip.stop();
}

#[test]
fn what_it_is_told_of_a_network() {
    let (_, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    let own = |at: u16| fake.borrow().register(at);
    assert_eq!((own(0x3024), own(0x3020) >> 16), (9, 342));
    assert_eq!((own(0x3050), own(0x3054)), (0x740E_0000, 0b11));
    assert_eq!(own(0x3064), 1 << 17 | 1600);
    let waits = [0x3420, 0x3424, 0x3428, 0x3474, 0x3478].map(own);
    assert_eq!(waits, [0x7322, 0x4432, 0xAA43, 0x005E_002F, 0]);
    assert_eq!(fake.borrow().told.last(), Some(&(0x50, [0x60, 0x60, 0])));
}

/// All the sizes and speeds, in all the rings: the made-up chip checks what it is told of each one.
#[test]
fn what_goes_out() {
    let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    let mut speeds = Vec::new();
    for size in (0..1500).chain(2000..2374) {
        let priority = (size % 8) as u8;
        send(&mut chip, data(priority, size)).unwrap();
        fake.borrow_mut().wait(20);
        fake.borrow_mut().hear(40, &beacon());
        chip.receive().unwrap();
        let sent = fake.borrow_mut().sent.pop().unwrap();
        assert_eq!(sent.frame.len(), 26 + size);
        let queue = [2, 3, 3, 2, 1, 1, 0, 0][usize::from(priority)];
        assert_eq!(sent.queue, queue);
        speeds.push(sent.speed());
    }
    speeds.sort();
    speeds.dedup();
    assert!(speeds.contains(&(1 << 14 | 7)) && speeds.contains(&(8 | 3)));
    send(&mut chip, data(0, 2400)).unwrap();
    assert!(fake.borrow().sent.is_empty());
}

/// Many at once without listening to it: it only keeps what became of a few.
#[test]
fn it_is_asked_in_time() {
    let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    for _ in 0..500 {
        send(&mut chip, data(0, 100)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 500);
}

/// It finds the fastest one that is heard, from what it says of each one.
#[test]
fn it_learns() {
    const OLD_ONE: u16 = 1 << 14;
    for (band, number) in [(Band::Two, 6), (Band::Five, 36)] {
        let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(band, number));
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
            let mut all: Vec<u16> = last.map(|one| one.speed()).collect();
            all.sort();
            all[1000]
        };
        assert_eq!(common(|_| true), OLD_ONE | 7);
        assert_eq!(common(|speed| speed <= OLD_ONE | 4), OLD_ONE | 4);
        assert_eq!(common(|_| true), OLD_ONE | 7);
        if band == Band::Two {
            assert_eq!(common(|speed| speed <= 1), 8 | 1);
        }
        let slowest = if band == Band::Two { 0 } else { OLD_ONE };
        assert_eq!(common(|_| false), slowest);
    }
}

/// While it does not take anything, what does not fit is lost, and after a while it is said.
#[test]
fn a_full_ring() {
    let (mut chip, fake, more) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    more.borrow_mut().holds = true;
    for _ in 0..32 {
        send(&mut chip, data(0, 9)).unwrap();
    }
    let start = fake.borrow().now();
    send(&mut chip, data(0, 9)).unwrap();
    let waited = fake.borrow().now() - start;
    assert!((50..200).contains(&waited), "{waited}");
    // There is still room for the others.
    send(&mut chip, data(6, 9)).unwrap();
    assert!(fake.borrow().now() - start - waited < 5);
    let failed = (0..300).find_map(|_| send(&mut chip, data(0, 9)).err());
    assert_eq!(failed, Some(Failure::Silent));
}

/// More than there are places for.
#[test]
fn it_goes_around() {
    let (mut chip, fake, _) = enter(OLD_BY_PCI[2], &network(Band::Two, 6));
    let mut heard = 0;
    for _ in 0..1000 {
        for _ in 0..3 {
            fake.borrow_mut().hear(40, &beacon());
        }
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 3000);
    for _ in 0..500 {
        fake.borrow_mut().hear(40, &beacon());
    }
    heard = 0;
    for _ in 0..8 {
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 500);
}

#[test]
fn garbage() {
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    for _ in 0..5000 {
        let size = 24 + random() as usize % 200;
        let mut packet: Vec<u8> = (0..size).map(|_| random() as u8).collect();
        if let Some(four) = packet.first_chunk_mut() {
            *four = (random() << 8).to_le_bytes();
        }
        fake.borrow_mut().arrivals.push_back(packet);
        fake.borrow_mut().news.push_back(random());
        fake.borrow_mut().news.push_back(random() << 8 | 1);
        fake.borrow_mut().registers.insert(0x30C4, random() << 12);
        fake.borrow_mut().wait(u64::from(random() % 90));
        chip.receive().unwrap();
        fake.borrow_mut().news.clear();
        send(&mut chip, data(random() as u8 % 8, random() as usize % 90)).unwrap();
    }
    for size in 0..60 {
        for first in [0x88, 0xB0, 0x40] {
            send(&mut chip, vec![first; size]).unwrap();
        }
    }
}

#[test]
fn it_is_taken_out() {
    let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    fake.borrow_mut().is_gone = true;
    assert_eq!(chip.receive().unwrap_err(), Failure::Bus(Gone));
    assert_eq!(send(&mut chip, data(0, 9)), Err(Failure::Bus(Gone)));
    assert_eq!(chip.start(&file_of(8192)), Err(Failure::Silent));
}

/// The network goes near and far, and somebody switches it off.
#[test]
fn it_looks_after_the_radio() {
    let (mut chip, fake, _) = enter(OLD_BY_PCI[0], &network(Band::Two, 6));
    let mut level = |heard: u8, noise: u32| {
        for _ in 0..200 {
            fake.borrow_mut().wait(1000);
            fake.borrow_mut().hear(heard, &beacon());
            fake.borrow_mut().registers.insert(0x30C4, noise << 16);
            chip.receive().unwrap();
        }
        fake.borrow().base[17]
    };
    assert_eq!(
        [level(12, 0), level(30, 0), level(46, 0), level(54, 0)],
        [0x60, 0x40, 0x30, 0x28]
    );
    assert_eq!(
        [level(60, 0), level(60, 900), level(60, 300)],
        [0x20, 0x3C, 0x3C]
    );
    fake.borrow_mut().is_allowed = false;
    fake.borrow_mut().wait(1000);
    assert_eq!(chip.receive().unwrap_err(), Failure::SwitchedOff);
}

/// In each channel with what was measured there, and never above what is allowed.
#[test]
fn how_loud_it_speaks() {
    for card in [OLD_BY_PCI[0], OLD_BY_PCI[5]] {
        for (band, number, place) in [
            (Band::Two, 1, 0),
            (Band::Two, 14, 13),
            (Band::Five, 40, 15),
            (Band::Five, 100, 22),
            (Band::Five, 165, 37),
        ] {
            let (mut chip, fake, _) = enter(card, &network(band, number));
            send(&mut chip, data(0, 9)).unwrap();
            assert_eq!(fake.borrow().power(), measured(place).min(20));
            assert_eq!(fake.borrow().sent.len(), 1);
        }
    }
}

#[test]
fn known_ones() {
    for (product, model, name) in [
        (0x0301, Model::Rt2561s, "rt2561s.bin"),
        (0x0302, Model::Rt2561, "rt2561.bin"),
        (0x0401, Model::Rt2661, "rt2661.bin"),
    ] {
        assert_eq!(find(0x1814, product), Some(model));
        assert!(is_one(0x1814, product));
        assert_eq!(model.firmware(), name);
        assert_eq!(registers(model), 0x8000);
        assert!(memory(model) <= MEMORY);
    }
    assert_eq!(
        (registers(Model::Rt2860), memory(Model::Rt2860)),
        (REGISTERS, MEMORY)
    );
}

#[test]
fn the_real_files() {
    let Some(folder) = std::env::var_os("WIFI_FIRMWARE") else {
        return;
    };
    for card in OLD_BY_PCI {
        let path = std::path::Path::new(&folder).join(card.model.firmware());
        let file = std::fs::read(path).unwrap();
        let (mut chip, fake) = off::<Pci<Slots>>(card);
        fake.borrow_mut().file = file.clone();
        chip.start(&file).unwrap();
        assert_eq!(fake.borrow().times_on, 1);
    }
}
