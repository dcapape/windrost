//! What only happens with the cards that go inside the computer.

mod fake;

use fake::board::{Board, Extra, released};
use fake::{Asked, Fake, OWN, Way, code, patch};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_mediatek::pci::{Gone, Pci, is_one};
use wifi_mediatek::{Chip, Failure, Step};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

struct World {
    chip: Chip<Pci<Board>>,
    fake: Rc<RefCell<Fake>>,
    extra: Rc<RefCell<Extra>>,
}

impl World {
    /// Before it has been given its program.
    fn off() -> Self {
        Self::off_as(0x7922)
    }

    fn off_as(model: u32) -> Self {
        let fake = Rc::new(RefCell::new(Fake::of(model)));
        let (board, extra) = Board::new(fake.clone());
        Self {
            chip: Chip::new(Pci::of(board, model as u16)),
            fake,
            extra,
        }
    }

    fn start(&mut self) -> Result<(), Failure<Gone>> {
        self.chip.start(&patch().0, &code().0)
    }

    fn on() -> Self {
        let mut world = Self::off();
        world.start().unwrap();
        world
    }

    fn joined() -> Self {
        Self::joined_as(0x7922)
    }

    fn joined_as(model: u32) -> Self {
        let mut world = Self::off_as(model);
        world.start().unwrap();
        world.join();
        world
    }

    fn join(&mut self) {
        let network = Network {
            mac: NETWORK,
            name: b"casa".into(),
            channel: Channel {
                band: Band::Five,
                number: 36,
            },
            signal: -50,
            kind: Kind::Open,
            abilities: 1,
            interval: 100,
            elements: vec![1, 4, 0x8C, 18, 0x98, 36],
            seen: 0,
        };
        self.chip.perform(&Action::Join(network)).unwrap();
    }

    fn send(&mut self, frame: Vec<u8>) -> Result<(), Failure<Gone>> {
        self.chip.perform(&Action::Send {
            frame,
            is_protected: false,
        })
    }

    fn frames(&mut self) -> Vec<Vec<u8>> {
        let all = self.chip.receive().unwrap().into_iter();
        all.map(|report| match report {
            Report::Frame(frame, _) => frame,
            other => panic!("{other:?}"),
        })
        .collect()
    }
}

/// One for the network, or from it, of the usual ones.
fn data(size: usize, order: u16) -> Vec<u8> {
    let mut frame = [&[8, 1, 0, 0][..], &OWN, &NETWORK, &NETWORK].concat();
    frame.extend((order << 4).to_le_bytes());
    frame.extend((0..size).map(|at| (at as u16 ^ order) as u8));
    frame
}

#[test]
fn known_ones() {
    for (vendor, product) in [(0x14C3, 0x0616), (0x14C3, 0x7961), (0x0B48, 0x7922)] {
        assert!(is_one(vendor, product));
    }
    // It has other registers.
    assert!(!is_one(0x14C3, 0x7925) && !is_one(0x8086, 0x7922));
}

#[test]
fn starting() {
    let world = World::on();
    let fake = world.fake.borrow();
    let all = [patch().1, code().1].concat();
    assert!(fake.sections == all, "the sections are not the same");
    assert_eq!(fake.start, Some((1, 0x91_5000)));
    assert_eq!(world.chip.mac(), OWN);
    let how = 1 << 0 | 1 << 2 | 0b111 << 4 | 0b111 << 11 | 1 << 15 | 1 << 21 | 1 << 28 | 1 << 30;
    let all = [
        (0x7C02_4208, how),
        (0x7C02_4204, 0),
        (0x7403_0188, 0),
        (0x7403_0194, 1 << 8),
        (0x7C02_4100, 0b11 << 4),
        (0x7C02_42B0, 0),
        (0x7C02_6004, 1 << 28),
        (0x7C02_420C, !0),
        (0x7C02_4600, 0x0140_0004),
        (0x7C02_4644, 0x0380_0004),
        (0x7C02_4680, 0x0000_0004),
        (0x7C02_4688, 0x0040_0004),
        (0x7C02_4694, 0x0100_0004),
        (0x7C02_41F4, 1),
        (0x5400_0120, 2),
        (0x820C_D000, 1 << 15 | 1 << 19),
        (0x820F_40F4, 0b11 << 17 | 0x3F),
        // These are only of USB.
        (0x7400_0008, 0),
        (0x7C02_7030, 0),
    ];
    for (register, value) in all {
        assert_eq!(fake.register(register), value, "{register:#x}");
    }
}

#[test]
fn models() {
    let names = |number, variant| {
        let mut world = World::off();
        world
            .fake
            .borrow_mut()
            .registers
            .insert(0x7001_0200, number);
        world
            .fake
            .borrow_mut()
            .registers
            .insert(0x7001_0020, variant);
        world.chip.identify().map(|one| (one.name, one.code))
    };
    let new = ("MediaTek MT7922", "WIFI_RAM_CODE_MT7922_1.bin");
    assert_eq!(names(0x1234_7922, 1 << 7), Ok(new));
    let old = ("MediaTek MT7921", "WIFI_RAM_CODE_MT7961_1.bin");
    assert_eq!(names(0x7961, 0), Ok(old));
    // It says that it is the same one, and it is not.
    let other = ("MediaTek MT7920", "WIFI_RAM_CODE_MT7961_1a.bin");
    assert_eq!(names(0x7961, 1 << 7), Ok(other));
    let single = ("MediaTek MT7902", "WIFI_RAM_CODE_MT7902_1.bin");
    assert_eq!(names(0x7902, 0), Ok(single));
    assert_eq!(names(0x7928, 0), Err(Failure::Model(0x7928)));
}

/// The MT7902 has its rings in other places, and one less.
#[test]
fn a_single_ring_for_what_is_told() {
    let mut world = World::off_as(0x7902);
    // Whoever used it before may have left it as it wanted.
    for register in [0x7C02_4410, 0x7C02_4540] {
        world.fake.borrow_mut().registers.insert(register, 0xDEAD);
    }
    world.start().unwrap();
    let fake = world.fake.borrow();
    let all = [
        (0x7C02_4600, 0x0100_0004),
        (0x7C02_4604, 0x0140_0004),
        (0x7C02_4608, 0x0180_0004),
        (0x7C02_460C, 0x01C0_0004),
        (0x7C02_4610, 0x0200_0004),
        (0x7C02_4614, 0x0240_0004),
        (0x7C02_4618, 0x0280_0004),
        (0x7C02_463C, 0x02C0_0004),
        (0x7C02_4640, 0x0300_0004),
        (0x7C02_4644, 0),
        (0x7C02_4680, 0x0000_0004),
        (0x7C02_4684, 0x0040_0004),
        (0x7C02_4688, 0x0080_0004),
        (0x7C02_468C, 0x00C0_0004),
        (0x7C02_4690, 0),
        // Nobody has touched those that it does not have.
        (0x7C02_4410, 0xDEAD),
        (0x7C02_4540, 0xDEAD),
    ];
    for (register, value) in all {
        assert_eq!(fake.register(register), value, "{register:#x}");
    }
    assert_ne!(fake.register(0x7C02_43F0), 0);
}

#[test]
fn it_insists() {
    let mut world = World::off();
    world.extra.borrow_mut().deaf = 8;
    world.fake.borrow_mut().fails_to_start = 2;
    world.start().unwrap();
    assert_eq!(world.fake.borrow().resets, 3);

    let mut world = World::off();
    world.extra.borrow_mut().deaf = 1000;
    assert_eq!(world.start(), Err(Failure::Silent));
    let mut world = World::off();
    world.fake.borrow_mut().mute = Some(Asked::Extended(0x46));
    assert_eq!(world.start(), Err(Failure::Silent));
}

#[test]
fn nobody_is_there() {
    let mut world = World::off();
    world.extra.borrow_mut().is_gone = true;
    assert_eq!(world.start(), Err(Failure::Bus(Gone)));

    let mut world = World::joined();
    world.extra.borrow_mut().is_gone = true;
    assert_eq!(world.chip.receive().err(), Some(Failure::Bus(Gone)));
    let mut world = World::on();
    world.extra.borrow_mut().is_gone = true;
    let search = world.chip.perform(&Action::Scan(Vec::new()));
    assert_eq!(search, Err(Failure::Bus(Gone)));
}

#[test]
fn what_goes_out() {
    let mut world = World::joined();
    world.send(data(4, 0)).unwrap();
    let farewell = [
        &[0xC0, 0, 0, 0][..],
        &NETWORK,
        &OWN,
        &NETWORK,
        &[0, 0, 3, 0],
    ]
    .concat();
    world.send(farewell.clone()).unwrap();
    let fake = world.fake.borrow();
    let long = 1 << 31 | 2 << 16 | 1 | 12 << 11;
    let (_, words, frame) = &fake.sent[0];
    assert_eq!(*frame, data(4, 0));
    let expected = [32 + 28 | 1 << 25, long, 0x20, 15 << 11, 0, 1, 0, 0x20 << 16];
    assert_eq!(words[..], expected);
    let (_, words, frame) = &fake.sent[1];
    assert_eq!(*frame, farewell);
    assert_eq!(words[..2], [32 + 26 | 0x10 << 25, long]);
    assert_eq!(words[2..4], [1 << 31 | 1 << 13 | 0xC, 1 << 28 | 15 << 11]);
    assert_eq!(words[6], (1 << 6 | 11) << 16 | 1 << 2);
    assert_eq!(words[7], 0xC << 16 | 24 << 11);
}

#[test]
fn the_rings_go_around() {
    for model in [0x7922, 0x7902, 0x7925] {
        the_rings_go_around_in(model);
    }
}

fn the_rings_go_around_in(model: u32) {
    let mut world = World::joined_as(model);
    // More than there are places, in both directions.
    for order in 0..1200 {
        world.send(data(1500, order)).unwrap();
        let sent = world.fake.borrow_mut().sent.pop().unwrap();
        assert!(sent.2 == data(1500, order), "{order}");
        let heard = data(1500, order);
        let mut fake = world.fake.borrow_mut();
        fake.hear([0, 0, 0, 36 << 8, 0], &[], &heard);
        drop(fake);
        assert!(world.frames() == [heard], "{order}");
    }
    // Many at once: what does not fit waits.
    for order in 0..1000 {
        let mut fake = world.fake.borrow_mut();
        fake.hear([0, 0, 0, 36 << 8, 0], &[], &data(100, order));
    }
    let mut all = Vec::new();
    for _ in 0..10 {
        all.extend(world.frames());
    }
    assert!(all == (0..1000).map(|order| data(100, order)).collect::<Vec<_>>());
    // And so do the orders.
    let mut world = World::off_as(model);
    world.start().unwrap();
    for _ in 0..50 {
        world.chip.perform(&Action::Scan(Vec::new())).unwrap();
        world.fake.borrow_mut().finish_search();
        world.chip.receive().unwrap();
    }
}

#[test]
fn in_pieces() {
    let mut world = World::joined();
    let hear = |world: &World, frame: &[u8]| {
        let mut fake = world.fake.borrow_mut();
        fake.hear([0, 0, 0, 36 << 8, 0], &[], frame);
    };
    // One that does not fit in a single place.
    hear(&world, &data(5000, 1));
    assert!(world.frames() == [data(5000, 1)]);
    world.extra.borrow_mut().piece = Some(7);
    hear(&world, &data(300, 2));
    assert!(world.frames() == [data(300, 2)]);
    world.extra.borrow_mut().piece = None;
    // One that makes no sense is lost, and only that one.
    hear(&world, &data(30_000, 3));
    hear(&world, &data(30, 4));
    assert!(world.frames() == [data(30, 4)]);
}

#[test]
fn frames_that_are_not_finished() {
    let mut world = World::joined();
    world.extra.borrow_mut().holds = true;
    for order in 0..255 {
        world.send(data(10, order)).unwrap();
    }
    assert_eq!(world.fake.borrow().sent.len(), 255);
    let start = world.fake.borrow().now;
    // There is no room for more, and meanwhile what arrives is not lost.
    let mut fake = world.fake.borrow_mut();
    fake.hear([0, 0, 0, 36 << 8, 0], &[], &data(20, 0));
    drop(fake);
    world.send(data(10, 300)).unwrap();
    assert_eq!(world.fake.borrow().sent.len(), 255);
    assert!(world.fake.borrow().now - start >= 100);
    assert!(world.frames() == [data(20, 0)]);

    // They come back in any order, and are used again.
    let mut held = std::mem::take(&mut world.extra.borrow_mut().held);
    held.reverse();
    held.truncate(200);
    let packet = (Way::Air, released(&held));
    world.fake.borrow_mut().out.push_back(packet);
    world.extra.borrow_mut().forget(&held);
    for order in 0..200 {
        world.send(data(10, order)).unwrap();
    }
    assert_eq!(world.fake.borrow().sent.len(), 455);

    // If they never come back, it has stopped working.
    world.fake.borrow_mut().now += 9000;
    world.send(data(10, 0)).unwrap();
    world.fake.borrow_mut().now += 1000;
    assert_eq!(world.send(data(10, 0)), Err(Failure::Silent));
    // With its program again, it has them all.
    world.start().unwrap();
    world.join();
    world.fake.borrow_mut().sent.clear();
    for order in 0..255 {
        world.send(data(10, order)).unwrap();
    }
    assert_eq!(world.fake.borrow().sent.len(), 255);
}

#[test]
fn garbage() {
    let mut world = World::joined();
    // Numbers that nobody has, twice the same one, and lists that are cut.
    let whole = released(&[0, 0, 7, 254, 255, 0x7FFF]);
    for size in 0..=whole.len() {
        let mut fake = world.fake.borrow_mut();
        fake.out.push_back((Way::Air, whole[..size].into()));
        fake.out.push_back((Way::Program, whole[..size].into()));
    }
    assert!(world.frames().is_empty());
    for order in 0..600 {
        world.send(data(10, order)).unwrap();
    }
    assert_eq!(world.fake.borrow().sent.len(), 600);
}

#[test]
fn it_calls() {
    let mut world = World::on();
    world.fake.borrow_mut().registers.insert(0x7C02_41F0, 1);
    assert!(world.frames().is_empty());
    assert_eq!(world.fake.borrow().register(0x7C02_41F0), 0);
}

#[test]
fn where_it_fails() {
    let fails = |mute| {
        let mut world = World::off();
        world.fake.borrow_mut().mute = Some(mute);
        assert_eq!(world.start(), Err(Failure::Silent));
        world.chip.step()
    };
    assert_eq!(fails(Asked::Loader(0x10)), Step::Patch);
    assert_eq!(fails(Asked::Loader(0x02)), Step::Code);
    assert_eq!(fails(Asked::Common(0x8A, false)), Step::FindOut);
    assert_eq!(fails(Asked::Extended(0x46)), Step::Prepare);
    let mut world = World::off();
    world.extra.borrow_mut().deaf = 1000;
    assert_eq!(world.start(), Err(Failure::Silent));
    assert_eq!(world.chip.step(), Step::Identify);
    assert_eq!(World::on().chip.step(), Step::Ready);
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for number in [0x7961, 0x7922, 0x7920, 0x7902] {
        let mut world = World::off_as(number);
        let model = world.chip.identify().unwrap();
        let read = |name| std::fs::read(format!("{folder}/{name}")).unwrap();
        world
            .chip
            .start(&read(model.patch), &read(model.code))
            .unwrap();
        let fake = world.fake.borrow();
        println!("{}", model.name);
        for (address, mode, data) in &fake.sections {
            println!("{address:#x} {mode:#x} {}", data.len());
        }
        println!("{:x?}", fake.start);
    }
}
