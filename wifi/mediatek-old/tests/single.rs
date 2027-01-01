//! What only happens in the MT76x0: how they are turned on, what they have written in them, every
//! channel, and what changes with the heat and with how strongly the network is heard.

mod fake;

use fake::board::Board;
use fake::single::{SINGLE_BY_PCI, SINGLE_BY_USB};
use fake::{Card, Fake, OWN, Reach, Wire, off, program, real, started};
use std::cell::RefCell;
use std::fmt::Debug;
use std::rc::Rc;
use wifi::station::{Action, Network};
use wifi::{Band, Channel};
use wifi_mediatek_old::pci::Pci;
use wifi_mediatek_old::usb::Usb;
use wifi_mediatek_old::{CONFIG, Chip, Failure, Model, Step, Way};

const NETWORK: [u8; 6] = [2, 0, 0, 0, 0, 9];

fn join<L: Reach>(chip: &mut Chip<L>, band: Band, number: u8)
where
    L::Error: Debug,
{
    let network = Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel: Channel { band, number },
        signal: -50,
        kind: wifi::security::Kind::Open,
        abilities: 1,
        interval: 100,
        elements: vec![1, 4, 0x8C, 0x98, 0xB0, 0x6C],
        seen: 0,
    };
    chip.perform(&Action::Join(network)).unwrap();
}

/// Something for the network, which has the chip look at how loud it speaks.
fn speak<L: Reach>(chip: &mut Chip<L>)
where
    L::Error: Debug,
{
    let frame = [&[0xB0, 0, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0; 8]].concat();
    let is_protected = false;
    chip.perform(&Action::Send {
        frame,
        is_protected,
    })
    .unwrap();
}

fn starts_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, OWN));
        assert_eq!(chip.model(), Some(Model::Mt76x0));
        let name = match (L::WAY, card.who >> 16) {
            (Way::Usb, _) => "mt7610u.bin",
            (Way::Pci, 0x7610) => "mt7610e.bin",
            _ => "mt7650e.bin",
        };
        assert_eq!(chip.names(), [name]);
        let own = fake.borrow();
        assert_eq!(own.times_on, 1);
        assert!(!own.is_taken);
        assert_eq!(own.channels, [(false, 1, 0)]);
        assert_eq!(own.network(), [0; 4]);
        for (at, value) in [
            (0x1004, 0b1100),
            (0x1400, 0x1_5F97),
            (0x1008, 0),
            (0x100C, 0x00FF_0100),
            (0x41C, 0x1810_0800),
            (0x428, 0x7870_6860),
            (0x1340, 0x583F),
            (0x260, 0),
            (0x250, 0),
        ] {
            assert_eq!(own.register(at), value, "{at:#x}");
        }
        assert_eq!(own.register(0x230) & 0x3FF, 0x201);
        assert_eq!(own.register(0x2300) >> 3 & 3, 0);
        assert_eq!(own.register(0x2714) & 3, 0);
        // The crystal, and that it was taken.
        assert_eq!(
            (own.radio.all[&(0, 22)], own.radio.all[&(0, 73)] >> 7),
            (0x55, 1)
        );
        if L::WAY == Way::Usb {
            assert_eq!(own.register(0x208), 0x30);
            let port = own.register(CONFIG | 0x9018);
            assert_eq!(
                port & (0b11 << 22 | 1 << 21 | 1 << 18 | 1 << 16),
                0b11 << 22
            );
        } else {
            assert_eq!(own.register(0x208) & 0xFF, 0b11_0101);
            assert_eq!(own.register(0x1018) >> 13 & 1, 1);
        }
        drop(own);

        let abilities = chip.abilities();
        assert_eq!(abilities.len(), 1 + usize::from(card.has_five()));
        // One antenna.
        assert_eq!(abilities[0].1[5..8], [0xFF, 0, 0]);
        let has_ac = |own: &[u8]| own.windows(2).any(|two| two == [191, 12]);
        assert!(!has_ac(&abilities[0].1));
        assert!(abilities.get(1).is_none_or(|(_, own)| has_ac(own)));

        chip.stop();
        assert_eq!(fake.borrow().register(0x80) & 0b11, 0);
        assert!(!fake.borrow().is_working);
        chip.start(&[], &program()).unwrap();
        assert_eq!(fake.borrow().times_on, 2);
    }
}

#[test]
fn starts() {
    starts_by::<Usb<Wire<true>>>();
    starts_by::<Pci<Board<true>>>();
}

fn what_is_not_right_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let program = program();
        let mut small = program[..32 + 64 + 9000].to_vec();
        small[..4].copy_from_slice(&64_u32.to_le_bytes());
        let mut large = vec![0; 32 + 0x5_4000 + 4];
        large[..4].copy_from_slice(&0x5_4000_u32.to_le_bytes());
        large[4] = 4;
        for file in [&[][..], &program[..program.len() - 4], &small, &large] {
            let (mut chip, fake) = off::<L>(card);
            let failure = chip.start(&[], file).unwrap_err();
            assert!(matches!(failure, Failure::File), "{failure:?}");
            assert_eq!(fake.borrow().times_on, 0);
        }

        // Nobody wrote anything inside, or it does not say how its amplifiers are.
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().inside = [0xFF; 512];
        let failure = chip.start(&[], &program).unwrap_err();
        assert!(matches!(failure, Failure::Nonsense), "{failure:?}");
        for value in [0, 0xFF] {
            let (mut chip, fake) = off::<L>(card);
            fake.borrow_mut().inside[0x34..0x36].fill(value);
            let failure = chip.start(&[], &program).unwrap_err();
            assert!(matches!(failure, Failure::Model(_)), "{failure:?}");
            assert_eq!(fake.borrow().times_on, 0);
        }

        // It never says that it has done anything.
        let (mut chip, fake) = off::<L>(card);
        fake.borrow_mut().is_mute = true;
        assert!(matches!(chip.start(&[], &program), Err(Failure::Silent)));
        fake.borrow_mut().is_mute = false;
        chip.start(&[], &program).unwrap();

        // It is taken out.
        fake.borrow_mut().is_gone = true;
        assert!(chip.receive().is_err());
        chip.stop();
        assert!(chip.start(&[], &program).is_err());
    }
}

#[test]
fn what_is_not_right() {
    what_is_not_right_by::<Usb<Wire<true>>>();
    what_is_not_right_by::<Pci<Board<true>>>();
}

/// Bluetooth has the chip, and does not let it go.
#[test]
fn whose_turn_it_is() {
    let (mut chip, fake) = off::<Pci<Board<true>>>(SINGLE_BY_PCI[1]);
    fake.borrow_mut().is_taken = true;
    assert!(matches!(chip.start(&[], &program()), Err(Failure::Silent)));
    assert_eq!(fake.borrow().times_on, 0);
}

/// Some are asked for what they have inside in another way.
#[test]
fn what_is_inside_through_its_registers() {
    let (mut chip, fake) = off::<Usb<Wire<true>>>(SINGLE_BY_USB[0]);
    fake.borrow_mut().registers.insert(0x24, 1 << 31);
    fake.borrow_mut().radio.is_inside = true;
    fake.borrow_mut().radio.is_only_there = true;
    chip.start(&[], &program()).unwrap();
    assert_eq!(chip.mac(), OWN);
}

fn every_channel_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = started::<L>(card);
        for channel in wifi_card::air::channels(card.has_five()) {
            join(&mut chip, channel.band, channel.number);
            let is_five = channel.band == Band::Five;
            let place = Some(&(is_five, channel.number, 0));
            assert_eq!(fake.borrow().channels.last(), place);
            speak(&mut chip);
        }
        // One that there is not.
        let before = fake.borrow().channels.len();
        let action = Action::Join(Network {
            mac: NETWORK,
            name: Vec::new(),
            channel: Channel {
                band: Band::Five,
                number: 200,
            },
            signal: 0,
            kind: wifi::security::Kind::Open,
            abilities: 0,
            interval: 100,
            elements: Vec::new(),
            seen: 0,
        });
        assert!(chip.perform(&action).is_err());
        assert_eq!(fake.borrow().channels.len(), before);
        assert!(fake.borrow().register(0x1004) & 0b100 == 0);
    }
}

/// The made-up chip looks at each one: where its oscillator is, and how loud it speaks.
#[test]
fn every_channel() {
    every_channel_by::<Usb<Wire<true>>>();
    every_channel_by::<Pci<Board<true>>>();
}

/// Of the board: which antenna it uses, by what is written in it.
#[test]
fn which_antenna() {
    let choose = |card: Card, kind: u16, second: u16| {
        let (mut chip, fake) = off::<Usb<Wire<true>>>(card);
        {
            let mut own = fake.borrow_mut();
            own.inside[0x22..0x24].copy_from_slice(&kind.to_le_bytes());
            own.inside[0x36..0x38].copy_from_slice(&second.to_le_bytes());
            for at in [0x20, 0x40, 0x4C] {
                own.registers.insert(at, 0x7FFF);
            }
        }
        chip.start(&[], &program()).unwrap();
        let own = fake.borrow();
        assert_eq!(own.register(0x40) & 1 << 2, 0);
        assert_eq!(own.register(0x20) & 1 << 14, 0);
        [
            own.register(0x80) >> 5 & 0b11,
            own.register(0x20) >> 12 & 1,
            own.register(0x4C) & 0b11_1110,
        ]
    };
    let [both, _, only_two] = SINGLE_BY_USB;
    assert_eq!(choose(both, 0, 0), [0, 0, 0b1_1000]);
    assert_eq!(choose(only_two, 0, 0), [0b10, 0, 0b10]);
    assert_eq!(choose(both, 1 << 15, 0), [0b10, 0, 0b1_1000]);
    assert_eq!(choose(both, 1 << 15, 1 << 11), [0b10, 1, 0b0_1000]);
    assert_eq!(
        choose(both, 1 << 15, 1 << 11 | 1 << 12),
        [0b10, 0, 0b1_1000]
    );
}

type Own = (Chip<Usb<Wire<true>>>, Rc<RefCell<Fake>>);

fn seconds((chip, fake): &mut Own, count: u32, signal: i8) {
    let beacon = [&[0x80, 0, 0, 0][..], &wifi::EVERYONE, &NETWORK, &NETWORK].concat();
    let beacon = [&beacon[..], &[0; 14]].concat();
    for _ in 0..count * 10 {
        fake.borrow_mut().wait(101);
        fake.borrow_mut().hear(signal, &beacon);
        chip.receive().unwrap();
    }
}

/// Each step of the sensor is one dB, and the other band begins again with what it is.
#[test]
fn the_heat() {
    let mut own = started::<Usb<Wire<true>>>(SINGLE_BY_USB[0]);
    join(&mut own.0, Band::Two, 6);
    let power = |own: &Own| (own.1.borrow().register(0x13B4) << 2) as i8 >> 2;
    // What it says when nothing changes is -2.
    for (heat, expected) in [
        (-2, 0),
        (3, 0),
        (4, 2),
        (8, 2),
        (9, 4),
        (-7, 0),
        (-8, -2),
        (-12, -2),
        (-13, -4),
        (100, 14),
        (-100, -14),
        (-2, 0),
    ] {
        own.1.borrow_mut().radio.heat = heat;
        seconds(&mut own, 11, -50);
        assert_eq!(power(&own), expected, "{heat}");
    }
    own.1.borrow_mut().radio.heat = 100;
    seconds(&mut own, 11, -50);
    join(&mut own.0, Band::Five, 36);
    assert_eq!(power(&own), 14);
    seconds(&mut own, 11, -50);
    assert_eq!(power(&own), 14);
    // What it was asked with is put back.
    let all = own.1.borrow().radio.all.clone();
    assert!(all[&(0, 66)] != 0x23 || all[&(0, 67)] != 1);

    // Another one that does not follow it.
    let mut own = started::<Usb<Wire<true>>>(SINGLE_BY_USB[1]);
    join(&mut own.0, Band::Two, 6);
    own.1.borrow_mut().radio.heat = 100;
    seconds(&mut own, 11, -50);
    assert_eq!(power(&own), 0);
}

/// The oscillator is adjusted again when it is more than 20 degrees hotter or colder.
#[test]
fn the_oscillator_with_the_heat() {
    let mut own = started::<Usb<Wire<true>>>(SINGLE_BY_USB[1]);
    join(&mut own.0, Band::Two, 6);
    seconds(&mut own, 11, -50);
    let mut adjusts = |heat: i8| {
        let before = own.1.borrow().radio.adjustments;
        own.1.borrow_mut().radio.heat = heat;
        seconds(&mut own, 11, -50);
        own.1.borrow().radio.adjustments - before
    };
    assert_eq!([5, 6, 6, 0, -1].map(&mut adjusts), [0, 1, 0, 1, 0]);
}

#[test]
fn how_strongly_it_is_heard() {
    for (band, number, first, outside) in [(Band::Two, 6, 0x4E, 8), (Band::Five, 36, 0x54, 6)] {
        let mut own = started::<Usb<Wire<true>>>(SINGLE_BY_USB[0]);
        join(&mut own.0, band, number);
        let gain = |own: &Own| own.1.borrow().register(0x2320) >> 8 & 0xFF;
        assert_eq!(gain(&own), first - outside);
        for (signal, less) in [(-80, 0), (-65, 0x10), (-50, 0x20), (-80, 0)] {
            seconds(&mut own, 30, signal);
            assert_eq!(gain(&own), first - less, "{signal}");
        }
    }
}

/// It stays waiting for the end of a frame.
#[test]
fn it_wakes_up() {
    let mut own = started::<Usb<Wire<true>>>(SINGLE_BY_USB[0]);
    join(&mut own.0, Band::Two, 6);
    for state in [1 << 29 | 1 << 7, 1 << 29 | 1 << 5] {
        own.1.borrow_mut().registers.insert(0x10F4, state);
        own.1.borrow_mut().radio.waked = 0;
        seconds(&mut own, 1, -50);
        assert_eq!(own.1.borrow().radio.waked, 1);
        assert_eq!(own.1.borrow().register(0x1004), 0b1100);
    }
}

/// Answers that are not what was asked for, and something that is not a card at all.
#[test]
fn garbage() {
    let mut value = 7_u32;
    let mut random = move || {
        value = value.wrapping_mul(1_103_515_245).wrapping_add(12345);
        value >> 8
    };
    for _ in 0..300 {
        let (mut chip, fake) = off::<Usb<Wire<true>>>(SINGLE_BY_USB[0]);
        {
            let mut own = fake.borrow_mut();
            own.inside[0x10..].fill_with(|| random() as u8);
            own.radio.is_wild = true;
        }
        // Whatever is written in it, it does not go beyond what its registers hold.
        if chip.start(&[], &program()).is_ok() {
            for _ in 0..20 {
                fake.borrow_mut().radio.heat = random() as i8;
                let size = random() as usize % 60;
                let what = (0..size).map(|_| random() as u8).collect();
                fake.borrow_mut().arrivals.push_back((1, what));
                fake.borrow_mut().wait(1001);
                let _ = chip.receive();
            }
        }
    }
}

/// The files of `linux-firmware`, if they are at hand.
fn real_files_by<L: Reach>()
where
    L::Error: Debug,
{
    for &card in L::CARDS {
        let (mut chip, fake) = off::<L>(card);
        chip.identify().unwrap();
        let Some(file) = real(chip.names()[0]) else {
            return;
        };
        fake.borrow_mut().program = file.clone();
        chip.start(&[], &file).unwrap();
        assert_eq!(fake.borrow().times_on, 1);
    }
}

#[test]
fn real_files() {
    real_files_by::<Usb<Wire<true>>>();
    real_files_by::<Pci<Board<true>>>();
}
