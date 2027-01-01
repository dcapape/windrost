//! What only the RT73 has: its registers, how it is told its speeds, and how it learns from what it
//! counts.

mod fake;

use fake::old::{OLD, OldWire, file, measured};
use fake::{Broken, Card, Fake, OWN, RANDOM, off, started};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_card::ccmp;
use wifi_ralink::usb::{self, Usb};
use wifi_ralink::{Chip, Failure, Model, Step};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

type Own = (Chip<Usb<OldWire>>, Rc<RefCell<Fake>>);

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
    let (mut chip, fake) = started::<Usb<OldWire>>(card);
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
    (chip, fake)
}

fn data(size: usize) -> Vec<u8> {
    let start = [&[0x88, 1, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0; 4]].concat();
    [start, vec![0xAA; size]].concat()
}

/// The network says that it is still there.
fn beacon() -> Vec<u8> {
    let start = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    [&start[..], &[0; 14]].concat()
}

fn send(chip: &mut Chip<Usb<OldWire>>, frame: Vec<u8>) -> Result<(), Failure<Broken>> {
    chip.perform(&Action::Send {
        frame,
        is_protected: false,
    })
}

#[test]
fn registers_of_each_one() {
    for card in OLD {
        let (chip, fake) = started::<Usb<OldWire>>(card);
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        assert_eq!(chip.abilities().len(), if card.has_five() { 2 } else { 1 });
        // Nothing after 802.11g.
        assert!(chip.abilities().iter().all(|(_, own)| own.is_empty()));
        let fake = fake.borrow();
        assert_eq!(fake.channels, [2412]);
        let is_new = [3, 4].contains(&card.radio);
        for (at, value) in [
            (0x3008, 0x0000_0002),
            (0x300C, 0x00FF_0100),
            (0x3010, 0),
            (0x3014, 0x0003_0000),
            (0x3018, 0xFFF),
            (0x3020, 364 << 16 | 0x030A),
            (0x3024, 20),
            (0x3028, 0x718),
            (0x302C, 0),
            (0x3034, 0x7F00),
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
            (0x3084, if is_new { 0x1_23B0 } else { 0x23B0 }),
            (0x3094, 0x0004_0A06),
            (0x3098, 0x0008_0606),
            (0x309C, 0x408),
            (0x0400, 0x2222),
            (0x0404, 0x4444),
            (0x0408, 0xAAAA),
        ] {
            assert_eq!(fake.register(at), value, "{at:#x}");
        }
        for (at, value) in [(15, 0x30), (21, 0xC8), (62, 0x04), (102, 0x16), (107, 0x04)] {
            assert_eq!(fake.base[at], value);
        }
        // Only those that hear in both bands know when a frame ends in another way.
        assert_eq!(fake.base[4] >> 5 & 1, u8::from(!card.has_five()));
        // It is on, and its lights are the other way round.
        assert_eq!(fake.told.last(), Some(&(10, [0x20, 0x60, 0])));
    }
}

/// An amplifier outside, and each antenna. The made-up chip checks it in each channel.
#[test]
fn with_other_parts() {
    for card in OLD {
        for antenna in [1, 2, 3] {
            let (mut chip, fake) = off::<Usb<OldWire>>(card);
            {
                let mut fake = fake.borrow_mut();
                fake.inside[0x22] = 0x10;
                fake.inside[0x20] = fake.inside[0x20] & !0x30 | antenna << 4;
            }
            chip.start(&file()).unwrap();
            // When it hears with any of them, it also says when a frame ends.
            let ends = antenna == 3 || !card.has_five();
            assert_eq!(fake.borrow().base[4] >> 5 & 1, u8::from(ends));
            if card.has_five() {
                chip.perform(&Action::Join(network(Band::Five, 64)))
                    .unwrap();
                assert_eq!(fake.borrow().channels.last(), Some(&5320));
                assert_eq!(fake.borrow().base[4] >> 5 & 1, 0);
            }
        }
    }
}

#[test]
fn failures() {
    let fails = |change: fn(&mut Fake)| {
        let (mut chip, fake) = off::<Usb<OldWire>>(OLD[0]);
        change(&mut fake.borrow_mut());
        chip.start(&file()).unwrap_err()
    };
    let who = |fake: &mut Fake, value| fake.registers.insert(0x3000, value);
    assert_eq!(fails(|fake| fake.is_allowed = false), Failure::SwitchedOff);
    assert_eq!(fails(|fake| fake.is_gone = true), Failure::Bus(Broken));
    // Another chip, a version that there is not, and another radio.
    let failure = fails(|fake| {
        fake.registers.insert(0x3000, 0x2_5611);
    });
    assert_eq!(failure, Failure::Model(0x2_5611));
    let failure = fails(|fake| {
        fake.registers.insert(0x3000, 0x2_5730);
    });
    assert_eq!(failure, Failure::Model(0x2_5730));
    assert_eq!(fails(|fake| fake.inside[0x21] = 9 << 3), Failure::Model(9));
    for value in [0, !0] {
        let (mut chip, fake) = off::<Usb<OldWire>>(OLD[0]);
        who(&mut fake.borrow_mut(), value);
        assert_eq!(chip.start(&file()), Err(Failure::Silent));
    }
}

#[test]
fn bad_files() {
    let (mut chip, _) = off::<Usb<OldWire>>(OLD[0]);
    let good = file();
    let mut changed = good.clone();
    changed[7] ^= 1;
    for bad in [&[][..], &good[..2047], &good[1..], &changed, &[0; 4096]] {
        assert_eq!(chip.start(bad), Err(Failure::File));
    }
    chip.start(&good).unwrap();
}

#[test]
fn one_without_anything_inside() {
    for byte in [0xFF, 0x7F, 0x80, 0xA5] {
        let (mut chip, fake) = off::<Usb<OldWire>>(OLD[0]);
        {
            let mut fake = fake.borrow_mut();
            let own = fake.inside;
            fake.inside.fill(byte);
            // These are checked.
            fake.inside[0x46..0x54].copy_from_slice(&own[0x46..0x54]);
            fake.inside[0x26..0x46].copy_from_slice(&own[0x26..0x46]);
            fake.inside[0x5E..0x60].copy_from_slice(&own[0x5E..0x60]);
            fake.inside[0x22..0x24].copy_from_slice(&own[0x22..0x24]);
            if byte != 0xFF {
                fake.inside[0x20..0x22].copy_from_slice(&own[0x20..0x22]);
            }
        }
        chip.start(&file()).unwrap();
        let has_address = byte != 0xFF && byte & 1 == 0;
        let spare = [RANDOM[0] & !1 | 2, 1, 2, 3, 4, 5];
        assert_eq!(chip.mac(), if has_address { [byte; 6] } else { spare });
    }
}

#[test]
fn turns_off_and_on() {
    let (mut chip, fake) = started::<Usb<OldWire>>(OLD[0]);
    chip.stop();
    {
        let fake = fake.borrow();
        assert_eq!((fake.register(0x3028), fake.register(0x3064)), (0x1818, 0));
        assert_eq!(fake.register(0x3040) >> 16 & 1, 1);
        assert_eq!(fake.told.last(), Some(&(10, [0, 0x60, 0])));
    }
    chip.start(&file()).unwrap();
    chip.start(&file()).unwrap();
    assert_eq!(fake.borrow().times_on, 3);
    fake.borrow_mut().is_gone = true;
    chip.stop();
}

#[test]
fn what_it_is_told_of_a_network() {
    let own = |fake: &Rc<RefCell<Fake>>, at: u16| fake.borrow().register(at);
    let (_, fake) = enter(OLD[0], &network(Band::Two, 6));
    // Short slots and starts, the beacons, and the speeds of the answers.
    assert_eq!((own(&fake, 0x3024), own(&fake, 0x3020) >> 16), (9, 342));
    assert_eq!(own(&fake, 0x3050), 0x740E_0000);
    assert_eq!(own(&fake, 0x3064), 1 << 17 | 1600);
    assert_eq!(own(&fake, 0x3054), 0b11);
    // Voice, video, the usual traffic and that of the background.
    let waits = [0x400, 0x404, 0x408, 0x40C, 0x410].map(|at| own(&fake, at));
    assert_eq!(waits, [0x7322, 0x4432, 0xAA43, 0x005E_002F, 0]);
    assert_eq!(fake.borrow().told.last(), Some(&(10, [0x60, 0x60, 0])));

    let (_, fake) = enter(OLD[0], &network(Band::Five, 36));
    assert_eq!(own(&fake, 0x3054), 0x150);
    assert_eq!(fake.borrow().told.last(), Some(&(10, [0xA0, 0x60, 0])));

    let mut old = network(Band::Two, 6);
    old.abilities = 1;
    let (_, fake) = enter(OLD[0], &old);
    assert_eq!((own(&fake, 0x3024), own(&fake, 0x3020) >> 16), (20, 364));
    assert_eq!(own(&fake, 0x3050), 0x740A_0000);
}

/// All the sizes and speeds: the made-up chip checks what it is told of each one.
#[test]
fn what_goes_out() {
    for (packet, outputs) in [(64, 1), (512, 4)] {
        let (mut chip, fake) = enter(OLD[2], &network(Band::Two, 6));
        (fake.borrow_mut().packet, fake.borrow_mut().outputs) = (packet, outputs);
        let mut speeds = Vec::new();
        for size in (0..1500).chain(2000..2374) {
            send(&mut chip, data(size)).unwrap();
            fake.borrow_mut().wait(20);
            fake.borrow_mut().hear(40, &beacon());
            chip.receive().unwrap();
            let sent = fake.borrow_mut().sent.pop().unwrap();
            assert_eq!(sent.frame.len(), 26 + size);
            speeds.push(sent.speed());
        }
        speeds.sort();
        speeds.dedup();
        // At 11 Mb/s, with the short start.
        assert!(speeds.contains(&(1 << 14 | 7)) && speeds.contains(&(8 | 3)));
        // More than what fits is not sent.
        send(&mut chip, data(2400)).unwrap();
        assert!(fake.borrow().sent.is_empty());
    }
}

/// It finds the fastest one that is heard, from what is counted of all of them together.
#[test]
fn it_learns() {
    const OLD_ONE: u16 = 1 << 14;
    for (band, number) in [(Band::Two, 6), (Band::Five, 36)] {
        let (mut chip, fake) = enter(OLD[2], &network(band, number));
        let mut common = |hears: fn(u16) -> bool| {
            fake.borrow_mut().hears = hears;
            for _ in 0..6000 {
                send(&mut chip, data(100)).unwrap();
                fake.borrow_mut().wait(5);
                fake.borrow_mut().hear(40, &beacon());
                chip.receive().unwrap();
            }
            let sent = std::mem::take(&mut fake.borrow_mut().sent);
            let mut all: Vec<u16> = sent
                .iter()
                .rev()
                .take(2000)
                .map(|one| one.speed())
                .collect();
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

#[test]
fn what_comes_in() {
    for (band, number) in [(Band::Two, 6), (Band::Five, 100)] {
        for outside in [0, 0x10] {
            let (mut chip, fake) = off::<Usb<OldWire>>(OLD[2]);
            fake.borrow_mut().inside[0x22] = outside;
            chip.start(&file()).unwrap();
            chip.perform(&Action::Join(network(band, number))).unwrap();
            let key = Key {
                kind: KeyKind::Pairwise,
                number: 0,
                key: [1; 16],
                signing: None,
                sequence: [0; 6],
            };
            chip.perform(&Action::Install(key)).unwrap();
            let plain = |order: u8| {
                let start = [&[0x88, 2, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
                [&start[..], &[order << 4, 0, 0, 0], b"what it says"].concat()
            };
            let mut closed = plain(1);
            ccmp::close(&[1; 16], 1, &mut closed).unwrap();
            fake.borrow_mut().hear(44, &closed);
            let reports = chip.receive().unwrap();
            let [Report::Frame(frame, heard)] = &reports[..] else {
                panic!("{reports:?}");
            };
            assert_eq!(frame[24..], plain(1)[24..]);
            assert_eq!((heard.signal, heard.was_protected), (-60, true));
            // The chip says that it is broken.
            fake.borrow_mut().hear_with(44, &plain(2), 1);
            assert!(chip.receive().unwrap().is_empty());
        }
    }
}

#[test]
fn garbage() {
    let mut value = 1_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    let (mut chip, fake) = enter(OLD[0], &network(Band::Two, 6));
    for _ in 0..5000 {
        let size = random() as usize % 200;
        let mut packet: Vec<u8> = (0..size).map(|_| random() as u8).collect();
        if let Some(four) = packet.first_chunk_mut() {
            *four = ((random() % 180) << 16).to_le_bytes();
        }
        fake.borrow_mut().arrivals.push_back(packet);
        for at in [0x30C4, 0x30D0, 0x30D4] {
            fake.borrow_mut().registers.insert(at, random() << 12);
        }
        fake.borrow_mut().wait(u64::from(random() % 90));
        chip.receive().unwrap();
        send(&mut chip, data(random() as usize % 90)).unwrap();
    }
    for size in 0..60 {
        for first in [0x88, 0xB0, 0x40] {
            send(&mut chip, vec![first; size]).unwrap();
        }
    }
}

/// The network goes near and far, and somebody switches it off.
#[test]
fn it_looks_after_the_radio() {
    let (mut chip, fake) = enter(OLD[0], &network(Band::Two, 6));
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
        [level(12, 0), level(30, 0), level(46, 0)],
        [0x60, 0x40, 0x2C]
    );
    assert_eq!(
        [level(54, 0), level(60, 0), level(60, 900)],
        [0x24, 0x1C, 0x3C]
    );
    fake.borrow_mut().is_allowed = false;
    fake.borrow_mut().wait(1000);
    assert_eq!(chip.receive().unwrap_err(), Failure::SwitchedOff);
}

/// In each channel with what was measured there, and never above what is allowed. The made-up chip also
/// checks it when it goes to each one.
#[test]
fn how_loud_it_speaks() {
    for (band, number, place) in [
        (Band::Two, 1, 0),
        (Band::Two, 11, 10),
        (Band::Two, 14, 13),
        (Band::Five, 40, 15),
        (Band::Five, 100, 22),
        (Band::Five, 165, 37),
    ] {
        let (mut chip, fake) = enter(OLD[2], &network(band, number));
        send(&mut chip, data(9)).unwrap();
        assert_eq!(fake.borrow().power(), measured(place).min(20));
        assert_eq!(fake.borrow().sent.len(), 1);
    }
}

#[test]
fn known_ones() {
    for (vendor, product) in [(0x148F, 0x2573), (0x148F, 0x2671), (0x07D1, 0x3C03)] {
        assert_eq!(usb::find(vendor, product), Some(Model::Rt73));
    }
    assert_eq!(Model::Rt73.firmware(), "rt73.bin");
}

#[test]
fn the_real_file() {
    let Some(folder) = std::env::var_os("WIFI_FIRMWARE") else {
        return;
    };
    let file = std::fs::read(std::path::Path::new(&folder).join("rt73.bin")).unwrap();
    for card in OLD {
        let (mut chip, fake) = off::<Usb<OldWire>>(card);
        fake.borrow_mut().file = file.clone();
        chip.start(&file).unwrap();
        assert_eq!(fake.borrow().times_on, 1);
    }
}
