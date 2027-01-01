//! What is done with the card before it can be used.

mod fake;

use fake::{Asked, Fake, OWN, Stall, Wire, code, patch, started, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi::Band;
use wifi_mediatek::usb::{Usb, is_one};
use wifi_mediatek::{Chip, Failure};

#[test]
fn known_ones() {
    assert!(is_one(0x0E8D, 0x7961) && is_one(0x0846, 0x9060));
    assert!(is_one(0x0E8D, 0x7902));
    // Only its Bluetooth goes through USB.
    assert!(!is_one(0x0E8D, 0x7922));
}

#[test]
fn the_firmware_goes_whole() {
    let (chip, fake) = started();
    let fake = fake.borrow();
    let all = [patch().1, code().1].concat();
    assert!(fake.sections == all, "the sections are not the same");
    assert_eq!(fake.start, Some((1, 0x91_5000)));
    assert_eq!((fake.resets, chip.refusals(), chip.mac()), (0, 0, OWN));
    let abilities = chip.abilities();
    let bands: Vec<Band> = abilities.iter().map(|one| one.0).collect();
    assert_eq!(bands, [Band::Two, Band::Five]);
    // Two antennas, with the good correction of errors.
    let expected = [&[45, 26, 0x2D, 0, 0x17, 0xFF, 0xFF][..], &[0; 10], &[1]].concat();
    assert_eq!(abilities[0].1[..18], expected);
    assert_eq!(abilities[0].1.len(), 28);
}

#[test]
fn the_registers_are_left_as_they_should() {
    let (_, fake) = started();
    let fake = fake.borrow();
    let all = [
        (0x7401_1890, 0),
        (0x7400_0018, 0x00F5_0000),
        (0x7400_000C, 50_000 << 8),
        (0x7400_0008, 0),
        (0x7C02_4208, 0x1020_0205),
        (0x7C02_4600, 0x0080_5604),
        (0x7C02_4644, 0x02C0_0004),
        (0x7C02_6010, 0xFFE0_0000),
        (0x7C02_601C, 1),
        (0x7C02_6030, 0x0FFF_0003),
        (0x7C02_6034, 0),
        (0x7C02_605C, 0),
        (0x7C02_6068, 0x5555_5444),
        (0x7C02_6070, 0x7654_0132),
        (0x7C02_7030, 1 << 6),
        (0x5400_0120, 2),
        (0x820C_D000, 1 << 15 | 1 << 19),
        (0x820C_D004, 1536 << 3),
        (0x820E_9008, 3 << 24),
        (0x820F_9008, 3 << 24),
        (0x820E_7000, 1536 << 3),
        (0x820F_40F4, 0b11 << 17 | 0x3F),
    ];
    for (register, value) in all {
        assert_eq!(fake.register(register), value, "{register:#x}");
    }
}

#[test]
fn what_it_is_told() {
    let (_, fake) = started();
    let fake = fake.borrow();
    let of = |asked: Asked| {
        let own = fake.orders.iter().filter(move |one| one.0 == asked);
        own.map(|one| &one.1[..]).collect::<Vec<_>>()
    };
    assert_eq!(of(Asked::Extended(0x21)), [[0, 1, 0, 0]]);
    assert_eq!(of(Asked::Extended(0x46)), [[1, 0, 0, 0]]);
    assert_eq!(of(Asked::Common(0xCA, false))[0].len(), 328);
    assert_eq!(&of(Asked::Common(0xCA, false))[0][8..21], b"KeepFullPwr 1");
    let filter = of(Asked::Common(0x0A, false))[0];
    assert_eq!((filter.len(), word(filter, 8)), (68, 1 << 31));

    // Where it may speak first, and where it only listens.
    let channels = of(Asked::Common(0x0F, false))[0];
    assert_eq!(channels[..12], *b"00\0\0\x00\x03\x03\x00\x0D\x19\x00\x00");
    assert_eq!(channels.len(), 12 + 38 * 8);
    let flags = |number: u8| {
        let all = channels[12..].chunks_exact(8);
        let own = all.clone().find(|one| one[0] == number).unwrap();
        word(own, 4)
    };
    let expected = [
        (1, 0),
        (11, 0),
        (12, 2),
        (36, 2),
        (52, 10),
        (144, 10),
        (149, 2),
    ];
    for (number, value) in expected {
        assert_eq!(flags(number), value, "{number}");
    }

    // The power of every channel, and only the last one says that it is.
    let power = of(Asked::Common(0x5D, false));
    let counts: Vec<_> = power.iter().map(|one| (one[5], one[4], one[6])).collect();
    let five = [(2, 8, 0); 5];
    assert_eq!(counts[..2], [(1, 8, 0), (1, 6, 0)]);
    assert_eq!((&counts[2..7], &counts[7..]), (&five[..], &[(2, 8, 1)][..]));
    for one in &power {
        assert_eq!(one.len(), 44 + usize::from(one[4]) * 162);
    }
    assert_eq!(power[0][44..50], [1, 40, 40, 40, 40, 40]);
    assert_eq!(power[2][44..50], [36, 127, 127, 127, 127, 40]);
    // After each one it is waited until it has been read.
    assert_eq!(of(Asked::Common(0xC0, true)).len(), power.len());
}

#[test]
fn the_other_half_has_put_the_patch() {
    let mut fake = Fake::new();
    fake.is_patched = true;
    let fake = Rc::new(RefCell::new(fake));
    let mut chip = Chip::new(Usb::new(Wire(fake.clone())));
    chip.start(&patch().0, &code().0).unwrap();
    assert!(fake.borrow().sections == code().1);
}

#[test]
fn it_insists() {
    let mut fake = Fake::new();
    (fake.fails_to_start, fake.stalls) = (2, 5);
    let fake = Rc::new(RefCell::new(fake));
    let mut chip = Chip::new(Usb::new(Wire(fake.clone())));
    chip.start(&patch().0, &code().0).unwrap();
    assert_eq!(fake.borrow().resets, 2);
    // One that already works is reset first.
    chip.start(&patch().0, &code().0).unwrap();
    assert_eq!(fake.borrow().resets, 3);
}

#[test]
fn what_cannot_be() {
    let start = |change: &dyn Fn(&mut Fake), patch: &[u8], code: &[u8]| {
        let mut fake = Fake::new();
        change(&mut fake);
        Chip::new(Usb::new(Wire(Rc::new(RefCell::new(fake))))).start(patch, code)
    };
    let ((patch, _), (code, _)) = (patch(), code());
    let set = |fake: &mut Fake| _ = fake.registers.insert(0x7001_0200, 0x7928);
    assert_eq!(start(&set, &patch, &code), Err(Failure::Model(0x7928)));
    let set = |fake: &mut Fake| fake.stalls = 100;
    assert_eq!(start(&set, &patch, &code), Err(Failure::Bus(Stall)));
    let set = |fake: &mut Fake| fake.fails_to_start = 100;
    assert_eq!(start(&set, &patch, &code), Err(Failure::Silent));
    let set = |fake: &mut Fake| fake.mute = Some(Asked::Extended(0x46));
    assert_eq!(start(&set, &patch, &code), Err(Failure::Silent));

    let start = |patch: &[u8], code: &[u8]| start(&|_| {}, patch, code);
    // Wherever it is cut, it is not a firmware.
    for size in (0..patch.len()).step_by(37) {
        assert_eq!(start(&patch[..size], &code), Err(Failure::File), "{size}");
    }
    for size in (0..120).chain([code.len() - 1, code.len() - 36, code.len() - 37]) {
        let result = start(&patch, &code[..size]);
        assert_eq!(result, Err(Failure::File), "{size}");
    }
    let mut odd = code.clone();
    let at = odd.len() - 36 - 40 + 20;
    odd[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(start(&patch, &odd), Err(Failure::File));
}
