//! What only happens in a slot: the rings, and the heat.

mod fake;

use fake::board::{BY_PCI, Board, Extra};
use fake::{Card, Fake, OWN, patch, program};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::station::{Action, Network};
use wifi::{Band, Channel};
use wifi_mediatek_old::pci::{ALIGNMENT, Gone, MEMORY, Pci, find, is_one};
use wifi_mediatek_old::{Chip, Failure, Model};

type Own = (Chip<Pci<Board>>, Rc<RefCell<Fake>>, Rc<RefCell<Extra>>);

fn started(card: Card) -> Own {
    let fake = Rc::new(RefCell::new(Fake::new(card)));
    let (board, extra) = Board::new(fake.clone());
    let mut chip = Chip::new(Pci::new(board));
    chip.start(&patch(), &program()).unwrap();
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

/// The queue of voice, where what is not data goes.
const TAKEN: u32 = 0x33C;

/// While it does not take anything, what does not fit is lost, and after a while it is said.
#[test]
fn a_full_ring() {
    let (mut chip, fake, extra) = started(BY_PCI[1]);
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
    fake.borrow_mut().registers.insert(TAKEN, 63);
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
    for (at, sends) in [(TAKEN, true), (0x3CC, false)] {
        let (mut chip, fake, extra) = started(BY_PCI[1]);
        join(&mut chip);
        extra.borrow_mut().holds = true;
        for value in [128, 0x1_0000, !0] {
            // It does not have anything new to say, or it would say where.
            fake.borrow_mut().registers.insert(0x3C4, 0);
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
    let (mut chip, fake, extra) = started(BY_PCI[1]);
    join(&mut chip);
    let mut heard = Vec::new();
    for order in 0..10 {
        extra.borrow_mut().is_late = true;
        fake.borrow_mut().hear(-60, &beacon(order));
        assert!(chip.receive().unwrap().is_empty());
        extra.borrow_mut().is_late = false;
        // The time goes on while it leaves and comes back.
        chip.perform(&Action::Leave).unwrap();
        join(&mut chip);
        heard.extend(chip.receive().unwrap());
    }
    assert_eq!(heard.len(), 10);
}

/// What does not fit in a place is not wanted, in any of its parts.
#[test]
fn something_in_two_notes() {
    let (mut chip, fake, extra) = started(BY_PCI[0]);
    join(&mut chip);
    extra.borrow_mut().is_split = true;
    fake.borrow_mut().hear(-60, &beacon(1));
    fake.borrow_mut().hear(-60, &beacon(2));
    assert_eq!(chip.receive().unwrap().len(), 1);
}

/// More than there are places for.
#[test]
fn it_goes_around() {
    let (mut chip, fake, _) = started(BY_PCI[2]);
    join(&mut chip);
    let mut heard = 0;
    for order in 0..1000 {
        for more in 0..3 {
            fake.borrow_mut()
                .hear(-60, &beacon((order * 3 + more) as u8 % 16));
        }
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 3000);
    // And all of them at once.
    for order in 0..500_u32 {
        fake.borrow_mut().hear(-60, &beacon(order as u8 % 16));
    }
    heard = 0;
    for _ in 0..8 {
        heard += chip.receive().unwrap().len();
    }
    assert_eq!(heard, 500);
}

/// With the heat, each step of two halves of dB is so many degrees, up to where it is allowed.
#[test]
fn how_the_heat_changes_the_power() {
    let (mut chip, fake, _) = started(BY_PCI[0]);
    join(&mut chip);
    // The sensor says 0x28 at 25 degrees.
    for (said, steps) in [
        (0x28, 0),
        (0x2A, 0),
        (0x2B, 1),
        (0x40, 2),
        (0x24, 1),
        (0x10, 2),
    ] {
        fake.borrow_mut().registers.insert(0x1_D000, said);
        fake.borrow_mut().wait(1001);
        chip.receive().unwrap();
        let own = [0x13B4, 0x13A8].map(|at| fake.borrow().register(at) & 0x3F);
        assert_eq!(own, [steps * 2; 2], "{said:#x}");
    }
}

#[test]
fn known_ones() {
    assert!(
        [0x7662, 0x7612, 0x7602]
            .iter()
            .all(|&one| is_one(0x14C3, one))
    );
    let single = [0x7610, 0x7630, 0x7650].map(|one| find(0x14C3, one));
    assert_eq!(single, [Some(Model::Mt76x0); 3]);
    assert!(!is_one(0x14C3, 0x7603) && !is_one(0x14C3, 0x7922) && !is_one(0x1814, 0x7612));
    assert_eq!(MEMORY % 16, 0);
    assert!(MEMORY < 0x20_0000 && ALIGNMENT.is_power_of_two());
}
