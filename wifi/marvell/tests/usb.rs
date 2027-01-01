//! The adapters of USB: receiving their program, and the networks with them.

mod fake;

use fake::program::OWN;
use fake::stick::{ALL, Fake, made, started, without_program};
use fake::world::{NETWORK, OTHER, World, whole_connection};
use fake::{Dice, block, dice};
use wifi::security::{Kind, Method};
use wifi::station::{Action, State};
use wifi::wire::Report;
use wifi_marvell::usb::{self, Way};
use wifi_marvell::{Failure, Step};

type Outcome = (Result<(), Failure<()>>, Step);

/// Brings the program to one that does not have it.
fn bring(product: u16, change: impl FnOnce(&mut Fake)) -> (Outcome, fake::stick::Shared) {
    let (mut stick, fake) = made(product, false);
    change(&mut fake.borrow_mut());
    let file = fake.borrow().file.clone();
    ((stick.start(&[file]), stick.step()), fake)
}

const COMES_BACK: Outcome = (Err(Failure::Bus(())), Step::Program);

#[test]
fn which_ones_are_known() {
    let files = ["usb8766_uapsta", "usb8797_uapsta", "usb8801_uapsta"];
    let files = files.into_iter().chain(["usbusb8997_combo_v4"]);
    for (product, file) in ALL.into_iter().zip(files) {
        let (mut stick, _) = made(product, false);
        let file = format!("mrvl/{file}.bin");
        assert_eq!(stick.identify().unwrap().1, [file]);
        assert!(made(product, true).0.identify().unwrap().1.is_empty());
        assert_eq!(usb::find(0x11AB, product), None);
    }
    // One whose numbers are not known for certain.
    for product in [0x2045, 0x2046, 0, 0xFFFF] {
        assert_eq!(usb::find(0x1286, product), None);
    }
}

#[test]
fn it_receives_its_program() {
    for product in ALL {
        let (outcome, fake) = bring(product, |_| {});
        assert_eq!(outcome, COMES_BACK);
        assert_eq!(fake.borrow().received, fake.borrow().file);
        let (stick, _) = started(product);
        assert_eq!((stick.step(), stick.mac()), (Step::Ready, OWN));
        assert_eq!(
            stick.abilities().len(),
            if product == 0x204A { 1 } else { 2 }
        );
    }
    // Something goes wrong, but not always.
    let (outcome, _) = bring(ALL[0], |fake| (fake.damages, fake.loses) = (2, 2));
    assert_eq!(outcome, COMES_BACK);
    // Its Bluetooth receives that of both.
    let (outcome, fake) = bring(ALL[3], |fake| fake.is_shared = true);
    assert_eq!(outcome, COMES_BACK);
    assert!(fake.borrow().received.is_empty());
}

#[test]
fn it_does_not_receive_it() {
    let (outcome, _) = bring(ALL[0], |fake| fake.damages = 3);
    assert_eq!(outcome, (Err(Failure::Refused), Step::Program));
    let (outcome, _) = bring(ALL[0], |fake| fake.loses = 3);
    assert_eq!(outcome, (Err(Failure::Silent), Step::Program));
    let (outcome, fake) = bring(ALL[0], |fake| fake.never_goes = true);
    assert_eq!(outcome, (Err(Failure::Silent), Step::Program));
    assert!((15_000..20_000).contains(&fake.borrow().now));
}

#[test]
fn files_that_are_wrong() {
    let good = made(ALL[3], false).1.borrow().file.clone();
    let mut wrong = vec![Vec::new(), dice(7, 5000), [&good[..], &[0]].concat()];
    wrong.extend([1, 15, 16, 17, 600, good.len() - 1].map(|size| good[..size].to_vec()));
    // Any bit that changes is seen.
    for at in (0..good.len()).step_by(97) {
        let mut one = good.clone();
        one[at] ^= 1 << (at % 8);
        wrong.push(one);
    }
    wrong.push([block(1, 8), block(2, 8), block(4, 0)].concat());
    wrong.push([block(1, 4096), block(4, 0)].concat());
    wrong.push([block(1, 9), block(4, 0)].concat());
    wrong.push(block(4, 0));
    // Without saying where the part of the wifi begins.
    wrong.push([block(7, 0), block(1, 8), block(4, 0)].concat());
    for file in wrong {
        let (mut stick, fake) = made(ALL[3], false);
        assert_eq!(stick.start(&[file]), Err(Failure::File));
        assert!(fake.borrow().received.is_empty());
    }
    assert_eq!(made(ALL[0], false).0.start(&[]), Err(Failure::File));
}

#[test]
fn whole_connections() {
    let ways = [
        (None, false),
        (Some(Method::Password), false),
        (Some(Method::Password), true),
        (Some(Method::PasswordSha256), false),
    ];
    for product in ALL {
        for (method, has_old_group) in ways {
            for is_late in [false, true] {
                let mut world = World::new(started(product), method);
                (world.point.has_old_group, world.is_late) = (has_old_group, is_late);
                whole_connection(&mut world);
            }
        }
    }
}

#[test]
fn only_one_may_do_wpa3() {
    for product in ALL {
        let mut world = World::new(started(product), Some(Method::Sae));
        world.find();
        let network = &world.station.networks()[0];
        if product == 0x204E {
            assert_eq!(network.kind, Kind::Password(Method::Sae));
            world.join();
            world.check_data();
        } else {
            assert_eq!(network.kind, Kind::Unknown);
        }
    }
}

/// The computer starts it again without its having forgotten anything.
#[test]
fn it_is_started_again() {
    let mut world = World::new(started(ALL[1]), Some(Method::Password));
    world.find();
    world.join();
    world.fake.borrow_mut().program.orders.clear();
    assert_eq!(world.chip.start(&[]), Ok(()));
    assert_eq!(world.fake.borrow().program.left, [(NETWORK, 3)]);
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

fn data(size: usize) -> Vec<u8> {
    let start = [&[8, 1, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat();
    [&start[..], &[0xAA, 0xAA, 3, 0, 0, 0, 8, 0], &vec![7; size]].concat()
}

/// The frames that end in a whole packet say that they have ended.
#[test]
fn frames_of_every_size() {
    let mut world = World::new(started(ALL[1]), None);
    world.find();
    world.join();
    let send = |size| Action::Send {
        frame: data(size),
        is_protected: false,
    };
    for size in 0..=1500 {
        world.chip.perform(&send(size)).unwrap();
        let sent = world.fake.borrow_mut().program.sent.pop().unwrap();
        assert_eq!(sent.ethernet.len(), 14 + size);
    }
    for size in [2048 - 33, 5000, 70_000] {
        world.chip.perform(&send(size)).unwrap();
        assert!(world.fake.borrow().program.sent.is_empty());
    }
}

#[test]
fn garbage() {
    let mut numbers = Dice(0x5EED);
    let mut world = World::new(started(ALL[3]), None);
    world.find();
    world.join();
    for turn in 0..40_000 {
        if turn % 500 == 0 {
            world.chip.perform(&Action::Scan(Vec::new())).unwrap();
        }
        let number = numbers.next();
        let size = number as usize % 200;
        let mut one = dice(number | 1, size);
        let is_order = number >> 8 & 1 != 0;
        if is_order && size > 8 {
            let front = [0xF00D_FACEu32, 0xBEEF_FACE][number as usize >> 9 & 1];
            one[..4].copy_from_slice(&front.to_le_bytes());
            let what = [
                0x58, 0x33, 0x34, 0x37, 0x55, 0x59, 0x17, 0x74, 0x5F, 0x107, 0x12,
            ];
            let what: u16 = what[(number >> 10) as usize % what.len()];
            one[4..6].copy_from_slice(&what.to_le_bytes());
            if number >> 14 & 1 != 0 && size > 20 {
                one[9..15].copy_from_slice(&NETWORK);
            }
        } else if size > 19 {
            (one[2], one[3], one[4], one[5]) = (number as u8 % 180, 0, 19, 0);
            (one[6], one[7]) = ([0, 0xE5, 0xE6, 0xE7][number as usize >> 10 & 3], 0);
        }
        let way = if is_order { Way::Orders } else { Way::Frames };
        world.fake.borrow_mut().out.push_back((way, one));
        world.fake.borrow_mut().program.entering = None;
        world.fake.borrow_mut().now += 1;
        world.chip.receive().unwrap();
    }
}

#[test]
fn it_is_unplugged() {
    let gone = Err(Failure::Bus(()));
    for is_running in [false, true] {
        let mut count = 0;
        loop {
            let (mut stick, fake) = made(ALL[3], is_running);
            fake.borrow_mut().goes_after = Some(count);
            let file = fake.borrow().file.clone();
            let result = stick.start(&[file]);
            if result == Ok(()) || !fake.borrow().received.is_empty() && count > 300 {
                break;
            }
            assert_eq!(result, gone, "{count}");
            count += 1;
        }
        assert!(count > 15, "{count}");
    }
    let mut world = World::new(started(ALL[3]), Some(Method::Password));
    world.find();
    world.join();
    world.fake.borrow_mut().is_gone = true;
    assert_eq!(world.chip.receive().map(|_| ()), gone);
    let another = world.station.networks()[0].clone();
    let result = world.chip.perform(&Action::Join(another));
    assert_eq!(result, gone);
    world.chip.stop();
}

/// With `WIFI_FIRMWARE`, the folder of linux-firmware.
#[test]
fn the_real_files() {
    let Ok(folder) = std::env::var("WIFI_FIRMWARE") else {
        return;
    };
    for product in ALL {
        let name = made(product, false).0.identify().unwrap().1[0];
        let file = std::fs::read(format!("{folder}/{name}")).unwrap();
        let (outcome, fake) = bring(product, |fake| fake.file = file);
        assert_eq!(outcome, COMES_BACK, "{name}");
        assert_eq!(fake.borrow().received.len(), fake.borrow().file.len());
    }
    assert_eq!(without_program(ALL[3]), 0x2052);
}
