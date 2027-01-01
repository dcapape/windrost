//! What is done with each chip before it can be used, and what is known of its board.

mod fake;

use fake::{MODELS, OWN, SPARE, off, started, write_back};
use wifi::Band;
use wifi_atheros::pci::{Gone, find};
use wifi_atheros::{Failure, Model, Step};

#[test]
fn all_of_them_start() {
    for model in MODELS {
        let (mut chip, fake) = off(model);
        assert_eq!(chip.identify().unwrap(), model);
        chip.start().unwrap();
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        let has_five = matches!(
            model,
            Model::Ar9280 | Model::Ar9280Usb | Model::Ar9300 | Model::Ar9580 | Model::Ar9462
        ) || fake::old::is_outside(model);
        let bands: Vec<Band> = chip.abilities().iter().map(|one| one.0).collect();
        let expected = if has_five {
            vec![Band::Two, Band::Five]
        } else {
            vec![Band::Two]
        };
        assert_eq!(bands, expected);
        // One, two or three streams, and up to 65 Mb/s with each one.
        let streams = match model {
            Model::Ar9300 | Model::Ar9580 => 3,
            Model::Ar9462 | Model::Ar9280 | Model::Ar9287 => 2,
            Model::Ar5416 | Model::Ar5418 | Model::Ar9160 => 2,
            Model::Ar9280Usb | Model::Ar9287Usb => 2,
            Model::Ar2427 => 0,
            _ => 1,
        };
        let element = &chip.abilities()[0].1;
        let count = element
            .iter()
            .skip(5)
            .take(10)
            .filter(|&&one| one == 0xFF)
            .count();
        assert_eq!(count, streams);
        let own = fake.borrow();
        assert_eq!(own.channels, [2412]);
        // It is told who it is, and nothing has a key.
        assert_eq!(own.register(0x8000), 0x3322_1102);
        assert_eq!(own.register(0x8004) & 0xFFFF, 0x5544);
        assert!((0..128).all(|key| own.register(0x8814 + key * 32) == 7));
        // It listens, and all of the places are its own.
        assert_eq!(own.register(0x8048) & 0x0200_0020, 0);
        if own.is_old() {
            assert_eq!(own.register(0x08), 4);
            continue;
        }
        assert_eq!([own.places[0].len(), own.places[1].len()], [16, 128]);
    }
}

/// Another time it is the same, and when it is turned off it sleeps.
#[test]
fn it_can_start_again() {
    for model in MODELS {
        let (mut chip, fake) = started(model);
        chip.start().unwrap();
        chip.stop();
        assert!(!fake.borrow().is_awake());
        chip.start().unwrap();
        assert_eq!(chip.step(), Step::Ready);
    }
}

#[test]
fn boards_that_are_written_in_other_ways() {
    let mac = [2, 9, 9, 9, 9, 9];
    // In the memory that it has inside, and over another of the usual ones.
    let (mut chip, fake) = off(Model::Ar9462);
    fake.borrow_mut().beside.fill(0xFF);
    let changes = [(2, mac.to_vec()), (32, vec![0x33, 3]), (48, vec![0])];
    write_back(&mut fake.borrow_mut().inside, 0xFFF, 4, &changes);
    chip.start().unwrap();
    assert_eq!(chip.mac(), mac);

    // In two pieces: the second one changes the first.
    let (mut chip, fake) = off(Model::Ar9300);
    let own = fake::board(Model::Ar9300);
    let next = write_back(&mut fake.borrow_mut().beside, 0xFFF, 2, &own);
    write_back(&mut fake.borrow_mut().beside, next, 0, &[(2, mac.to_vec())]);
    chip.start().unwrap();
    assert_eq!(chip.mac(), mac);

    // Without an address of its own, it has the one made by chance.
    let (mut chip, fake) = off(Model::Ar9300);
    fake.borrow_mut().write_board(&[(48, vec![0])]);
    chip.start().unwrap();
    assert_eq!(chip.mac(), [0x42, SPARE[1], 2, 3, 4, 5]);
}

/// Without knowing how the board is, the radio could be spoiled.
#[test]
fn boards_that_are_not_understood() {
    let is_model = |chip: &mut fake::Card| {
        assert!(matches!(chip.start(), Err(Failure::Model(_))));
        assert_ne!(chip.step(), Step::Ready);
    };
    for model in MODELS {
        let (mut chip, fake) = off(model);
        fake.borrow_mut().beside.fill(0xFF);
        is_model(&mut chip);
        // The sum is another one.
        let (mut chip, fake) = off(model);
        fake.borrow_mut().spoil();
        is_model(&mut chip);
        // Garbage of all kinds.
        for seed in 0..40_u32 {
            let (mut chip, fake) = off(model);
            let mut value = seed;
            for byte in &mut fake.borrow_mut().beside {
                value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
                *byte = (value >> 16) as u8;
            }
            let _ = chip.start();
        }
    }
    // It has no band, or it asks for numbers that nobody has.
    for (model, at, value) in [
        (Model::Ar9300, 33, 0),
        (Model::Ar9462, 48, 0x20),
        (Model::Ar9565, 48, 0x40),
        (Model::Ar9485, 48, 0x40),
    ] {
        let (mut chip, fake) = off(model);
        let mut own = fake::board(model);
        for one in &mut own {
            if one.0 == at {
                one.1 = vec![value];
            } else if one.0 + 1 == at {
                one.1[1] = value;
            }
        }
        fake.borrow_mut().write_board(&own);
        is_model(&mut chip);
    }
}

#[test]
fn others() {
    assert_eq!(find(0x168C, 0x0034), Some(Model::Ar9462));
    assert_eq!(find(0x168C, 0x0037), Some(Model::Ar9485));
    assert_eq!(find(0x168C, 0x003C), None);
    assert_eq!(find(0x10EC, 0x0034), None);
    // Those that came out before are not known, nor those of another family.
    for version in [0x001C_00FF, 0x0024_00FF, 0x0028_00FF, 0x000A_00FF, 0x18] {
        let (mut chip, fake) = off(Model::Ar9300);
        fake.borrow_mut().version = version;
        assert_eq!(chip.start(), Err(Failure::Model(version)));
    }
}

#[test]
fn it_is_taken_out() {
    for model in MODELS {
        let (mut chip, fake) = started(model);
        fake.borrow_mut().is_gone = true;
        fake.borrow_mut().wait(2000);
        assert_eq!(chip.receive().err(), Some(Failure::Bus(Gone)));
        assert_eq!(chip.start(), Err(Failure::Bus(Gone)));
        chip.stop();
        fake.borrow_mut().is_gone = false;
        chip.start().unwrap();
    }
}

#[test]
fn one_that_never_ends_finding_out() {
    for model in MODELS {
        let (mut chip, fake) = off(model);
        fake.borrow_mut().is_noisy = true;
        assert_eq!(chip.start(), Err(Failure::Silent));
        fake.borrow_mut().is_noisy = false;
        chip.start().unwrap();
    }
}

/// Some computers have a switch for the radio.
#[test]
fn the_switch() {
    // It has one, it is off when it is high, and it is the pin 3.
    const HOW: u8 = 1 | 1 << 1 | 3 << 2;
    let (mut chip, fake) = off(Model::Ar9485);
    let mut own = fake::board(Model::Ar9485);
    own.insert(2, (35, vec![HOW]));
    fake.borrow_mut().write_board(&own);
    fake.borrow_mut().registers.insert(0x404C, 1 << 3);
    assert_eq!(chip.start(), Err(Failure::SwitchedOff));
    fake.borrow_mut().registers.insert(0x404C, 0);
    chip.start().unwrap();
    fake.borrow_mut().registers.insert(0x404C, 1 << 3);
    fake.borrow_mut().wait(2000);
    assert_eq!(chip.receive().err(), Some(Failure::SwitchedOff));
}

/// The program of the one that goes by USB.
#[test]
fn the_program_inside() {
    use wifi_atheros::usb;
    let with = |program: Vec<u8>| {
        let (mut chip, fake) = off(Model::Ar9271);
        let fake::Way::Outside(link) = chip.link() else {
            panic!("it goes by USB");
        };
        link.give(program);
        (chip, fake)
    };
    assert_eq!(with(Vec::new()).0.start(), Err(Failure::File));
    assert_eq!(with(vec![1; 200_000]).0.start(), Err(Failure::File));
    // One that does not speak in this way.
    let (mut chip, fake) = off(Model::Ar9271);
    fake.borrow_mut().inside_usb.version = [0, 1, 0, 2];
    assert_eq!(chip.start(), Err(Failure::File));

    // It is not given it again if it still works.
    let (mut chip, fake) = started(Model::Ar9271);
    chip.start().unwrap();
    assert_eq!(fake.borrow().inside_usb.starts, 1);
    // It fails, and says so in one way or another.
    let whom = fake.borrow().inside_usb.whom(0x100);
    for (times, what) in [
        (2, vec![whom, 0, 0, 4, 0, 0, 0, 0, 0x10, 3, 0, 0]),
        (3, vec![0x99, 0x11, 0x22, 0x33, 0, 0, 0, 0, 1, 2, 3, 4]),
    ] {
        fake.borrow_mut().inside_usb.says.push_back((1, what));
        assert_eq!(chip.receive().err(), Some(Failure::Fallen));
        chip.start().unwrap();
        assert_eq!(fake.borrow().inside_usb.starts, times);
    }
    // Or it says nothing.
    fake.borrow_mut().inside_usb.is_silent = true;
    fake.borrow_mut().wait(2000);
    assert_eq!(chip.receive().err(), Some(Failure::Silent));
    chip.start().unwrap();
    assert_eq!(fake.borrow().inside_usb.starts, 4);

    assert_eq!(usb::find(0x0CF3, 0x9271), Some(Model::Ar9271));
    // Those have another one in front, with another program.
    assert_eq!(usb::find(0x0CF3, 0x7015), Some(Model::Ar9287Usb));
    assert_eq!(usb::find(0x0846, 0x9018), Some(Model::Ar9280Usb));
    // It only looks like a disk, until it is told to go.
    assert_eq!(usb::find(0x0CF3, 0x20FF), None);
    assert_eq!(usb::program(Model::Ar9271), usb::PROGRAM);
    let other = usb::program(Model::Ar9280Usb);
    assert_eq!(other, "ath9k_htc/htc_7010-1.4.0.fw");
    assert_eq!(usb::program(Model::Ar9287Usb), other);
}

/// The two that have an AR7010 in front.
#[test]
fn behind_another() {
    // The program of the other one is not for it.
    for (model, wrong) in [
        (Model::Ar9271, Model::Ar9280Usb),
        (Model::Ar9280Usb, Model::Ar9271),
        (Model::Ar9287Usb, Model::Ar9271),
    ] {
        let (mut chip, fake) = off(model);
        let fake::Way::Outside(link) = chip.link() else {
            panic!("it goes by USB");
        };
        link.give(fake::program(wrong));
        assert_eq!(chip.start(), Err(Failure::File));
        assert_eq!(fake.borrow().inside_usb.starts, 0);
    }
    for model in [Model::Ar9280Usb, Model::Ar9287Usb] {
        // One of the others through the same place.
        let (mut chip, fake) = off(model);
        fake.borrow_mut().version = 0x0014_01FF;
        assert!(matches!(chip.start(), Err(Failure::Model(_))));
        // Nothing of PCI Express is touched.
        let (_chip, fake) = started(model);
        let own = fake.borrow();
        assert!(
            [0x4004, 0x4040]
                .iter()
                .all(|at| !own.registers.contains_key(at))
        );
        assert_ne!(
            own.register(0xA0),
            0,
            "whoever is inside is told of everything"
        );
    }
    // The switch: its pin is said to come in to the one in front.
    let (mut chip, fake) = off(Model::Ar9287Usb);
    fake.borrow_mut()
        .write_old_board(|own| own[20] = 1 | 5 << 2);
    assert_eq!(chip.start(), Err(Failure::SwitchedOff));
    assert_eq!(fake.borrow().register(0x5_2000), 1 << 5);
}

#[test]
fn the_older_ones() {
    assert_eq!(find(0x168C, 0x002A), Some(Model::Ar9280));
    assert_eq!(find(0x168C, 0x002C), Some(Model::Ar2427));
    // Those that come through the old PCI.
    assert_eq!(find(0x168C, 0x0023), Some(Model::Ar5416));
    assert_eq!(find(0x168C, 0x0024), Some(Model::Ar5418));
    assert_eq!(find(0x168C, 0x0027), Some(Model::Ar9160));
    assert_eq!(find(0x168C, 0x0029), Some(Model::Ar9280));
    assert_eq!(find(0x168C, 0x002D), Some(Model::Ar9287));
    // The last ones of the AR9285 say it in their radio.
    let (mut chip, fake) = off(Model::Ar9285);
    fake.borrow_mut().registers.insert(0x7868, 1);
    chip.start().unwrap();
    assert_ne!(fake.borrow().register(0x4004) & 1 << 23, 0);
    let (mut chip, fake) = started(Model::Ar9285);
    assert_eq!(fake.borrow().register(0x4004) & 1 << 23, 0);
    // The pin of the switch is somewhere else, and is off when it is low.
    fake.borrow_mut()
        .write_old_board(|own| own[20] = 1 | 5 << 2);
    assert!(chip.start().is_ok());
    let (mut chip, fake) = off(Model::Ar9285);
    fake.borrow_mut()
        .write_old_board(|own| own[20] = 1 | 5 << 2);
    assert_eq!(chip.start(), Err(Failure::SwitchedOff));
    fake.borrow_mut().registers.insert(0x4048, 1 << 17);
    chip.start().unwrap();
    // The words of its memory the other way round.
    let (mut chip, fake) = off(Model::Ar9285);
    for word in fake.borrow_mut().beside.as_chunks_mut::<2>().0 {
        word.swap(0, 1);
    }
    chip.start().unwrap();
    assert_eq!(chip.mac(), OWN);
}
