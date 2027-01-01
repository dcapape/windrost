//! The adapters of USB: receiving their program, and the networks with them.

mod fake;

use fake::program::{OWN, news};
use fake::stick::{Fake, made, made_up, started};
use fake::world::{NETWORK, OTHER, World, whole_connection};
use fake::{Dice, dice};
use wifi::Mac;
use wifi::security::Method;
use wifi::station::{Action, State};
use wifi::wire::Report;
use wifi_broadcom::{Failure, Step, usb};

const ALL: [(u32, u32); 5] = [(43143, 2), (43236, 3), (43242, 1), (43569, 2), (0x4373, 0)];

fn start_with(kind: (u32, u32), change: impl FnOnce(&mut Fake)) -> (Result<(), Failure<()>>, Step) {
    let (mut stick, fake) = made(kind);
    change(&mut fake.borrow_mut());
    let file = fake.borrow().file.clone();
    (stick.start(&[file]), stick.step())
}

#[test]
fn all_of_them_start() {
    let files = [
        "brcm/brcmfmac43143.bin",
        "brcm/brcmfmac43236b.bin",
        "brcm/brcmfmac43242a.bin",
        "brcm/brcmfmac43569.bin",
        "cypress/brcmfmac4373.bin",
    ];
    for (kind, file) in ALL.into_iter().zip(files) {
        let (mut stick, fake) = made(kind);
        assert_eq!(stick.identify().unwrap().1, [file]);
        let file = fake.borrow().file.clone();
        assert_eq!(stick.start(&[file]), Ok(()));
        assert_eq!((stick.step(), stick.mac()), (Step::Ready, OWN));
        assert_eq!(stick.abilities().len(), if kind.0 == 43143 { 1 } else { 2 });
        // It already has it, and it needs nothing else.
        stick.stop();
        assert!(stick.identify().unwrap().1.is_empty());
        assert_eq!(stick.start(&[]), Ok(()));
    }
}

#[test]
fn it_comes_back_as_another() {
    let (mut stick, fake) = made(ALL[1]);
    fake.borrow_mut().comes_back = true;
    let file = fake.borrow().file.clone();
    assert_eq!(stick.start(&[file]), Err(Failure::Bus(())));
    fake.borrow_mut().plug_in();
    assert_eq!(stick.start(&[]), Ok(()));
    assert!(fake.borrow().is_settled);
}

#[test]
fn which_ones_are_known() {
    for (vendor, product) in [
        (0x0A5C, 0xBD1E),
        (0x0A5C, 0xBD17),
        (0x0A5C, 0x0BDC),
        (0x04B4, 0xBD29),
    ] {
        assert!(usb::is_one(vendor, product));
        assert!(!usb::is_one(product, vendor));
    }
    for kind in [(43236, 2), (43235, 4), (0x4330, 1), (0, 0)] {
        let (result, step) = start_with(kind, |_| {});
        assert_eq!(
            (result, step),
            (Err(Failure::Model(kind.0)), Step::Identify)
        );
    }
}

#[test]
fn files_that_are_wrong() {
    let good = made_up(5000);
    let with = |at: usize, value: u32| {
        let mut file = good.clone();
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        file
    };
    let mut wrong = vec![
        with(0, 0),
        with(4, 4999),
        with(12, 1),
        with(16, 4972),
        with(16, !0),
    ];
    wrong.extend([0, 3, 4, 27, 28, 4000].map(|size| good[..size].to_vec()));
    for file in wrong {
        let (mut stick, _) = made(ALL[0]);
        assert_eq!(stick.start(&[file]), Err(Failure::File));
    }
    let (mut stick, _) = made(ALL[0]);
    assert_eq!(stick.start(&[]), Err(Failure::File));
    let (result, step) = start_with(ALL[0], |fake| fake.finds_wrong = true);
    assert_eq!((result, step), (Err(Failure::File), Step::Program));
}

#[test]
fn whole_connections() {
    let ways = [
        (None, false),
        (Some(Method::Password), false),
        (Some(Method::Password), true),
        (Some(Method::PasswordSha256), false),
    ];
    for kind in ALL {
        for (method, has_old_group) in ways {
            let mut world = World::new(started(kind), method);
            world.point.has_old_group = has_old_group;
            whole_connection(&mut world);
        }
        let mut world = World::new(started(kind), Some(Method::Sae));
        world.find();
        let network = &world.station.networks()[0];
        assert_eq!(network.kind, wifi::security::Kind::Unknown);
    }
}

/// The computer starts it again without its having forgotten anything.
#[test]
fn it_is_started_again() {
    let mut world = World::new(started(ALL[3]), Some(Method::Password));
    world.find();
    world.join();
    assert_eq!(world.chip.start(&[]), Ok(()));
    assert!(world.fake.borrow().program.network.is_none());
    let reports = world.chip.receive().unwrap();
    assert!(matches!(reports[..], [Report::Lost]));
    world.station.lost();
    world.settle();
    world.point.keys = None;
    world.events = Vec::new();
    world.find();
    world.join();
    assert_eq!(world.station.state(), State::Connected);
    world.check_data();
}

#[test]
fn a_program_that_is_silent() {
    let (mut stick, fake) = started(ALL[2]);
    fake.borrow_mut().program.how.is_mute = Some(|_, _| true);
    let before = fake.borrow().now;
    assert_eq!(
        stick.perform(&Action::Scan(Vec::new())),
        Err(Failure::Silent)
    );
    assert!((2000..2100).contains(&(fake.borrow().now - before)));
}

fn data(size: usize) -> Vec<u8> {
    let start = [&[8, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat();
    [&start[..], &[0xAA, 0xAA, 3, 0, 0, 0, 8, 0], &vec![7; size]].concat()
}

/// The frames that end in a whole packet say that they have ended.
#[test]
fn frames_of_every_size() {
    let mut world = World::new(started(ALL[3]), None);
    world.find();
    world.join();
    for size in 0..=1500 {
        let send = Action::Send {
            frame: data(size),
            is_protected: false,
        };
        world.chip.perform(&send).unwrap();
        let sent = world.fake.borrow_mut().program.sent.pop().unwrap();
        assert_eq!(sent.0.len(), 14 + size);
    }
    let send = Action::Send {
        frame: data(3000),
        is_protected: false,
    };
    world.chip.perform(&send).unwrap();
    assert!(world.fake.borrow().program.sent.is_empty());
}

#[test]
fn garbage() {
    let mut numbers = Dice(0x5EED);
    let mut world = World::new(started(ALL[3]), None);
    world.find();
    world.join();
    world.chip.perform(&Action::Scan(Vec::new())).unwrap();
    for _ in 0..20_000 {
        let number = numbers.next();
        let size = number as usize % 200;
        let mut one = dice(number | 1, size);
        if size > 4 && number >> 8 & 3 != 0 {
            one[..4].copy_from_slice(&[0x20, 0, 0, number as u8 % 7]);
        }
        if number >> 10 & 3 == 0 {
            let what = [69, 1000, 54][number as usize % 3];
            one = [&[0x20, 0, 0, 0][..], &news(what, 8, 0, 0, NETWORK, &one)].concat();
            one.truncate(4 + number as usize % 300);
        }
        world.fake.borrow_mut().out.push_back(one);
        world.chip.receive().unwrap();
    }
    // Of another version, or of another interface.
    let to: Mac = OWN;
    let frame = [&to[..], &OTHER, &[8, 0], b"hola"].concat();
    for (header, count) in [
        ([0x10, 0, 0, 0], 0),
        ([0x20, 0, 1, 0], 0),
        ([0x20, 0, 0, 0], 1),
    ] {
        let one = [&header[..], &frame].concat();
        world.fake.borrow_mut().out.push_back(one);
        assert_eq!(world.chip.receive().unwrap().len(), count);
    }
}

#[test]
fn it_is_unplugged() {
    let gone = Err(Failure::Bus(()));
    let mut count = 0;
    loop {
        let (result, _) = start_with(ALL[1], |fake| fake.goes_after = Some(count));
        if result == Ok(()) {
            break;
        }
        assert_eq!(result, gone, "{count}");
        count += 1;
    }
    assert!(count > 100, "{count}");
    let mut world = World::new(started(ALL[1]), Some(Method::Password));
    world.find();
    world.join();
    world.fake.borrow_mut().is_gone = true;
    assert_eq!(world.chip.receive().map(|_| ()), gone);
    assert_eq!(world.chip.perform(&Action::Leave), gone);
    world.chip.stop();
}

/// With `WIFI_FIRMWARE`, the folder of linux-firmware.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for kind in ALL {
        let name = made(kind).0.identify().unwrap().1[0];
        // There, the one of Cypress is with those of Broadcom.
        let path = name.replace("cypress/", "brcm/");
        let file = std::fs::read(format!("{folder}/{path}")).unwrap();
        let (result, _) = start_with(kind, |fake| fake.file = file);
        assert_eq!(result, Ok(()), "{name}");
    }
}
