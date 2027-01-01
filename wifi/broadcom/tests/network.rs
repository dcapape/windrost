//! Networks with the card: finding them, coming into them, and what goes and comes.

mod fake;

use fake::program::{Installed, Near, OWN, Search};
use fake::world::{HOME, NETWORK, OTHER, Random, World, random, whole_connection};
use fake::{Dice, InSlot, Kind as Card, Shared as Fake, dice, started};
use wifi::security::Method;
use wifi::station::{Action, Event, Heard, Key, KeyKind, Network, Reason, State};
use wifi::wire::Report;
use wifi::{Band, Channel, Mac};
use wifi_broadcom::Failure;
use wifi_keys::access_point::{AccessPoint, OLD_SIGNING};

type Chip = wifi_broadcom::Chip<InSlot>;

#[test]
fn whole_connections() {
    let ways = [
        (None, false),
        (Some(Method::Password), false),
        (Some(Method::Password), true),
        (Some(Method::PasswordSha256), false),
    ];
    for card in Card::ALL {
        for (method, has_old_group) in ways {
            for is_late in [false, true] {
                let mut world = World::new(started(card), method);
                (world.point.has_old_group, world.is_late) = (has_old_group, is_late);
                whole_connection(&mut world);
            }
        }
    }
}

/// Its program cannot be lent for WPA3: such a network is not one that it can come into.
#[test]
fn a_network_of_wpa3() {
    for card in Card::ALL {
        let mut world = World::new(started(card), Some(Method::Sae));
        world.find();
        let network = &world.station.networks()[0];
        assert_eq!(network.kind, wifi::security::Kind::Unknown);
    }
}

/// The chip does not know the usual way of coming in, only the one of all of them.
#[test]
fn the_old_way_of_coming_in() {
    let mut world = World::new(started(Card::Bcm4350), Some(Method::Password));
    world.fake.borrow_mut().program.how.refuses = vec!["join", "sup_wpa"];
    world
        .fake
        .borrow_mut()
        .program
        .variables
        .insert("sup_wpa".into(), vec![0; 4]);
    world.find();
    world.join();
    world.check_data();
}

#[test]
fn it_is_not_let_in() {
    // The network does not want it.
    let mut world = World::new(started(Card::Bcm4350), None);
    world.find();
    world.point.name = b"other".into();
    world.ask_in();
    assert_eq!(world.events.last(), Some(&Event::Left(Reason::Refused(1))));
    assert_eq!(world.fake.borrow().program.left.len(), 1);

    // It does not know how to protect the orders.
    for card in [Card::Bcm4350, Card::Bcm4356] {
        let (mut chip, fake) = started(card);
        fake.borrow_mut().program.heard.insert(6);
        chip.perform(&Action::Join(network(HOME))).unwrap();
        ask(&mut chip, &security(2, 0x80));
        let does = card == Card::Bcm4356;
        assert_eq!(fake.borrow().program.entering.is_some(), does);
        let answers = read(&mut chip);
        assert_eq!(answers.first().map(|one| one.0[26]), (!does).then_some(31));
        if does {
            assert_eq!(fake.borrow().program.variables["mfp"][0], 1);
        }
        // A way that nobody has asked it for.
        ask(&mut chip, &security(1, 0));
        chip.perform(&Action::Join(network(HOME))).unwrap();
        ask(&mut chip, &security(1, 0));
        assert_eq!(read(&mut chip)[0].0[26], 43);
    }

    // It says nothing, or that there is no such network, or that it is in another one.
    for what in 0..5 {
        let (mut chip, fake) = started(Card::Bcm4371);
        fake.borrow_mut().program.heard.insert(6);
        chip.perform(&Action::Join(network(HOME))).unwrap();
        ask(&mut chip, &[]);
        assert!(read(&mut chip).is_empty());
        // It asks again, and it is not begun again.
        ask(&mut chip, &[]);
        let say = |what, status, mac| {
            fake.borrow_mut().program.say(what, status, 0, 0, mac, &[]);
            fake.borrow_mut().flush();
        };
        match what {
            0 => fake.borrow_mut().now += 8000,
            1 => say(0, 3, NETWORK),
            2 => say(16, 3, NETWORK),
            3 => say(0, 0, OTHER),
            // That of the previous one is not of this one.
            _ => {
                say(16, 0, NETWORK);
                say(5, 0, NETWORK);
                assert!(read(&mut chip).is_empty());
                continue;
            }
        }
        let (frame, _) = read(&mut chip).pop().unwrap();
        assert_eq!((frame[0], frame[26]), (0x10, 1), "{what}");
        assert_eq!(fake.borrow().program.left.len(), 1);
    }
}

#[test]
fn it_is_put_out() {
    let mut world = World::new(started(Card::Bcm4366), Some(Method::Password));
    world.find();
    world.join();
    let sent = world.point.put_out(OWN, 7, true);
    world.hear(sent);
    world.settle();
    assert_eq!(world.station.state(), State::Out);
    assert_eq!(world.events.last(), Some(&Event::Left(Reason::PutOut(7))));
    let fake = world.fake.borrow();
    assert!(fake.program.network.is_none() && fake.program.keys.is_empty());
    drop(fake);

    for (what, flags) in [(16, 0), (5, 0)] {
        let mut world = World::new(started(Card::Cyw54591), Some(Method::Password));
        world.find();
        world.join();
        // It only says that it is still there.
        world
            .fake
            .borrow_mut()
            .program
            .say(16, 0, 0, 1, NETWORK, &[]);
        world.fake.borrow_mut().flush();
        world.settle();
        assert_eq!(world.station.state(), State::Connected);
        world
            .fake
            .borrow_mut()
            .program
            .say(what, 0, 1, flags, NETWORK, &[]);
        world.fake.borrow_mut().flush();
        world.settle();
        assert_eq!(world.events.last(), Some(&Event::Left(Reason::Lost)));
    }
}

#[test]
fn a_program_that_fails() {
    for card in Card::ALL {
        let mut world = World::new(started(card), Some(Method::Password));
        world.find();
        world.join();
        world.station.scan(b"");
        world.settle();
        world.fake.borrow_mut().ask_to_sleep();
        world.chip.receive().unwrap();
        assert_eq!(world.fake.borrow().allowed(), 1, "{card:?}");
        world.fake.borrow_mut().fall();
        assert_eq!(world.chip.receive().err(), Some(Failure::Fallen));
        let files = world.fake.borrow().files.clone();
        world.chip.start(&files).unwrap();
        let reports = world.chip.receive().unwrap();
        assert!(matches!(reports[..], [Report::Scanned, Report::Lost]));
        // It is as good as new.
        world.station.lost();
        world.station.scanned(0);
        world.settle();
        world.point.keys = None;
        world.events = Vec::new();
        world.find();
        world.join();
        world.check_data();
    }
}

/// One that no longer does anything without saying so.
#[test]
fn a_program_that_is_silent() {
    let (mut chip, fake) = entered(Card::Bcm4350, &[]);
    fake.borrow_mut().program.signal = -61;
    fake.borrow_mut().now += 5000;
    chip.receive().unwrap();
    fake.borrow_mut()
        .program
        .hear(&ethernet(OWN, b"what it says"));
    fake.borrow_mut().flush();
    assert_eq!(read(&mut chip)[0].1.signal, -61);
    fake.borrow_mut().program.how.is_mute = Some(|_, _| true);
    fake.borrow_mut().now += 4000;
    chip.receive().unwrap();
    fake.borrow_mut().now += 1000;
    assert_eq!(chip.receive().err(), Some(Failure::Silent));
}

fn reports(chip: &mut Chip, fake: &Fake) -> Vec<Report> {
    fake.borrow_mut().program.finish_search();
    fake.borrow_mut().flush();
    chip.receive().unwrap()
}

#[test]
fn searches() {
    for card in Card::ALL {
        let (mut chip, fake) = started(card);
        let mut five = AccessPoint::new(NETWORK, b"", None, b"", random as Random);
        five.number = 100;
        let channel = Channel {
            band: Band::Five,
            number: 100,
        };
        let has_five = fake.borrow().program.how.has_five;
        let near = Near {
            beacon: five.beacon(),
            channel,
            signal: -70,
            hidden: Some(b"Secreta".into()),
        };
        fake.borrow_mut().program.near = vec![near];
        chip.perform(&Action::Scan(b"Secreta".into())).unwrap();
        // Another one meanwhile is the same one.
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        assert!(reports(&mut chip, &fake).is_empty());
        let heard = reports(&mut chip, &fake);
        if has_five {
            assert_eq!(names(&heard), [b""]);
            let heard = reports(&mut chip, &fake);
            assert_eq!(names(&heard), [b"Secreta"]);
            assert!(matches!(heard[1..], [Report::Scanned]));
        } else {
            assert!(matches!(heard[..], [Report::Scanned]));
        }
        let fake = fake.borrow();
        let version = fake.program.how.scan_version.unwrap_or(1).into();
        let all = fake::program::channels(has_five);
        let is_free = |one: &Channel| one.band == Band::Two && one.number < 12 && one.number != 3;
        let (free, quiet): (Vec<_>, Vec<_>) = all.into_iter().partition(is_free);
        let first = Search {
            version,
            channels: free,
            names: vec![Vec::new(), b"Secreta".into()],
            only_listens: false,
        };
        assert_eq!(fake.program.searches[0], first);
        let second = Search {
            version,
            channels: quiet,
            names: Vec::new(),
            only_listens: true,
        };
        assert_eq!(fake.program.searches[1], second);
        assert_eq!(fake.program.searches.len(), if has_five { 3 } else { 2 });
        if has_five {
            assert_eq!(fake.program.searches[2].channels, [channel]);
        }
    }
}

/// One that some computers have made up among themselves does not count.
#[test]
fn a_network_without_an_access_point() {
    let (mut chip, fake) = started(Card::Bcm4350);
    let mut beacon = AccessPoint::new(NETWORK, b"casa", None, b"", random as Random).beacon();
    for (abilities, count) in [(0x02, 0), (0x01, 1)] {
        beacon[34] = abilities;
        let near = Near {
            beacon: beacon.clone(),
            channel: HOME,
            signal: -50,
            hidden: None,
        };
        fake.borrow_mut().program.near = vec![near];
        chip.perform(&Action::Scan(Vec::new())).unwrap();
        let heard = [reports(&mut chip, &fake), reports(&mut chip, &fake)].concat();
        assert_eq!(names(&heard).len(), count);
    }
}

fn names(all: &[Report]) -> Vec<Vec<u8>> {
    let mut names = Vec::new();
    for one in all {
        if let Report::Frame(frame, _) = one {
            names.push(frame[38..38 + usize::from(frame[37])].to_vec());
        }
    }
    names
}

#[test]
fn searches_that_do_not_end() {
    let (mut chip, fake) = started(Card::Tablet);
    for name in [vec![], vec![b'a'; 32]] {
        chip.perform(&Action::Scan(name)).unwrap();
        fake.borrow_mut().now += 9000;
        assert!(chip.receive().unwrap().is_empty());
        fake.borrow_mut().now += 1000;
        assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
        assert!(fake.borrow().program.search.is_none());
    }
    fake.borrow_mut().program.how.refuses = vec!["escan"];
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    // While it is coming into a network, it does not look for others.
    let (mut chip, fake) = started(Card::Tablet);
    fake.borrow_mut().program.heard.insert(6);
    chip.perform(&Action::Join(network(HOME))).unwrap();
    ask(&mut chip, &[]);
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    // And if it was looking, it stops.
    let (mut chip, fake) = started(Card::Tablet);
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    chip.perform(&Action::Join(network(HOME))).unwrap();
    assert!(fake.borrow().program.search.is_none());
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    // But when it is in, it does.
    let (mut chip, fake) = entered(Card::Bcm4371, &[]);
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(fake.borrow().program.search.is_some());
}

fn network(channel: Channel) -> Network {
    Network {
        mac: NETWORK,
        name: b"casa".into(),
        channel,
        signal: -50,
        kind: wifi::security::Kind::Open,
        abilities: 1 << 10 | 1,
        interval: 100,
        elements: Vec::new(),
        seen: 0,
    }
}

fn start(kind: u8, flags: u8) -> Vec<u8> {
    [&[kind, flags, 0, 0][..], &NETWORK, &OWN, &OTHER, &[0, 0]].concat()
}

/// Asks to be let in, with those elements.
fn ask(chip: &mut Chip, elements: &[u8]) {
    let frame = [&start(0, 0)[..], &[0x11, 0, 10, 0, 0, 4], b"casa", elements].concat();
    send(chip, frame);
}

fn send(chip: &mut Chip, frame: Vec<u8>) {
    let is_protected = false;
    chip.perform(&Action::Send {
        frame,
        is_protected,
    })
    .unwrap();
}

fn security(method: u8, abilities: u8) -> Vec<u8> {
    let mut all = vec![
        48, 20, 1, 0, 0, 0x0F, 0xAC, 4, 1, 0, 0, 0x0F, 0xAC, 4, 1, 0, 0, 0x0F, 0xAC,
    ];
    all.extend([method, abilities, 0]);
    all
}

/// Already in a network.
fn entered(card: Card, elements: &[u8]) -> (Chip, Fake) {
    let (mut chip, fake) = started(card);
    fake.borrow_mut().program.heard.insert(6);
    chip.perform(&Action::Join(network(HOME))).unwrap();
    ask(&mut chip, elements);
    fake.borrow_mut().program.answered(Some(&[1, 1, 0x82]));
    fake.borrow_mut().flush();
    let (frame, _) = read(&mut chip).pop().unwrap();
    let answer = [0x01, 0x04, 0, 0, 0x01, 0xC0, 1, 1, 0x82];
    assert_eq!((frame[0], &frame[24..]), (0x10, &answer[..]));
    (chip, fake)
}

fn read(chip: &mut Chip) -> Vec<(Vec<u8>, Heard)> {
    let all = chip.receive().unwrap().into_iter();
    all.map(|report| match report {
        Report::Frame(frame, heard) => (frame, heard),
        other => panic!("{other:?}"),
    })
    .collect()
}

fn ethernet(to: Mac, body: &[u8]) -> Vec<u8> {
    [&to[..], &OTHER, &[8, 0], body].concat()
}

#[test]
fn what_goes_out() {
    for card in Card::ALL {
        let (mut chip, fake) = entered(card, &[]);
        let mut out = |frame: Vec<u8>| {
            send(&mut chip, frame);
            chip.receive().unwrap();
            let sent = std::mem::take(&mut fake.borrow_mut().program.sent);
            sent.into_iter().map(|one| one.0).collect::<Vec<_>>()
        };
        let header = [0xAA, 0xAA, 3, 0, 0, 0, 8, 0];
        for size in [0, 1, 17, 1000, 1500] {
            for priority in 0..8 {
                let body = vec![7; size];
                let data = [&start(0x88, 1)[..], &[priority, 0], &header, &body].concat();
                let expected = [&OTHER[..], &OWN, &[8, 0], &body].concat();
                assert_eq!(out(data), [expected]);
            }
        }
        // Without a protocol, it has a size.
        let data = [&start(8, 1)[..], &[0x42, 0x42, 3, 9]].concat();
        let expected = [&OTHER[..], &OWN, &[0, 4, 0x42, 0x42, 3, 9]].concat();
        assert_eq!(out(data), [expected]);
        // What is not data is of the chip, and what is too long, or is not a frame, does not go.
        let farewell = [&start(0xC0, 0)[..], &[3, 0]].concat();
        for size in 0..=farewell.len() {
            assert!(out(farewell[..size].to_vec()).is_empty());
        }
        assert!(out([&start(0xD0, 0)[..], &[3, 0]].concat()).is_empty());
        assert!(out([&start(8, 1)[..], &header, &[0; 3000]].concat()).is_empty());
        assert!(out(start(0x88, 1)).is_empty());
    }
}

/// Before there are keys nothing goes out but the messages with which they are agreed on.
#[test]
fn nothing_goes_out_in_the_clear() {
    let (mut chip, fake) = entered(Card::Bcm4356, &security(2, 0));
    let data = |protocol: [u8; 2]| {
        let header = [0xAA, 0xAA, 3, 0, 0, 0];
        [&start(8, 1)[..], &header, &protocol, b"hola"].concat()
    };
    send(&mut chip, data([8, 0]));
    assert!(fake.borrow().program.sent.is_empty());
    send(&mut chip, data([0x88, 0x8E]));
    chip.receive().unwrap();
    assert_eq!(fake.borrow().program.sent.len(), 1);
    chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
        .unwrap();
    send(&mut chip, data([8, 0]));
    assert_eq!(fake.borrow().program.sent.len(), 2);
}

/// The key does not go in until the last message has gone out, or until it is clear that it does not.
#[test]
fn the_last_message_goes_out_first() {
    let (mut chip, fake) = entered(Card::Bcm4350, &security(2, 0));
    fake.borrow_mut().holds = true;
    let header = [0xAA, 0xAA, 3, 0, 0, 0, 0x88, 0x8E];
    send(&mut chip, [&start(8, 1)[..], &header, b"hola"].concat());
    chip.receive().unwrap();
    let before = fake.borrow().now;
    chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
        .unwrap();
    assert!((950..1000).contains(&(fake.borrow().now - before)));
    fake.borrow_mut().release();
    let before = fake.borrow().now;
    chip.perform(&Action::Install(key(KeyKind::Group, 1)))
        .unwrap();
    assert!(fake.borrow().now - before < 10);
}

#[test]
fn a_card_that_does_not_finish() {
    let (mut chip, fake) = entered(Card::Bcm4366, &[]);
    fake.borrow_mut().holds = true;
    let header = [0xAA, 0xAA, 3, 0, 0, 0, 8, 0];
    let frame = |number: u16| [&start(8, 1)[..], &header, &number.to_le_bytes()].concat();
    for number in 0..600 {
        send(&mut chip, frame(number));
        chip.receive().unwrap();
    }
    assert_eq!(fake.borrow().program.sent.len(), 128);
    // Those that it was keeping go out in their order, and the rest were lost.
    fake.borrow_mut().holds = false;
    fake.borrow_mut().release();
    for _ in 0..5 {
        chip.receive().unwrap();
    }
    let fake = fake.borrow();
    let numbers: Vec<u16> = fake
        .program
        .sent
        .iter()
        .map(|one| u16::from_le_bytes([one.0[14], one.0[15]]))
        .collect();
    assert_eq!(numbers, (0..128 + 256).collect::<Vec<_>>());
}

#[test]
fn what_comes_in() {
    for card in Card::ALL {
        let (mut chip, fake) = entered(card, &[]);
        let mut hear = |one: &[u8]| {
            fake.borrow_mut().program.hear(one);
            fake.borrow_mut().flush();
            read(&mut chip)
        };
        // It goes around all the rings several times.
        let mut last = None;
        for number in 0_u16..5000 {
            let body = number.to_le_bytes();
            let (frame, heard) = hear(&ethernet(OWN, &body)).pop().unwrap();
            assert_eq!(
                (heard.channel, heard.signal, heard.was_protected),
                (HOME, -50, false)
            );
            let start = [&[8, 2, 0, 0][..], &OWN, &NETWORK, &OTHER].concat();
            assert_eq!(frame[..22], start);
            assert_eq!(
                frame[24..],
                [&[0xAA, 0xAA, 3, 0, 0, 0, 8, 0][..], &body].concat()
            );
            let order = [frame[22], frame[23]];
            assert_ne!(last.replace(order), Some(order));
        }
        let size = [&OWN[..], &OTHER, &[0, 3, 0x42, 0x42, 3, 0, 0, 0]].concat();
        assert_eq!(hear(&size)[0].0[24..], [0x42, 0x42, 3]);
        // For another one, cut, or what the access points say among themselves.
        assert!(hear(&ethernet([2; 6], b"")).is_empty());
        for size in 0..14 {
            assert!(hear(&ethernet(OWN, b"")[..size]).is_empty());
        }
        let update = [&wifi::EVERYONE[..], &OTHER, &[0, 6, 0, 1, 0xAF, 0x81, 1, 0]].concat();
        assert!(hear(&update).is_empty());
        assert_eq!(hear(&ethernet(wifi::EVERYONE, b"")).len(), 1);
    }
}

fn key(kind: KeyKind, number: u8) -> Key {
    Key {
        kind,
        number,
        key: [number + 1; 16],
        signing: None,
        sequence: [1, 2, 3, 4, 5, 6],
    }
}

#[test]
fn keys() {
    let (mut chip, fake) = entered(Card::Bcm4356, &security(2, 0xC0));
    let mut install = |key: Key| chip.perform(&Action::Install(key)).unwrap();
    install(key(KeyKind::Pairwise, 0));
    install(key(KeyKind::Group, 1));
    install(key(KeyKind::Management, 4));
    install(Key {
        signing: Some(OLD_SIGNING),
        ..key(KeyKind::Group, 2)
    });
    let one = |number: u8, is_for_all, mac| Installed {
        data: vec![number + 1; 16],
        cipher: 4,
        is_for_all,
        sequence: 0x0605_0403_0201,
        mac,
    };
    {
        let fake = fake.borrow();
        assert_eq!(fake.program.pairwise, Some(one(0, false, NETWORK)));
        assert_eq!(fake.program.keys[&1], one(1, true, [0; 6]));
        assert_eq!(fake.program.keys[&4], one(4, true, [0; 6]));
        let old = &fake.program.keys[&2];
        let expected = [[3; 16], [8, 8, 8, 8, 8, 8, 8, 8, 7, 7, 7, 7, 7, 7, 7, 7]].concat();
        assert_eq!((&old.data, old.cipher), (&expected, 2));
        assert_eq!(fake.program.variables["wsec"], [6, 0, 0, 0]);
        assert_eq!(fake.program.variables["mfp"], [2, 0, 0, 0]);
    }
    // Each one says what came with it.
    let mut was_protected = |to| {
        fake.borrow_mut().program.hear(&ethernet(to, b"hola"));
        fake.borrow_mut().flush();
        read(&mut chip)[0].1.was_protected
    };
    assert!(was_protected(OWN) && was_protected(wifi::EVERYONE));
    // One that it does not want.
    fake.borrow_mut().program.how.refuses = vec!["wsec_key"];
    let result = chip.perform(&Action::Install(key(KeyKind::Group, 1)));
    assert_eq!(result, Err(Failure::Refused));
    chip.perform(&Action::Leave).unwrap();
    // Outside of a network there are none.
    chip.perform(&Action::Install(key(KeyKind::Group, 1)))
        .unwrap();
}

#[test]
fn garbage_in_the_news() {
    let mut dice_ = Dice(0x5EED);
    for card in [Card::Bcm4350, Card::Bcm4366, Card::Cyw54591] {
        for round in 0..20 {
            let (mut chip, fake) = entered(card, &[]);
            chip.perform(&Action::Scan(b"casa".into())).unwrap();
            for _ in 0..200 {
                let number = dice_.next();
                let size = number as usize % 300;
                let mut data = dice(number | 1, size);
                if size > 140 && round % 2 == 0 {
                    // It could be a network, were it not for the rest.
                    data[..4].copy_from_slice(&(size as u32).to_le_bytes());
                    data[8..12].copy_from_slice(&[0x34, 0x12, 1, 0]);
                    data[12..16].copy_from_slice(&[109, 0, 0, 0]);
                    data[16..20].copy_from_slice(&(size as u32 - 12).to_le_bytes());
                    data[84..86].copy_from_slice(&[6, 0x10]);
                    data[129] = 0;
                    data[134..136].fill(0);
                }
                let mut fake = fake.borrow_mut();
                let status = if number % 5 < 4 { 8 } else { number >> 5 & 3 };
                let what = if number % 7 < 6 { 69 } else { 1000 };
                let mut news = fake::program::news(what, status, 0, 0, NETWORK, &data);
                if number % 11 == 0 {
                    news.truncate(size);
                }
                fake.program.out.push_back(fake::program::Out::News(news));
                fake.flush();
                drop(fake);
                chip.receive().unwrap();
            }
        }
    }
}

/// What is said in the rings can be anything too.
#[test]
fn garbage_in_the_rings() {
    let mut dice_ = Dice(0xA1_5EED);
    for card in Card::ALL {
        for _ in 0..30 {
            let (mut chip, fake) = entered(card, &[]);
            fake.borrow_mut().is_confused = true;
            for _ in 0..100 {
                let number = dice_.next();
                let mut message = dice(number | 1, 24);
                message[0] = [4, 0x0C, 0x0E, 0x10, 0x12, 0x24][number as usize % 6];
                message[1] = 0;
                if message[0] == 0x24 {
                    message[15] &= 0xEF;
                }
                if number >> 8 & 1 == 0 {
                    message[4..8].copy_from_slice(&(number >> 9 & 0x10FF).to_le_bytes());
                    message[13] &= 0x1F;
                }
                let ring = 2 + (number >> 4) as usize % 3;
                fake.borrow_mut().answer(ring, message);
                chip.receive().unwrap();
            }
        }
    }
}

#[test]
fn it_is_unplugged() {
    for card in Card::ALL {
        let mut world = World::new(started(card), Some(Method::Password));
        world.find();
        world.join();
        world.fake.borrow_mut().is_gone = true;
        let gone = Err(Failure::Bus(wifi_broadcom::Gone));
        assert_eq!(world.chip.receive().map(|_| ()), gone);
        for action in [Action::Scan(Vec::new()), Action::Leave] {
            assert_eq!(world.chip.perform(&action), gone);
        }
        let files = world.fake.borrow().files.clone();
        assert_eq!(world.chip.start(&files), gone);
        world.chip.stop();
    }
}
