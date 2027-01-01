//! Finding out which card it is, and starting it.

mod fake;

use fake::{Fake, InSlot, Kind, Shared, dice, made};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::Band;
use wifi_broadcom::{Board, Chip, Computer, Failure, Gone, Step, pci};

type Result = std::result::Result<(), Failure<Gone>>;

fn start_with(kind: Kind, change: impl FnOnce(&mut Fake)) -> (Result, Step, Chip<InSlot>, Shared) {
    let (mut chip, fake) = made(kind);
    change(&mut fake.borrow_mut());
    let files = fake.borrow().files.clone();
    let result = chip.start(&files);
    (result, chip.step(), chip, fake)
}

#[test]
fn all_of_them_start() {
    for kind in Kind::ALL {
        let (mut chip, fake) = made(kind);
        let (name, files) = chip.identify().unwrap();
        assert!(name.starts_with("Broadcom BCM4") || name == "Cypress CYW54591");
        assert_eq!(files, kind.traits().files);
        let files = fake.borrow().files.clone();
        assert_eq!(chip.start(&files), Ok(()), "{kind:?}");
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, fake::program::OWN));
        let program = &fake.borrow().program;
        assert!(program.is_up);
        assert_eq!(program.numbers[&86], 0);
        let expected = [
            ("mpc", 1),
            ("roam_off", 1),
            ("bcn_timeout", 4),
            ("allmulti", 1),
        ];
        for (name, value) in expected {
            assert_eq!(program.variables[name], [value, 0, 0, 0]);
        }
        let bands: Vec<Band> = chip.abilities().into_iter().map(|one| one.0).collect();
        let expected = if program.how.has_five {
            &[Band::Two, Band::Five][..]
        } else {
            &[Band::Two]
        };
        assert_eq!(bands, expected);
        assert_eq!(fake.borrow().starts, 1);
    }
}

#[test]
fn it_can_be_started_again() {
    for kind in Kind::ALL {
        let (result, _, mut chip, fake) = start_with(kind, |_| {});
        assert_eq!(result, Ok(()));
        let files = fake.borrow().files.clone();
        assert_eq!(chip.start(&files), Ok(()));
        chip.stop();
        assert!(!fake.borrow().is_running);
        assert_eq!(chip.start(&files), Ok(()));
    }
}

#[test]
fn it_is_tried_again() {
    for fails in 0..4 {
        let (result, step, ..) = start_with(Kind::Bcm4350, |fake| fake.fails_to_start = fails);
        assert_eq!(
            result,
            if fails < 3 {
                Ok(())
            } else {
                Err(Failure::Silent)
            }
        );
        assert_eq!(
            step,
            if fails < 3 {
                Step::Ready
            } else {
                Step::Program
            }
        );
    }
    // One that may need somebody to have written its board.
    let (result, ..) = start_with(Kind::Bcm4356, |fake| fake.fails_to_start = 1);
    assert_eq!(result, Err(Failure::Model(0x4356)));
    let (result, ..) = start_with(Kind::Tablet, |fake| fake.fails_to_start = 1);
    assert_eq!(result, Ok(()));
}

#[test]
fn files_that_are_wrong() {
    for kind in Kind::ALL {
        let good = Fake::new(kind).files;
        let program = &good[0];
        let mut wrong = vec![vec![], vec![Vec::new()], vec![b"something else".to_vec()]];
        for size in [100, 0x1000, program.len() - 40] {
            let mut files = good.clone();
            files[0].truncate(size);
            wrong.push(files);
        }
        for number in 1..good.len() {
            wrong.push(good[..number].to_vec());
            for file in [Vec::new(), b"# nothing\n".to_vec()] {
                let mut files = good.clone();
                files[number] = file;
                wrong.push(files);
            }
        }
        let mut long = good.clone();
        let mut data = vec![0; 0x24_0000];
        data.extend(&program[program.len() - 40..]);
        long[0] = data;
        wrong.push(long);
        for files in wrong {
            let (mut chip, fake) = made(kind);
            assert_eq!(chip.start(&files), Err(Failure::File), "{kind:?}");
            assert_eq!(fake.borrow().starts, 0);
        }
    }
}

/// Of the settings of several cards, only those of the place of this one go.
#[test]
fn settings_of_several_cards() {
    let own = |file: &[u8]| {
        let (mut chip, fake) = made(Kind::Tablet);
        let mut files = fake.borrow().files.clone();
        files[2] = file.to_vec();
        fake.borrow_mut().files = files.clone();
        chip.start(&files).map(|()| fake.borrow().settings())
    };
    let all = b"devpath0=pcie/1/3\ndevpath1=pcie/1/4/\n0:a=1\n1:a=2\n0:boardrev=3\n";
    assert_eq!(own(all).unwrap(), "a=1|boardrev=3");
    let all = b"pcie/1/4/a=2\npcie/1/3/a=1\n";
    assert_eq!(own(all).unwrap(), "a=1|boardrev=0xff");
    assert_eq!(own(b"devpath0=pcie/1/30\n0:a=1\n"), Err(Failure::File));
    assert_eq!(own(b"devpath0=pci/2/3\n0:a=1\n"), Err(Failure::File));
    for seed in 1..300 {
        let mut file = dice(seed, seed as usize * 3);
        for byte in &mut file {
            *byte = b"devpath0=pcie/1/3\n:#\0 \t\xFF"[usize::from(*byte) % 24];
        }
        let _ = own(&file);
    }
}

#[test]
fn which_ones_are_known() {
    let mut count = 0;
    for product in 0..=u16::MAX {
        assert!(!pci::is_one(0x168C, product));
        count += usize::from(pci::is_one(0x14E4, product));
    }
    assert_eq!(count, 26);
    let fake = Rc::new(RefCell::new(Fake::new(Kind::Bcm4350)));
    let other = Board {
        product: 0x4360,
        ..Kind::Bcm4350.board()
    };
    assert!(Chip::new(InSlot(fake), other).is_none());
    // Those whose program nobody distributes.
    for (chip, revision) in [
        (0x4359, 9),
        (0x4365, 4),
        (0x4355, 12),
        (0x4364, 3),
        (43752, 2),
        (0x4377, 4),
    ] {
        let (result, step, ..) = start_with(Kind::Bcm4350, |fake| fake.set_chip(chip, revision));
        assert_eq!((result, step), (Err(Failure::Model(chip)), Step::Identify));
    }
}

/// The only boards of which there is a file.
#[test]
fn boards_with_a_file() {
    let of = |computer: Computer| {
        let fake = Rc::new(RefCell::new(Fake::new(Kind::Bcm4356)));
        let board = Board {
            computer,
            ..Kind::Bcm4356.board()
        };
        let files = Chip::new(InSlot(fake), board)
            .unwrap()
            .identify()
            .unwrap()
            .1;
        files.get(2).copied()
    };
    let unnamed = String::from("Default string");
    let pocket = Computer {
        maker: unnamed.clone(),
        product: unnamed.clone(),
        board_maker: "AMI Corporation".into(),
        board: unnamed.clone(),
        board_serial: unnamed,
    };
    assert_eq!(
        of(pocket.clone()),
        Some("brcm/brcmfmac4356-pcie.gpd-win-pocket.txt")
    );
    assert_eq!(
        of(Computer {
            board: "X1".into(),
            ..pocket
        }),
        None
    );
    let tablet = Computer {
        maker: "Intel Corporation".into(),
        product: "CHERRYVIEW D1 PLATFORM".into(),
        ..Computer::default()
    };
    let name = "brcm/brcmfmac4356-pcie.Intel Corporation-CHERRYVIEW D1 PLATFORM.txt";
    assert_eq!(of(tablet), Some(name));
}

/// What the program says of itself is not believed either.
#[test]
fn a_program_that_says_something_else() {
    let model = |version| Err(Failure::Model(version));
    for version in [0, 4, 8, 255] {
        let (result, step, ..) = start_with(Kind::Bcm4371, |fake| fake.says_flags = Some(version));
        assert_eq!((result, step), (model(version), Step::Agree));
    }
    for place in [4, 0x17_FFFC, 0x24_0000, 0xFFFF_FFF0, 0x23_FFF8, 0x18_0002] {
        let (result, ..) = start_with(Kind::Bcm4350, |fake| fake.says_place = Some(place));
        assert!(result.is_err(), "{place:x}");
    }
    let (result, ..) = start_with(Kind::Bcm4350, |fake| fake.skip = 5000);
    assert_eq!(result, Err(Failure::Nonsense));
    // Anything in what it says of its rings.
    for kind in [Kind::Bcm4371, Kind::Bcm4366] {
        for seed in 1..200 {
            let mut said = dice(seed, 60);
            if seed % 2 == 0 {
                // The addresses are inside, and the counts are not right.
                for at in (0..20).step_by(4) {
                    said[at..at + 4].copy_from_slice(&0x20_0000_u32.to_le_bytes());
                }
                said[52..58].copy_from_slice(&[seed as u8, 0, seed as u8 / 2, 0, 3, 0]);
            }
            let fake = |fake: &mut Fake| (fake.says_rings, fake.is_deaf) = (Some(said), true);
            assert!(start_with(kind, fake).0.is_err());
        }
    }
}

#[test]
fn orders_that_fail() {
    // What has to be so, and what does not.
    for name in ["mpc", "roam_off", "bcn_timeout", "chanspecs", "event_msgs"] {
        let (result, step, ..) =
            start_with(Kind::Bcm4350, |fake| fake.program.how.refuses = vec![name]);
        assert!(
            matches!(result, Err(Failure::Refused | Failure::Nonsense)),
            "{name}"
        );
        assert_eq!(step, Step::Prepare);
    }
    for name in [
        "txbf", "arpoe", "allmulti", "rxchain", "scan_ver", "wlc_ver", "nmode",
    ] {
        let (result, ..) = start_with(Kind::Bcm4366, |fake| fake.program.how.refuses = vec![name]);
        assert_eq!(result, Ok(()), "{name}");
    }
    let (result, ..) = start_with(Kind::Bcm4356, |fake| {
        fake.program.how.refuses = vec!["clmload"]
    });
    assert_eq!(result, Err(Failure::Refused));
    let mute: [fn(u32, &str) -> bool; 3] = [
        |_, name| name == "cur_etheraddr",
        |number, _| number == 86,
        |_, name| name == "chanspecs",
    ];
    for is_mute in mute {
        let (result, step, ..) = start_with(Kind::Bcm4371, |fake| {
            fake.program.how.is_mute = Some(is_mute)
        });
        assert_eq!((result, step), (Err(Failure::Silent), Step::Prepare));
    }
    let version = Some(2);
    let (result, ..) = start_with(Kind::Bcm4371, |fake| {
        fake.program.how.join_version = version
    });
    assert_eq!(result, Err(Failure::Model(2)));
}

#[test]
fn answers_that_are_wrong() {
    let names = [
        "cur_etheraddr",
        "chanspecs",
        "rxchain",
        "per_chan_info",
        "scan_ver",
        "wlc_ver",
        "join_ver",
        "mfp",
    ];
    for (seed, name) in (1..).zip(names.into_iter().cycle().take(400)) {
        let said = dice(seed, seed as usize % 40);
        let change = |fake: &mut Fake| {
            fake.program.how.says.insert(name, said);
        };
        let _ = start_with(Kind::Bcm4350, change);
    }
}

#[test]
fn addresses() {
    let spare = Kind::Bcm4350.board().spare;
    for mac in [
        [0; 6],
        [0, 0x90, 0x4C, 0xC5, 0x12, 0x38],
        [0xFF; 6],
        [1, 2, 3, 4, 5, 6],
    ] {
        let (result, _, chip, fake) = start_with(Kind::Bcm4350, |fake| fake.program.how.mac = mac);
        assert_eq!(
            (result, chip.mac(), fake.borrow().program.how.mac),
            (Ok(()), spare, spare)
        );
    }
    let fake = Rc::new(RefCell::new(Fake::new(Kind::Bcm4350)));
    fake.borrow_mut().program.how.mac = [0; 6];
    let files = fake.borrow().files.clone();
    let board = Board {
        spare: [0; 6],
        ..Kind::Bcm4350.board()
    };
    let mut chip = Chip::new(InSlot(fake), board).unwrap();
    assert_eq!(chip.start(&files), Err(Failure::Nonsense));
}

/// Whenever it is taken out, it is known, and it does not wait forever.
#[test]
fn it_is_unplugged_while_it_starts() {
    for kind in [Kind::Bcm4350, Kind::Bcm4366, Kind::Cyw54591] {
        let mut count = 0;
        loop {
            let (result, ..) = start_with(kind, |fake| fake.goes_after = Some(count));
            match result {
                Ok(()) => break,
                Err(error) => assert_eq!(error, Failure::Bus(Gone), "{kind:?} {count}"),
            }
            count += if count < 500 { 1 } else { 41 };
        }
        assert!(count > 500, "{count}");
    }
}

/// With `WIFI_FIRMWARE`, the folder of linux-firmware.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let read = |name: &str| std::fs::read(format!("{folder}/{name}")).unwrap();
    for kind in Kind::ALL {
        let files: Vec<Vec<u8>> = kind.traits().files.iter().map(|name| read(name)).collect();
        let (result, ..) = start_with(kind, |fake| {
            fake.files = files.clone();
            if files.len() > 1 {
                fake.program.how.limits = Some(files[1].clone());
            }
        });
        assert_eq!(result, Ok(()), "{kind:?}");
    }
    // The others.
    let others = [
        (0x4350, 4, "brcm/brcmfmac4350c2-pcie.bin"),
        (0x4358, 3, "brcm/brcmfmac4358-pcie.bin"),
        (43570, 2, "cypress/cyfmac43570-pcie.bin"),
    ];
    for (chip, revision, name) in others {
        let limits = (chip == 43570).then(|| read("cypress/cyfmac43570-pcie.clm_blob"));
        let (result, _, mut chip, _) = start_with(Kind::Bcm4350, |fake| {
            fake.set_chip(chip, revision);
            fake.files = vec![read(name)];
            fake.files.extend(limits.clone());
            fake.program.how.limits = limits;
        });
        assert_eq!(result, Ok(()), "{name}");
        assert_eq!(chip.identify().unwrap().1[0], name);
    }
}
