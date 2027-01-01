//! Networks with a made-up card of PCI Express: searching, coming in, keys, data in order, and everything
//! that can go wrong.

mod fake;

use fake::board::{InSlot, Shared, started, started_with};
use fake::program::{Entering, Near, OWN, halves, piece};
use fake::world::{HOME, NETWORK, OTHER, World, board_channels, whole_connection};
use fake::{Dice, dice};
use wifi::security::Method;
use wifi::station::{Action, Event, Heard, Key, KeyKind, Network, Reason, State};
use wifi::wire::Report;
use wifi::{Band, Channel, EVERYONE, Mac, element};
use wifi_marvell::pci::Model;
use wifi_marvell::{Failure, Gone, Step};

type Chip = wifi_marvell::Chip<InSlot>;
const BOTH: [Model; 2] = [Model::W8897, Model::W8997];
const FAR: Channel = Channel {
    band: Band::Five,
    number: 36,
};

#[test]
fn whole_connections() {
    let ways = [
        (None, false),
        (Some(Method::Password), false),
        (Some(Method::Password), true),
        (Some(Method::PasswordSha256), false),
    ];
    for model in BOTH {
        for (method, has_old_group) in ways {
            for (is_late, has_new_keys) in [(false, true), (true, true), (false, false)] {
                let card = started_with(model, |fake| {
                    fake.program.how.has_new_keys = has_new_keys;
                });
                let mut world = World::new(card, method);
                (world.point.has_old_group, world.is_late) = (has_old_group, is_late);
                world.channel = if is_late { FAR } else { HOME };
                whole_connection(&mut world);
            }
        }
    }
}

#[test]
fn a_network_of_wpa3() {
    for is_direct in [false, true] {
        let mut world = World::new(started(Model::W8997), Some(Method::Sae));
        world.point.is_direct = is_direct;
        whole_connection(&mut world);
        let fake = world.fake.borrow();
        let entered = &fake.program.entered[0];
        assert_eq!(entered.get(0x253).is_some(), is_direct);
        assert_eq!(entered.get(0x11F), Some(&[6, 0][..]));
        assert_eq!(fake.program.stays, None);
    }
}

#[test]
fn it_is_not_let_in() {
    // What the network answers, and what the chip says when it has not got to it.
    let answers = [
        ([0x11, 17, 0], 17),
        ([0xFFFD, 15, 0], 15),
        ([0xFFFC, 2, 0], 1),
        ([0xFFFF, 9, 0], 1),
        ([0xFFFE, 0, 0], 1),
    ];
    for (numbers, expected) in answers {
        let (mut chip, fake) = entering();
        fake.borrow_mut().program.answer_entry(numbers, &[]);
        fake.borrow_mut().program.network = None;
        let said = read(&mut chip);
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].0[0], 0x10);
        assert_eq!(said[0].0[26..28], u16::to_le_bytes(expected));
        // And it can be tried again.
        ask(&mut chip, &[]);
        chip.receive().unwrap();
        assert!(fake.borrow().program.entering.is_some());
    }
}

/// An answer that is cut is not believed.
#[test]
fn an_answer_that_is_cut() {
    for size in 0..6 {
        let (mut chip, fake) = entering();
        let mut program = std::cell::RefMut::map(fake.borrow_mut(), |fake| &mut fake.program);
        program.entering = None;
        let mut answer = halves(&[0x8012, 8 + size, 0, 0]);
        answer.extend(vec![0; size.into()]);
        program.out.push_back(fake::program::Out::Answer(answer));
        drop(program);
        let said = read(&mut chip);
        assert_eq!((said.len(), said[0].0[26]), (1, 1));
    }
}

#[test]
fn what_cannot_be_come_into() {
    let rsn = |group, own, method| security(group, own, method);
    for elements in [
        // Of 256 bits, GCMP, old, with the name of a company, and WPA3 in one that does not do it.
        rsn(10, 4, 2),
        rsn(4, 8, 2),
        rsn(4, 2, 2),
        rsn(4, 4, 1),
        rsn(4, 4, 8),
        vec![48, 1, 1],
    ] {
        let (mut chip, fake) = started(Model::W8897);
        chip.perform(&Action::Join(network(HOME, &[]))).unwrap();
        ask(&mut chip, &elements);
        let said = read(&mut chip);
        assert_eq!((said[0].0[0], said[0].0[26]), (0x10, 43), "{elements:?}");
        assert!(fake.borrow().program.entered.is_empty());
    }
    // One that is moving, and another one where the board does not let it be.
    let moving = [37, 3, 0, 11, 1];
    let forbidden = Channel {
        band: Band::Five,
        number: 56,
    };
    for network in [network(HOME, &moving), network(forbidden, &[])] {
        let (mut chip, fake) = started(Model::W8897);
        chip.perform(&Action::Join(network)).unwrap();
        ask(&mut chip, &[]);
        assert_eq!(read(&mut chip)[0].0[26], 1);
        assert!(fake.borrow().program.entered.is_empty());
    }
    // The proof of WPA3 where it is not done, and one that nobody knows.
    for (method, model) in [(3, Model::W8897), (2, Model::W8997)] {
        let (mut chip, _) = started(model);
        chip.perform(&Action::Join(network(HOME, &[]))).unwrap();
        let mut frame = start(0xB0);
        frame.extend(halves(&[method, 1, 0]));
        send(&mut chip, frame);
        let said = read(&mut chip);
        assert_eq!(said[0].0[24..30], halves(&[method, 1, 13]));
    }
}

/// The elements that make a network fast.
fn fast(primary: u8, other: u8, is_faster: bool) -> Vec<u8> {
    let mut all = Vec::new();
    element::write(&mut all, 1, &[0x8C, 0x12, 0x98, 0x24, 0xFF]);
    element::write(
        &mut all,
        45,
        &[
            0xEF, 9, 3, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let mut operation = [0; 22];
    (operation[0], operation[1]) = (primary, other);
    element::write(&mut all, 61, &operation);
    element::write(&mut all, 221, &[0x00, 0x50, 0xF2, 2, 1, 1, 0]);
    if is_faster {
        element::write(
            &mut all,
            191,
            &[0xB2, 1, 0x80, 3, 0xFD, 0xFF, 0, 0, 0xFA, 0xFF, 0, 0],
        );
        element::write(&mut all, 192, &[1, 42, 0, 0, 0]);
    }
    all
}

fn entered(model: Model, network: Network) -> Entering {
    let (mut chip, fake) = started(model);
    chip.perform(&Action::Join(network)).unwrap();
    ask(&mut chip, &[]);
    chip.receive().unwrap();
    chip.receive().unwrap();
    fake.borrow().program.entered[0].clone()
}

#[test]
fn what_is_said_when_coming_in() {
    // 80 MHz with the other channel above.
    let one = entered(Model::W8897, network(FAR, &fast(36, 5, true)));
    assert_eq!((one.abilities, one.interval), (0x11, 100));
    assert_eq!(one.get(0), Some(&b"casa"[..]));
    assert_eq!(one.get(1), Some(&[0x8C, 0x12, 0x98, 0x24][..]));
    assert_eq!(one.get(0x101), Some(&[0x11, 36, 0, 0, 0, 0, 0][..]));
    let mut own = vec![0xFF, 2, 3, 0xFF, 0xFF, 0, 0, 1];
    own.resize(26, 0);
    own[15] = 1;
    assert_eq!(one.get(45), Some(&own[..]));
    let faster = one.get(191).unwrap();
    assert_eq!(faster[..4], 0x3380_71B2u32.to_le_bytes());
    // It sends up to what the other one receives: with one antenna, up to the second fastest.
    assert_eq!(faster[4..], [0xFA, 0xFF, 0x0C, 3, 0xFD, 0xFF, 0x5F, 1]);
    assert_eq!(one.get(192), Some(&[1, 42, 0, 0, 0][..]));
    // Below.
    let forty = Channel {
        band: Band::Five,
        number: 40,
    };
    let one = entered(Model::W8997, network(forty, &fast(40, 7, false)));
    assert_eq!(one.get(0x101), Some(&[0x31, 40, 0, 0, 0, 0, 0][..]));
    assert!(one.get(191).is_none());
    // Where the board does not let it have 40 MHz.
    let narrow = Channel {
        band: Band::Five,
        number: 153,
    };
    let one = entered(Model::W8997, network(narrow, &fast(153, 7, true)));
    assert_eq!(one.get(0x101), Some(&[1, 153, 0, 0, 0, 0, 0][..]));
    assert_eq!(one.get(45).unwrap()[0] & 0x42, 0);
    assert_eq!(one.get(192).unwrap()[0], 0);
    // In the other band it never has them, and nothing of 802.11ac.
    let mut elements = fast(6, 5, true);
    elements.splice(..7, [1, 4, 0x82, 0x84, 0x0B, 0x16]);
    let one = entered(Model::W8897, network(HOME, &elements));
    assert_eq!(one.get(0x101), Some(&[0, 6, 0, 0, 0, 0, 0][..]));
    assert_eq!(one.get(1), Some(&[0x82, 0x84, 0x0B, 0x16][..]));
    assert!(one.get(191).is_none());
    // One that follows the rules about radar.
    let one = entered(Model::W8897, network(FAR, &[1, 1, 0x8C, 32, 1, 3]));
    assert_eq!(one.abilities, 0x111);
    assert_eq!(one.get(0x20), Some(&[36, 3][..]));
    let channels = one.get(0x10A).unwrap();
    assert_eq!(
        channels,
        [
            36, 16, 36, 1, 40, 1, 44, 1, 48, 1, 52, 1, 149, 1, 153, 1, 165, 1
        ]
    );
}

/// When the chip has heard the network, it is told when.
#[test]
fn the_clocks_of_a_network() {
    let mut world = World::new(started(Model::W8897), None);
    world.find();
    world.join();
    let fake = world.fake.borrow();
    let times = fake.program.entered[0].get(0x113).unwrap();
    assert_eq!(times[..8], 0x1234_5678u64.to_le_bytes());
    assert_eq!(times[8..], [7; 8]);
}

fn names(all: &[Report]) -> Vec<Vec<u8>> {
    let read = |one: &Report| match one {
        Report::Frame(frame, _) => {
            Some(element::find(&frame[36..], 0).map_or(Vec::new(), |one| one.body.to_vec()))
        }
        _ => None,
    };
    all.iter().filter_map(read).collect()
}

/// Everything that is said until the search ends.
fn search(chip: &mut Chip, fake: &Shared, name: &[u8]) -> Vec<Report> {
    chip.perform(&Action::Scan(name.to_vec())).unwrap();
    let mut all = Vec::new();
    for _ in 0..20_000 {
        all.extend(chip.receive().unwrap());
        if matches!(all.last(), Some(Report::Scanned)) {
            return all;
        }
        fake.borrow_mut().now += 1;
    }
    panic!("it does not end");
}

fn near(number: u8, name: &[u8], channel: Channel) -> Near {
    let mut elements = Vec::new();
    element::write(&mut elements, 0, name);
    Near {
        mac: [2, 0, 0, 0, 1, number],
        channel,
        signal: -60,
        abilities: 1,
        elements,
        hidden: None,
    }
}

#[test]
fn searches() {
    for hides_nothing in [false, true] {
        let (mut chip, fake) = started_with(Model::W8897, |fake| {
            fake.program.how.hides_nothing = hides_nothing;
        });
        let quiet = Channel {
            band: Band::Five,
            number: 52,
        };
        let mut hidden = near(3, &[0; 6], quiet);
        let mut elements = Vec::new();
        element::write(&mut elements, 0, b"oculta");
        hidden.hidden = Some((b"oculta".to_vec(), elements));
        let broken = Near {
            elements: vec![0, 9, 1],
            ..near(4, b"", HOME)
        };
        fake.borrow_mut().program.near =
            vec![near(1, b"una", HOME), near(2, b"otra", FAR), hidden, broken];
        let all = search(&mut chip, &fake, b"");
        assert_eq!(names(&all), [&b"una"[..], b"otra", &[0; 6]]);
        let places = |all: &[Report]| -> Vec<Heard> {
            let heard = all.iter().filter_map(|one| match one {
                Report::Frame(_, heard) => Some(*heard),
                _ => None,
            });
            heard.collect()
        };
        assert_eq!(places(&all)[1].channel, FAR);
        assert_eq!(places(&all)[1].signal, -60);
        {
            let mut fake = fake.borrow_mut();
            let searches = std::mem::take(&mut fake.program.searches);
            // All those that are allowed, once: neither 56 nor those that are not said.
            let mut all: Vec<(u8, bool)> = searches
                .iter()
                .flat_map(|one| one.channels.iter().map(|at| (at.number, one.only_listens)))
                .collect();
            all.sort_unstable();
            let asked: Vec<u8> = all.iter().filter(|one| !one.1).map(|one| one.0).collect();
            assert_eq!(asked, [1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
            let heard: Vec<u8> = all.iter().filter(|one| one.1).map(|one| one.0).collect();
            let five = board_channels(true);
            let five = five[14..].iter().filter(|one| one[1] & 0x80 == 0);
            let expected = [3, 12, 13].into_iter().chain(five.map(|one| one[0]));
            assert!(heard.iter().copied().filter(|&one| one != 14).eq(expected));
            assert!(searches.iter().all(|one| !one.has_pauses));
        }
        // By its name, one that hides where nothing can be said before hearing something.
        let all = search(&mut chip, &fake, b"oculta");
        assert!(names(&all).contains(&b"oculta".to_vec()));
        let fake = fake.borrow();
        let last = fake.program.searches.last().unwrap();
        assert_eq!(
            (&last.channels[..], last.only_listens),
            (&[quiet][..], false)
        );
        assert_eq!(last.names, [b"oculta"]);
    }
}

/// Inside a network the chip comes back to it between two channels.
#[test]
fn searches_inside_a_network() {
    let mut world = World::new(started(Model::W8897), None);
    world.find();
    world.join();
    world.fake.borrow_mut().program.searches.clear();
    world.search();
    let fake = world.fake.borrow();
    assert!(fake.program.searches.iter().all(|one| one.has_pauses));
}

#[test]
fn searches_that_do_not_end() {
    // The chip is slow, and meanwhile the computer wants to come in.
    let (mut chip, fake) = started(Model::W8897);
    fake.borrow_mut().program.is_slow = true;
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    for _ in 0..50 {
        assert!(chip.receive().unwrap().is_empty());
    }
    chip.perform(&Action::Join(network(HOME, &[]))).unwrap();
    ask(&mut chip, &[]);
    let said = chip.receive().unwrap();
    assert!(matches!(said[..], [Report::Scanned]));
    assert!(fake.borrow().program.entering.is_none());
    fake.borrow_mut().program.finish_search();
    chip.receive().unwrap();
    chip.receive().unwrap();
    assert!(fake.borrow().program.entering.is_some());
    // While it comes in, none is done.
    chip.perform(&Action::Scan(Vec::new())).unwrap();
    assert!(matches!(chip.receive().unwrap()[..], [Report::Scanned]));
    // Refused, it ends too.
    let (mut chip, fake) = started_with(Model::W8897, |fake| {
        fake.program.how.refuses = vec![0x107];
    });
    assert_eq!(search(&mut chip, &fake, b"").len(), 1);
}

#[test]
fn it_is_lost() {
    for (what, is_put_out) in [(3, false), (8, true), (9, true), (0x50, false)] {
        let mut world = World::new(started(Model::W8897), Some(Method::Password));
        world.find();
        world.join();
        world.events.clear();
        {
            let mut fake = world.fake.borrow_mut();
            match what {
                0x50 => fake.program.news(what, &[]),
                _ => fake.program.lose(what, 7),
            }
        }
        world.settle();
        assert_eq!(world.station.state(), State::Out);
        let why = if is_put_out {
            Reason::PutOut(7)
        } else {
            Reason::Lost
        };
        assert_eq!(world.events, [Event::Left(why)]);
        let left = world.fake.borrow().program.left.clone();
        assert_eq!(left.len(), usize::from(what == 0x50));
        // And it comes in again.
        world.events.clear();
        world.point.keys = None;
        world.find();
        world.join();
        world.check_data();
    }
}

/// The program stops working, and after it is started again everything goes on.
#[test]
fn a_program_that_fails() {
    for way in 0..3 {
        let mut world = World::new(started(Model::W8997), Some(Method::Password));
        world.find();
        world.join();
        let expected = {
            let mut fake = world.fake.borrow_mut();
            match way {
                0 => {
                    fake.program.news(0x73, &[1, 2, 3]);
                    Failure::Fallen
                }
                1 => {
                    fake.is_fallen = true;
                    fake.now += 2000;
                    Failure::Fallen
                }
                _ => {
                    fake.program.how.is_mute = vec![0xA4];
                    fake.now += 6000;
                    Failure::Silent
                }
            }
        };
        let mut result = Ok(Vec::new());
        for _ in 0..30 {
            result = world.chip.receive();
            if result.is_err() {
                break;
            }
            world.fake.borrow_mut().now += 500;
        }
        assert_eq!(result.map(|_| ()), Err(expected));
        world.fake.borrow_mut().program.how.is_mute.clear();
        let files = world.fake.borrow().files.clone();
        assert_eq!(world.chip.start(&files), Ok(()));
        assert_eq!(world.fake.borrow().resets, 1);
        assert!(matches!(world.chip.receive().unwrap()[..], [Report::Lost]));
        world.station.lost();
        world.settle();
        world.events.clear();
        world.point.keys = None;
        world.find();
        world.join();
        world.check_data();
    }
}

fn network(channel: Channel, elements: &[u8]) -> Network {
    Network {
        mac: NETWORK,
        name: b"casa".to_vec(),
        channel,
        signal: -40,
        kind: wifi::security::Kind::Open,
        abilities: 0x0A11,
        interval: 100,
        elements: match elements {
            [] => vec![1, 4, 0x82, 0x84, 0x0B, 0x16],
            _ => elements.to_vec(),
        },
        seen: 0,
    }
}

/// A frame for the network, of that kind.
fn start(kind: u8) -> Vec<u8> {
    let flags = if kind == 8 { 1 } else { 0 };
    [&[kind, flags, 0, 0][..], &NETWORK, &OWN, &NETWORK, &[0; 2]].concat()
}

fn send(chip: &mut Chip, frame: Vec<u8>) {
    let is_protected = false;
    chip.perform(&Action::Send {
        frame,
        is_protected,
    })
    .unwrap();
}

fn ask(chip: &mut Chip, elements: &[u8]) {
    send(chip, [&start(0)[..], &[0x11, 0, 10, 0], elements].concat());
}

fn security(group: u8, own: u8, method: u8) -> Vec<u8> {
    let suites = [
        &[
            48, 20, 1, 0, 0x00, 0x0F, 0xAC, group, 1, 0, 0x00, 0x0F, 0xAC, own,
        ][..],
        &[1, 0, 0x00, 0x0F, 0xAC, method, 0, 0],
    ];
    suites.concat()
}

/// It has asked to come in, and the network has not answered yet.
fn entering() -> (Chip, Shared) {
    let (mut chip, fake) = started(Model::W8897);
    chip.perform(&Action::Join(network(HOME, &[]))).unwrap();
    ask(&mut chip, &[]);
    assert!(read(&mut chip).is_empty());
    (chip, fake)
}

/// It is in, in a network with those elements and that security.
fn inside(model: Model, elements: &[u8], security: &[u8]) -> (Chip, Shared) {
    let (mut chip, fake) = started(model);
    let band = if elements.is_empty() { HOME } else { FAR };
    chip.perform(&Action::Join(network(band, elements)))
        .unwrap();
    ask(&mut chip, security);
    read(&mut chip);
    fake.borrow_mut()
        .program
        .answer_entry([0x11, 0, 0xC001], &[]);
    assert_eq!(read(&mut chip)[0].0[0], 0x10);
    (chip, fake)
}

fn read(chip: &mut Chip) -> Vec<(Vec<u8>, Heard)> {
    let mut all = Vec::new();
    for _ in 0..4 {
        for one in chip.receive().unwrap() {
            match one {
                Report::Frame(frame, heard) => all.push((frame, heard)),
                _ => panic!("something else"),
            }
        }
    }
    all
}

fn data(priority: Option<u8>, protocol: [u8; 2], body: &[u8]) -> Vec<u8> {
    let mut frame = start(8);
    if let Some(priority) = priority {
        frame[0] = 0x88;
        frame.extend([priority, 0]);
    }
    frame.extend([0xAA, 0xAA, 3, 0, 0, 0]);
    frame.extend(protocol);
    frame.extend(body);
    frame
}

const KEYS: [u8; 2] = [0x88, 0x8E];
const IP: [u8; 2] = [8, 0];

#[test]
fn nothing_goes_out_in_the_clear() {
    let (mut chip, fake) = inside(Model::W8897, &[], &security(4, 4, 2));
    let sent = |chip: &mut Chip, protocol| {
        send(chip, data(None, protocol, &[1; 30]));
        std::mem::take(&mut fake.borrow_mut().program.sent).len()
    };
    assert_eq!(sent(&mut chip, IP), 0);
    assert_eq!(sent(&mut chip, KEYS), 1);
    chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
        .unwrap();
    assert_eq!(sent(&mut chip, IP), 0);
    chip.perform(&Action::Install(key(KeyKind::Group, 1)))
        .unwrap();
    assert_eq!(sent(&mut chip, IP), 1);
    // Out of the network, nothing at all.
    chip.perform(&Action::Leave).unwrap();
    assert_eq!(sent(&mut chip, KEYS), 0);
}

/// The ring fills, and the messages of the keys go before what waits.
#[test]
fn a_card_that_does_not_finish() {
    let (mut chip, fake) = inside(Model::W8897, &[], &[]);
    fake.borrow_mut().is_stopped = true;
    for count in 0..400u16 {
        send(&mut chip, data(None, IP, &count.to_le_bytes()));
    }
    send(&mut chip, data(None, KEYS, &[9]));
    fake.borrow_mut().resume();
    for _ in 0..30 {
        chip.receive().unwrap();
    }
    let sent = std::mem::take(&mut fake.borrow_mut().program.sent);
    // What there is in the ring, and what can wait.
    assert_eq!(sent.len(), 32 + 256 + 1);
    assert_eq!(sent[32].ethernet[12..], [0x88, 0x8E, 9]);
    let counts = sent.iter().filter(|one| one.mark == 0);
    let counts = counts.map(|one| u16::from_le_bytes([one.ethernet[14], one.ethernet[15]]));
    assert!(counts.eq(0..288));
}

/// A key is not put until the last message has gone out, but it is not waited for forever.
#[test]
fn the_last_message_goes_out_first() {
    for hides_marks in [false, true] {
        let (mut chip, fake) = inside(Model::W8897, &[], &security(4, 4, 2));
        fake.borrow_mut().program.how.hides_marks = hides_marks;
        fake.borrow_mut().is_stopped = true;
        send(&mut chip, data(None, KEYS, &[1]));
        if !hides_marks {
            fake.borrow_mut().resume();
        }
        let before = fake.borrow().now;
        chip.perform(&Action::Install(key(KeyKind::Pairwise, 0)))
            .unwrap();
        let waited = fake.borrow().now - before;
        assert_eq!(waited >= 500, hides_marks, "{waited}");
        assert!(waited < 600);
        assert!(fake.borrow().program.pairwise.is_some());
    }
}

#[test]
fn priorities() {
    let elements = fast(36, 0, false);
    let (mut chip, fake) = inside(Model::W8997, &elements, &[]);
    let sent = |chip: &mut Chip, priority| {
        send(chip, data(Some(priority), IP, &[1]));
        fake.borrow_mut().program.sent.pop().unwrap().priority
    };
    for priority in 0..8 {
        assert_eq!(sent(&mut chip, priority), priority);
    }
    // The network closes the usual one to those without permission.
    fake.borrow_mut().program.news(0x17, &[]);
    read(&mut chip);
    for (priority, expected) in [(0, 1), (3, 1), (2, 2), (5, 5), (6, 6)] {
        assert_eq!(sent(&mut chip, priority), expected);
    }
    // And it wants nothing to be sent, for a while or without saying until when.
    let pause = |is_paused: u8| {
        let value = [&NETWORK[..], &[is_paused, 0]].concat();
        fake.borrow_mut().program.news(0x55, &piece(0x194, &value));
    };
    for says_it in [true, false] {
        pause(1);
        read(&mut chip);
        send(&mut chip, data(None, IP, &[1]));
        read(&mut chip);
        assert!(fake.borrow().program.sent.is_empty());
        if says_it {
            pause(0);
        } else {
            fake.borrow_mut().now += 5000;
        }
        read(&mut chip);
        assert_eq!(std::mem::take(&mut fake.borrow_mut().program.sent).len(), 1);
    }
}

/// An Ethernet frame for that one, as it comes from the network.
fn ethernet(to: Mac, number: u8) -> Vec<u8> {
    [&to[..], &OTHER, &[8, 0, number]].concat()
}

fn arrived(chip: &mut Chip) -> Vec<u8> {
    let all = read(chip).into_iter();
    all.map(|(frame, heard)| {
        assert_eq!(heard.signal, -45);
        assert_eq!(frame[..32][24..], [0xAA, 0xAA, 3, 0, 0, 0, 8, 0]);
        frame[32]
    })
    .collect()
}

#[test]
fn several_in_a_row() {
    let (mut chip, fake) = inside(Model::W8897, &fast(36, 0, false), &[]);
    let hear = |number: u16, priority, to| {
        let frame = ethernet(to, number as u8);
        fake.borrow_mut()
            .program
            .arrives(0, number, priority, &frame);
    };
    // Without having said anything, they are given as they come.
    for number in [7, 5, 6] {
        hear(number, 5, OWN);
    }
    assert_eq!(arrived(&mut chip), [7, 5, 6]);
    let mut asks = vec![0];
    asks.extend(NETWORK);
    asks.extend([3, 3 | 5 << 2, 0, 0, 0, 10, 0]);
    fake.borrow_mut().program.news(0x33, &asks);
    assert!(read(&mut chip).is_empty());
    let (number, answer) = fake.borrow().program.orders.last().unwrap().clone();
    assert_eq!((number, answer[8], answer[9], answer[11]), (0xCF, 0, 0, 16));
    for number in [10, 12, 13, 11, 15, 16] {
        hear(number, 5, OWN);
    }
    hear(1, 0, OWN);
    hear(2, 5, EVERYONE);
    assert_eq!(arrived(&mut chip), [10, 11, 12, 13, 1, 2]);
    // 14 is not coming: after a while it is given up.
    fake.borrow_mut().now += 100;
    assert_eq!(arrived(&mut chip), [15, 16]);
    // The network says that 17 is not coming, and the chip says the same of 19.
    hear(18, 5, OWN);
    fake.borrow_mut().program.arrives(0xE7, 18, 5, &[]);
    hear(20, 5, OWN);
    assert_eq!(arrived(&mut chip), [18]);
    let value = [&NETWORK[..], &[5, 0, 19, 0, 1, 0, 1]].concat();
    fake.borrow_mut().program.news(0x59, &piece(0x199, &value));
    assert_eq!(arrived(&mut chip), [20]);
    // Several in one only have a number.
    let inside = |number: u8| {
        let mut all = [&OWN[..], &OTHER, &[0, 9, 0xAA, 0xAA, 3, 0, 0, 0, 8, 0]].concat();
        all.push(number);
        all
    };
    let both = [&inside(21)[..], &[0], &inside(22)].concat();
    fake.borrow_mut().program.arrives(0xE6, 21, 5, &both);
    hear(22, 5, OWN);
    assert_eq!(arrived(&mut chip), [21, 22, 22]);
    // It ends, with one still waiting.
    hear(24, 5, OWN);
    assert!(arrived(&mut chip).is_empty());
    let mut ends = vec![0];
    ends.extend(NETWORK);
    ends.extend(halves(&[1 << 11 | 5 << 12, 1]));
    ends.push(0);
    fake.borrow_mut().program.news(0x34, &ends);
    assert_eq!(arrived(&mut chip), [24]);
}

#[test]
fn what_is_sent_in_a_row() {
    let orders = |fake: &Shared| {
        let fake = fake.borrow();
        let all = fake.program.orders.iter();
        all.filter(|one| one.0 == 0xCE).count()
    };
    let (mut chip, fake) = inside(Model::W8897, &fast(36, 0, false), &[]);
    for count in 1..40 {
        send(&mut chip, data(Some(0), IP, &[1]));
        chip.receive().unwrap();
        assert_eq!(orders(&fake), usize::from(count >= 16));
    }
    // It has not been used for a while.
    let idle = [&[0][..], &NETWORK, &[1]].concat();
    fake.borrow_mut().program.news(0x37, &idle);
    read(&mut chip);
    let (number, ends) = fake.borrow().program.orders.last().unwrap().clone();
    assert_eq!((number, &ends[7..11]), (0xD0, &[0, 8, 39, 0][..]));
    // In one without 802.11n it is not asked for.
    let (mut chip, fake) = inside(Model::W8897, &[], &[]);
    for _ in 0..40 {
        send(&mut chip, data(None, IP, &[1]));
        chip.receive().unwrap();
    }
    assert_eq!(orders(&fake), 0);
}

#[test]
fn what_comes_in() {
    let (mut chip, fake) = inside(Model::W8897, &[], &[]);
    for to in [OWN, EVERYONE, OTHER] {
        let frame = ethernet(to, 1);
        fake.borrow_mut().program.arrives(0, 1, 0, &frame);
    }
    let all = read(&mut chip);
    let targets: Vec<&[u8]> = all.iter().map(|(frame, _)| &frame[4..10]).collect();
    assert_eq!(targets, [&OWN[..], &EVERYONE]);
    for (frame, heard) in &all {
        assert_eq!(frame[..4], [8, 2, 0, 0]);
        assert_eq!((&frame[10..16], &frame[16..22]), (&NETWORK[..], &OTHER[..]));
        assert_eq!((heard.channel, heard.was_protected), (HOME, false));
    }
    // Each one with its number, so that none seems a repetition.
    assert_ne!(all[0].0[22..24], all[1].0[22..24]);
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
    for has_new_keys in [true, false] {
        let (mut chip, fake) = started_with(Model::W8897, |fake| {
            fake.program.how.has_new_keys = has_new_keys;
        });
        let install = |chip: &mut Chip, one| chip.perform(&Action::Install(one)).unwrap();
        // Without a network there is nowhere to put it.
        install(&mut chip, key(KeyKind::Pairwise, 0));
        chip.perform(&Action::Join(network(HOME, &[]))).unwrap();
        install(&mut chip, key(KeyKind::Pairwise, 0));
        ask(&mut chip, &security(4, 4, 6));
        read(&mut chip);
        fake.borrow_mut()
            .program
            .answer_entry([0x11, 0, 0xC001], &[]);
        read(&mut chip);
        install(&mut chip, key(KeyKind::Pairwise, 0));
        install(&mut chip, key(KeyKind::Group, 1));
        install(&mut chip, key(KeyKind::Management, 4));
        {
            let fake = fake.borrow();
            let own = fake.program.management.as_ref().unwrap();
            let counter = [1, 2, 3, 4, 5, 6, 0, 0];
            if has_new_keys {
                assert_eq!((own.number, own.counter), (Some(4), Some(counter)));
                assert_eq!((&own.key[..], fake.program.chosen), (&[5; 16][..], Some(4)));
            } else {
                assert_eq!(own.key, [&counter[..], &[5; 16]].concat());
                assert_eq!(fake.program.chosen, None);
            }
        }
        // What is for everyone is not protected with the same one.
        for to in [OWN, EVERYONE] {
            fake.borrow_mut().program.arrives(0, 1, 0, &ethernet(to, 1));
            assert!(read(&mut chip)[0].1.was_protected);
        }
        // One that the chip does not want has to be known.
        fake.borrow_mut().program.how.refuses = vec![0x5E];
        let result = chip.perform(&Action::Install(key(KeyKind::Group, 2)));
        assert_eq!(result, Err(Failure::Refused));
    }
}

#[test]
fn garbage_in_the_news() {
    const TURNS: usize = 200;
    let mut numbers = Dice(0xBAD);
    let kinds = [0x58, 0x33, 0x34, 0x37, 0x55, 0x59, 0x17, 0x74, 0x5F, 0x1234];
    for session in 0..100 {
        let (mut chip, fake) = inside(Model::W8897, &fast(36, 5, true), &[]);
        for _ in 0..TURNS {
            let number = numbers.next();
            let kind = kinds[number as usize % kinds.len()];
            let mut body = dice(number | 1, number as usize >> 8 & 0x7F);
            if number >> 16 & 1 != 0 && body.len() > 20 {
                body[1..7].copy_from_slice(&NETWORK);
            }
            if number >> 17 & 1 != 0 && body.len() > 20 {
                // Something that seems right until it is looked at.
                let size = body.len() as u16 - 11;
                let (at, inner) = if kind == 0x58 { (7, 0x156) } else { (0, 0x199) };
                body[4..6].copy_from_slice(&(size + 4).to_le_bytes());
                body[at..at + 4].copy_from_slice(&halves(&[inner, size]));
                if kind == 0x59 {
                    body[4..10].copy_from_slice(&NETWORK);
                    body[10] = 5;
                }
            }
            fake.borrow_mut().program.news(kind, &body);
            fake.borrow_mut().now += 3;
            chip.receive().unwrap();
            if number >> 18 & 0xF == 0 {
                chip.perform(&Action::Scan(Vec::new())).unwrap();
            }
        }
        // What it was looking for ends.
        for _ in 0..500 {
            fake.borrow_mut().now += 10;
            chip.receive().unwrap();
        }
        // Those that say that it is out, without anything else or with too much.
        let kind = [3, 8, 9, 0x50][session % 4];
        if kind != 0x50 {
            fake.borrow_mut().program.forget_network();
        }
        fake.borrow_mut().program.news(kind, &dice(1, session));
        let mut all = Vec::new();
        for _ in 0..3 {
            all.extend(chip.receive().unwrap());
        }
        let is_out = |one: &Report| match one {
            Report::Lost => true,
            Report::Frame(frame, _) => frame[0] == 0xC0,
            _ => false,
        };
        assert_eq!(all.iter().filter(|one| is_out(one)).count(), 1);
    }
}

#[test]
fn garbage_in_the_rings() {
    let mut numbers = Dice(0xFACE);
    let (mut chip, fake) = inside(Model::W8897, &fast(36, 5, true), &[]);
    for _ in 0..20_000 {
        let number = numbers.next();
        let size = number as usize >> 4 & 0xFF;
        let mut data = dice(number | 1, size + 4);
        let is_news = number & 1 != 0;
        let says = [size as u16 + 4, number as u16, 0, 4, 5, 4096][number as usize >> 12 & 3];
        data[..2].copy_from_slice(&says.to_le_bytes());
        data[2..4].copy_from_slice(&[if is_news { 3 } else { 0 }, 0]);
        if is_news && size > 4 {
            // That its program has failed is believed.
            data[4] &= 0x0F;
        } else if size > 30 {
            data[4..12].copy_from_slice(&[
                0,
                0,
                number as u8 & 0x3F,
                0,
                19,
                0,
                0xE0 | number as u8 >> 5,
                0,
            ]);
        }
        fake.borrow_mut().scribble(is_news, &data);
        fake.borrow_mut().now += 1;
        chip.receive().unwrap();
    }
    // Places that cannot be.
    for which in 0..3 {
        let (mut chip, fake) = inside(Model::W8897, &[], &[]);
        fake.borrow_mut().is_mad(which);
        assert!(matches!(chip.receive(), Err(Failure::Nonsense)), "{which}");
    }
}

/// It is taken out at any moment, and it is always known.
#[test]
fn it_is_taken_out() {
    for count in 0..120 {
        let mut world = World::new(started(Model::W8897), Some(Method::Password));
        world.find();
        world.join();
        world.fake.borrow_mut().goes_after = Some(count);
        let mut result = Ok(());
        for turn in 0..100 {
            let action = match turn % 3 {
                0 => Action::Scan(Vec::new()),
                1 => Action::Send {
                    frame: data(None, IP, &[1]),
                    is_protected: true,
                },
                _ => Action::Install(key(KeyKind::Group, 1)),
            };
            let done = world.chip.perform(&action);
            result = done.and_then(|()| world.chip.receive().map(|_| ()));
            if result.is_err() {
                break;
            }
        }
        assert_eq!(result, Err(Failure::Bus(Gone)), "{count}");
        world.chip.stop();
        assert_eq!(world.chip.step(), Step::Open);
    }
}
