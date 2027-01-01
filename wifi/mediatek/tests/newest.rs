//! What only the MT7927 and the MT7928 do in another way. The made-up chip checks on its own that each
//! order and each frame are as the one that it is needs them.

mod fake;

use fake::board::Board;
use fake::{Asked, Fake, OWN, Reach, Way, Wire, code, patch, shared, started_as, word};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wifi::security::{Kind, Method};
use wifi::station::{Action, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_mediatek::pci::{Gone, Pci};
use wifi_mediatek::usb::Usb;
use wifi_mediatek::{Chip, Failure, Step};

const DOUBLE: u32 = 0x7927;
const LAST: u32 = 0x7928;
const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

fn network(band: Band, number: u8, kind: Kind) -> Network {
    let elements = match band {
        Band::Two => vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36],
        _ => vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108],
    };
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind,
        abilities: 1 << 10 | 1,
        interval: 100,
        elements,
        seen: 0,
    }
}

fn frame(kind: u8, body: &[u8]) -> Action {
    let start = [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0, 0]];
    Action::Send {
        frame: [&start.concat()[..], body].concat(),
        is_protected: false,
    }
}

fn enter<L: Reach>(chip: &mut Chip<L>) {
    let action = Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    };
    chip.perform(&action).unwrap();
}

/// A whole visit to a network: its first words, its keys, something each way, a search, and goodbye.
fn visit<L: Reach>(chip: &mut Chip<L>, fake: &Rc<RefCell<Fake>>, network: Network) {
    let is_open = network.kind == Kind::Open;
    let channel = network.channel;
    chip.perform(&Action::Join(network)).unwrap();
    chip.perform(&frame(0xB0, &[0, 0, 1, 0, 0, 0])).unwrap();
    enter(chip);
    if !is_open {
        for (kind, number) in [(KeyKind::Pairwise, 0), (KeyKind::Group, 1)] {
            let key = Key {
                kind,
                number,
                key: [7; 16],
                signing: None,
                sequence: [0; 6],
            };
            chip.perform(&Action::Install(key)).unwrap();
        }
        assert_eq!(fake.borrow().keys[&1].len(), 1);
        assert_eq!(fake.borrow().keys[&19].len(), 1);
    }
    let body = [&[0xAA, 0xAA, 3, 0, 0, 0, 8, 0][..], b"hola"].concat();
    for _ in 0..600 {
        chip.perform(&frame(8, &body)).unwrap();
    }
    let start = [&[8, 2, 0, 0][..], &OWN, &NETWORK, &[2; 6], &[0, 0]].concat();
    let own = [&start[..], &body].concat();
    let place = u32::from(channel.number) << 8;
    if is_open {
        fake.borrow_mut().hear([0, 0, 0, place, 0], &[], &own);
        assert_eq!(chip.receive().unwrap().len(), 1);
    }
    chip.perform(&Action::Scan(b"casa".into())).unwrap();
    fake.borrow_mut().finish_search();
    let reports = chip.receive().unwrap();
    assert!(matches!(reports[..], [Report::Scanned]), "{reports:?}");
    chip.perform(&Action::Leave).unwrap();
    assert!(!fake.borrow().stations.contains_key(&1));
    assert_eq!(chip.refusals(), 0);
}

fn visits<L: Reach>(model: u32) {
    let (mut chip, fake) = started_as::<L>(model);
    assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
    // From a band to the other one and back, which changes the half that is used.
    let password = Kind::Password(Method::Password);
    visit(&mut chip, &fake, network(Band::Two, 6, Kind::Open));
    visit(&mut chip, &fake, network(Band::Five, 36, password));
    visit(&mut chip, &fake, network(Band::Five, 40, Kind::Open));
    visit(&mut chip, &fake, network(Band::Two, 1, password));
    // And after starting again it is as at first.
    let more = [&shared().0[..], &code().0];
    let more = if model == LAST { &more[..] } else { &[] };
    chip.start_with(&patch().0, &code().0, more).unwrap();
    visit(&mut chip, &fake, network(Band::Five, 36, Kind::Open));
}

#[test]
fn whole_visits() {
    visits::<Usb<Wire>>(DOUBLE);
    visits::<Pci<Board>>(DOUBLE);
    visits::<Pci<Board>>(LAST);
}

#[test]
fn known_by_its_product() {
    let identify = |model, product| {
        let fake = Rc::new(RefCell::new(Fake::of(model)));
        let mut chip = Chip::new(Pci::of(Board::new(fake).0, product));
        chip.identify().map(|one| (one.name, one.more.len()))
    };
    for product in [0x7927, 0x6639, 0x0738] {
        assert_eq!(identify(DOUBLE, product), Ok(("MediaTek MT7927", 0)));
    }
    for product in [0x7928, 0x7935] {
        assert_eq!(identify(LAST, product), Ok(("MediaTek MT7928", 2)));
    }
    let fake = Rc::new(RefCell::new(Fake::of(LAST)));
    let mut chip = Chip::new(Usb::new(Wire(fake)));
    assert_eq!(chip.identify().err(), Some(Failure::Model(LAST)));

    for (model, product) in [(DOUBLE, 0x7927), (LAST, 0x7928)] {
        let fake = Rc::new(RefCell::new(Fake::of(model)));
        let (board, extra) = Board::new(fake);
        extra.borrow_mut().is_gone = true;
        let mut chip = Chip::new(Pci::of(board, product));
        assert_eq!(chip.identify().err(), Some(Failure::Bus(Gone)));
    }
}

/// The registers, from the functions of the Linux driver that are only of each one.
#[test]
fn how_a_card_is_left() {
    let common = [
        (0x1801_1100, 1 << 1),
        (0x7C02_4204, 0),
        (0x7C02_420C, !0),
        (0x7C02_4280, !0),
        (0x7C02_42F0, 0),
        (0x5400_0120, 2),
        (0x7C02_41F4, 1),
        (0x7C02_6004, 1 << 28),
    ];
    let double = [
        (0x7403_0188, 0),
        (0x7403_0194, 1 << 8),
        (0x7002_8600, 0),
        (0x7002_5034, 1),
        (0x820E_4008, 0x1234_5678),
        (0x7C02_70F0, 0x0066_0077),
        (0x7C02_70F4, 0x0000_1100),
        (0x7C02_70F8, 0x0030_004F),
        (0x7C02_70FC, 0x0054_2200),
        (0x7C02_4690, 0x0000_0008),
        (0x7C02_4698, 0x0080_0008),
        (0x7C02_469C, 0x0100_0004),
        (0x7C02_4640, 0x0140_0004),
        (0x7C02_463C, 0x0180_0010),
        (0x7C02_4600, 0x0280_0004),
        (0x7C02_42B4, 1 << 28),
        (0x7C02_4298, 0x0F00),
        (0x7C02_429C, 0x7F00),
        // Sends, receives, and how; what it had is not in it.
        (0x7C02_4208, 0x5420_BA75),
    ];
    let last = [
        (0x7404_0188, 0),
        (0x7404_0194, 1 << 8),
        (0x7C02_4680, 0x0000_0008),
        (0x7C02_4684, 0x0080_0004),
        (0x7C02_4688, 0x00C0_0008),
        (0x7C02_468C, 0x0140_0004),
        (0x7C02_4690, 0x0180_0004),
        (0x7C02_4694, 0x01C0_0004),
        (0x7C02_4698, 0x0200_0004),
        (0x7C02_4600, 0x0240_0010),
        (0x7C02_4604, 0x0340_0010),
        (0x7C02_4608, 0x0440_0010),
        (0x7C02_460C, 0x0540_0010),
        (0x7C02_4610, 0x0640_0010),
        (0x7C02_4614, 0x0740_0010),
        (0x7C02_463C, 0x0840_0004),
        (0x7C02_4640, 0x0880_0004),
        (0x7C02_4208, 0x5410_B855),
        (0x7C02_4260, 0x0002_0002),
        (0x7C02_426C, 0x0002_0002),
        (0x7C02_42B0, 0x28C0_049F),
        (0x7C02_4298, 0),
        (0x7C02_429C, 0),
        (0x7C02_6204, 1 << 18),
        (0x7C02_6208, 0x0010_07E0),
        (0x7C02_620C, 0x0008_0001),
        (0x7C02_6210, 0xFFFF_7FC0),
        (0x7C02_6214, !0),
        (0x7C02_6218, !0),
        (0x7C02_6224, !0),
        (0x7C02_6228, 0x0400_0000),
        (0x7C02_6234, 0x0403_0303),
        (0x7C02_6244, 5),
        (0x7C02_6300, 0x03F0_0010),
        (0x7C02_6314, 0x03F0_0010),
        (0x7C02_6318, 0),
        (0x7C02_633C, 0x0030_0000),
        (0x7C02_63FC, 0),
    ];
    let check = |model, own: &[(u32, u32)]| {
        let (_, fake) = started_as::<Pci<Board>>(model);
        for &(register, value) in common.iter().chain(own) {
            let is = fake.borrow().register(register);
            assert_eq!(is, value, "{model:#x} {register:#x}: {is:#x}");
        }
        let speeds = [0, 1, 2, 3, 0x4B, 0x4F, 0x4A, 0x4E, 0x49, 0x4D, 0x48, 0x4C];
        let speeds: HashMap<u32, u32> = (14..).zip(speeds).collect();
        assert_eq!(fake.borrow().newer.speeds, speeds);
    };
    check(DOUBLE, &double);
    check(LAST, &last);
}

/// Where the half of the radio goes in what is before a frame, and what is only of the last one.
#[test]
fn what_goes_out() {
    let sent = |model, band, number| {
        let (mut chip, fake) = started_as::<Pci<Board>>(model);
        chip.perform(&Action::Join(network(band, number, Kind::Open)))
            .unwrap();
        chip.perform(&frame(0xB0, &[0, 0, 1, 0, 0, 0])).unwrap();
        let (_, words, _) = fake.borrow_mut().sent.pop().unwrap();
        (words[1] >> 12 & 3, words[6])
    };
    let usual = 1 << 2 | 1 << 3 | 1 << 4;
    assert_eq!(sent(DOUBLE, Band::Two, 1), (0, usual | 14 << 16));
    assert_eq!(sent(DOUBLE, Band::Five, 36), (1, usual | 18 << 16));
    let own = 1 << 2 | 1 << 3 | 1 << 10 | 8 << 22;
    assert_eq!(sent(LAST, Band::Five, 36), (0, own | 18 << 16));
}

#[test]
fn the_files_of_the_last_one() {
    let start = |fake: Fake, shared: &[u8], radio: &[u8]| {
        let fake = Rc::new(RefCell::new(fake));
        let mut chip = Chip::new(Pci::of(Board::new(fake.clone()).0, 0x7928));
        let result = chip.start_with(&patch().0, &code().0, &[shared, radio]);
        (result, chip.step(), fake)
    };
    let (file, sections) = shared();
    let (result, _, fake) = start(Fake::of(LAST), &file, &code().0);
    assert_eq!(result, Ok(()));
    assert!(fake.borrow().newer.shared == sections);
    // Those of the radio are said to be of another part.
    let radio = code().1.into_iter();
    let radio: Vec<_> = radio
        .map(|(address, mode, data)| (address, mode | 1 << 4, data))
        .collect();
    assert!(fake.borrow().newer.radio == radio);

    // Cut anywhere, with sizes that lie, or something else.
    for size in 0..file.len() {
        let (result, step, _) = start(Fake::of(LAST), &file[..size], &code().0);
        assert_eq!((result, step), (Err(Failure::File), Step::Patch));
    }
    for at in [44, 96, 104, 160 + 4, 160 + 8, 224 + 4, 224 + 8] {
        let mut file = file.clone();
        file[at..at + 4].fill(0xFF);
        assert_eq!(
            start(Fake::of(LAST), &file, &code().0).0,
            Err(Failure::File)
        );
    }
    let (result, step, _) = start(Fake::of(LAST), &file, &[1; 50]);
    assert_eq!((result, step), (Err(Failure::File), Step::Code));
    // It does not like who has signed it.
    let mut fake = Fake::of(LAST);
    fake.rejects_shared = true;
    let (result, step, _) = start(fake, &file, &code().0);
    assert_eq!((result, step), (Err(Failure::Refused), Step::Patch));
    // The other half has already put it.
    let mut fake = Fake::of(LAST);
    fake.keeps_shared = true;
    let (result, _, fake) = start(fake, &file, &code().0);
    assert_eq!(result, Ok(()));
    assert!(fake.borrow().newer.shared.is_empty());
    // Without them, or with those of others.
    let fake = Rc::new(RefCell::new(Fake::of(LAST)));
    let mut chip = Chip::new(Pci::of(Board::new(fake).0, 0x7928));
    let result = chip.start(&patch().0, &code().0);
    assert_eq!(result, Err(Failure::File));
    let fake = Rc::new(RefCell::new(Fake::of(DOUBLE)));
    let mut chip = Chip::new(Pci::of(Board::new(fake).0, 0x7927));
    let result = chip.start_with(&patch().0, &code().0, &[&file, &code().0]);
    assert_eq!(result, Err(Failure::File));
}

/// It works with a single half if it does not say anything of both.
#[test]
fn where_it_fails() {
    let start = |model, mute| {
        let mut fake = Fake::of(model);
        fake.mute = Some(mute);
        let fake = Rc::new(RefCell::new(fake));
        let mut chip = Chip::new(<Pci<Board> as Reach>::new(fake));
        let more = [&shared().0[..], &code().0];
        let more = if model == LAST { &more[..] } else { &[] };
        let result = chip.start_with(&patch().0, &code().0, more);
        (result, chip.step())
    };
    let silent = Err(Failure::Silent);
    for kind in 0x30..=0x32 {
        assert_eq!(start(LAST, Asked::Loader(kind)), (silent, Step::Patch));
    }
    let asks = Asked::Unified(0x0D);
    assert_eq!(start(LAST, asks), (silent, Step::Prepare));
}

#[test]
fn garbage() {
    for model in [DOUBLE, LAST] {
        let (mut chip, fake) = started_as::<Pci<Board>>(model);
        let own = network(Band::Five, 36, Kind::Open);
        chip.perform(&Action::Join(own)).unwrap();
        enter(&mut chip);
        for kind in (0..32).filter(|&kind| kind != 7) {
            for size in 4..80 {
                let mut packet = vec![0xFF; size];
                packet[3] = kind << 3;
                for way in [Way::Air, Way::Program] {
                    fake.borrow_mut().out.push_back((way, packet.clone()));
                }
            }
            chip.receive().unwrap();
        }
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        fake.borrow_mut().finish_search();
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    }
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for model in [DOUBLE, LAST] {
        let fake = Rc::new(RefCell::new(Fake::of(model)));
        let mut chip = Chip::new(<Pci<Board> as Reach>::new(fake.clone()));
        let own = chip.identify().unwrap();
        let read = |name: &str| std::fs::read(format!("{folder}/{name}")).unwrap();
        let more: Vec<_> = own.more.iter().map(|one| read(one)).collect();
        let more: Vec<_> = more.iter().map(|one| &one[..]).collect();
        chip.start_with(&read(own.patch), &read(own.code), &more)
            .unwrap();
        let fake = fake.borrow();
        for (address, mode, data) in fake.newer.radio.iter().chain(&fake.sections) {
            println!("{address:#x} {mode:#x} {}", data.len());
        }
        assert!(word(&fake.sections[0].2, 0) != 0 && fake.start.is_some());
        let shared: Vec<_> = fake.newer.shared.iter().map(Vec::len).collect();
        let expected = [64 + 3 * 64 + 0x700, 0xCE40, 0x1C0];
        assert_eq!(shared, if model == LAST { &expected[..] } else { &[] });
    }
}
