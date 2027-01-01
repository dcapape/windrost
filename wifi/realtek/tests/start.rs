//! Turning the chip on: its power, its program and what it has written inside.

mod fake;

use fake::board::Board;
use fake::{Fake, OWN, Reach, Wire, file, file_of, off, started, whole_fuse};
use wifi_realtek::pci::Pci;
use wifi_realtek::usb::Usb;
use wifi_realtek::{Failure, Model, Step, pci, usb};

fn starts_by<L: Reach>() {
    for &model in L::MODELS {
        let (chip, fake) = started::<L>(model);
        let fake = fake.borrow();
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        // Once to know what it is, and another one to use it.
        assert_eq!(fake.times_on, 2);
        for (own, (place, part)) in fake.parts.iter().zip(file_of(model).1) {
            // The last word is filled up with nothing.
            let (is_same, more) = (own.1.starts_with(&part), &own.1[part.len()..]);
            assert!(own.0 == place && is_same, "its program is not the same");
            assert!(more.len() < 4 && more.iter().all(|&one| one == 0));
        }
        assert_eq!(fake.parts.len(), file_of(model).1.len());
        assert!(fake.is_working());
        let mac: Vec<u8> = (0x610..0x616).map(|at| fake.byte(at)).collect();
        assert_eq!(mac, OWN);
        assert_eq!(fake.channels.last(), Some(&1));
        // The long orders, each one with its number.
        let numbers: Vec<_> = fake
            .long_orders
            .iter()
            .map(|one| (one[2], one[6]))
            .collect();
        let has_long = !fake.is_small();
        let expected = [(0x0D, 0), (0x11, 1)];
        assert_eq!(numbers, expected[..if has_long { 2 } else { 0 }]);
        let bands = if model == Model::Rtl8723d { 1 } else { 2 };
        assert_eq!(chip.abilities().len(), bands);
    }
}

#[test]
fn starts() {
    starts_by::<Usb<Wire>>();
    starts_by::<Pci<Board>>();
}

#[test]
fn starts_with_any_outputs() {
    for &model in Usb::<Wire>::MODELS {
        for outputs in usb::OUTPUTS {
            for packet in [64, 512, 1024] {
                let (mut chip, fake) = off::<Usb<Wire>>(model);
                (fake.borrow_mut().outputs, fake.borrow_mut().packet) = (outputs, packet);
                chip.start(&file_of(model).0).unwrap();
                let size = fake.borrow().byte(0x290) >> 4;
                assert_eq!(
                    size,
                    [2, 1, 0][packet.ilog2() as usize / 4 + packet / 1024 - 1]
                );
            }
        }
    }
}

fn failures_by<L: Reach>() {
    for &model in L::MODELS {
        // Once it is tried again, and always it is not.
        let (mut chip, fake) = off::<L>(model);
        fake.borrow_mut().is_wrong = 1;
        chip.start(&file_of(model).0).unwrap();
        fake.borrow_mut().is_wrong = u32::MAX;
        assert_eq!(chip.start(&file_of(model).0), Err(Failure::Refused));
        assert_eq!(chip.step(), Step::Code);

        if matches!(model, Model::Rtl8821a | Model::Rtl8723d) {
            // It does not say on which one it is.
            continue;
        }
        // A board that is not known is not touched.
        let (mut chip, fake) = off::<L>(model);
        let mut whole = whole_fuse(model);
        whole[0xCA] = 9;
        fake.borrow_mut().write_inside(&whole);
        assert_eq!(chip.start(&file_of(model).0), Err(Failure::Model(9)));
        assert_eq!(fake.borrow().times_on, 1);
    }
}

#[test]
fn failures() {
    failures_by::<Usb<Wire>>();
    failures_by::<Pci<Board>>();
}

#[test]
fn bad_files() {
    let (file, _) = file();
    let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8821c);
    let mut longer = file.clone();
    longer.push(0);
    let mut huge = file.clone();
    huge[0x24..0x28].fill(0xFF);
    for one in [
        &file[..0],
        &file[..63],
        &file[..file.len() - 1],
        &longer,
        &huge,
    ] {
        assert_eq!(chip.start(one), Err(Failure::File));
    }
    assert_eq!(fake.borrow().times_on, 0);
}

#[test]
fn turns_off_and_on() {
    turns_off_and_on_by::<Usb<Wire>>();
    turns_off_and_on_by::<Pci<Board>>();
}

fn turns_off_and_on_by<L: Reach>() {
    for &model in L::MODELS {
        let (mut chip, fake) = started::<L>(model);
        chip.stop();
        assert!(!fake.borrow().is_on);
        chip.start(&file_of(model).0).unwrap();
        // What it had written is already known.
        assert_eq!(fake.borrow().times_on, 3);
        // And if somebody else left it on, it is turned off first.
        chip.start(&file_of(model).0).unwrap();
        assert_eq!(fake.borrow().times_on, 4);
    }
}

#[test]
fn one_without_address() {
    let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8821c);
    let mut whole = fake::whole_fuse(Model::Rtl8821c);
    whole[0x107..0x10D].fill(0xFF);
    fake.borrow_mut().fuse = fake::write_fuse(&whole);
    chip.start(&file().0).unwrap();
    assert_eq!(chip.mac(), [0x42, 1, 2, 3, 4, 5]);
    // And it is still the same one if it is started again.
    chip.start(&file().0).unwrap();
    assert_eq!(chip.mac(), [0x42, 1, 2, 3, 4, 5]);
}

/// In a port of USB 3 it goes away and comes back faster; in one of USB 2 it comes back the same.
#[test]
fn it_goes_faster_when_it_can() {
    const PADS: u16 = 0xC4;
    let speed = |can: bool, has_tried: bool, is_fast: bool| {
        let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8822b);
        {
            let mut fake = fake.borrow_mut();
            let mut whole = fake::whole_fuse(Model::Rtl8822b);
            whole[6] = if can { 0x80 } else { 0 };
            fake.fuse = fake::write_fuse(&whole);
            fake.set(PADS, 1 << 20 | if has_tried { 2 << 18 } else { 0 });
            fake.set(0xFC, if is_fast { 0x20 << 24 } else { 0 });
        }
        chip.start(&file().0).unwrap();
        fake.borrow().register(PADS) >> 16 & 0xF
    };
    assert_eq!(speed(true, false, false), 0b1011);
    assert_eq!(speed(false, false, false), 0);
    assert_eq!(speed(true, true, false), 0b1000);
    assert_eq!(speed(true, false, true), 0);
}

#[test]
fn a_bad_cable() {
    let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8822b);
    fake.borrow_mut().stalls = 4;
    chip.start(&file().0).unwrap();
    fake.borrow_mut().stalls = u32::MAX;
    assert_eq!(chip.start(&file().0), Err(Failure::Bus(fake::Stall)));
}

#[test]
fn nobody_there() {
    let mut fake = Fake::new(Model::Rtl8821c);
    fake.set(0xF0, 0);
    let fake = std::rc::Rc::new(std::cell::RefCell::new(fake));
    let mut chip = wifi_realtek::Chip::new(Usb::new(Wire(fake)), Model::Rtl8821c, fake::SPARE);
    assert_eq!(chip.start(&file().0), Err(Failure::Silent));
}

/// The RTL8822C measures itself when it is turned on, and is told what was measured when it was made.
#[test]
fn the_newest_measures_itself() {
    let (_, fake) = started::<Pci<Board>>(Model::Rtl8822c);
    let fake = fake.borrow();
    for (radio, own) in fake::newest::SAYS.into_iter().enumerate() {
        for (told, says) in fake.told(radio).into_iter().zip(own) {
            let left = says + (told as i32 - 0x80) * 5 / 12;
            assert!(left.abs() < 5, "{radio} {says} {told:#x}");
        }
        // Nothing is left of what was only to measure.
        assert_eq!(fake.register([0x1868, 0x4168][radio]), 0);
    }
    assert_eq!(fake.byte(0x1D70) & 0x7F, 0x20);
    assert_eq!(fake.register(0x1040) >> 10 & 0x3FFF, 0x20 << 7 | 0x20);
    let inside = |radio: usize, at: u8| fake.radios[radio][&at];
    assert_eq!([0, 1].map(|one| inside(one, 0x43) >> 16), [0b1010, 0b0110]);
    assert_eq!([0, 1].map(|one| inside(one, 0x60) >> 12), [0x64, 0x75]);
    // Nobody has said how one with a single radio is measured.
    let (mut chip, fake) = off::<Pci<Board>>(Model::Rtl8822c);
    fake.borrow_mut().set(0xF0, 3 << 12 | 1);
    assert_eq!(chip.start(&file().0), Err(Failure::Model(3)));
}

#[test]
fn known_ones() {
    assert_eq!(usb::find(0x0BDA, 0xC811), Some(Model::Rtl8821c));
    assert_eq!(usb::find(0x0BDA, 0xB82C), Some(Model::Rtl8822b));
    assert_eq!(usb::find(0x0BDA, 0x8153), None);
    assert_eq!(pci::find(0x10EC, 0xC821), Some(Model::Rtl8821c));
    assert_eq!(pci::find(0x10EC, 0xB822), Some(Model::Rtl8822b));
    assert_eq!(pci::find(0x10EC, 0xC822), Some(Model::Rtl8822c));
    assert_eq!(pci::find(0x10EC, 0xC82F), Some(Model::Rtl8822c));
    assert_eq!(usb::find(0x0BDA, 0xC812), Some(Model::Rtl8822c));
    assert_eq!(pci::find(0x10EC, 0x8852), None);
    assert_eq!(usb::find(0x0BDA, 0x8812), Some(Model::Rtl8812a));
    assert_eq!(usb::find(0x0BDA, 0xD723), Some(Model::Rtl8723d));
    assert_eq!(usb::find(0x7392, 0xD611), Some(Model::Rtl8723d));
    assert_eq!(pci::find(0x10EC, 0xD723), Some(Model::Rtl8723d));
    assert_eq!(usb::find(0x2357, 0x0120), Some(Model::Rtl8821a));
    assert_eq!(usb::find(0x0B05, 0x1817), Some(Model::Rtl8814a));
    assert_eq!(pci::find(0x10EC, 0x8813), Some(Model::Rtl8814a));
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn the_real_files() {
    let Some(folder) = std::env::var_os("WIFI_FIRMWARE") else {
        return;
    };
    for &model in Usb::<Wire>::MODELS {
        let path = std::path::Path::new(&folder).join(model.firmware());
        let file = std::fs::read(&path).unwrap_or_else(|_| panic!("{path:?} is missing"));
        let (mut chip, fake) = off::<Usb<Wire>>(model);
        chip.start(&file).unwrap();
        let fake = fake.borrow();
        let all: usize = fake.parts.iter().map(|(_, part)| part.len()).sum();
        let header = if fake.is_small() { 32 } else { 64 };
        assert_eq!(all + header, file.len());
    }
}

/// Which page goes after each one: those of the queues in a row, and those of the chip in a circle.
#[test]
fn the_older_ones_join_their_memory() {
    for (model, boundary) in [(Model::Rtl8812a, 247_u8), (Model::Rtl8821a, 248)] {
        for (outputs, shares) in [
            (2, [0, 0]),
            (3, [1, 0]),
            (4, if boundary == 248 { [1, 4] } else { [1, 0] }),
        ] {
            let (mut chip, fake) = off::<Usb<Wire>>(model);
            fake.borrow_mut().outputs = outputs;
            chip.start(&file_of(model).0).unwrap();
            let fake = fake.borrow();
            let next = |page: u8| fake.older.next[&page];
            assert!((0..boundary - 1).all(|page| next(page) == page + 1));
            assert_eq!([next(boundary - 1), next(255)], [255, boundary]);
            assert!((boundary..255).all(|page| next(page) == page + 1));
            // All of them but one are shared out.
            let high = if boundary == 248 { 8 } else { 16 };
            let [low, extra] = [shares[0] * high, shares[1]];
            let common = u32::from(boundary) - high - low - extra - 1;
            let all = 1 << 31 | common << 16 | low << 8 | high;
            assert_eq!(
                (fake.register(0x200), fake.register(0x214)),
                (all, extra << 16)
            );
            assert_eq!(
                [0x424, 0x425, 0x45D, 0x114, 0x209].map(|at| fake.byte(at)),
                [boundary; 5]
            );
        }
    }
}

#[test]
fn bad_files_of_the_older_ones() {
    for model in [Model::Rtl8812a, Model::Rtl8821a, Model::Rtl8723d] {
        let (file, _) = file_of(model);
        let (mut chip, fake) = off::<Usb<Wire>>(model);
        let longer = [&file[..], &[0]].concat();
        let mut other = file.clone();
        other[1] ^= 0x40;
        let mut huge = vec![0; 32 + 0x8001];
        huge[..32].copy_from_slice(&file[..32]);
        huge[0x0C..0x0E].copy_from_slice(&0x8001_u16.to_le_bytes());
        let (shortest, short) = (&file[..31], &file[..file.len() - 1]);
        let of_others = fake::file().0;
        for one in [
            shortest,
            short,
            &longer,
            &other,
            &huge,
            &file[..32],
            &of_others,
        ] {
            assert_eq!(chip.start(one), Err(Failure::File));
        }
        assert_eq!(fake.borrow().times_on, 0);
    }
}

/// Some RTL8812A have a single antenna, or less width.
#[test]
fn the_older_ones_with_less() {
    // Where it is written, what, and how many antennas and what it says of 802.11ac that gives.
    for (antennas, kind, is_one, has_fastest) in [
        (0xFF, 0xFF, false, true),
        (1 << 5, 0xFF, true, true),
        (2 << 5, 2 << 2, false, false),
    ] {
        let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8812a);
        fake.borrow_mut().fuse[1019] = antennas;
        fake.borrow_mut().fuse[1021] = kind;
        chip.start(&file_of(Model::Rtl8812a).0).unwrap();
        let (_, five) = chip.abilities().pop().unwrap();
        let find = |kind| wifi::element::find(&five, kind).map(|one| one.body.to_vec());
        assert_eq!(find(191).is_some(), has_fastest);
        // The speeds of the second stream.
        assert_eq!(find(45).unwrap()[4], if is_one { 0 } else { 0xFF });
        assert_eq!(fake.borrow().byte(0x808), if is_one { 0x11 } else { 0x33 });
    }
}

/// It goes away and comes back faster, in a port that can and if it says so.
#[test]
fn an_older_one_goes_faster_when_it_can() {
    let speed = |model, place: (usize, u8), can: bool, has_tried: bool, packet: usize| {
        let (mut chip, fake) = off::<Usb<Wire>>(model);
        {
            let mut fake = fake.borrow_mut();
            let mut whole = whole_fuse(model);
            let (at, bit) = place;
            whole[at] = if can { bit } else { 0 };
            fake.write_inside(&whole);
            fake.packet = packet;
            fake.set(0x74, if has_tried { 8 } else { 0 });
        }
        chip.start(&file_of(model).0).unwrap();
        fake.borrow().byte(0x74)
    };
    for (model, place) in [(Model::Rtl8812a, (8, 2)), (Model::Rtl8814a, (0x0E, 0x10))] {
        let speed = |can, has_tried, packet| speed(model, place, can, has_tried, packet);
        assert_eq!(speed(true, false, 512), 8);
        assert_eq!(speed(false, false, 512), 0);
        assert_eq!(speed(true, true, 512), 8);
        assert_eq!(speed(true, false, 1024), 0);
    }
}

/// Four radios that are set up, the pins of its board, and how its memory is shared out.
#[test]
fn the_one_with_four_radios() {
    fn check<L: Reach>(outputs: usize, said: u8, board: u8, queues: u16) {
        let (mut chip, fake) = off::<L>(Model::Rtl8814a);
        let mut whole = whole_fuse(Model::Rtl8814a);
        // It is not said, or it is; and each radio is scaled in its own way.
        (whole[0xCA], whole[0xC6]) = (said, 0b11_10_01_00);
        fake.borrow_mut().write_inside(&whole);
        fake.borrow_mut().outputs = outputs;
        chip.start(&file().0).unwrap();
        let fake = fake.borrow();
        let pins = if board == 0 { 0xC0 } else { 0xF0 };
        assert_eq!(fake.byte(0x42) & 0xF0, pins);
        for (at, scale) in [
            (0xC1C, 0x200),
            (0xE1C, 0x16A),
            (0x181C, 0x101),
            (0x1A1C, 0x0B6),
        ] {
            assert_eq!(fake.register(at) >> 21, scale);
        }
        assert!(fake.radios.iter().all(|one| one.len() > 9));
        assert!(
            [0x1F, 0x20, 0x21, 0x76]
                .iter()
                .all(|&at| fake.byte(at) == 7)
        );
        assert_eq!(fake.half(0x10C) & 0xFFF0, queues);
        let shares = [0x230, 0x234, 0x238, 0x23C].map(|at| fake.half(at));
        assert_eq!((shares, fake.half(0x240)), ([32; 4], 1986 - 128));
        assert_eq!(fake.half(0x204) & 0xFFF, 1986);
        // All of them send each speed, with the same.
        let power = |radio, speed| fake.four.powers[&(radio, speed)];
        for speed in 0..0x1C {
            assert!((1..4).all(|radio| power(radio, speed) == power(0, speed)));
        }
        assert!((1..0x3F).contains(&power(0, 0)));
    }
    // High, high, low, low, normal and high; and with two, high twice, normal twice, high twice.
    const USUAL: u16 = 0b11_11_01_01_10_11 << 4;
    const WITH_TWO: u16 = 0b11_11_10_10_11_11 << 4;
    check::<Pci<Board>>(1, 0xFF, 0, USUAL);
    check::<Pci<Board>>(1, 1, 1, USUAL);
    check::<Usb<Wire>>(2, 0xFF, 1, WITH_TWO);
    check::<Usb<Wire>>(3, 0, 0, USUAL);
    check::<Usb<Wire>>(4, 0xFF, 1, USUAL);
}

/// The first ones that were made need more each time that they change of channel.
#[test]
fn the_first_ones_with_four_radios() {
    let (mut chip, fake) = off::<Usb<Wire>>(Model::Rtl8814a);
    fake.borrow_mut().set(0xF0, 1 << 27 | 1);
    // It is never still, and it goes on all the same.
    chip.start(&file().0).unwrap();
    let fake = fake.borrow();
    assert_eq!(fake.register(0xC60), 0x0780_8003);
    assert_eq!(fake.register(0x1A14), 0x0100_0000);
    assert_eq!((fake.byte(0x522), fake.byte(0x765) & 0b110), (0, 0));
    assert_eq!(fake.byte(0x808 + 3) >> 4 & 0b11, 0b11);
}

/// The RTL8723D shares its memory out in the same way whatever it has, and joins it itself.
#[test]
fn the_single_one_is_prepared() {
    fn check<L: Reach>() {
        let (mut chip, fake) = off::<L>(Model::Rtl8723d);
        let mut whole = whole_fuse(Model::Rtl8723d);
        whole[0xB9] = 0xFF;
        whole[0x10..0x1C].fill(0xFF);
        whole[0xC3] = 1 << 6;
        fake.borrow_mut().write_inside(&whole);
        chip.start(&file_of(Model::Rtl8723d).0).unwrap();
        let fake = fake.borrow();
        assert_eq!(fake.register(0x214), 2);
        assert_eq!(fake.register(0x200), 1 << 31 | 231 << 16 | 2 << 8 | 12);
        assert_eq!(
            [0x424, 0x425, 0x45D, 0x114, 0x209].map(|at| fake.byte(at)),
            [248; 5]
        );
        assert_eq!(fake.half(0x116), 16384 - 128 - 1);
        assert_eq!(fake.older.next.len(), 1);
        // What is not written has its usual numbers.
        assert_eq!(fake.register(0x2C) & 0xFF_F000, (0x20 | 0x20 << 6) << 12);
        let power = fake.byte(0xE09);
        assert!((1..0x3F).contains(&power), "{power:#x}");
        // The second way out, without sharing it.
        assert_eq!(fake.half(0x948), 0x280);
        assert_eq!(fake.byte(0xC50), 0x20);
    }
    check::<Usb<Wire>>();
    check::<Pci<Board>>();
}
