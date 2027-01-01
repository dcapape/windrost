//! What is only of the newer ones, like the MT7925. What they have in common with the others is tested
//! with them.

mod fake;

use fake::board::{Board, Extra, newer_released};
use fake::{Asked, Fake, OWN, Reach, Stall, Way, Wire, code, half, parts, patch, started_as, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::{Kind, Method};
use wifi::station::{Action, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_mediatek::pci::{self, Gone, Pci};
use wifi_mediatek::usb::{self, Usb};
use wifi_mediatek::{Chip, Failure, Step};

const MODEL: u32 = 0x7925;
const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];

type Shared = Rc<RefCell<Fake>>;

/// One of 802.11ac with 80 MHz, or one of the other band with the abilities of 802.11n.
fn network(band: Band, number: u8, kind: Kind) -> Network {
    let mut elements = match band {
        Band::Two => vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36],
        _ => vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108],
    };
    elements.extend([5, 4, 0, 3, 0, 0]);
    elements.extend([45, 26, 0xEF, 0x01, 0x17, 0xFF, 0xFF]);
    elements.extend([0; 21]);
    elements.extend([221, 24, 0x00, 0x50, 0xF2, 2, 1, 1, 0x80, 0]);
    elements.extend([0x03, 0xA4, 0, 0, 0x27, 0xA4, 0, 0]);
    elements.extend([0x42, 0x43, 0x5E, 0, 0x62, 0x32, 0x2F, 0]);
    if band == Band::Five {
        elements.extend([61, 3, number, 7, 0, 192, 5, 1, 0, 0, 0, 0]);
        elements.extend([191, 12, 0xB2, 0x79, 0x8B, 0x03]);
        elements.extend([0xEA, 0xFF, 0, 0, 0xEA, 0xFF, 0, 0]);
    }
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

fn enter<L: Reach>(chip: &mut Chip<L>) {
    let action = Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    };
    chip.perform(&action).unwrap();
}

fn entered(network: &Network) -> (Chip<Usb<Wire>>, Shared) {
    let (mut chip, fake) = started_as(MODEL);
    chip.perform(&Action::Join(network.clone())).unwrap();
    enter(&mut chip);
    assert_eq!(chip.refusals(), 0);
    (chip, fake)
}

/// The orders of a kind that it has been given.
fn told(fake: &Fake, number: u16) -> Vec<Vec<u8>> {
    let all = fake.orders.iter();
    let own = all.filter(|one| one.0 == Asked::Unified(number));
    own.map(|one| one.1.clone()).collect()
}

fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    [
        &[kind, 1, 0, 0][..],
        &NETWORK,
        &OWN,
        &NETWORK,
        &[0, 0],
        body,
    ]
    .concat()
}

fn send(frame: Vec<u8>) -> Action {
    Action::Send {
        frame,
        is_protected: false,
    }
}

#[test]
fn known_ones() {
    for (vendor, product) in [(0x0E8D, 0x7925), (0x0846, 0x9050), (0x0846, 0x9072)] {
        assert!(usb::is_one(vendor, product));
    }
    // It needs more than what those that only ask whether it is one have at hand.
    for product in [0x7925, 0x0717, 0x7927, 0x6639, 0x0738, 0x7928, 0x7935] {
        assert!(!pci::is_one(0x14C3, product));
        assert_eq!(pci::registers(0x14C3, product), Some(0x20_0000));
        assert_eq!(pci::registers(0x8086, product), None);
    }
    assert_eq!(pci::registers(0x14C3, 0x7922), Some(pci::REGISTERS));
    // These are others.
    assert_eq!(pci::registers(0x14C3, 0x7990), None);
    assert!(usb::is_one(0x0E8D, 0x6639));
    assert!(!usb::is_one(0x0E8D, 0x7928));
}

#[test]
fn it_has_to_be_what_it_says() {
    let identify = |model, product| {
        let fake = Rc::new(RefCell::new(Fake::of(model)));
        let slot = Pci::of(Board::new(fake).0, product);
        Chip::new(slot).identify().map(|one| (one.name, one.code))
    };
    let own = ("MediaTek MT7925", "mt7925/WIFI_RAM_CODE_MT7925_1_1.bin");
    assert_eq!(identify(MODEL, 0x7925), Ok(own));
    assert_eq!(identify(MODEL, 0x0717), Ok(own));
    assert!(identify(0x7922, 0x0616).is_ok());

    // Someone has put another number in it.
    let fake = Rc::new(RefCell::new(Fake::of(MODEL)));
    fake.borrow_mut().registers.insert(0x7001_0200, 0x7927);
    let mut chip = Chip::new(Pci::of(Board::new(fake).0, 0x7925));
    assert_eq!(chip.identify().err(), Some(Failure::Model(0x7927)));
}

#[test]
fn starting() {
    starting_by::<Usb<Wire>>();
    starting_by::<Pci<Board>>();
}

fn starting_by<L: Reach>() {
    let (chip, fake) = started_as::<L>(MODEL);
    let fake = fake.borrow();
    let all = [patch().1, code().1].concat();
    assert!(fake.sections == all, "the sections are not the same");
    assert_eq!((chip.mac(), chip.refusals()), (OWN, 0));
    assert_eq!(chip.step(), Step::Ready);
    let bands: Vec<Band> = chip.abilities().iter().map(|one| one.0).collect();
    assert_eq!(bands, [Band::Two, Band::Five]);

    // What it can do, its log, its adjustments, where it may be, how it protects itself, its power
    // (five in one band and seventeen in the other), three texts, itself, no network, and what it lets
    // through.
    let numbers = fake.orders.iter().filter_map(|one| match one.0 {
        Asked::Unified(number) => Some(number),
        _ => None,
    });
    let mut expected = vec![0x0E, 0x0B, 0x2D, 0x15, 8];
    expected.extend([0x2C; 5 + 17]);
    expected.extend([0x0E, 0x0E, 0x0E, 1, 2, 8]);
    assert_eq!(numbers.collect::<Vec<_>>(), expected);

    let all = [
        (0x820C_C800, 1 << 15),
        (0x820C_C804, 1536 << 3),
        (0x7001_0200, MODEL),
    ];
    for (register, value) in all {
        assert_eq!(fake.register(register), value, "{register:#x}");
    }
    let speeds = [0, 1, 2, 3, 0x4B, 0x4F, 0x4A, 0x4E, 0x49, 0x4D, 0x48, 0x4C];
    for (entry, speed) in (14..).zip(speeds) {
        assert_eq!(fake.newer.speeds[&entry], speed);
    }

    let power = told(&fake, 0x2C);
    let first = &power[0];
    // Its version, how many, their band, whether they are the last ones, and the country.
    assert_eq!(first[8..16], [0, 0, 0, 0, 3, 1, 0, 0]);
    assert_eq!(first[52..58], [1, 40, 40, 40, 40, 40]);
    // Those of 802.11a and g, and of n.
    assert_eq!(first[52 + 1 + 11..52 + 1 + 14], [40, 127, 127]);
    assert_eq!(first[52 + 1 + 43..52 + 1 + 46], [127, 40, 40]);
    // Of each width of 802.11ac there are ten.
    assert_eq!(first[52 + 1 + 70..52 + 1 + 74], [40, 127, 127, 40]);
    assert_eq!(first[52 + 1 + 448], 40);
    let last = |one: &Vec<u8>| one[14] == 1;
    let lasts: Vec<_> = (0..power.len()).filter(|&at| last(&power[at])).collect();
    assert_eq!(lasts, [4, 21]);
    assert_eq!(power[5][13], 2);
    assert_eq!(power[5][52..58], [36, 127, 127, 127, 127, 40]);

    let text = &told(&fake, 0x0E)[1];
    assert_eq!(half(text, 12), 46);
    assert_eq!(&text[16..36], b"ThermalProtGband 0 1");
}

#[test]
fn how_a_card_is_left() {
    let (_, fake) = started_as::<Pci<Board>>(MODEL);
    let fake = fake.borrow();
    let all = [
        (0x1801_1100, 1 << 1),
        (0x7C00_0140, 1 << 0 | 1 << 4),
        (0x7403_0188, 0),
        (0x7403_0194, 1 << 8),
        (0x7C02_4204, 0),
        (0x7C02_420C, !0),
        (0x7C02_4280, !0),
        (0x7C02_42F0, 0),
        (0x7C02_42B4, 1 << 28),
        (0x7C02_4298, 0x0F00),
        (0x7C02_429C, 0x7F00),
        (0x5400_0120, 2),
        (0x7C02_41F4, 1),
        // How much of each ring is read ahead.
        (0x7C02_4680, 0x0000_0004),
        (0x7C02_4684, 0x0040_0004),
        (0x7C02_4688, 0x0080_0004),
        (0x7C02_468C, 0x00C0_0004),
        (0x7C02_4600, 0x0100_0010),
        (0x7C02_4604, 0x0200_0010),
        (0x7C02_4608, 0x0300_0010),
        (0x7C02_460C, 0x0400_0010),
        (0x7C02_463C, 0x0500_0004),
        (0x7C02_4640, 0x0540_0004),
    ];
    for (register, value) in all {
        // The state of its reset is of the chip.
        let mask = if register == 0x7C00_0140 { 1 } else { !0 };
        let own = fake.register(register);
        assert_eq!(own & mask, value & mask, "{register:#x}");
    }
    assert_ne!(fake.register(0x7C02_43F0), 0);
}

#[test]
fn searches() {
    let (mut chip, fake) = started_as::<Usb<Wire>>(MODEL);
    chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
    let asked = fake.borrow().search.clone().unwrap();
    assert_eq!(asked[0], 1);
    // It goes to two channels and comes back.
    assert_eq!(asked[4..12], [1, 0, 20, 0, 1, 2, 1 << 5, 0]);
    let names = &asked[24..];
    assert_eq!(names[..12], [10, 0, 0x70, 1, 4, 1, 0, 0, 7, 0, 0, 0]);
    assert_eq!(&names[12..19], b"Secreta");
    let place = &names[368 + 16..];
    assert_eq!(place[..12], [12, 0, 136, 0, 4, 38, 0, 0, 1, 1, 1, 2]);
    assert_eq!(place[8 + 13 * 2..][..4], [2, 36, 2, 40]);
    let mut said = &place[136 + 12..];
    // What it says when it asks, for each band.
    for (band, first) in [(1, 2), (2, 12)] {
        let size = usize::from(half(said, 2));
        assert_eq!((said[0], said[6]), (13, band));
        assert_eq!(usize::from(half(said, 4)), size - 8);
        assert_eq!((said[8], said[10]), (1, first));
        said = &said[size..];
    }
    assert!(said.is_empty());

    fake.borrow_mut().finish_search();
    let reports = chip.receive().unwrap();
    assert!(matches!(reports[..], [Report::Scanned]));
    // One that does not finish is stopped.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert_eq!(
        fake.borrow().search.as_ref().unwrap()[28..36],
        [1, 0, 0, 0, 0, 0, 0, 0]
    );
    fake.borrow_mut().now += 15_000;
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    assert!(fake.borrow().search.is_none());
}

#[test]
fn what_it_is_told_of_a_network() {
    let (_, fake) = entered(&network(Band::Five, 40, Kind::Open));
    let fake = fake.borrow();
    let own = &fake.stations[&1];
    let basic = [&[2, 0, 1, 0, 2, 1, 5, 0][..], &NETWORK, &[1, 0]].concat();
    assert_eq!(own[&0], basic);
    // 6, 12 and 24 Mb/s are needed; 802.11a, n and ac; 64 KB with 4 µs, and up to 1 MB.
    assert_eq!(own[&0x15], [0x15, 0, 0b11_1000, 0x17, 0, 0, 7, 0]);
    assert_eq!(own[&9], [0x6F, 0, 0, 0]);
    let fastest = [0x30, 0, 0x80, 3, 0xFA, 0xFF, 0xFA, 0xFF, 0, 0, 0, 0];
    assert_eq!(own[&10], fastest);
    let mut speeds = vec![0xC0, 0x3F, 0xFF, 0xFF];
    speeds.resize(12, 0);
    assert_eq!(own[&1], speeds);
    assert_eq!(own[&7], [2, 0, 0, 0, 0, 0, 0, 0, 0x12, 0, 0, 0]);
    let links = [&NETWORK[..], &[1, 0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0]].concat();
    assert_eq!(own[&0x20], [&links[..], &[0; 6]].concat());
    assert_eq!(own[&0x2B], [0, 1, 1, 0]);
    assert_eq!(own.len(), 8);
    assert_eq!(fake.stations[&19].len(), 1);

    let of = &fake.network;
    let start = [&[1, 0, 0, 0xFF, 1, 0, 1, 0, 0, 0][..], &NETWORK].concat();
    let rest = [19, 0, 100, 0, 3, 0b11_0001, 1, 0, 3, 0, 0, 0];
    assert_eq!(of[&0], [&start[..], &rest].concat());
    assert_eq!(of[&16], [0, 1, 0, 0]);
    assert_eq!(of[&11], [0, 0, 0x40, 5, 0, 0, 0, 0, 0, 18, 18, 0]);
    assert_eq!(of[&15], [1, 0, 0, 0]);
    let links = [&[0xFF, 32][..], &OWN, &[0xFF, 0xFF], &[0; 6]].concat();
    assert_eq!(of[&26], links);
    assert_eq!(of[&23][..6], [1, 0, 0, 0, 9, 0]);
    assert_eq!(of[&23].len(), 16);
    // The other half of its 40 MHz is below it.
    assert_eq!(of[&2], [40, 42, 0, 2, 2, 2, 4, 3, 2, 0, 0, 0]);
    // An open one lets it sleep at once.
    assert_eq!(of[&21], [2, 0, 0, 0]);

    let waits = &told(&fake, 4)[0];
    let waits: Vec<_> = parts(&waits[4..]).into_iter().map(|one| one.1).collect();
    let expected = [
        [0, 15, 4, 10, 0, 0, 3, 0],
        [1, 15, 4, 10, 0, 0, 7, 0],
        [2, 15, 3, 4, 94, 0, 2, 0],
        [3, 15, 2, 3, 47, 0, 2, 0],
    ];
    assert_eq!(waits, expected);

    // It asked to stay with all its width, and let it go when it came in.
    let stays = told(&fake, 0x27);
    assert_eq!(stays.len(), 2);
    let number = stays[0][9];
    let expected = [0, number, 40, 3, 2, 1, 42, 0, 1, 42, 0, 0, 0xE8, 3, 0, 0];
    assert_eq!(stays[0][8..24], expected);
    assert_eq!(stays[1][8..], [0, number, 0xFF, 0, 0, 0, 0, 0]);
}

#[test]
fn the_other_band() {
    let mut own = network(Band::Two, 6, Kind::Open);
    own.abilities = 1;
    let (_, fake) = entered(&own);
    let fake = fake.borrow();
    let of = &fake.network;
    assert_eq!(of[&0][21..25], [0b1110, 1, 0, 1]);
    assert_eq!(of[&11], [0, 0, 15, 0, 0, 0, 0, 0, 1, 14, 14, 0]);
    assert_eq!(of[&23][4..6], [20, 0]);
    assert_eq!(of[&2], [6, 6, 0, 0, 2, 2, 0, 0, 1, 0, 0, 0]);
    let own = &fake.stations[&1];
    assert_eq!(own[&0x15], [0b1_0011, 0, 0b1_0011, 0x17, 0, 0, 3, 0]);
    assert!(!own.contains_key(&10));
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = entered(&network(Band::Five, 36, Kind::Open));
    let mut send = |frame: Vec<u8>, is_protected| {
        let action = Action::Send {
            frame,
            is_protected,
        };
        chip.perform(&action).unwrap();
        fake.borrow_mut().sent.pop().unwrap()
    };
    let header = [0xAA, 0xAA, 3, 0, 0, 0];
    let how = 1 << 2 | 1 << 3 | 1 << 4;
    let data = frame(0x88, &[&[5, 0][..], &header, &[8, 0], b"hola"].concat());
    let (output, words, _) = send(data.clone(), true);
    let size = 64 + data.len() as u32;
    assert_eq!((output, words[0]), (1, size | 1 << 23 | 1 << 25));
    assert_eq!(words[1], 1 | 2 << 14 | 13 << 16 | 5 << 21);
    assert_eq!(words[2..5], [2 << 4 | 8, 15 << 11 | 1 << 1, 0]);
    assert_eq!(words[5..9], [1, how, 0, 0]);

    // Those of the keys go at the slowest speed, in case the others do not arrive.
    let keys = frame(
        0x88,
        &[&[0, 0][..], &header, &[0x88, 0x8E], b"hola"].concat(),
    );
    let (_, words, _) = send(keys, false);
    assert_eq!(words[1], 1 << 31 | 1 | 2 << 14 | 13 << 16);
    assert_eq!(words[3], 1 << 28 | 15 << 11);
    assert_eq!(words[6], how | 18 << 16);

    let (output, words, _) = send(frame(0xC0, &[3, 0]), false);
    assert_eq!((output, words[0] >> 25), (5, 0x10));
    assert_eq!(words[1], 1 << 31 | 1 | 2 << 14 | 12 << 16);
    assert_eq!(words[2], 0xC);
    // The one that asks to send several in a row says that it is it.
    let asks = [3, 0, 1, 2, 16, 0, 0, 0, 1];
    let (_, words, _) = send(frame(0xD0, &asks), false);
    assert_eq!((words[1] >> 21 & 0xF, words[2]), (2, 0xD));
}

#[test]
fn several_in_a_row() {
    let (mut chip, fake) = entered(&network(Band::Five, 36, Kind::Open));
    let mut say = |body: &[u8]| {
        let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0, 0]];
        let frame = [&start.concat()[..], body].concat();
        fake.borrow_mut().hear([0, 0, 0, 36 << 8, 0], &[], &frame);
        assert!(chip.receive().unwrap().is_empty());
        fake.borrow().stations[&1][&6].clone()
    };
    let own = say(&[3, 0, 9, 2 | 5 << 2, 16, 0, 0, 0x50, 0]);
    // The priority goes as a bit in what says whether they are on.
    assert_eq!(own, [5, 2, 0, 1 << 5, 5, 0, 64, 0, 0, 0, 0, 0]);
    let own = say(&[3, 2, 0, 1 << 3 | 5 << 4, 1, 0]);
    assert_eq!(own, [5, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
}

/// Until it is in, it does not speak without having a turn, and it always gives it back.
#[test]
fn turns_to_stay() {
    let own = network(Band::Five, 36, Kind::Password(Method::Password));
    let (mut chip, fake) = started_as::<Usb<Wire>>(MODEL);
    chip.perform(&Action::Join(own)).unwrap();
    let hello = || send(frame(0xB0, &[0, 0, 1, 0, 0, 0]));
    chip.perform(&hello()).unwrap();
    assert_eq!(
        fake.borrow().newer.stays,
        2,
        "that of another one, and this one"
    );
    // It is over, and it is asked for again when it is needed.
    fake.borrow_mut().now += 1000;
    chip.receive().unwrap();
    assert!(fake.borrow().newer.stay.is_none());
    chip.perform(&hello()).unwrap();
    assert!(fake.borrow().newer.stay.is_some());

    // Meanwhile it does not go to search anywhere else.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    assert!(fake.borrow().newer.stay.is_some());
    enter(&mut chip);
    // It stays while the keys are agreed on, and it does not sleep.
    assert!(fake.borrow().newer.stay.is_some());
    assert_eq!(fake.borrow().network[&21], [0; 4]);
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
    assert!(fake.borrow().newer.stay.is_none());
    assert_eq!(fake.borrow().network[&21], [2, 0, 0, 0]);
    // Once it is in, it needs none.
    let before = fake.borrow().newer.stays;
    chip.perform(&hello()).unwrap();
    assert_eq!(fake.borrow().newer.stays, before);
    chip.perform(&Action::Leave).unwrap();
    assert!(!fake.borrow().stations.contains_key(&1));
    assert_eq!(chip.refusals(), 0);
}

/// Once it is in, even if its keys are not there yet, it can go to search.
#[test]
fn a_turn_that_is_cut() {
    let own = network(Band::Five, 36, Kind::Password(Method::Password));
    let (mut chip, fake) = started_as::<Usb<Wire>>(MODEL);
    chip.perform(&Action::Join(own)).unwrap();
    enter(&mut chip);
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(fake.borrow().newer.stay.is_none());
    fake.borrow_mut().finish_search();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    // And if it leaves half way, it is not left waiting.
    let own = network(Band::Five, 36, Kind::Open);
    chip.perform(&Action::Leave).unwrap();
    chip.perform(&Action::Join(own)).unwrap();
    assert!(fake.borrow().newer.stay.is_some());
    chip.perform(&Action::Leave).unwrap();
    assert!(fake.borrow().newer.stay.is_none());
    assert_eq!(fake.borrow().network[&0][8], 1);
}

/// If it does not find a moment, it is told that it is no longer wanted, and nothing gets stuck.
#[test]
fn without_a_turn() {
    let own = network(Band::Five, 36, Kind::Open);
    let (mut chip, fake) = started_as::<Usb<Wire>>(MODEL);
    fake.borrow_mut().newer.refuses_to_stay = 1;
    let before = fake.borrow().now;
    chip.perform(&Action::Join(own)).unwrap();
    let waited = fake.borrow().now - before;
    assert!((4000..5000).contains(&waited), "{waited}");
    assert!(fake.borrow().newer.stay.is_none());
    // The next time it may.
    chip.perform(&send(frame(0xB0, &[0, 0, 1, 0, 0, 0])))
        .unwrap();
    assert_eq!(fake.borrow().sent.len(), 1);
}

#[test]
fn garbage() {
    let (mut chip, fake) = entered(&network(Band::Five, 36, Kind::Open));
    // What it says that has happened, cut anywhere and with sizes that lie.
    for kind in 0..=0x30 {
        if kind == 0x0A {
            continue;
        }
        for size in 0..40 {
            for value in [0, 1, 4, 0xFF] {
                let mut fake = fake.borrow_mut();
                fake.tell(kind, 0, 1 << 2, 0, &vec![value; size]);
                fake.tell_news(kind, &vec![value; size]);
            }
        }
        chip.receive().unwrap();
    }
    // Every group, or none, whatever there is after.
    for about in (0..32_u32).map(|bits| bits << 16) {
        for size in 0..260 {
            let words = [0, about, 7 << 13, 0, 3];
            fake.borrow_mut().hear_newer(words, &[], &vec![0x88; size]);
        }
        chip.receive().unwrap();
    }
    // It still works.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    fake.borrow_mut().finish_search();
    let reports = chip.receive().unwrap();
    assert!(matches!(reports[..], [Report::Scanned]));
}

/// The chip marks those that it has not been able to understand.
#[test]
fn frames_that_are_broken() {
    let (mut chip, fake) = entered(&network(Band::Five, 36, Kind::Open));
    let start = [&[8, 2, 0, 0][..], &OWN, &NETWORK, &OTHER, &[0, 0]].concat();
    let mut arrives = |words: [u32; 3]| {
        let [about, more, place] = words;
        let words = [0, about, more, 36 << 8 | place, 0];
        fake.borrow_mut().hear_newer(words, &[], &start);
        chip.receive().unwrap().len()
    };
    assert_eq!(arrives([0, 0, 0]), 1);
    for words in [
        [1 << 25, 0, 0],
        [1 << 26, 0, 0],
        [0, 1 << 7, 0],
        [0, 1 << 23, 0],
        [0, 1 << 24, 0],
        [0, 0, 1 << 24],
    ] {
        assert_eq!(arrives(words), 0, "{words:x?}");
    }
}

#[test]
fn where_it_fails() {
    let fails = |mute| {
        let mut fake = Fake::of(MODEL);
        fake.mute = Some(mute);
        let mut chip = Chip::new(Usb::new(Wire(Rc::new(RefCell::new(fake)))));
        let result = chip.start(&patch().0, &code().0);
        assert_eq!(result, Err(Failure::Silent));
        chip.step()
    };
    assert_eq!(fails(Asked::Loader(0x10)), Step::Patch);
    assert_eq!(fails(Asked::Loader(0x02)), Step::Code);
    assert_eq!(fails(Asked::Unified(0x0E)), Step::FindOut);
    for number in [0x0B, 0x2D, 0x15, 8, 0x2C, 1, 2] {
        assert_eq!(fails(Asked::Unified(number)), Step::Prepare);
    }
    let mut fake = Fake::of(MODEL);
    fake.stalls = 1000;
    let mut chip = Chip::new(Usb::new(Wire(Rc::new(RefCell::new(fake)))));
    let result = chip.start(&patch().0, &code().0);
    assert_eq!(result, Err(Failure::Bus(Stall)));
    // It starts even if it does not at first, and also when it was already working.
    let mut fake = Fake::of(MODEL);
    fake.fails_to_start = 2;
    let fake = Rc::new(RefCell::new(fake));
    let mut chip = Chip::new(Usb::new(Wire(fake.clone())));
    chip.start(&patch().0, &code().0).unwrap();
    chip.start(&patch().0, &code().0).unwrap();
    assert_eq!(fake.borrow().resets, 3);
}

struct Card {
    chip: Chip<Pci<Board>>,
    fake: Shared,
    extra: Rc<RefCell<Extra>>,
}

impl Card {
    fn new() -> Self {
        let fake = Rc::new(RefCell::new(Fake::of(MODEL)));
        let (board, extra) = Board::new(fake.clone());
        let mut chip = Chip::new(Pci::of(board, 0x7925));
        chip.start(&patch().0, &code().0).unwrap();
        let own = network(Band::Five, 36, Kind::Open);
        chip.perform(&Action::Join(own)).unwrap();
        enter(&mut chip);
        Self { chip, fake, extra }
    }

    fn send(&mut self, order: u16) -> Result<(), Failure<Gone>> {
        let body = [&[0; 8][..], &order.to_le_bytes()].concat();
        self.chip.perform(&send(frame(8, &body)))
    }
}

#[test]
fn frames_that_are_not_finished() {
    let mut card = Card::new();
    card.extra.borrow_mut().holds = true;
    for order in 0..255 {
        card.send(order).unwrap();
    }
    card.send(255).unwrap();
    assert_eq!(card.fake.borrow().sent.len(), 255, "there is no room");
    let mut held = std::mem::take(&mut card.extra.borrow_mut().held);
    held.reverse();
    held.truncate(201);
    // How many there are does not have to be even.
    let packet = (Way::Air, newer_released(&held));
    card.fake.borrow_mut().out.push_back(packet);
    card.extra.borrow_mut().forget(&held);
    for order in 0..201 {
        card.send(order).unwrap();
    }
    assert_eq!(card.fake.borrow().sent.len(), 255 + 201);

    // Those that nobody has, one twice, and lists that are cut or of something else.
    let mut card = Card::new();
    let whole = newer_released(&[0, 0, 7, 254, 255, 0x7FFE]);
    for size in 0..=whole.len() {
        let packet = whole[..size].to_vec();
        card.fake.borrow_mut().out.push_back((Way::Air, packet));
    }
    let mut old = whole;
    old[6] = 3;
    card.fake.borrow_mut().out.push_back((Way::Air, old));
    assert!(card.chip.receive().unwrap().is_empty());
    for order in 0..600 {
        card.send(order).unwrap();
    }
}

#[test]
fn nobody_is_there() {
    let mut card = Card::new();
    card.extra.borrow_mut().is_gone = true;
    let gone = Failure::Bus(Gone);
    assert_eq!(card.chip.receive().err(), Some(gone));
    let result = card.chip.start(&patch().0, &code().0);
    assert_eq!(result, Err(Failure::Bus(Gone)));
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let fake = Rc::new(RefCell::new(Fake::of(MODEL)));
    let mut chip = Chip::new(Pci::of(Board::new(fake.clone()).0, 0x7925));
    let model = chip.identify().unwrap();
    let read = |name| std::fs::read(format!("{folder}/{name}")).unwrap();
    chip.start(&read(model.patch), &read(model.code)).unwrap();
    let fake = fake.borrow();
    for (address, mode, data) in &fake.sections {
        println!("{address:#x} {mode:#x} {}", data.len());
    }
    println!("{:x?}", fake.start);
    assert!(word(&fake.sections[0].2, 0) != 0 && fake.start.is_some());
}
