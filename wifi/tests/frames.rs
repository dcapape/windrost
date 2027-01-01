//! Frames and elements, with those that are cut or badly made too.

use wifi::element::{self, kind as piece};
use wifi::frame::{self, Frame, flag, kind};
use wifi::security::{
    Kind, Method, Skills, ask, has_old_group, is_direct, is_protected, kind_for, kind_of,
};
use wifi::station::{Heard, Station};
use wifi::{Band, Channel, Mac};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
const OWN: Mac = [2, 0, 0, 0, 0, 1];
const OTHER: Mac = [2, 0, 0, 0, 0, 7];
const IP: [u8; 8] = [0xAA, 0xAA, 3, 0, 0, 0, 8, 0];

fn channel(band: Band, number: u8) -> Channel {
    Channel { band, number }
}

fn all(frame: &[u8]) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    frame::to_ethernet(frame, |one| all.push(one.into()));
    all
}

/// One of data from the network, with the first two bytes that are given.
fn from_network(start: [u8; 2], sequence: u16, body: &[u8]) -> Vec<u8> {
    let header = [&start[..], &[0, 0], &OWN, &NETWORK, &OTHER].concat();
    [&header[..], &sequence.to_le_bytes(), body].concat()
}

#[test]
fn frequencies() {
    let known = [
        (Band::Two, 1, 2412),
        (Band::Two, 14, 2484),
        (Band::Five, 36, 5180),
        (Band::Five, 165, 5825),
        (Band::Six, 1, 5955),
        (Band::Six, 233, 7115),
    ];
    for (band, number, expected) in known {
        assert_eq!(channel(band, number).frequency(), Some(expected));
    }
    for (band, number) in [
        (Band::Two, 0),
        (Band::Two, 15),
        (Band::Five, 37),
        (Band::Six, 2),
    ] {
        assert_eq!(channel(band, number).frequency(), None);
    }
    assert!(channel(Band::Two, 11).is_free());
    assert!(!channel(Band::Two, 12).is_free() && !channel(Band::Five, 36).is_free());
}

#[test]
fn data_that_goes_out() {
    let ethernet = [&OTHER[..], &OWN, &[8, 0], b"hola"].concat();
    let plain = frame::from_ethernet(&ethernet, NETWORK, None).unwrap();
    let read = Frame::read(&plain).unwrap();
    assert_eq!((read.kind, read.flags), (kind::DATA, flag::TO));
    assert_eq!((read.to, read.from, read.third), (NETWORK, OWN, OTHER));
    assert_eq!(read.body, [&IP[..], b"hola"].concat());
    let with = frame::from_ethernet(&ethernet, NETWORK, Some(5)).unwrap();
    assert_eq!(
        (with[0], with.len()),
        (kind::PRIORITY_DATA, plain.len() + 2)
    );
    assert_eq!(with[24..26], [5, 0]);
    assert_eq!(Frame::read(&with).unwrap().body, read.body);
    assert_eq!(frame::from_ethernet(&ethernet[..13], NETWORK, None), None);
}

#[test]
fn data_that_comes_in() {
    let expected = [&OWN[..], &OTHER, &[8, 0], b"hola"].concat();
    let body = [&IP[..], b"hola"].concat();
    let one = from_network([kind::DATA, flag::FROM], 16, &body);
    assert_eq!(all(&one), std::slice::from_ref(&expected));
    let with = [&[0, 0], &body[..]].concat();
    let one = from_network([kind::PRIORITY_DATA, flag::FROM], 16, &with);
    assert_eq!(all(&one), std::slice::from_ref(&expected));
    // In pieces, towards the network, or without data.
    for (start, sequence) in [
        ([kind::DATA, flag::FROM | flag::MORE_PIECES], 16),
        ([kind::DATA, flag::FROM], 17),
        ([kind::DATA, flag::TO], 16),
        ([kind::DATA, flag::TO | flag::FROM], 16),
        ([kind::EMPTY, flag::FROM], 16),
    ] {
        assert!(all(&from_network(start, sequence, &body)).is_empty());
    }
}

#[test]
fn several_together() {
    let one = |to: Mac, data: &[u8]| {
        let size = (IP.len() + data.len()) as u16;
        let mut one = [&to[..], &OTHER, &size.to_be_bytes(), &IP, data].concat();
        one.resize(one.len().next_multiple_of(4), 0);
        one
    };
    let start = [kind::PRIORITY_DATA, flag::FROM];
    let body = [&[0x80, 0][..], &one(OWN, b"hola"), &one(OWN, b"adios")].concat();
    let expected = |data: &[u8]| [&OWN[..], &OTHER, &[8, 0], data].concat();
    assert_eq!(
        all(&from_network(start, 16, &body)),
        [expected(b"hola"), expected(b"adios")]
    );
    // The size of the second one is more than what there is.
    let cut = &body[..body.len() - 8];
    assert_eq!(all(&from_network(start, 16, cut)), [expected(b"hola")]);
    // A normal one that someone has marked so that its content is taken as frames.
    let body = [&[0x80, 0][..], &IP, b"lo que sea que haya dentro"].concat();
    assert!(all(&from_network(start, 16, &body)).is_empty());
}

fn security(group: u8, pairwise: &[u8], methods: &[u8], abilities: u16) -> Vec<u8> {
    let mut body = vec![1, 0, 0x00, 0x0F, 0xAC, group];
    for list in [pairwise, methods] {
        body.extend((list.len() as u16).to_le_bytes());
        for number in list {
            body.extend([0x00, 0x0F, 0xAC, *number]);
        }
    }
    body.extend(abilities.to_le_bytes());
    let mut elements = Vec::new();
    element::write(&mut elements, piece::SECURITY, &body);
    elements
}

#[test]
fn kinds_of_networks() {
    const CAN: u16 = 0x80;
    let known = [
        (security(4, &[4], &[2], 0), Kind::Password(Method::Password)),
        (
            security(4, &[4], &[2, 6], 0),
            Kind::Password(Method::PasswordSha256),
        ),
        (security(4, &[4], &[2, 8], CAN), Kind::Password(Method::Sae)),
        // It says WPA3, but it cannot be without protecting the orders.
        (
            security(4, &[4], &[2, 8], 0),
            Kind::Password(Method::Password),
        ),
        (security(4, &[4], &[1], 0), Kind::Company),
        (security(4, &[4], &[18], CAN), Kind::Enhanced),
        (security(4, &[4], &[99], 0), Kind::Unknown),
        // With TKIP for everything, or only for what goes to everyone.
        (security(2, &[2], &[2], 0), Kind::Old),
        (security(4, &[2], &[2], 0), Kind::Old),
        (
            security(2, &[2, 4], &[2], 0),
            Kind::Password(Method::Password),
        ),
        (
            security(2, &[4], &[2, 6, 8], CAN),
            Kind::Password(Method::Password),
        ),
        // The new things do not go with it.
        (security(2, &[4], &[8], CAN), Kind::Unknown),
        (security(2, &[4], &[2], CAN | 0x40), Kind::Unknown),
        (security(9, &[9], &[8], CAN), Kind::Unknown),
    ];
    for (elements, expected) in known {
        assert_eq!(kind_of(&elements, true), expected);
    }
    assert_eq!(kind_of(&[], false), Kind::Open);
    assert_eq!(kind_of(&[], true), Kind::Old);
    let wpa = [221, 6, 0x00, 0x50, 0xF2, 1, 1, 0];
    assert_eq!(kind_of(&wpa, true), Kind::Old);
    // Only the version: the rest is as usual, which is a company's.
    assert_eq!(kind_of(&[48, 2, 1, 0], true), Kind::Company);
    assert_eq!(kind_of(&[48, 2, 2, 0], true), Kind::Unknown);
    assert!(is_direct(&[244, 1, 0x20]) && !is_direct(&[244, 1, 0]) && !is_direct(&[244, 0]));
}

/// Some cards cannot do everything, and then a network that also has another way is entered by it.
#[test]
fn cards_that_cannot_do_everything() {
    const CAN: u16 = 0x80;
    const MUST: u16 = 0xC0;
    let without_proof = Skills {
        has_proof: false,
        ..Skills::ALL
    };
    let without_protection = Skills {
        protects: false,
        ..Skills::ALL
    };
    let mixed = security(4, &[4], &[2, 8], CAN);
    let new = security(4, &[4], &[8], MUST);
    let strict = security(4, &[4], &[2, 6], MUST);
    for skills in [without_proof, without_protection] {
        let kind = |elements: &[u8]| kind_for(elements, true, skills);
        assert_eq!(kind(&mixed), Kind::Password(Method::Password));
        assert_eq!(kind(&new), Kind::Unknown);
    }
    let kind = |skills| kind_for(&strict, true, skills);
    assert_eq!(kind(without_proof), Kind::Password(Method::PasswordSha256));
    assert_eq!(kind(without_protection), Kind::Unknown);
    // It is not known whether it can, and it is only tried if there is no other way.
    let doubtful = Skills {
        doubts_proof: true,
        ..Skills::ALL
    };
    let kind = |elements: &[u8]| kind_for(elements, true, doubtful);
    assert_eq!(kind(&mixed), Kind::Password(Method::Password));
    assert_eq!(kind(&new), Kind::Password(Method::Sae));
    // It is only said that the orders are protected if they are going to be.
    let asked = |skills| ask(Method::Password, &mixed, skills);
    assert!(is_protected(&asked(without_proof)));
    assert!(!is_protected(&asked(without_protection)));
}

#[test]
fn asking_to_come_in() {
    let suite = |number| [0x00, 0x0F, 0xAC, number];
    let start = [&[1, 0][..], &suite(4), &[1, 0], &suite(4), &[1, 0]].concat();
    let network = security(4, &[4], &[2], 0);
    let expected = [&[48, 20][..], &start, &suite(2), &[0, 0]].concat();
    assert_eq!(ask(Method::Password, &network, Skills::ALL), expected);
    let network = security(4, &[4], &[8], 0xC0);
    assert!(is_protected(&network));
    let expected = [
        &[48, 26][..],
        &start,
        &suite(8),
        &[0xC0, 0, 0, 0],
        &suite(6),
    ]
    .concat();
    assert_eq!(ask(Method::Sae, &network, Skills::ALL), expected);

    // What a router of a company says: the key of everyone has to be repeated to it as it is, and that
    // of this computer is the good one.
    let network = security(2, &[4, 2], &[2], 0x0C);
    assert!(has_old_group(&network) && !is_protected(&network));
    let ways = [&suite(2)[..], &[1, 0], &suite(4), &[1, 0], &suite(2)].concat();
    let expected = [&[48, 20, 1, 0][..], &ways, &[0, 0]].concat();
    assert_eq!(ask(Method::Password, &network, Skills::ALL), expected);
    let network = security(2, &[4], &[2], 0x80);
    assert!(!is_protected(&network));
}

/// Anyone can send anything.
#[test]
fn nonsense() {
    let mut seed = 0x1234_5678_u32;
    let mut number = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let heard = Heard {
        channel: channel(Band::Two, 6),
        signal: -50,
        was_protected: false,
    };
    let mut station = Station::new(OWN, Vec::new());
    let kinds = [0x10, 0x50, 0x80, 0xA0, 0xB0, 0xC0, 0xD0, 0x08, 0x88, 0x48];
    for round in 0..200_000 {
        let size = number() as usize % 120;
        let mut frame: Vec<u8> = (0..size).map(|_| number() as u8).collect();
        if let Some(first) = frame.first_mut() {
            *first = kinds[round % kinds.len()];
        }
        // Half of them, with elements that fit.
        if round % 2 == 0 && size > 40 {
            frame[37] = (size - 38) as u8;
            frame[36] = 48;
        }
        station.receive(&frame, heard, round as u64, |_| {
            panic!("it is in no network")
        });
        frame::to_ethernet(&frame, |_| {});
    }
    assert!(station.networks().len() <= 256 && station.next_action().is_none());
}
