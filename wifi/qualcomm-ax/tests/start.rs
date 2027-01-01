//! Starting the card, and everything that can go wrong meanwhile.

mod fake;

use fake::files::{BOARD, Files, about, boards_of, name};
use fake::orders::Order;
use fake::{Dice, Fake, InSlot, Kind, OWN, are_different, board, made, started, word};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wifi::Band;
use wifi_qualcomm_ax::pci::{folder, is_one};
use wifi_qualcomm_ax::{Board, Chip, Failure, Gone, Step};

/// Starts it with a chip that is not the usual one.
fn start_with(kind: Kind, change: impl FnOnce(&mut Fake)) -> (Result<(), Failure<Gone>>, Step) {
    let (mut chip, fake) = made(kind);
    change(&mut fake.borrow_mut());
    let files = fake.borrow().files.all.clone();
    (chip.start(&files), chip.step())
}

#[test]
fn which_ones_they_are() {
    for kind in Kind::ALL {
        assert!(is_one(0x17CB, kind.product()));
        let (mut chip, fake) = made(kind);
        let (name, files) = chip.identify().unwrap();
        let folder = match kind {
            Kind::New20 | Kind::New21 => "WCN6855/hw2.0",
            Kind::Qca2066 => "QCA2066/hw2.1",
            Kind::Qca6698 => "QCA6698AQ/hw2.1",
            Kind::First => "QCA6390/hw2.0",
            Kind::Last => "WCN7850/hw2.0",
        };
        let expected = ["amss", "board-2", "m3"].map(|one| format!("{folder}/{one}.bin"));
        assert_eq!(files[..3], expected);
        assert_eq!(chip.folder(), self::folder(kind.product()));
        assert!(name.contains(folder.split('/').next().unwrap()), "{name}");
        let all = fake.borrow().files.all.clone();
        chip.start(&all).unwrap();
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        chip.stop();
        assert!(!fake.borrow().is_working());
        chip.start(&all).unwrap();
        assert!(fake.borrow().is_working());
    }
    // Its files are in another place than those of the others.
    let folders = [0x1101, 0x1103, 0x1107].map(folder);
    assert_eq!(folders, ["ath11k", "ath11k", "ath12k"]);
    // This one is for an access point.
    assert!(!is_one(0x17CB, 0x1109) && !is_one(0x8086, 0x1103));
    let other = Board {
        product: 0x1109,
        ..Board::default()
    };
    let fake = Rc::new(RefCell::new(Fake::new(Kind::New21)));
    assert!(Chip::new(InSlot(fake), other).is_none());
}

#[test]
fn one_that_is_not_known() {
    for kind in Kind::ALL {
        for version in [0x400C_1100, 0x400C_1300, 0x4010_0100, 0x1017_0300] {
            let (mut chip, fake) = made(kind);
            fake.borrow_mut().version = version;
            let result = chip.identify().err();
            assert!(matches!(result, Some(Failure::Model(_))), "{version:x}");
        }
    }
}

#[test]
fn what_it_can_do() {
    for kind in Kind::EACH {
        let (chip, fake) = started(kind);
        let all = chip.abilities();
        let bands: Vec<Band> = all.iter().map(|one| one.0).collect();
        assert_eq!(bands, [Band::Two, Band::Five]);
        // 802.11n in both, and 802.11ac only in the second one.
        assert_eq!((all[0].1[0], all[0].1.len()), (45, 28));
        assert_eq!((all[1].1[28], all[1].1.len()), (191, 28 + 14));

        let fake = fake.borrow();
        let lists = fake.asked(|one| matches!(one, Order::Channels(_)));
        let [Order::Channels(all)] = &lists[..] else {
            panic!("{lists:?}");
        };
        let numbers: Vec<u32> = all.iter().map(|one| one.frequency).collect();
        assert!(are_different(&numbers));
        assert_eq!(all.len(), 36);
        for one in all {
            assert_eq!(one.middle, one.frequency);
            assert!(one.power <= 20);
            // It only speaks first where everyone can.
            let is_free = one.frequency <= 2462;
            assert_eq!(one.allows & 1 << 7 == 0, is_free, "{one:?}");
        }
        // It never sleeps.
        let sleeps = |one: &Order| matches!(one, Order::SavePower(true));
        assert!(fake.asked(sleeps).is_empty());
    }
    let (mut chip, fake) = made(Kind::New20);
    fake.borrow_mut().how.has_only_two = true;
    let files = fake.borrow().files.all.clone();
    chip.start(&files).unwrap();
    let bands: Vec<Band> = chip.abilities().iter().map(|one| one.0).collect();
    assert_eq!(bands, [Band::Two]);
}

/// Without rules, only what can be used everywhere.
#[test]
fn the_rules() {
    let channels = |fake: &Fake| -> Vec<u32> {
        let all = fake.asked(|one| matches!(one, Order::Channels(_)));
        let [Order::Channels(all)] = &all[..] else {
            panic!("{all:?}");
        };
        all.iter().map(|one| one.frequency).collect()
    };
    let (mut chip, fake) = made(Kind::New21);
    fake.borrow_mut().how.says_no_rules = true;
    let files = fake.borrow().files.all.clone();
    chip.start(&files).unwrap();
    assert_eq!(channels(&fake.borrow()).len(), 11 + 8 + 5);
    let (mut chip, fake) = made(Kind::New21);
    fake.borrow_mut().how.rules = Some(vec![[2402, 2482, 12, 0], [5170, 5250, 23, 1]]);
    chip.start(&files).unwrap();
    assert_eq!(channels(&fake.borrow()).len(), 13);
    // There is nowhere where it can be.
    let (result, _) = start_with(Kind::New21, |fake| {
        fake.how.rules = Some(vec![[5170, 5250, 23, 1]]);
    });
    assert_eq!(result, Err(Failure::Refused));
}

/// A chip that sometimes does not start does the next time.
#[test]
fn it_is_tried_again() {
    for kind in Kind::EACH {
        for fails in 0..5 {
            let (result, _) = start_with(kind, |fake| fake.fails_to_start = fails);
            assert_eq!(result.is_ok(), fails < 3, "{result:?}");
        }
    }
}

#[test]
fn files_that_are_wrong() {
    for kind in Kind::EACH {
        let files = Files::new(kind.product()).all;
        let try_with = |at: usize, file: Vec<u8>| {
            let mut all = files.clone();
            all[at] = file;
            start_with(kind, |fake| fake.files.all = all).0
        };
        for at in 0..3 {
            assert_eq!(try_with(at, Vec::new()), Err(Failure::File), "{at}");
        }
        assert_eq!(try_with(0, vec![0; 100]), Err(Failure::File));
        assert_eq!(try_with(0, vec![0; 7 << 20]), Err(Failure::File));
        assert_eq!(try_with(2, vec![0; 1 << 20]), Err(Failure::File));
        assert_eq!(try_with(1, b"something else".to_vec()), Err(Failure::File));
        for size in [10, 19, 25, 100, files[1].len() - 8] {
            let cut = files[1][..size].to_vec();
            assert_eq!(try_with(1, cut), Err(Failure::File), "{size}");
        }
        for count in 0..3 {
            let few = files[..count].to_vec();
            let (result, _) = start_with(kind, |fake| fake.files.all = few);
            assert_eq!(result, Err(Failure::File));
        }
    }
}

#[test]
fn which_board_it_is() {
    for kind in [Kind::New21, Kind::Last] {
        let mut dice = Dice(77);
        let [usual, other, own_rules, usual_rules] = [0; 4].map(|_| dice.bytes(8124));
        let name = name(kind.product());
        let longer = format!("{name},variant=XX_12");
        let list = [
            about(0, &[&name], &usual),
            about(0, &[&longer], &other),
            about(1, &["bus=pci"], &usual_rules),
            about(1, &[&longer], &own_rules),
        ];
        let file = boards_of(kind.product(), &list);
        // Whichever it is, it has to be the one that it receives: the chip looks at it.
        let try_one = |variant: &str, expected: [&[u8]; 2], file: &[u8]| {
            let fake = Rc::new(RefCell::new(Fake::new(kind)));
            let one = Board {
                variant: variant.into(),
                ..board(kind)
            };
            let mut chip = Chip::new(InSlot(fake.clone()), one).unwrap();
            fake.borrow_mut().files.board = expected[0].into();
            fake.borrow_mut().files.rules = expected[1].into();
            let mut files = fake.borrow().files.all.clone();
            files[1] = file.into();
            chip.start(&files)
        };
        assert_eq!(try_one("", [&usual, &usual_rules], &file), Ok(()));
        assert_eq!(try_one("XX_12", [&other, &own_rules], &file), Ok(()));
        assert_eq!(try_one("XX_13", [&usual, &usual_rules], &file), Ok(()));
        // It is not guessed.
        let unknown = Err(Failure::Model(fake::files::NUMBER));
        let file = boards_of(
            kind.product(),
            &[about(0, &["bus=pci", "bus=pci,qmi-chip-id=18"], &usual)],
        );
        assert_eq!(try_one("", [&usual, &usual_rules], &file), unknown);
    }
}

#[test]
fn a_program_that_says_something_else() {
    for kind in Kind::EACH {
        // More memory than there is, in few pieces or in many.
        for wanted in [vec![0x100_0000; 2], vec![0xFFFF_FFFF], vec![0x10_0000; 40]] {
            let (result, step) = start_with(kind, |fake| fake.how.wanted = Some(wanted));
            // It asks again for less, and it is given.
            assert!(result.is_ok() || step == Step::Board, "{result:?} {step:?}");
        }
        for what in [0x20, 0x34, 0x24, 0x25, 0x3C, 0x23, 0x22] {
            let (result, _) = start_with(kind, |fake| fake.how.is_silent_to = Some(what));
            assert_eq!(result, Err(Failure::Silent), "{what:x}");
            let (result, _) = start_with(kind, |fake| fake.how.says_no_to = Some(what));
            assert_eq!(result, Err(Failure::Refused), "{what:x}");
        }
        let (result, step) = start_with(kind, |fake| fake.how.major = Some(4));
        assert_eq!((result, step), (Err(Failure::Nonsense), Step::Frames));
        for size in [0, 4, 60, 100, 150] {
            let body = vec![0; size];
            let (result, _) = start_with(kind, |fake| fake.how.services = Some(body));
            assert!(result.is_err(), "{size}");
        }
        for mac in [[0; 6], [1, 2, 3, 4, 5, 6]] {
            let (result, _) = start_with(kind, |fake| fake.how.mac = Some(mac));
            assert_eq!(result, Err(Failure::Nonsense));
        }
        let (result, step) = start_with(kind, |fake| {
            fake.how.is_mute = Some(|one| matches!(one, Order::Init { .. }));
        });
        assert_eq!((result, step), (Err(Failure::Silent), Step::FindOut));
    }
}

/// Whenever it is unplugged, it is known, and it does not wait forever.
#[test]
fn it_is_unplugged_while_it_starts() {
    for kind in Kind::EACH {
        let mut count = 0;
        loop {
            let (result, _) = start_with(kind, |fake| fake.goes_after = Some(count));
            match result {
                Ok(()) => break,
                Err(error) => assert_eq!(error, Failure::Bus(Gone), "{kind:?} {count}"),
            }
            count += if count < 100 { 1 } else { 37 };
        }
        assert!(count > 100);
    }
}

/// The things of a file, without what they say of themselves.
fn things(mut data: &[u8]) -> Vec<(u32, &[u8])> {
    let mut all = Vec::new();
    while data.len() >= 8 {
        let (number, size) = (word(data, 0), word(data, 4) as usize);
        all.push((number, &data[8..8 + size]));
        data = data.get(8 + size.next_multiple_of(4)..).unwrap_or(&[]);
    }
    all
}

/// Without its own memory, or with one that is not there, the last one cannot work.
#[test]
fn a_card_without_memory() {
    for inside in [
        None,
        Some([0, 0x8_0000]),
        Some([0x110_0010, 0x8_0000]),
        Some([0x110_0000, 8]),
        Some([0x200_0000, 0x8_0000]),
        Some([0xFFFF_F000, 0x8_0000]),
        Some([0x1_0110_0000, 0x8_0000]),
    ] {
        let (result, _) = start_with(Kind::Last, |fake| fake.how.inside = Some(inside));
        assert_eq!(result, Err(Failure::Nonsense), "{inside:x?}");
    }
    let other = Some([0x8_0000, 0x1000]);
    let (result, _) = start_with(Kind::Last, |fake| fake.how.inside = Some(other));
    assert_eq!(result, Ok(()));
}

/// With `WIFI_FIRMWARE`, the folder of linux-firmware where `ath11k` and `ath12k` are.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for kind in Kind::ALL {
        let (mut chip, _) = made(kind);
        let (_, names) = chip.identify().unwrap();
        let inside = self::folder(kind.product());
        let read = |name: &&str| std::fs::read(format!("{folder}/{inside}/{name}")).unwrap();
        let all: Vec<Vec<u8>> = names.iter().map(read).collect();
        let mut known = Vec::new();
        let mut rules = HashMap::new();
        for (what, one) in things(&all[1][20..]) {
            let parts = things(one);
            let data = parts.iter().find(|one| one.0 == 1).unwrap().1;
            for (_, name) in parts.iter().filter(|one| one.0 == 0) {
                let name = std::str::from_utf8(name).unwrap().to_string();
                match what {
                    1 => _ = rules.insert(name, data.to_vec()),
                    _ => known.push((name, data.to_vec())),
                }
            }
        }
        let usual_rules = rules.get("bus=pci").or(all.get(3)).cloned();
        let mut count = 0;
        for (name, data) in &known {
            let get = |what: &str| {
                let mut all = name.split(',').filter_map(|one| one.split_once('='));
                all.find(|one| one.0 == what).map(|one| one.1)
            };
            let number = |what: &str| u16::from_str_radix(get(what)?, 16).ok();
            let decimal = |what: &str| get(what)?.parse::<u32>().ok();
            // Those that are only of a chip are not used.
            let ids = (decimal("qmi-chip-id"), decimal("qmi-board-id"));
            let (Some(chip_number), Some(board_number)) = ids else {
                continue;
            };
            assert!(number("device").is_none_or(|one| one == kind.product()));
            let fake = Rc::new(RefCell::new(Fake::new(kind)));
            let one = Board {
                maker: number("subsystem-vendor").unwrap_or(BOARD.0),
                model: number("subsystem-device").unwrap_or(BOARD.1),
                variant: get("variant").unwrap_or("").into(),
                ..board(kind)
            };
            let rules = rules.get(name).or(usual_rules.as_ref()).cloned();
            fake.borrow_mut().files = Files {
                chip: chip_number,
                number: board_number,
                program: all[0].clone(),
                board: data.clone(),
                second: all[2].clone(),
                rules: rules.unwrap_or_default(),
                all: all.clone(),
            };
            let mut chip = Chip::new(InSlot(fake.clone()), one).unwrap();
            assert_eq!(chip.start(&all), Ok(()), "{kind:?} {name}");
            count += 1;
        }
        println!("{kind:?}: {count} boards of {}", known.len());
        assert!(count > 2);
    }
}
