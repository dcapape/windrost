//! Turning the chip on: its power, its program and what it has written inside.

mod fake;

use fake::board::Board;
use fake::{Fake, OWN, Reach, Wire, file, off, started, whole_fuse};
use wifi_realtek::pci::Pci;
use wifi_realtek::usb::Usb;
use wifi_realtek::{Failure, Model, Step, pci, usb};

const MODELS: [Model; 2] = [Model::Rtl8821c, Model::Rtl8822b];

fn starts_by<L: Reach>() {
    for model in MODELS {
        let (chip, fake) = started::<L>(model);
        let fake = fake.borrow();
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        // Once to know what it is, and another one to use it.
        assert_eq!(fake.times_on, 2);
        assert!(fake.parts == file().1, "its program is not the same");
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
        assert_eq!(numbers, [(0x0D, 0), (0x11, 1)]);
        assert_eq!(chip.abilities().len(), 2);
    }
}

#[test]
fn starts() {
    starts_by::<Usb<Wire>>();
    starts_by::<Pci<Board>>();
}

#[test]
fn starts_with_any_outputs() {
    for model in MODELS {
        for outputs in usb::OUTPUTS {
            for packet in [64, 512, 1024] {
                let (mut chip, fake) = off::<Usb<Wire>>(model);
                (fake.borrow_mut().outputs, fake.borrow_mut().packet) = (outputs, packet);
                chip.start(&file().0).unwrap();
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
    for model in MODELS {
        // Once it is tried again, and always it is not.
        let (mut chip, fake) = off::<L>(model);
        fake.borrow_mut().is_wrong = 1;
        chip.start(&file().0).unwrap();
        fake.borrow_mut().is_wrong = u32::MAX;
        assert_eq!(chip.start(&file().0), Err(Failure::Refused));
        assert_eq!(chip.step(), Step::Code);

        // A board that is not known is not touched.
        let (mut chip, fake) = off::<L>(model);
        let mut whole = whole_fuse(model);
        whole[0xCA] = 9;
        fake.borrow_mut().write_inside(&whole);
        assert_eq!(chip.start(&file().0), Err(Failure::Model(9)));
        assert_eq!(fake.borrow().times_on, 1);

        // Without an address.
        let mut whole = whole_fuse(model);
        whole[0xD0..].fill(0xFF);
        fake.borrow_mut().write_inside(&whole);
        assert_eq!(chip.start(&file().0), Err(Failure::Nonsense));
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
    for model in MODELS {
        let (mut chip, fake) = started::<Pci<Board>>(model);
        chip.stop();
        assert!(!fake.borrow().is_on);
        chip.start(&file().0).unwrap();
        // What it had written is already known.
        assert_eq!(fake.borrow().times_on, 3);
        // And if somebody else left it on, it is turned off first.
        chip.start(&file().0).unwrap();
        assert_eq!(fake.borrow().times_on, 4);
    }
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
    let mut chip = wifi_realtek::Chip::new(Usb::new(Wire(fake)), Model::Rtl8821c);
    assert_eq!(chip.start(&file().0), Err(Failure::Silent));
}

#[test]
fn known_ones() {
    assert_eq!(usb::find(0x0BDA, 0xC811), Some(Model::Rtl8821c));
    assert_eq!(usb::find(0x0BDA, 0xB82C), Some(Model::Rtl8822b));
    assert_eq!(usb::find(0x0BDA, 0x8153), None);
    assert_eq!(pci::find(0x10EC, 0xC821), Some(Model::Rtl8821c));
    assert_eq!(pci::find(0x10EC, 0xB822), Some(Model::Rtl8822b));
    assert_eq!(pci::find(0x10EC, 0xC822), None);
}

/// With the real files, which are not here: `WIFI_FIRMWARE` says in which folder they are.
#[test]
fn the_real_files() {
    let Some(folder) = std::env::var_os("WIFI_FIRMWARE") else {
        return;
    };
    for model in MODELS {
        let path = std::path::Path::new(&folder).join(model.firmware());
        let file = std::fs::read(&path).unwrap_or_else(|_| panic!("{path:?} is missing"));
        let (mut chip, fake) = off::<Usb<Wire>>(model);
        chip.start(&file).unwrap();
        let fake = fake.borrow();
        let all: usize = fake.parts.iter().map(|(_, part)| part.len()).sum();
        assert_eq!(all + 64, file.len());
    }
}
