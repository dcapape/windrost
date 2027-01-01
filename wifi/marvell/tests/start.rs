//! The cards of PCI Express: knowing which one it is, bringing it its program and starting it.

mod fake;

use fake::board::{Fake, made, started, started_with};
use fake::program::OWN;
use fake::{dice, made_up};
use wifi::{Band, Channel};
use wifi_marvell::pci::{self, Model};
use wifi_marvell::{Failure, Gone, Step};

const BOTH: [Model; 2] = [Model::W8897, Model::W8997];

fn start_with(model: Model, change: impl FnOnce(&mut Fake)) -> (Result<(), Failure<Gone>>, Step) {
    let (mut chip, fake) = made(model);
    change(&mut fake.borrow_mut());
    if let Err(error) = chip.identify() {
        return (Err(error), chip.step());
    }
    let files = fake.borrow().files.clone();
    (chip.start(&files), chip.step())
}

#[test]
fn which_ones_are_known() {
    assert_eq!(pci::find(0x11AB, 0x2B38), Some(Model::W8897));
    assert_eq!(pci::find(0x11AB, 0x2B42), Some(Model::W8997));
    assert_eq!(pci::find(0x1B4B, 0x2B42), Some(Model::W8997));
    // The program of the first one is not anywhere.
    for (vendor, product) in [(0x11AB, 0x2B30), (0x1B4B, 0x2B38), (0x14E4, 0x2B42)] {
        assert_eq!(pci::find(vendor, product), None);
    }
}

#[test]
fn both_start() {
    for model in BOTH {
        let (chip, fake) = started(model);
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        assert_eq!(fake.borrow().received, fake.borrow().files[0]);
        assert_eq!(fake.borrow().resets, 0);
        assert_eq!(chip.abilities().len(), 2);
        assert_eq!(chip.skills().has_proof, model == Model::W8997);
        assert!(chip.skills().protects);
    }
}

#[test]
fn which_file_it_needs() {
    let names = |model, change: &dyn Fn(&mut Fake)| {
        let (mut chip, fake) = made(model);
        change(&mut fake.borrow_mut());
        chip.identify().map(|(_, files)| files)
    };
    let serial = "mrvl/pcieuart8997_combo_v4.bin";
    let usb = "mrvl/pcieusb8997_combo_v4.bin";
    assert_eq!(names(Model::W8997, &|_| {}), Ok(vec![usb]));
    let by_serial = |fake: &mut Fake| fake.is_by_serial = true;
    assert_eq!(names(Model::W8997, &by_serial), Ok(vec![serial]));
    // Once its program works, it is no longer known.
    assert_eq!(names(Model::W8997, &Fake::is_awake), Ok(vec![serial, usb]));
    let file = Ok(vec!["mrvl/pcie8897_uapsta.bin"]);
    assert_eq!(names(Model::W8897, &|_| {}), file);
    assert_eq!(names(Model::W8897, &|fake| fake.revision = 0x1300), file);
    let first = |fake: &mut Fake| fake.revision = 0x1100;
    let result = names(Model::W8897, &first);
    assert_eq!(result, Err(Failure::Model(0x2B38_1100)));
}

/// It was already working, and if that does not go well it is reset and then it is known which file it needs.
#[test]
fn one_that_already_works() {
    for model in BOTH {
        let (chip, fake) = started_with(model, |fake| {
            fake.is_awake();
            let own = fake.files[0].clone();
            fake.files = if model == Model::W8997 {
                vec![made_up(false, false), own]
            } else {
                vec![own]
            };
        });
        assert!(fake.borrow().received.is_empty());
        assert_eq!((chip.step(), fake.borrow().resets), (Step::Ready, 0));
    }
    for is_by_serial in [false, true] {
        let (mut chip, fake) = made(Model::W8997);
        fake.borrow_mut().is_awake();
        fake.borrow_mut().is_by_serial = is_by_serial;
        fake.borrow_mut().program.how.is_mute = vec![0xA9];
        assert_eq!(chip.identify().unwrap().1.len(), 2);
        let files = [made_up(false, false), made_up(true, true)];
        // It never answers, not even when it is reset.
        assert_eq!(chip.start(&files), Err(Failure::Silent));
        assert_eq!(fake.borrow().resets, 2);
        fake.borrow_mut().program.how.is_mute.clear();
        assert_eq!(chip.identify().unwrap().1.len(), 1);
        let own = &files[usize::from(!is_by_serial)];
        assert_eq!(chip.start(std::slice::from_ref(own)), Ok(()));
        assert_eq!(fake.borrow().received, *own);
    }
}

#[test]
fn the_other_part_is_already_there() {
    // Another one brings the program of both.
    let (_, fake) = started_with(Model::W8997, |fake| {
        fake.is_shared = true;
        fake.is_awake_at(5000);
    });
    assert!(fake.borrow().received.is_empty());
    // After a reset its Bluetooth goes on, and only the part of the wifi is brought.
    for (model, is_whole) in [(Model::W8997, false), (Model::W8897, true)] {
        let (mut chip, fake) = started(model);
        fake.borrow_mut().keeps_bluetooth = true;
        let files = fake.borrow().files.clone();
        assert_eq!(chip.start(&files), Ok(()));
        let fake = fake.borrow();
        assert_eq!(fake.resets, 1);
        assert!(files[0].ends_with(&fake.received));
        assert_eq!(fake.received.len() == files[0].len(), is_whole);
        // Neither the header, nor that of Bluetooth with its two blocks, nor its end.
        let before = [28, 16, 16 + 2048, 16 + 492, 16].iter().sum::<usize>();
        assert_eq!(
            files[0].len() - fake.received.len(),
            if is_whole { 0 } else { before }
        );
    }
}

#[test]
fn it_is_stopped_and_started() {
    for can_reset in [true, false] {
        let (mut chip, fake) = started_with(Model::W8897, |fake| fake.set_can_reset(can_reset));
        chip.stop();
        {
            let fake = fake.borrow();
            assert_eq!((fake.program.stops, fake.is_there), (1, false));
        }
        let files = fake.borrow().files.clone();
        fake.borrow_mut().program.orders.clear();
        assert_eq!(chip.start(&files), Ok(()));
        assert_eq!(fake.borrow().resets, u32::from(can_reset));
        chip.stop();
        chip.stop();
    }
}

#[test]
fn it_does_not_start() {
    let damaged = |count| start_with(Model::W8897, move |fake| fake.damages = count);
    assert_eq!(damaged(2), (Ok(()), Step::Ready));
    // Three tries, with three times each.
    assert_eq!(damaged(3), (Ok(()), Step::Ready));
    assert_eq!(damaged(100), (Err(Failure::Refused), Step::Program));
    let result = start_with(Model::W8897, |fake| fake.never_starts = true);
    assert_eq!(result, (Err(Failure::Silent), Step::Program));
    let result = start_with(Model::W8897, Fake::is_stuck);
    assert_eq!(result, (Err(Failure::Silent), Step::Program));
    let result = start_with(Model::W8897, |fake| fake.set_wanted(4000));
    assert_eq!(result.1, Step::Ready);

    let refuses = |number| {
        start_with(Model::W8897, move |fake| {
            fake.program.how.refuses = vec![number]
        })
    };
    for number in [0xFA, 0xA9, 0x03, 0xD9, 0x28] {
        assert_eq!(refuses(number), (Err(Failure::Refused), Step::Prepare));
    }
    // It can do without these.
    for number in [0xE4, 0x242, 0xDF, 0x16, 0xCD] {
        assert_eq!(refuses(number), (Ok(()), Step::Ready));
    }
    let result = start_with(Model::W8897, |fake| fake.program.how.mac = [0; 6]);
    assert_eq!(result, (Err(Failure::Nonsense), Step::Prepare));
    let result = start_with(Model::W8897, |fake| fake.program.how.accepts = 100);
    assert_eq!(result, (Err(Failure::Nonsense), Step::Prepare));
}

#[test]
fn files_that_are_wrong() {
    let good = made_up(true, true);
    for file in [&good[..good.len() - 1], &good[16..], &dice(5, 9000), &[]] {
        let file = file.to_vec();
        let result = start_with(Model::W8997, |fake| fake.files = vec![file]);
        assert_eq!(result, (Err(Failure::File), Step::Program));
    }
    for count in [0, 3] {
        let files = vec![good.clone(); count];
        let result = start_with(Model::W8997, |fake| fake.files = files);
        assert_eq!(result.0, Err(Failure::File));
    }
}

#[test]
fn it_is_taken_out() {
    let mut count = 0;
    loop {
        let (result, _) = start_with(Model::W8997, |fake| fake.goes_after = Some(count));
        if result == Ok(()) {
            break;
        }
        assert_eq!(result, Err(Failure::Bus(Gone)), "{count}");
        count += 7;
    }
    assert!(count > 100, "{count}");
}

#[test]
fn channels() {
    // What the board says, except those that it does not allow, and the usual ones if it says nothing.
    let count = |list: Option<Vec<[u8; 2]>>| {
        let (chip, _) = started_with(Model::W8897, |fake| fake.program.how.channels = list);
        chip.abilities().len()
    };
    assert_eq!(count(Some(vec![[1, 0], [6, 0]])), 1);
    assert_eq!(count(Some(vec![[1, 0], [36, 0x80]])), 1);
    assert_eq!(count(Some(vec![[1, 0], [0, 0]])), 2);
    assert_eq!(count(None), 2);
    let five = Channel {
        band: Band::Five,
        number: 36,
    };
    assert!(!five.is_free());
}

/// With `WIFI_FIRMWARE`, the folder of linux-firmware.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for (model, is_by_serial) in [(BOTH[0], false), (BOTH[1], false), (BOTH[1], true)] {
        let (mut chip, fake) = made(model);
        fake.borrow_mut().is_by_serial = is_by_serial;
        let name = chip.identify().unwrap().1[0];
        let file = std::fs::read(format!("{folder}/{name}")).unwrap();
        assert_eq!(chip.start(std::slice::from_ref(&file)), Ok(()), "{name}");
        assert!(fake.borrow().received == file, "{name}");
        // The part of the wifi alone is the same as in the file that only has that.
        fake.borrow_mut().keeps_bluetooth = true;
        assert_eq!(chip.start(std::slice::from_ref(&file)), Ok(()), "{name}");
        if (model, is_by_serial) == (Model::W8997, false)
            // windrost does not bring that one.
            && let Ok(alone) = std::fs::read(format!("{folder}/mrvl/pcie8997_wlan_v4.bin"))
        {
            assert!(fake.borrow().received == alone);
        }
    }
}
