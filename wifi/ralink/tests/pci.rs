//! What only happens in a slot: the rings, and what each chip needs there.

mod fake;

use fake::board::{BY_PCI, Board, Extra};
use fake::{Card, Fake, OWN, RANDOM, file};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::station::{Action, Network};
use wifi::{Band, Channel};
use wifi_ralink::pci::{ALIGNMENT, Gone, MEMORY, Pci, find, is_one};
use wifi_ralink::{Chip, Failure, Model};

type Own = (Chip<Pci<Board>>, Rc<RefCell<Fake>>, Rc<RefCell<Extra>>);

fn started(card: Card) -> Own {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    let (board, extra) = Board::new(fake.clone());
    let link = Pci::new(board, card.kind() != 0x2860);
    let mut chip = Chip::new(link, card.model, RANDOM);
    chip.start(&file(card.model)).unwrap();
    (chip, fake, extra)
}

const NETWORK: [u8; 6] = [2, 0, 0, 0, 0, 9];

fn join(chip: &mut Chip<Pci<Board>>) {
    let network = Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel {
            band: Band::Two,
            number: 6,
        },
        signal: -50,
        kind: wifi::security::Kind::Open,
        abilities: 1,
        interval: 100,
        elements: vec![1, 4, 0x82, 0x84, 11, 22],
        seen: 0,
    };
    chip.perform(&Action::Join(network)).unwrap();
}

fn asks() -> Action {
    let frame = [&[0xB0, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0; 8]].concat();
    Action::Send {
        frame,
        is_protected: false,
    }
}

fn beacon(order: u8) -> Vec<u8> {
    let start = [&[0xB0, 0, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
    [&start[..], &[order << 4, 0], &[order; 9]].concat()
}

#[test]
fn registers_of_each_one() {
    for card in BY_PCI {
        let (_, fake, _) = started(card);
        let fake = fake.borrow();
        let kind = card.kind();
        // How long its microsecond is, only in PCI Express.
        let clock = if kind == 0x2860 { 0 } else { 125 };
        assert_eq!(fake.register(0x2A4) & 0xFF, clock);
        let row = if kind == 0x2872 { 2 } else { 1 };
        assert_eq!(fake.register(0x1018) & 0xF_FFFF, 0xA_8F00 | row << 12);
        assert_eq!(fake.register(0x1204), 0b11);
        assert_eq!(fake.register(0x400) & 0xFFFF, 0xE00);
        assert_eq!((fake.register(0x204), fake.register(0x210)), (0, 0));
        let is_kept = [0x3090, 0x3290, 0x3390, 0x3572, 0x5392].contains(&kind);
        let awake = if is_kept { 0x402 } else { 0 };
        assert_eq!(fake.register(0x10C) & 0x402, awake, "{card:x?}");
        // The rings.
        for ring in [0x230, 0x240, 0x250, 0x260] {
            assert_eq!(fake.register(ring) % 16, 0);
            assert_eq!(fake.register(ring + 4), 64);
        }
        for at in (0x270..0x290).step_by(4) {
            assert_eq!(fake.register(at), 0);
        }
        assert_eq!((fake.register(0x294), fake.register(0x298)), (128, 127));
        // It has slept once, before anything else.
        let numbered: Vec<_> = fake
            .told
            .iter()
            .filter(|one| [2, 3].contains(&one.1[0]))
            .collect();
        assert_eq!(numbered, [&(0x30, [2, 0xFF, 2]), &(0x31, [3, 0, 0])]);
        // The crystal goes little by little, and it gets where it has to.
        if [0x3290, 0x5392].contains(&kind) {
            assert_eq!(fake.radio[17] & 0x7F, 0x20);
        }
        if kind == 0x3290 {
            for (at, mask, value) in [
                (0x80, 0x11, 0x11),
                (0x20, 0xB000_0000, 0xB000_0000),
                (0x38, 0xC000_1FFF, 0xC000_0027),
                (0x40, 0xFF00_0000, 0x5E00_0000),
                (0x48, !0, 0x0017_937F),
                (0x50, 0x7_0000, 0x1_0000),
                (0x1330, !0, 0x404),
            ] {
                assert_eq!(fake.register(at) & mask, value, "{at:#x}");
            }
        }
    }
}

/// While it does not take anything, what does not fit is lost, and after a while it is said.
#[test]
fn a_full_ring() {
    let (mut chip, fake, extra) = started(BY_PCI[4]);
    join(&mut chip);
    extra.borrow_mut().holds = true;
    for _ in 0..63 {
        chip.perform(&asks()).unwrap();
    }
    let start = fake.borrow().now();
    chip.perform(&asks()).unwrap();
    let waited = fake.borrow().now() - start;
    assert!((50..200).contains(&waited), "{waited}");
    // It takes them again.
    extra.borrow_mut().holds = false;
    fake.borrow_mut().registers.insert(0x23C, 63);
    for _ in 0..200 {
        chip.perform(&asks()).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 200);
    extra.borrow_mut().holds = true;
    let failed = (0..300).find_map(|_| chip.perform(&asks()).err());
    assert_eq!(failed, Some(Failure::Silent));
}

#[test]
fn a_place_that_there_is_not() {
    for (at, sends) in [(0x23C, true), (0x29C, false)] {
        let (mut chip, fake, extra) = started(BY_PCI[4]);
        join(&mut chip);
        extra.borrow_mut().holds = true;
        for value in [128, 0x1_0000, !0] {
            fake.borrow_mut().registers.insert(at, value);
            let failure = match sends {
                true => chip.perform(&asks()).unwrap_err(),
                false => chip.receive().unwrap_err(),
            };
            assert_eq!(failure, Failure::Bus(Gone));
        }
    }
}

#[test]
fn a_note_that_comes_late() {
    let (mut chip, fake, extra) = started(BY_PCI[4]);
    join(&mut chip);
    extra.borrow_mut().is_late = true;
    let mut heard = Vec::new();
    for order in 0..10 {
        fake.borrow_mut().hear(40, &beacon(order));
        assert!(chip.receive().unwrap().is_empty());
        chip.perform(&asks()).unwrap();
        // The time goes on.
        extra.borrow_mut().is_late = false;
        wifi_card_wait(&mut chip);
        heard.extend(chip.receive().unwrap());
        extra.borrow_mut().is_late = true;
    }
    assert_eq!(heard.len(), 10);
}

/// Leaving waits a little, which is all that is wanted.
fn wifi_card_wait(chip: &mut Chip<Pci<Board>>) {
    chip.perform(&Action::Leave).unwrap();
    join(chip);
}

/// More than there are places for.
#[test]
fn it_goes_around() {
    let (mut chip, fake, _) = started(BY_PCI[7]);
    join(&mut chip);
    let mut heard = 0;
    for order in 0..1000 {
        for more in 0..3 {
            fake.borrow_mut()
                .hear(40, &beacon((order * 3 + more) as u8 % 16));
        }
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 3000);
    // And all of them at once.
    for order in 0..500_u32 {
        fake.borrow_mut().hear(40, &beacon(order as u8 % 16));
    }
    heard = 0;
    for _ in 0..8 {
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 500);
}

#[test]
fn known_ones() {
    assert_eq!(find(0x1814, 0x3290), Some(Model::Rt3290));
    assert_eq!(find(0x1814, 0x5390), Some(Model::Rt2860));
    assert!(is_one(0x1432, 0x7758) && !is_one(0x1814, 0x3593) && !is_one(0x1814, 0x0102));
    assert_eq!(MEMORY % 16, 0);
    assert!(MEMORY < 0x20_0000 && ALIGNMENT.is_power_of_two());
}
