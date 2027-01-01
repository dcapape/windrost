//! Turning the chip on: its program, what it has written inside and its registers.

mod fake;

use fake::{OWN, SPARE, off, program, started};
use wifi::Band;
use wifi_mediatek_7601::{Failure, NAME, Step};

#[test]
fn starts() {
    let (mut chip, fake) = started();
    assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
    chip.identify().unwrap();
    let own = fake.borrow();
    // 19936 bytes, 8192 at once.
    assert_eq!((own.times_on, own.pieces), (1, 3));
    assert_eq!((&own.channels[..], own.light), (&[1][..], Some(0)));
    // Each part in its turn, and the last one with each channel.
    let measured = [
        (1, 0),
        (9, 0),
        (6, 1),
        (6, 0),
        (4, 0),
        (5, 0),
        (8, 0),
        (6, 0x1_0001),
    ];
    assert_eq!(own.measured, measured);
    drop(own);

    let abilities = chip.abilities();
    let [(Band::Two, elements)] = &abilities[..] else {
        panic!("{abilities:?}");
    };
    assert_eq!(elements[..2], [45, 26]);
    // Neither 40 MHz nor its short pause, and one antenna.
    assert_eq!(elements[2] & (1 << 1 | 1 << 6), 0);
    assert_eq!(elements[5..8], [0xFF, 0, 0]);

    chip.stop();
    let own = fake.borrow();
    assert_eq!((own.register(0x1004), own.register(0x238)), (0, 0));
    assert_eq!(own.register(0x208) & 0b101, 0);
    drop(own);
    // And again: its program was still there.
    chip.start(&program()).unwrap();
    assert_eq!(fake.borrow().times_on, 1);
    assert!(fake.borrow().can_hear());
}

/// The registers, as OpenBSD leaves them.
#[test]
fn registers() {
    let (_, fake) = started();
    let own = fake.borrow();
    for (at, value) in [
        (0x1004, 0b1100),
        // Who it is, and that nobody else is known.
        (0x1008, 0),
        (0x100C, 0x00FF_0100),
        (0x1800, !0),
        (0x1808, !0),
        (0x1FFC, !0),
        (0xA800, 1),
        (0xABFC, 1),
        (0xAC00, 0),
        (0xB000, 0),
        (0x1648, 0x0083_0083),
        (0x1400, 0x1_7F97),
        (0x1340, 0x583F),
        (0x1344, 0x0110_0020 & !0xFF_FF00 | 0x1000 << 8),
        (0x135C, 0xEDCB_A988),
        (0x1360, 0x2100),
        (0x2A4, 0x1E),
        // How loud, by speeds. What nobody measured is left as it was.
        (0x1314, 0x0302_0100),
        (0x1318, 0x0706_0504),
        (0x1320, 0x0F0E_0D0C),
        (0x1324, 0x1312_1110),
        (0x13D4, 0),
        (0x13DC, 0),
        (0x7010, 0),
        (0x208, 0x75),
        // It is not told to join what it hears.
        (0x238, 1 << 23 | 1 << 22 | 2 << 8 | 128),
        (0x6C, 1 << 2),
    ] {
        assert_eq!(own.register(at), value, "{at:#x}");
    }
    assert!(![0x0B0A_0908, !0].contains(&own.register(0x131C)));
    // How the crystal is corrected, and the parts that are not touched again.
    assert_eq!(own.radio[&(0, 12)], 0x2C);
    assert_eq!(own.radio[&(5, 8)], 0);
    let behind = [0x23, 0x24, 0x81, 0x83].map(|at| own.behind[&(195, at)]);
    assert_eq!(behind, [0x17, 0x06, 0x12, 0x17]);
    assert_eq!(own.behind[&(158, 0x8D)], 0xE0);
}

#[test]
fn what_is_not_right() {
    let file = program();
    let longer = [&file[..], &[0; 4]].concat();
    for file in [&[][..], &file[..file.len() - 4], &file[..32], &longer] {
        let (mut chip, fake) = off();
        let failure = chip.start(file).unwrap_err();
        assert!(matches!(failure, Failure::File), "{failure:?}");
        assert!(fake.borrow().registers.is_empty());
    }

    // Its relatives, and those that nobody knows, are not touched.
    for who in [0x7610_0044, 0x7612_0044, 0x7650_0011, 0x7961_0000] {
        let (mut chip, fake) = off();
        fake.borrow_mut().who = who;
        let failure = chip.start(&file).unwrap_err();
        assert!(matches!(failure, Failure::Model(value) if value == who));
        assert!(fake.borrow().registers.is_empty());
    }
    for who in [0, !0] {
        let (mut chip, fake) = off();
        fake.borrow_mut().who = who;
        assert!(matches!(chip.identify(), Err(Failure::Silent)));
    }

    // Nobody wrote anything inside: it speaks low, with an address of its own.
    for value in [0, 0xFF] {
        let (mut chip, fake) = off();
        fake.borrow_mut().inside = [value; 256];
        chip.start(&file).unwrap();
        let [_, rest @ ..] = SPARE;
        let [first, own @ ..] = chip.mac();
        assert_eq!((first, own), (2, rest));
        assert!(fake.borrow().register(0x13B0) & 0x3F <= 5);
    }
}

#[test]
fn one_that_fails() {
    let file = program();
    // It does what it is told, but it never says it.
    let (mut chip, fake) = off();
    fake.borrow_mut().is_mute = true;
    assert!(matches!(chip.start(&file), Err(Failure::Silent)));
    assert_eq!(chip.step(), Step::Radio);
    // It has been tried from the beginning.
    assert_eq!(fake.borrow().times_on, 3);
    fake.borrow_mut().is_mute = false;
    chip.start(&file).unwrap();

    let (mut chip, fake) = off();
    fake.borrow_mut().is_deaf = true;
    assert!(matches!(chip.start(&file), Err(Failure::Silent)));
    assert_eq!(chip.step(), Step::Radio);

    // Some requests have to be made again.
    let (mut chip, fake) = off();
    fake.borrow_mut().fails = 5;
    chip.start(&file).unwrap();
    fake.borrow_mut().fails = 5;
    chip.stop();
    chip.start(&file).unwrap();

    // It is taken out.
    fake.borrow_mut().is_gone = true;
    assert!(chip.receive().is_err());
    chip.stop();
    assert!(chip.start(&file).is_err());
}

/// The file of `linux-firmware`, if it is at hand.
#[test]
fn real_file() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    let file = std::fs::read(std::path::Path::new(&folder).join(NAME)).unwrap();
    // The made-up chip only wants its own, so it gets as far as being put in whole.
    let (mut chip, fake) = off();
    let start = std::panic::AssertUnwindSafe(|| chip.start(&file));
    assert!(std::panic::catch_unwind(start).is_err());
    // 45316 bytes.
    assert_eq!(fake.borrow().pieces, 6);
}
