//! The card itself: starting it, what goes through its rings, and what happens when it fails.

mod fake;

use fake::{Fake, Heard, KEEPS, OWN, PROTECTION, file, file_with, half, off, part, started, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::security::Kind;
use wifi::station::{Action, Network};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_intel::{Chip, Failure, Gone, Step, is_one};

const NETWORK: Mac = [2, 0, 0, 0, 0, 9];

type World = (Chip<fake::Board>, Rc<RefCell<Fake>>);

fn joined() -> World {
    let (mut chip, fake) = started();
    join(&mut chip);
    (chip, fake)
}

fn join(chip: &mut Chip<fake::Board>) {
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
    chip.perform(&Action::Join(network)).unwrap();
}

fn send(chip: &mut Chip<fake::Board>, frame: Vec<u8>) -> Result<(), Failure<Gone>> {
    chip.perform(&Action::Send {
        frame,
        is_protected: false,
    })
}

fn frames(chip: &mut Chip<fake::Board>) -> Vec<Vec<u8>> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, _) => frame,
        other => panic!("{other:?}"),
    })
    .collect()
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
    for product in [
        0x2723, 0x02F0, 0x06F0, 0x34F0, 0x3DF0, 0x4DF0, 0x43F0, 0xA0F0,
    ] {
        assert!(is_one(0x8086, product));
    }
    // The next ones start in another way, and so do the previous ones.
    assert!(!is_one(0x8086, 0x2725) && !is_one(0x8086, 0x51F0) && !is_one(0x8086, 0x24FD));
    assert!(!is_one(0x14C3, 0x2723));
}

#[test]
fn models() {
    let file = |product, revision, radio: u32| {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        fake.borrow_mut()
            .registers
            .insert(0x09C, radio << 12 | 0x800);
        chip.identify().map(|one| (one.name, one.file))
    };
    let whole = ("Intel AX200", "iwlwifi-cc-a0-77.ucode");
    assert_eq!(file(0x2723, 0x341, 0x10A), Ok(whole));
    let one = |name, file| Ok((name, file));
    let new = "Intel AX201";
    assert_eq!(
        file(0x02F0, 0x354, 0x10A),
        one(new, "iwlwifi-QuZ-a0-hr-b0-77.ucode")
    );
    assert_eq!(
        file(0x34F0, 0x331, 0x10A),
        one(new, "iwlwifi-Qu-b0-hr-b0-77.ucode")
    );
    assert_eq!(
        file(0xA0F0, 0x332, 0x10A),
        one(new, "iwlwifi-Qu-c0-hr-b0-77.ucode")
    );
    let old = "Intel 9560";
    assert_eq!(
        file(0x06F0, 0x354, 0x105),
        one(old, "iwlwifi-QuZ-a0-jf-b0-77.ucode")
    );
    assert_eq!(
        file(0x4DF0, 0x331, 0x105),
        one(old, "iwlwifi-Qu-b0-jf-b0-77.ucode")
    );
    // A radio that is not known, and a card that is not known.
    assert_eq!(file(0x43F0, 0x332, 0x10D), Err(Failure::Model(0x0332_010D)));
    assert_eq!(file(0x43F0, 0x370, 0x10A), Err(Failure::Model(0x0370_010A)));
}

#[test]
fn starting() {
    let (chip, fake) = started();
    assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
    let fake = fake.borrow();
    let registers = [
        // What it was before, less what is said of the radio: its step is the second one.
        (0x000, 0x0010_0000 | 1 << 19 | 1 << 2 | 2 << 14 | 1 << 12),
        (0x004, 0x1234_5640),
        (0x00C, 0),
        (0x03C, 2),
        (0x088, 1 << 5),
        (0x0A8, 0x800F_FFFF),
        (0x0D4, 0x88FA_88FA),
        (0x100, 1 << 23),
        (0x240, 0xFFFF_0000),
    ];
    for (register, value) in registers {
        assert_eq!(fake.registers[&register], value, "{register:#x}");
    }
    assert_eq!(fake.inside[&0x0300_5C00], 1 << 24);
    let order = |group, code| fake.has(group, code).unwrap();
    assert_eq!(order(1, 0x98), &[3, 0, 0, 0]);
    assert_eq!(order(1, 0x9B), &[3, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(order(2, 0x01), &[1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(order(1, 0x0C), &[0, 0, 0, 0, 3, 0, 0, 0, 3, 0, 0, 0]);
    assert_eq!(order(1, 0xEE)[..5], [1, 0, 0, 0, 0]);
    let all = chip.abilities();
    assert_eq!([all[0].0, all[1].0], [Band::Two, Band::Five]);
    // Two antennas.
    assert_eq!(all[0].1[5..8], [0xFF, 0xFF, 0]);
}

#[test]
fn the_one_in_the_processor() {
    let (mut chip, fake) = off(0xA0F0);
    fake.borrow_mut().registers.insert(0x028, 0x332);
    // The maker of the computer has given it another address.
    let given = [(0x388, 0x0201_0203), (0x38C, 0xFFFF_0405)];
    fake.borrow_mut().registers.extend(given);
    // It has a single antenna and only one band, and nobody has said where it is.
    fake.borrow_mut().about = 0b10_0101;
    chip.start(&file()).unwrap();
    let fake = fake.borrow();
    assert_eq!(chip.mac(), [2, 1, 2, 3, 4, 5]);
    assert_eq!(fake.inside[&0x0300_348C], 0xF);
    assert_eq!(fake.inside[&0x0300_3480], 0x88FA_88FA);
    assert_eq!(fake.inside[&0x0300_3458], 0b11);
    assert!(!fake.registers.contains_key(&0x0D4));
    let order = fake.has(2, 0x01).unwrap();
    assert_eq!((word(order, 0), word(order, 4)), (2 << 2 | 1 << 1, 12000));
    let all = chip.abilities();
    assert_eq!((all.len(), &all[0].1[5..8]), (1, &[0xFF, 0, 0][..]));
}

#[test]
fn the_one_that_chooses_its_antenna() {
    for (radio, is_told) in [(0x10C, true), (0x10A, false)] {
        let (mut chip, fake) = off(0x4DF0);
        fake.borrow_mut().registers.insert(0x028, 0x331);
        fake.borrow_mut().registers.insert(0x09C, radio << 12);
        chip.start(&file()).unwrap();
        let fake = fake.borrow();
        let told = fake.has(1, 0x6A);
        assert_eq!(told.is_some(), is_told);
        let Some(told) = told else {
            continue;
        };
        let words: Vec<_> = (0..7).map(|at| word(told, at * 4)).collect();
        assert_eq!(words, [0x33_0018, 0x51, 0x52, 0, 0, 0, 0]);
    }
}

#[test]
fn it_says_it_only_once() {
    for late in 0..20 {
        let (mut chip, fake) = off(0x2723);
        fake.borrow_mut().late = late;
        chip.start(&file()).unwrap();
        // The first time.
        assert_eq!(fake.borrow().resets, 1, "{late}");
    }
}

#[test]
fn it_insists() {
    let (mut chip, fake) = off(0x2723);
    fake.borrow_mut().deaf = 8;
    fake.borrow_mut().fails_to_start = 2;
    chip.start(&file()).unwrap();
    assert_eq!(chip.step(), Step::Ready);

    let fails = |change: &dyn Fn(&mut Fake)| {
        let (mut chip, fake) = off(0x2723);
        change(&mut fake.borrow_mut());
        (chip.start(&file()), chip.step())
    };
    let silent = |step| (Err(Failure::Silent), step);
    assert_eq!(fails(&|fake| fake.deaf = 100_000), silent(Step::Identify));
    assert_eq!(fails(&|fake| fake.fails_to_start = 3), silent(Step::Boot));
    assert_eq!(
        fails(&|fake| fake.mute = Some((0xC, 2))),
        silent(Step::FindOut)
    );
    assert_eq!(
        fails(&|fake| fake.mute = Some((1, 0xD2))),
        silent(Step::Prepare)
    );
    let refused = fails(&|fake| fake.refuses = Some((1, 0x9B)));
    assert_eq!(refused, (Err(Failure::Nonsense), Step::Prepare));
}

#[test]
fn what_it_keeps() {
    let (mut chip, fake) = off(0x2723);
    fake.borrow_mut().inside.insert(KEEPS, 1 << 12 | 5);
    chip.start(&file()).unwrap();
    assert_eq!(fake.borrow().inside[&KEEPS], 5);

    // It does not let anyone touch it.
    let (mut chip, fake) = off(0x2723);
    fake.borrow_mut().inside.insert(KEEPS, 1 << 12);
    fake.borrow_mut().inside.insert(PROTECTION, 1 << 12);
    assert_eq!(chip.start(&file()), Err(Failure::Refused));
}

#[test]
fn files() {
    let try_with = |file: &[u8]| off(0x2723).0.start(file);
    let whole = file();
    assert_eq!(try_with(&whole), Ok(()));
    for size in (0..whole.len()).step_by(997).chain([4, 8, 88, 92, 96]) {
        assert_eq!(try_with(&whole[..size]), Err(Failure::File), "{size}");
    }
    // Orders that are written in another way.
    let other = file_with(|one| {
        if (one.0, one.1) == (1, 0x28) {
            one.2 = 6;
        }
    });
    assert_eq!(try_with(&other), Err(Failure::File));
    let other = file_with(|one| {
        if (one.0, one.1) == (0, 0xC1) {
            one.3 = 5;
        }
    });
    assert_eq!(try_with(&other), Err(Failure::File));
    // More than fits.
    let mut long = whole.clone();
    for _ in 0..58 {
        part(&mut long, 19, &vec![0; 32772]);
    }
    assert_eq!(try_with(&long), Err(Failure::File));
    for _ in 0..3 {
        part(&mut long, 19, &[0; 8]);
    }
    assert_eq!(try_with(&long), Err(Failure::File));
}

#[test]
fn nobody_is_there() {
    let (mut chip, fake) = off(0x2723);
    fake.borrow_mut().is_gone = true;
    assert_eq!(chip.start(&file()), Err(Failure::Bus(Gone)));

    let (mut chip, fake) = joined();
    fake.borrow_mut().is_gone = true;
    assert_eq!(chip.receive().err(), Some(Failure::Bus(Gone)));
    let (mut chip, fake) = started();
    fake.borrow_mut().is_gone = true;
    let search = chip.perform(&Action::Scan(Vec::new()));
    assert_eq!(search, Err(Failure::Bus(Gone)));
}

#[test]
fn switched_off() {
    let (mut chip, fake) = off(0x2723);
    fake.borrow_mut().is_switched_off = true;
    assert_eq!(chip.start(&file()), Err(Failure::SwitchedOff));
    fake.borrow_mut().is_switched_off = false;
    chip.start(&file()).unwrap();
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    fake.borrow_mut().switch(false);
    assert_eq!(chip.receive().err(), Some(Failure::SwitchedOff));
    // It says so only once, but it cannot start.
    assert_eq!(chip.start(&file()), Err(Failure::SwitchedOff));
    fake.borrow_mut().switch(true);
    chip.start(&file()).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
}

#[test]
fn why_it_fails() {
    let (mut chip, fake) = joined();
    assert_eq!(chip.faults(), None);
    fake.borrow_mut().fall();
    assert_eq!(chip.receive().err(), Some(Failure::Fallen));
    assert_eq!(chip.faults(), Some([0x34, 0x2010_1234]));
    chip.start(&file()).unwrap();
    assert_eq!(chip.faults(), None);
    assert!(matches!(chip.receive().unwrap()[..], [Report::Lost]));
    // Also while something is waited for.
    fake.borrow_mut().fall();
    let search = chip.perform(&Action::Scan(Vec::new()));
    assert_eq!(search, Err(Failure::Fallen));
}

#[test]
fn stopping() {
    let (mut chip, fake) = joined();
    chip.stop();
    let own = fake.borrow();
    assert!(own.queue.is_none() && own.network.is_none());
    assert_eq!(own.inside[&0x0300_9820], 0);
    drop(own);
    chip.start(&file()).unwrap();
    join(&mut chip);
}

#[test]
fn the_rings_go_around() {
    for (is_messy, is_together) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut chip, fake) = joined();
        fake.borrow_mut().is_messy = is_messy;
        fake.borrow_mut().is_together = is_together;
        // More than there are places, in both directions.
        for order in 0..1200 {
            send(&mut chip, data(1500, order)).unwrap();
            let sent = fake.borrow_mut().sent.pop().unwrap();
            assert!(sent.1 == data(1500, order), "{order}");
            let heard = data(1500, order);
            fake.borrow_mut().hear(&Heard::default(), &heard);
            assert!(frames(&mut chip) == [heard], "{order}");
        }
        // Many at once: what does not fit waits.
        for order in 0..1500 {
            let size = 20 + usize::from(order) % 300;
            fake.borrow_mut()
                .hear(&Heard::default(), &data(size, order));
        }
        let mut all = Vec::new();
        for _ in 0..10 {
            all.extend(frames(&mut chip));
        }
        let expected = (0..1500).map(|order| data(20 + usize::from(order) % 300, order));
        assert!(all == expected.collect::<Vec<_>>());
    }
    // And so do the orders.
    let (mut chip, fake) = started();
    for _ in 0..600 {
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        fake.borrow_mut().finish_search();
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    }
}

#[test]
fn frames_that_are_not_finished() {
    // It can start anywhere.
    let (mut chip, fake) = started();
    fake.borrow_mut().starts_at = 250;
    fake.borrow_mut().holds = true;
    join(&mut chip);
    for order in 0..224 {
        send(&mut chip, data(10, order)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 224);
    let start = fake.borrow().now;
    // There is no room for more, and meanwhile what arrives is not lost.
    fake.borrow_mut().hear(&Heard::default(), &data(20, 0));
    send(&mut chip, data(10, 300)).unwrap();
    assert_eq!(fake.borrow().sent.len(), 224);
    assert!(fake.borrow().now - start >= 100);
    assert!(frames(&mut chip) == [data(20, 0)]);

    // It does not make sense that it has finished with one that it does not have.
    fake.borrow_mut().release((250 + 230) % 256);
    send(&mut chip, data(10, 300)).unwrap();
    assert_eq!(fake.borrow().sent.len(), 224);
    fake.borrow_mut().release((250 + 100) % 256);
    for order in 0..100 {
        send(&mut chip, data(10, order)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 324);

    // If they never come back, it has stopped working.
    fake.borrow_mut().now += 9000;
    send(&mut chip, data(10, 0)).unwrap();
    fake.borrow_mut().now += 1000;
    assert_eq!(send(&mut chip, data(10, 0)), Err(Failure::Silent));
    chip.start(&file()).unwrap();
    join(&mut chip);
    fake.borrow_mut().sent.clear();
    for order in 0..224 {
        send(&mut chip, data(10, order)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 224);
}

#[test]
fn garbage() {
    let (mut chip, fake) = joined();
    // Sizes that make no sense, and things that are cut.
    let what = [0xC1, 0, 0, 0x80];
    for size in [0_u32, 1, 3, 4, 5, 50, 0x3FFF, 0x5555_0000] {
        let packet = [&size.to_le_bytes()[..], &what].concat();
        fake.borrow_mut().push_raw(packet);
    }
    for (group, code) in [
        (0, 0xC1),
        (1, 0x0F),
        (3, 0xFB),
        (0, 0x1C),
        (0, 0x02),
        (9, 9),
    ] {
        for size in 0..90 {
            fake.borrow_mut().say(group, code, &vec![0xFF; size]);
        }
    }
    assert!(frames(&mut chip).is_empty());
    assert!(frames(&mut chip).is_empty());
    for order in 0..600 {
        send(&mut chip, data(10, order)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 600);
    // One that is longer than any is not sent.
    send(&mut chip, data(3000, 1)).unwrap();
    assert_eq!(fake.borrow().sent.len(), 600);
}

#[test]
fn what_goes_out() {
    let (mut chip, fake) = joined();
    send(&mut chip, data(4, 0)).unwrap();
    let farewell = [
        &[0xC0, 0, 0, 0][..],
        &NETWORK,
        &OWN,
        &NETWORK,
        &[0, 0, 3, 0],
    ]
    .concat();
    send(&mut chip, farewell.clone()).unwrap();
    // One that is only a header.
    send(&mut chip, data(0, 1)).unwrap();
    let fake = fake.borrow();
    let (about, frame) = &fake.sent[0];
    assert_eq!(*frame, data(4, 0));
    assert_eq!((half(about, 0), half(about, 2)), (28, 12 << 8));
    // It chooses the speed.
    assert_eq!((word(about, 4), word(about, 16)), (0b10, 0));
    let (about, frame) = &fake.sent[1];
    assert_eq!(*frame, farewell);
    // At 6 Mb/s, with the first antenna.
    assert_eq!((word(about, 4), word(about, 16)), (0b11, 1 << 14 | 1 << 8));
    assert_eq!(fake.sent[2].1, data(0, 1));
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let cards = [
        (0x2723, 0x341, 0x10A),
        (0x02F0, 0x354, 0x10A),
        (0x02F0, 0x354, 0x105),
        (0x34F0, 0x331, 0x10A),
        (0x34F0, 0x331, 0x105),
        (0x34F0, 0x332, 0x10A),
        (0x34F0, 0x332, 0x105),
    ];
    for (product, revision, radio) in cards {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        fake.borrow_mut().registers.insert(0x09C, radio << 12);
        fake.borrow_mut().is_real = true;
        let model = chip.identify().unwrap();
        let file = std::fs::read(format!("{folder}/{}", model.file)).unwrap();
        chip.start(&file).unwrap();
        println!("{} {:?}", model.file, fake.borrow().sections);
    }
}
