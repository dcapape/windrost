//! The networks that there are around the card in the tests, and how it is told to use them.

use super::{Card, Fake, OWN, off, started};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Heard, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_atheros::Model;

pub const NETWORK: Mac = [2, 0, 0, 0, 0, 9];
pub const OTHER: Mac = [2, 0, 0, 0, 0, 7];

/// Where its network is.
pub fn home(model: Model) -> Channel {
    match model {
        Model::Ar9485
        | Model::Ar9565
        | Model::Ar9285
        | Model::Ar2427
        | Model::Ar9287
        | Model::Ar9287Usb
        | Model::Ar9271 => Channel {
            band: Band::Two,
            number: 6,
        },
        _ => Channel {
            band: Band::Five,
            number: 36,
        },
    }
}

/// One with everything that this card knows how to do, and more.
pub fn fast(band: Band, number: u8) -> Network {
    let mut elements = vec![1, 8, 0x82, 0x84, 11, 22, 0x8C, 18, 24, 36];
    if band != Band::Two {
        elements = vec![1, 8, 0x8C, 18, 0x98, 36, 0xB0, 72, 96, 108];
    }
    // Three antennas, and more width.
    elements.extend([
        45, 26, 0xEF, 0x01, 0x17, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0,
    ]);
    elements.extend([0; 13]);
    elements.extend([221, 24, 0x00, 0x50, 0xF2, 2, 1, 1, 0x80, 0]);
    elements.extend([0x03, 0xA4, 0, 0, 0x27, 0xA4, 0, 0]);
    elements.extend([0x42, 0x43, 0x5E, 0, 0x62, 0x32, 0x2F, 0]);
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind: Kind::Open,
        abilities: 1 << 10 | 1,
        interval: 100,
        elements,
        seen: 0,
    }
}

pub fn enter(model: Model, network: &Network) -> (Card, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = started(model);
    come_in(&mut chip, network);
    (chip, fake)
}

pub fn come_in(chip: &mut Card, network: &Network) {
    chip.perform(&Action::Join(network.clone())).unwrap();
    chip.perform(&Action::Enter {
        number: 5,
        elements: Vec::new(),
        has_priorities: true,
    })
    .unwrap();
}

pub fn frame_to_network(kind: u8, more: &[u8]) -> Vec<u8> {
    [&[kind, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0], more].concat()
}

pub fn install(chip: &mut Card, kind: KeyKind, number: u8, sequence: [u8; 6]) {
    let key = Key {
        kind,
        number,
        key: [number + 1; 16],
        signing: None,
        sequence,
    };
    chip.perform(&Action::Install(key)).unwrap();
}

/// If it asks whether it can send several in a row, it cannot.
pub fn refuse(chip: &mut Card, fake: &Rc<RefCell<Fake>>) {
    let asked = {
        let own = fake.borrow();
        let last = own.sent.last().map(|one| one.frame.clone());
        last.filter(|frame| frame[0] == 0xD0 && frame[24..26] == [3, 0])
    };
    if let Some(asked) = asked {
        let start = [&[0xD0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK, &[0; 2]].concat();
        let answer = [&start[..], &[3, 1, asked[26], 37, 0, 2, 0x10, 0, 0]].concat();
        fake.borrow_mut().hear(40, &answer);
        chip.receive().unwrap();
    }
}

pub fn read(chip: &mut Card) -> Vec<(Vec<u8>, Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

pub fn started_with(model: Model, change: impl Fn(&mut Fake)) -> (Card, Rc<RefCell<Fake>>) {
    let (mut chip, fake) = off(model);
    change(&mut fake.borrow_mut());
    chip.start().unwrap();
    (chip, fake)
}
