//! Starting the card, and everything that can go wrong meanwhile.

mod fake;

use fake::files::{BOARD, Files, boards, name, program};
use fake::orders::Order;
use fake::{Dice, Fake, InSlot, Kind, OWN, are_different, board, made, started, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::Band;
use wifi_qualcomm::pci::is_one;
use wifi_qualcomm::{Board, Chip, Failure, Gone, Step};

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
        assert!(is_one(0x168C, kind.product()));
        let (mut chip, fake) = made(kind);
        let (name, files) = chip.identify().unwrap();
        let folder = match kind {
            Kind::New21 => "QCA6174/hw2.1/firmware-5.bin",
            Kind::New30 | Kind::New32 => "QCA6174/hw3.0/firmware-6.bin",
            Kind::Small10 | Kind::Small11 => "QCA9377/hw1.0/firmware-6.bin",
            Kind::Old => "QCA988X/hw2.0/firmware-5.bin",
            Kind::OldSmall => "QCA9887/hw1.0/firmware-5.bin",
        };
        assert_eq!(files[0], folder);
        assert!(name.contains(folder.split('/').next().unwrap()), "{name}");
        // The files are brought afterwards.
        let all = fake.borrow().files.all.clone();
        chip.start(&all).unwrap();
        assert_eq!((chip.mac(), chip.step()), (OWN, Step::Ready));
        chip.stop();
        assert!(!fake.borrow().is_working());
        chip.start(&all).unwrap();
        assert!(fake.borrow().is_working());
    }
    assert!(!is_one(0x168C, 0x0036) && !is_one(0x8086, 0x003E));
    let other = Board {
        product: 0x36,
        ..Board::default()
    };
    let fake = Rc::new(RefCell::new(Fake::new(Kind::New30)));
    assert!(Chip::new(InSlot(fake), other).is_none());
}

#[test]
fn one_that_is_not_known() {
    for kind in Kind::ALL {
        let (mut chip, fake) = made(kind);
        fake.borrow_mut().version = 0x0700_0000;
        let expected = Failure::Model(0x0700_0000);
        assert_eq!(chip.identify().err(), Some(expected));
        // Another revision, which could break if it were treated as one of these.
        let (mut chip, fake) = made(kind);
        let place = if kind.is_old() { 0x40EC } else { 0x8F0 };
        fake.borrow_mut().revision = Some((place, 3 << 8));
        assert_eq!(chip.identify().err(), Some(Failure::Model(3)));
    }
}

#[test]
fn what_it_can_do() {
    for kind in Kind::ALL {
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
        let numbers: Vec<u8> = all
            .iter()
            .map(|one| (one.frequency / 5 % 256) as u8)
            .collect();
        assert!(are_different(&numbers));
        assert_eq!(all.len(), 38);
        for one in all {
            assert_eq!(one.middle, one.frequency);
            // It never goes above 20 dBm, and it only speaks first where everyone can.
            assert_eq!(one.power, [0, 40, 40, 0, 0, 40]);
            let is_free = one.frequency <= 2462;
            assert_eq!(one.allows & 1 << 7 == 0, is_free, "{one:?}");
            assert_eq!(one.mode, u8::from(one.frequency < 3000));
        }
        let rules = fake.asked(|one| matches!(one, Order::Rules(_)));
        assert_eq!(rules.len(), 1);
        for which in [3, 4] {
            let told = fake.asked(|one| *one == Order::SetCard(which, 40));
            assert_eq!(told.len(), 1);
        }
        // It never sleeps.
        let sleeps = |one: &Order| matches!(one, Order::SavePower(true));
        assert!(fake.asked(sleeps).is_empty());
    }
    let (mut chip, fake) = made(Kind::Small10);
    fake.borrow_mut().how.has_only_two = true;
    let files = fake.borrow().files.all.clone();
    chip.start(&files).unwrap();
    let bands: Vec<Band> = chip.abilities().iter().map(|one| one.0).collect();
    assert_eq!(bands, [Band::Two]);
}

/// A chip that sometimes does not start does the next time.
#[test]
fn it_is_tried_again() {
    for kind in [Kind::New30, Kind::Old] {
        for fails in 0..12 {
            let (result, _) = start_with(kind, |fake| fake.fails_to_start = fails);
            assert!(
                matches!(result, Ok(()) | Err(Failure::Fallen)),
                "{result:?}"
            );
            assert!(result.is_ok() || fails > 1);
        }
    }
}

#[test]
fn files_that_are_wrong() {
    for kind in Kind::ALL {
        let files = Files::new(kind);
        let other = if kind.is_old() {
            Kind::New30
        } else {
            Kind::Old
        };
        let (first, code) = (&files.first, &files.code);
        let wrong = [
            Vec::new(),
            b"something else".to_vec(),
            // Of another one, or without something.
            program(other, first, code),
            program(kind, &[], code),
            program(kind, first, &[]),
        ];
        let cut = [10, 12, 15, 100, files.all[0].len() - 8];
        let cut = cut.map(|size| files.all[0][..size].to_vec());
        for file in wrong.into_iter().chain(cut) {
            let all = vec![file, files.all[1].clone()];
            let (result, _) = start_with(kind, |fake| fake.files.all = all);
            assert_eq!(result, Err(Failure::File), "{kind:?}");
        }
        let few = [vec![], vec![files.all[0].clone()]];
        for all in few {
            let (result, _) = start_with(kind, |fake| fake.files.all = all);
            assert_eq!(result, Err(Failure::File));
        }
        let mut all = files.all.clone();
        all[1].clear();
        let (result, _) = start_with(kind, |fake| fake.files.all = all.clone());
        assert_eq!(result, Err(Failure::File));
        if !kind.is_old() {
            all[1] = files.all[1][..files.all[1].len() - 100].to_vec();
            let (result, _) = start_with(kind, |fake| fake.files.all = all);
            assert_eq!(result, Err(Failure::File));
        }
    }
}

#[test]
fn which_board_it_is() {
    let kind = Kind::New30;
    let (maker, model) = BOARD;
    let mut dice = Dice(77);
    let [usual, other, third] = [0; 3].map(|_| dice.bytes(8124));
    let longer = format!("{},variant=XX_12", name(kind));
    let file = boards(&[
        (&[&name(kind)], &usual),
        (&[&longer], &other),
        (&["bus=pci,bmi-chip-id=2,bmi-board-id=9"], &third),
    ]);
    // Whichever it is, it has to be the one that it receives: the chip looks at it.
    let try_one = |variant: &str, number: u32, expected: &[u8], file: &[u8]| {
        let fake = Rc::new(RefCell::new(Fake::new(kind)));
        let one = Board {
            variant: variant.into(),
            ..board(kind)
        };
        let mut chip = Chip::new(InSlot(fake.clone()), one).unwrap();
        fake.borrow_mut().board_number = number;
        fake.borrow_mut().files.board = expected.into();
        let files = vec![fake.borrow().files.all[0].clone(), file.into()];
        chip.start(&files)
    };
    assert_eq!(try_one("", 0, &usual, &file), Ok(()));
    assert_eq!(try_one("XX_12", 0, &other, &file), Ok(()));
    assert_eq!(try_one("XX_13", 0, &usual, &file), Ok(()));
    assert_eq!(try_one("", 9 << 10 | 2 << 15, &third, &file), Ok(()));
    // It is not guessed.
    let unknown = Err(Failure::Model(u32::from(maker) << 16 | u32::from(model)));
    assert_eq!(try_one("", 8 << 10, &usual, &file), unknown);
    let file = boards(&[(&["bus=pci"], &usual)]);
    assert_eq!(try_one("", 0, &usual, &file), unknown);
}

/// The QCA9887 has what was measured of it in another memory, if there is something there.
#[test]
fn what_was_measured_apart() {
    let mut measured = Dice(5).bytes(2116);
    let sum = |all: &[u8]| all.iter().step_by(2).fold(0, |sum, one| sum ^ one);
    measured[0] ^= sum(&measured) ^ 0xFF;
    measured[1] ^= sum(&measured[1..]) ^ 0xFF;
    let kind = Kind::OldSmall;
    let (result, _) = start_with(kind, |fake| fake.measured = measured.clone());
    assert_eq!(result, Ok(()));
}

#[test]
fn a_program_that_says_something_else() {
    let kinds = [Kind::New30, Kind::Old];
    for kind in kinds {
        // More memory than there is, and a size that does not fit in a number.
        for wanted in [[1, 0x8_0001, 0, 1], [1, 0xFFFF_FFFF, 0, 0xFFFF_FFFF]] {
            let (result, step) = start_with(kind, |fake| fake.how.wanted = Some(vec![wanted; 1]));
            assert!(result.is_err());
            assert_eq!(step, Step::FindOut);
        }
        let none = start_with(kind, |fake| fake.how.wanted = Some(Vec::new()));
        assert_eq!(none.0, Ok(()));
        let many = start_with(kind, |fake| fake.how.wanted = Some(vec![[1, 4, 0, 1]; 17]));
        assert_eq!(many.0, Err(Failure::Nonsense));
        // Other rules, which nobody knows.
        let (result, _) = start_with(kind, |fake| fake.how.rules = Some(0x3FF));
        assert_eq!(result, Err(Failure::Model(0x3FF)));
        let (result, step) = start_with(kind, |fake| fake.how.major = Some(4));
        assert_eq!((result, step), (Err(Failure::Nonsense), Step::Frames));
        for size in [0, 4, 60, 100, 150] {
            let body = vec![0; size];
            let (result, _) = start_with(kind, |fake| fake.how.services = Some(body));
            assert_eq!(result, Err(Failure::Nonsense), "{size}");
        }
        type IsMute = fn(&Order) -> bool;
        let mute: [(IsMute, Step); 2] = [
            (|one| matches!(one, Order::Init { .. }), Step::FindOut),
            (|one| matches!(one, Order::Echo(_)), Step::Frames),
        ];
        for (is_mute, expected) in mute {
            let (result, step) = start_with(kind, |fake| fake.how.is_mute = Some(is_mute));
            assert_eq!((result, step), (Err(Failure::Silent), expected));
        }
    }
}

#[test]
fn the_switch_of_the_radio() {
    let (result, _) = start_with(Kind::New30, |fake| fake.how.has_switch = true);
    assert_eq!(result, Ok(()));
    let (result, _) = start_with(Kind::New30, |fake| {
        (fake.how.has_switch, fake.how.is_off) = (true, true);
    });
    assert_eq!(result, Err(Failure::SwitchedOff));
}

/// Whenever it is unplugged, it is known, and it does not wait forever.
#[test]
fn it_is_unplugged_while_it_starts() {
    for kind in [Kind::New32, Kind::OldSmall] {
        let mut count = 0;
        loop {
            let (result, _) = start_with(kind, |fake| fake.goes_after = Some(count));
            match result {
                Ok(()) => break,
                Err(error) => assert_eq!(error, Failure::Bus(Gone), "{kind:?} {count}"),
            }
            count += if count < 300 { 1 } else { 37 };
        }
        assert!(count > 300);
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

/// With `WIFI_FIRMWARE`, the folder `ath10k` of linux-firmware.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for kind in Kind::ALL {
        let (mut chip, _) = made(kind);
        let (_, names) = chip.identify().unwrap();
        let all = names.map(|name| std::fs::read(format!("{folder}/{name}")).unwrap());
        let own = things(&all[0][12..]);
        let find = |number| own.iter().find(|one| one.0 == number).unwrap().1.to_vec();
        let mut known = vec![(BOARD, all[1].clone())];
        if !kind.is_old() {
            // All the ones that there are for this product.
            let start = format!("bus=pci,vendor=168c,device={:04x},", kind.product());
            known.clear();
            for (_, one) in things(&all[1][20..]) {
                let parts = things(one);
                let data = parts.iter().find(|one| one.0 == 1).unwrap().1;
                for (_, name) in parts.iter().filter(|one| one.0 == 0) {
                    let name = std::str::from_utf8(name).unwrap();
                    let Some(rest) = name.strip_prefix(&start) else {
                        continue;
                    };
                    if rest.contains("variant") {
                        continue;
                    }
                    let mut numbers = rest.split(',').map(|one| {
                        let number = one.split_once('=').unwrap().1;
                        u16::from_str_radix(number, 16).unwrap()
                    });
                    let ids = (numbers.next().unwrap(), numbers.next().unwrap());
                    known.push((ids, data.to_vec()));
                }
            }
            assert!(known.len() > 5, "{}", known.len());
        }
        for ((maker, model), data) in known {
            let fake = Rc::new(RefCell::new(Fake::new(kind)));
            let one = Board {
                maker,
                model,
                ..board(kind)
            };
            fake.borrow_mut().files = Files {
                first: find(4),
                code: find(3),
                board: data,
                all: all.to_vec(),
            };
            let mut chip = Chip::new(InSlot(fake.clone()), one).unwrap();
            assert_eq!(chip.start(&all), Ok(()), "{kind:?} {maker:x} {model:x}");
        }
    }
}
