//! The card itself: starting it, what goes through its rings, and what happens when it fails.

mod fake;

use fake::{
    ALLOWED, Fake, Family, Heard, KEEPS, OWN, PROTECTION, family, file, file_of, file_with, half,
    is_apart, is_new, off, part, radio_file, started, whole, word,
};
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
        0x2723, 0x02F0, 0x06F0, 0x34F0, 0x3DF0, 0x4DF0, 0x43F0, 0xA0F0, 0x2725, 0x7AF0, 0x7F70,
        0x51F0, 0x51F1, 0x54F0, 0x7A70, 0x2729, 0x7E40, 0x272B, 0xA840, 0x4D40,
    ] {
        assert!(is_one(0x8086, product));
    }
    // The programs of the BE211 are told everything in another way, and those from before the 7260 are
    // another thing.
    assert!(!is_one(0x8086, 0xE440) && !is_one(0x8086, 0x0085));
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
    let whole = ("Intel AX210", "iwlwifi-ty-a0-gf-a0-72.ucode");
    assert_eq!(file(0x2725, 0x420, 0x10D), Ok(whole));
    let halves = [
        (0x7AF0, 0x370, 0x10D, "Intel AX211", "gf-a0"),
        (0x51F0, 0x430, 0x10D, "Intel AX211", "gf-a0"),
        (0x51F1, 0x370, 0x1_010D, "Intel AX411", "gf4-a0"),
        (0x54F0, 0x371, 0x10A, new, "hr-b0"),
        (0x7A70, 0x370, 0x10C, "Intel AX101", "hr-b0"),
        (0x7F70, 0x370, 0x105, old, "jf-b0"),
        (0x7AF0, 0x370, 0x108, "Intel 9461", "jf-b0"),
    ];
    for (product, revision, radio, name, radio_name) in halves {
        let expected = format!("iwlwifi-so-a0-{radio_name}-72.ucode");
        let (found, file) = file(product, revision, radio).unwrap();
        assert_eq!((found, file), (name, &expected[..]));
    }
    // Only the new radio needs another file.
    let more = |product, revision, radio: u32| {
        let (mut chip, fake) = off(product);
        let registers = [(0x028, revision), (0x09C, radio << 12)];
        fake.borrow_mut().registers.extend(registers);
        chip.identify().unwrap().more
    };
    assert_eq!(more(0x2725, 0x420, 0x10D), Some("iwlwifi-ty-a0-gf-a0.pnvm"));
    assert_eq!(more(0x51F0, 0x370, 0x10D), Some("iwlwifi-so-a0-gf-a0.pnvm"));
    let double = more(0x51F0, 0x370, 0x1_010D);
    assert_eq!(double, Some("iwlwifi-so-a0-gf4-a0.pnvm"));
    assert_eq!(more(0x51F0, 0x370, 0x10A), None);
    assert_eq!(more(0x2723, 0x341, 0x10A), None);
    let newest = [
        (
            0x7E40,
            0x441,
            0x10D,
            "Intel AX211",
            "ma-b0-gf-a0-89",
            "ma-b0-gf-a0",
        ),
        (
            0x7E40,
            0x441,
            0x1_010D,
            "Intel AX411",
            "ma-b0-gf4-a0-89",
            "ma-b0-gf4-a0",
        ),
        (0x2729, 0x441, 0x10A, new, "ma-b0-hr-b0-89", ""),
        (
            0x272B,
            0x472,
            0x112,
            "Intel BE200",
            "gl-c0-fm-c0-92",
            "gl-c0-fm-c0",
        ),
        (
            0xA840,
            0x460,
            0x112,
            "Intel BE201",
            "bz-b0-fm-c0-93",
            "bz-b0-fm-c0",
        ),
        (
            0x4D40,
            0x4B0,
            0x10D,
            "Intel AX211",
            "bz-b0-gf-a0-92",
            "bz-b0-gf-a0",
        ),
        (
            0xA840,
            0x460,
            0x10C,
            "Intel AX101",
            "bz-b0-hr-b0-93",
            "bz-b0-hr-b0",
        ),
    ];
    for (product, revision, radio, name, own, second) in newest {
        let expected = format!("iwlwifi-{own}.ucode");
        assert_eq!(file(product, revision, radio), Ok((name, &expected[..])));
        let second = (!second.is_empty()).then(|| format!("iwlwifi-{second}.pnvm"));
        assert_eq!(more(product, revision, radio), second.as_deref());
    }
    assert_eq!(file(0x7E40, 0x441, 0x105), Err(Failure::Model(0x0441_0105)));
    assert_eq!(file(0x272B, 0x472, 0x10D), Err(Failure::Model(0x0472_010D)));
    // A radio that is not known, and a card that is not known.
    assert_eq!(file(0x2725, 0x420, 0x10A), Err(Failure::Model(0x0420_010A)));
    assert_eq!(file(0x51F0, 0x440, 0x10D), Err(Failure::Model(0x0440_010D)));
    assert_eq!(file(0x43F0, 0x332, 0x10D), Err(Failure::Model(0x0332_010D)));
    assert_eq!(file(0x43F0, 0x370, 0x10A), Err(Failure::Model(0x0370_010A)));
}

#[test]
fn starting() {
    let (chip, fake) = started();
    assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
    let fake = fake.borrow();
    // The newest ones are taken again after they are reset.
    let is_taken = u32::from(family() == Family::Newest) << 22;
    let how = match is_new() {
        // What it was before, less what is said of the radio: its step is the second one.
        false => 0x0010_0000 | 1 << 19 | 1 << 2 | 2 << 14 | 1 << 12,
        // It already knows that, and it is told to run its loader.
        true => 0x0010_0F00 | 1 << 19 | 1 << 1,
    };
    let registers = [
        (0x000, how | is_taken),
        (0x004, 0x1234_5640),
        (0x00C, 0),
        (0x088, 1 << 5),
        (0x0A8, 0x800F_FFFF),
        (0x100, 1 << 23),
        (0x240, 0xFFFF_0000),
    ];
    for (register, value) in registers {
        assert_eq!(fake.registers[&register], value, "{register:#x}");
    }
    if family() != Family::Newest {
        assert_eq!(fake.registers[&0x03C], 2);
    }
    // Only the ones that are whole in their slot, and before the newest ones, are told how long they wait.
    let waits = [0x2723, 0x2725].contains(&whole()).then_some(0x88FA_88FA);
    assert_eq!(fake.registers.get(&0x0D4).copied(), waits);
    let features = if is_new() { 0x03D0_5C00 } else { 0x0300_5C00 };
    assert_eq!(fake.inside[&features], 1 << 24);
    let order = |group, code| fake.has(group, code).unwrap();
    assert_eq!(order(1, 0x98), &[3, 0, 0, 0]);
    assert_eq!(order(1, 0x9B), &[3, 0, 0, 0, 0, 0, 0, 0]);
    let (how, clock) = match family() {
        Family::First => (1, 0_u32),
        Family::New => (1, 500),
        _ => (3, 12000),
    };
    assert_eq!([0, 4].map(|at| word(order(2, 0x01), at)), [how, clock]);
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
    chip.start(&file_of(Family::First, |_| {}), None).unwrap();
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
    let cards = [
        (0x4DF0, 0x331, Family::First),
        (0x54F0, 0x370, Family::New),
        (0x7E40, 0x441, Family::Apart),
    ];
    let all = cards.map(|card| [(card, 0x10C, true), (card, 0x10A, false)]);
    for ((product, revision, family), radio, is_told) in all.concat() {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        fake.borrow_mut().registers.insert(0x09C, radio << 12);
        chip.start(&file_of(family, |_| {}), None).unwrap();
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
        let (mut chip, fake) = off(whole());
        fake.borrow_mut().late = late;
        chip.start(&file(), None).unwrap();
        // The first time.
        assert_eq!(fake.borrow().resets, 1, "{late}");
    }
}

#[test]
fn it_insists() {
    let (mut chip, fake) = off(whole());
    fake.borrow_mut().deaf = 8;
    fake.borrow_mut().fails_to_start = 2;
    chip.start(&file(), None).unwrap();
    assert_eq!(chip.step(), Step::Ready);

    let fails = |change: &dyn Fn(&mut Fake)| {
        let (mut chip, fake) = off(whole());
        change(&mut fake.borrow_mut());
        (chip.start(&file(), None), chip.step())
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

/// The half of the new family that is in the processor.
#[test]
fn the_new_one_in_the_processor() {
    for (product, clock, how) in [
        (0x7AF0, 500, 1 << 2),
        (0x51F0, 12000, 2 << 2 | 1 << 1),
        (0x7A70, 12000, 2 << 2 | 1 << 1),
    ] {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, 0x370);
        chip.start(&file_of(Family::New, |_| {}), None).unwrap();
        let fake = fake.borrow();
        let order = fake.has(2, 0x01).unwrap();
        assert_eq!((word(order, 0), word(order, 4)), (how, clock));
        // Nobody tells it how long it may wait, but it is not left alone until it has its loader.
        assert!(!fake.registers.contains_key(&0x0D4) && !fake.inside.contains_key(&0x0300_3480));
        assert_eq!(fake.asked, 30);
    }
    // If that is not seen, its program works anyway.
    let (mut chip, fake) = off(0x51F1);
    fake.borrow_mut().registers.insert(0x028, 0x370);
    fake.borrow_mut().hides_loader = true;
    chip.start(&file_of(Family::New, |_| {}), None).unwrap();
    assert_eq!((fake.borrow().asked, fake.borrow().resets), (100, 1));
}

/// The half of the newest ones that is in the processor, which says inside of which batch it is.
#[test]
fn the_newest_one_in_the_processor() {
    // What is said of it inside, and whether it has a program.
    for (product, revision, about, works) in [
        (0xA840, 0x460, 0x0100_0900, true),
        (0xA840, 0x460, 0x0000_0930, true),
        (0xA840, 0x460, 0x0000_0900, false),
        (0x4D40, 0x4B0, 0x0000_0900, true),
    ] {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        let inside = [(0x03D0_3030, 0), (0x03A2_00B0, about)];
        fake.borrow_mut().inside.extend(inside);
        let result = chip.start(&file_of(Family::Newest, |_| {}), None);
        if !works {
            assert_eq!(result, Err(Failure::Model(about)));
            continue;
        }
        result.unwrap();
        let fake = fake.borrow();
        let order = fake.has(2, 0x01).unwrap();
        assert_eq!((word(order, 0), word(order, 4)), (2 << 2 | 1 << 1, 12000));
        assert!(!fake.registers.contains_key(&0x0D4) && !fake.inside.contains_key(&0x0300_3480));
        assert_eq!(chip.mac(), OWN);
    }
}

#[test]
fn what_its_radio_is_told() {
    if !is_new() {
        return;
    }
    let try_with = |allowed, more: Option<&[u8]>| {
        let (mut chip, fake) = off(whole());
        fake.borrow_mut().allowed_to_be = allowed;
        let result = chip.start(&file(), more);
        (result, fake.borrow_mut().radio.take())
    };
    let file = radio_file();
    let own = Some(b"it is this one".to_vec());
    assert_eq!(try_with(ALLOWED, Some(&file)), (Ok(()), own));
    // There is nothing for it, or it does not need anything.
    assert_eq!(try_with([1, 2, 5], Some(&file)), (Ok(()), None));
    assert_eq!(try_with(ALLOWED, None), (Ok(()), None));
    assert_eq!(try_with([0; 3], Some(&file)), (Ok(()), None));
    // It is cut.
    let cut = try_with([1, 2, 5], Some(&file[..file.len() - 6]));
    assert_eq!(cut, (Err(Failure::File), None));
}

/// One with a half for each band has to be told which one it is.
#[test]
fn the_double_one() {
    for (is_double, expected) in [(true, 1), (false, 0)] {
        let mut file = file_of(Family::New, |_| {});
        if is_double {
            part(&mut file, 30, &[1, 0, 0, 0, 0xEE, 0xFB, 0x7F, 0xBF]);
        }
        let (mut chip, fake) = off(0x51F0);
        fake.borrow_mut().registers.insert(0x028, 0x370);
        chip.start(&file, None).unwrap();
        join(&mut chip);
        let half = |code, at| word(fake.borrow().has(1, code).unwrap(), at);
        assert_eq!([half(0x08, 16), half(0x2B, 24)], [expected; 2]);
        chip.perform(&Action::Leave).unwrap();
        assert_eq!([half(0x08, 16), half(0x2B, 24)], [expected; 2]);
    }
}

/// What does not fit in a piece comes in several, and none of them is anything on its own.
#[test]
fn what_is_too_long() {
    let (mut chip, fake) = off(0x2725);
    chip.start(&file_of(Family::New, |_| {}), None).unwrap();
    for size in [4096, 5000, 9000, 12288] {
        let packet = [&(size as u32 - 4).to_le_bytes()[..], &[0xC1, 0, 0, 0x80]].concat();
        let packet = [&packet[..], &vec![0xC1; size - 8]].concat();
        fake.borrow_mut().push_raw(packet);
        fake.borrow_mut().hear(&Heard::default(), &data(20, 1));
        assert!(frames(&mut chip) == [data(20, 1)], "{size}");
    }
}

#[test]
fn what_it_keeps() {
    // The new one forgets it on its own.
    if is_new() {
        return;
    }
    let (mut chip, fake) = off(whole());
    fake.borrow_mut().inside.insert(KEEPS, 1 << 12 | 5);
    chip.start(&file(), None).unwrap();
    assert_eq!(fake.borrow().inside[&KEEPS], 5);

    // It does not let anyone touch it.
    let (mut chip, fake) = off(whole());
    fake.borrow_mut().inside.insert(KEEPS, 1 << 12);
    fake.borrow_mut().inside.insert(PROTECTION, 1 << 12);
    assert_eq!(chip.start(&file(), None), Err(Failure::Refused));
}

#[test]
fn files() {
    let try_with = |file: &[u8]| off(whole()).0.start(file, None);
    let whole = file();
    assert_eq!(try_with(&whole), Ok(()));
    for size in (0..whole.len()).step_by(997).chain([4, 8, 88, 92, 96]) {
        assert_eq!(try_with(&whole[..size]), Err(Failure::File), "{size}");
    }
    // Orders that are written in another way.
    let changed = if is_apart() { (3, 0x09) } else { (1, 0x28) };
    let other = file_with(|one| {
        if (one.0, one.1) == changed {
            one.2 = 6;
        }
    });
    assert_eq!(try_with(&other), Err(Failure::File));
    let other = file_with(|one| {
        if (one.0, one.1) == (0, 0xC1) {
            one.3 = if is_new() { 4 } else { 5 };
        }
    });
    assert_eq!(try_with(&other), Err(Failure::File));
    // Those of the other families.
    let others = [
        Family::First,
        Family::New,
        Family::Newest.min(family().max(Family::Apart)),
    ];
    for other in others {
        let is_own = other == family();
        let result = try_with(&file_of(other, |_| {}));
        assert_eq!(result.is_ok(), is_own, "{other:?}");
    }
    // More than fits.
    let mut long = whole.clone();
    for _ in 0..60 {
        part(&mut long, 19, &vec![0; 32772]);
    }
    assert_eq!(try_with(&long), Err(Failure::File));
    for _ in 0..4 {
        part(&mut long, 19, &[0; 8]);
    }
    assert_eq!(try_with(&long), Err(Failure::File));
}

#[test]
fn nobody_is_there() {
    let (mut chip, fake) = off(whole());
    fake.borrow_mut().is_gone = true;
    assert_eq!(chip.start(&file(), None), Err(Failure::Bus(Gone)));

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
    let (mut chip, fake) = off(whole());
    fake.borrow_mut().is_switched_off = true;
    assert_eq!(chip.start(&file(), None), Err(Failure::SwitchedOff));
    fake.borrow_mut().is_switched_off = false;
    chip.start(&file(), None).unwrap();
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    fake.borrow_mut().switch(false);
    assert_eq!(chip.receive().err(), Some(Failure::SwitchedOff));
    // It says so only once, but it cannot start.
    assert_eq!(chip.start(&file(), None), Err(Failure::SwitchedOff));
    fake.borrow_mut().switch(true);
    chip.start(&file(), None).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
}

#[test]
fn why_it_fails() {
    let (mut chip, fake) = joined();
    assert_eq!(chip.faults(), None);
    fake.borrow_mut().fall();
    assert_eq!(chip.receive().err(), Some(Failure::Fallen));
    assert_eq!(chip.faults(), Some([0x34, 0x2010_1234]));
    chip.start(&file(), None).unwrap();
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
    assert!(own.queues.is_empty() && own.network.is_none());
    let rings = if is_new() { 0x03D0_7880 } else { 0x0300_9820 };
    assert_eq!(own.inside[&rings], 0);
    drop(own);
    chip.start(&file(), None).unwrap();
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
    // It can start anywhere, and what it counts starts again after as many as its family has.
    let lap = if is_new() { 1 << 16 } else { 256 };
    let first = lap - 6;
    let (mut chip, fake) = started();
    fake.borrow_mut().starts_at = first;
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
    fake.borrow_mut().release((first + 230) % lap);
    send(&mut chip, data(10, 300)).unwrap();
    assert_eq!(fake.borrow().sent.len(), 224);
    fake.borrow_mut().release((first + 100) % lap);
    for order in 0..100 {
        send(&mut chip, data(10, order)).unwrap();
    }
    assert_eq!(fake.borrow().sent.len(), 324);

    // If they never come back, it has stopped working.
    fake.borrow_mut().now += 9000;
    send(&mut chip, data(10, 0)).unwrap();
    fake.borrow_mut().now += 1000;
    assert_eq!(send(&mut chip, data(10, 0)), Err(Failure::Silent));
    chip.start(&file(), None).unwrap();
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
        (0x2725, 0x420, 0x10D),
        (0x51F0, 0x370, 0x10D),
        (0x51F0, 0x370, 0x1_010D),
        (0x51F0, 0x370, 0x10A),
        (0x51F0, 0x370, 0x105),
        (0x7E40, 0x441, 0x10D),
        (0x7E40, 0x441, 0x1_010D),
        (0x7E40, 0x441, 0x10A),
        (0x272B, 0x472, 0x112),
        (0x4D40, 0x4B0, 0x112),
        (0x4D40, 0x4B0, 0x10D),
        (0x4D40, 0x4B0, 0x10A),
    ];
    for (product, revision, radio) in cards {
        let (mut chip, fake) = off(product);
        fake.borrow_mut().registers.insert(0x028, revision);
        fake.borrow_mut().registers.insert(0x09C, radio << 12);
        fake.borrow_mut().is_real = true;
        let model = chip.identify().unwrap();
        let read = |name| std::fs::read(format!("{folder}/{name}")).unwrap();
        let (file, more) = (read(model.file), model.more.map(read));
        // The first one that it is for.
        let allowed = more
            .as_ref()
            .map(|more| [8, 12, 16].map(|at| word(more, at)));
        fake.borrow_mut().allowed_to_be = allowed.unwrap_or_default();
        chip.start(&file, more.as_deref()).unwrap();
        let fake = fake.borrow();
        let told = fake.radio.as_ref().map(Vec::len);
        println!("{} {:?} {told:?}", model.file, fake.sections);
        assert_eq!(told.is_some(), more.is_some());
    }
}
