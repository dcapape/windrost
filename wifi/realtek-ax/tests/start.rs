//! Starting the card: with its file, with files that are not right, and with a card that fails.

mod fake;

use fake::Reach;
use fake::board::{Board, slot};
use fake::stick::{Stall, Stick, leave_on, port};
use fake::{SPARE, antennas, file, off, started, whole_fuse};
use wifi::Band;
use wifi_realtek_ax::pci::{Gone, Pci, find};
use wifi_realtek_ax::usb::{self, Bus, Usb};
use wifi_realtek_ax::{Chip, Failure, Model, Step};
use wifi_realtek_ax::{Clock, Link, Queue};

const MODELS: [Model; 6] = [
    Model::Rtl8851b,
    Model::Rtl8852a,
    Model::Rtl8852b,
    Model::Rtl8852bt,
    Model::Rtl8852c,
    Model::Rtl8922a,
];
/// One of each of the two generations, which do each thing in their own way.
const EACH: [Model; 2] = [Model::Rtl8852b, Model::Rtl8922a];
type Way = Pci<Board>;

#[test]
fn it_starts() {
    it_starts_by::<Way>(MODELS.into_iter());
    it_starts_by::<Usb<Stick>>(sticks());
}

fn it_starts_by<L: Reach>(models: impl Iterator<Item = Model>) {
    for model in models {
        let (mut chip, fake) = started::<L>(model);
        assert_eq!((chip.step(), chip.mac()), (Step::Ready, fake::OWN));
        {
            let own = fake.borrow();
            assert_eq!(
                own.stuck
                    .iter()
                    .map(|at| format!("{at:x}"))
                    .collect::<Vec<_>>(),
                [""; 0],
                "{model:?}"
            );
            // Once to know what is written in it, and once more.
            assert_eq!(own.starts, 2);
            // What is only for its board and its version.
            assert_eq!(own.signal_register(file::SIGNAL.0), file::SIGNAL.1);
            for (radio, (at, value)) in file::radios(model)
                .into_iter()
                .take(antennas(model))
                .enumerate()
            {
                assert_eq!(own.radios[radio][&at], value);
                // Its program knows it too.
                let told = own.last(2, 8 + radio as u32, 0).unwrap();
                assert_eq!(told.word(0), (at << 20) | value);
            }
            // The powers of all the speeds: no more than what is allowed everywhere, in halves.
            let (places, speeds): (&[u32], _) = match model {
                // Each of its two halves has its own.
                Model::Rtl8922a => (&[0x1_1FAC, 0x1_5FAC], Some(0x1_1E00)),
                _ => (&[0xD2EC], None),
            };
            for &at in places {
                assert_eq!(own.register(at), 0x1E1E_1E1E, "{at:x}");
            }
            if let Some(at) = speeds {
                assert_eq!(own.register(at), 0x2424_2424);
            }
            // Its crystal, as it is written.
            match model {
                Model::Rtl8851b => {
                    assert_eq!(own.register(0x28C) & 0x7F7F, 0x4040);
                    // What goes after the list of the calibrations.
                    assert_eq!(own.signal_register(0xC60) & 3, 3);
                }
                Model::Rtl8852a => {
                    assert_eq!(own.register(0x280) >> 10 & 0x3FFF, 0x40 << 7 | 0x40);
                }
                _ => assert_eq!(own.side(4), 0x40),
            }
        }
        let bands: Vec<_> = chip.abilities().iter().map(|one| one.0).collect();
        assert_eq!(bands, [Band::Two, Band::Five]);

        // It can be done again, also after it has been turned off.
        chip.start(&file::whole(model)).unwrap();
        chip.stop();
        assert!(!fake.borrow().is_on());
        chip.stop();
        chip.start(&file::whole(model)).unwrap();
        assert_eq!(fake.borrow().starts, 6);
    }
}

#[test]
fn what_it_is_given() {
    // The kind of program that it prefers, for its version; and one that asks for a signature is given
    // the one that it asks for.
    for (lock, signature) in [
        ([0xFF, 0xFF], None),
        ([0xFF, 0x7F], Some(file::SIGNATURES[0])),
        ([0xFF, 0x6E], Some(file::SIGNATURES[1])),
    ] {
        let (mut chip, fake) = off::<Way>(Model::Rtl8852b);
        fake.borrow_mut().fuse[0x5EC..0x5EE].copy_from_slice(&lock);
        fake.borrow_mut().wanted = Some(file::sections(2, signature));
        assert_eq!(
            chip.start(&file::whole(Model::Rtl8852b)),
            Ok(()),
            "{lock:x?}"
        );
    }
    let (mut chip, fake) = off::<Way>(Model::Rtl8852b);
    fake.borrow_mut().wanted = Some(file::sections(9, None));
    assert_eq!(
        chip.start(&file::whole(Model::Rtl8852b)),
        Err(Failure::Refused)
    );
    assert!(!fake.borrow().is_on());
}

#[test]
fn bad_files() {
    EACH.into_iter().for_each(bad_files_of);
}

fn bad_files_of(model: Model) {
    let whole = file::whole(model);
    let sizes = (0..200).chain((200..whole.len()).step_by(997));
    for size in sizes {
        let (mut chip, fake) = off::<Way>(model);
        assert_eq!(chip.start(&whole[..size]), Err(Failure::File), "{size}");
        assert!(!fake.borrow().is_on());
    }
    // With any of the first bytes changed, or any of those that say what each part is, it may be worth
    // or not, but nothing else happens.
    let program = 16 + 3 * 16;
    let chosen = u32::from_le_bytes(whole[16 + 2 * 16 + 4..][..4].try_into().unwrap()) as usize;
    for at in (0..program + 64)
        .chain((chosen..chosen + 128).step_by(3))
        .chain(whole.len() - 640..whole.len() - 560)
    {
        for bits in [1, 0x80, 0xFF] {
            let mut file = whole.clone();
            file[at] ^= bits;
            let (mut chip, _) = off::<Way>(model);
            let _ = chip.start(&file);
        }
    }
}

#[test]
fn a_card_that_is_not_as_it_should_be() {
    EACH.into_iter().for_each(as_it_should_not_be);
}

fn as_it_should_not_be(model: Model) {
    // Without an address, it is given one.
    let (mut chip, fake) = off::<Way>(model);
    if model == Model::Rtl8922a {
        fake.borrow_mut().forget_address();
    } else {
        let mut map = whole_fuse();
        map[0x400..0x406].fill(0xFF);
        fake.borrow_mut().write_fuse(&map);
    }
    chip.start(&file::whole(model)).unwrap();
    let mut spare = SPARE;
    spare[0] = 0x32;
    assert_eq!(chip.mac(), spare);

    // Written in a way that nobody knows.
    let (mut chip, fake) = off::<Way>(model);
    fake.borrow_mut().fuse[4..0x4C0].fill(0);
    let result = chip.start(&file::whole(model));
    assert!(
        matches!(
            result,
            Ok(()) | Err(Failure::Nonsense | Failure::Model(0xFF))
        ),
        "{result:?}"
    );

    // Its program does not answer.
    let (mut chip, fake) = off::<Way>(model);
    fake.borrow_mut().is_mute = true;
    assert_eq!(chip.start(&file::whole(model)), Err(Failure::Silent));
    assert_eq!(chip.step(), Step::FindOut);
    assert!(!fake.borrow().is_on());
}

/// It is taken out at any moment.
#[test]
fn it_is_taken_out() {
    it_is_taken_out_by::<Way>(|failure| matches!(failure, Failure::Bus(Gone) | Failure::Silent));
    it_is_taken_out_by::<Usb<Stick>>(|failure| matches!(failure, Failure::Bus(Stall)));
}

fn it_is_taken_out_by<L: Reach>(is_known: fn(&Failure<L::Error>) -> bool) {
    for model in EACH {
        one_is_taken_out::<L>(model, is_known);
    }
}

fn one_is_taken_out<L: Reach>(model: Model, is_known: fn(&Failure<L::Error>) -> bool) {
    let mut left = 1;
    loop {
        let (mut chip, fake) = off::<L>(model);
        fake.borrow_mut().left = left;
        let start = fake.borrow().now;
        let result = chip.start(&file::whole(model));
        if fake.borrow().left > 0 {
            assert_eq!(result, Ok(()));
            break;
        }
        assert!(result.as_ref().is_err_and(is_known), "{left}: {result:?}");
        // Nobody waits for ever for one that is not there.
        let took = fake.borrow().now - start;
        assert!(took < 20_000, "{left}: {took}");
        left += 1 + left / 40;
    }
}

/// Those that there are by USB.
fn sticks() -> impl Iterator<Item = Model> {
    MODELS
        .into_iter()
        .filter(|&model| model != Model::Rtl8852bt)
}

/// The radio says anything: it works badly or not at all, but nothing else happens.
#[test]
fn radios_that_say_nonsense() {
    for model in MODELS {
        for seed in 1..=8u64 {
            let (mut chip, fake) = off::<Way>(model);
            fake.borrow_mut().noise = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let _ = chip.start(&file::whole(model));
            for _ in 0..20 {
                fake.borrow_mut().now += 2000;
                let _ = chip.receive();
            }
        }
    }
}

#[test]
fn known_ones() {
    assert_eq!(find(0x10EC, 0xB851), Some(Model::Rtl8851b));
    for product in [0xB852, 0xB85B] {
        assert_eq!(find(0x10EC, product), Some(Model::Rtl8852b));
    }
    assert_eq!(find(0x10EC, 0xB520), Some(Model::Rtl8852bt));
    for product in [0x8922, 0x892B] {
        assert_eq!(find(0x10EC, product), Some(Model::Rtl8922a));
    }
    assert_eq!(find(0x10EC, 0xC822), None);
    assert_eq!(find(0x14C3, 0xB852), None);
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
        for (cut, lock) in [
            (3, [0xFF; 2]),
            (1, [0xFF; 2]),
            (2, [0xFF; 2]),
            (1, [0xFF, 0x7F]),
            (1, [0xFF, 0x6E]),
        ] {
            let (mut chip, fake) = off::<Way>(model);
            fake.borrow_mut().set_cut(cut);
            fake.borrow_mut().fuse[0x5EC..0x5EE].copy_from_slice(&lock);
            let result = chip.start(&file);
            // Some of the files do not have the signatures that a few cards ask for, and with them the
            // guide does not start either.
            let expected = match lock[1] {
                0xFF => Ok(()),
                _ if has_signatures(model) => Ok(()),
                _ => Err(Failure::File),
            };
            assert_eq!(
                result,
                expected,
                "{model:?} {cut} {lock:x?} {:?}",
                chip.step()
            );
        }
    }
}

fn has_signatures(model: Model) -> bool {
    match model {
        Model::Rtl8851b | Model::Rtl8852a | Model::Rtl8852b => false,
        Model::Rtl8852bt | Model::Rtl8852c | Model::Rtl8922a => true,
    }
}

/// One of them adjusts how it hears its link by itself, and has to be told to stay as it is.
#[test]
fn the_link_of_the_newer_one() {
    const PARTS: [u32; 2] = [0x3800, 0x3880];
    for speed in [1, 2, 3] {
        let (board, extra, fake) = slot(Model::Rtl8852c);
        extra.borrow_mut().speed = speed;
        let put = |start: u32, at: u32, value: u32| {
            let place = start + at * 2;
            let mut own = fake.borrow_mut();
            let old = own.register(place);
            let shift = (place & 2) * 8;
            own.set(place & !3, old & !(0xFFFF << shift) | value << shift);
        };
        for start in PARTS {
            // What it has found: 0x15 of one thing, 0xA of another, and 0b11010, as Gray writes it.
            put(start, 0x1F, 0x15 << 8 | 0xA << 4);
            put(start, 0x0D, 1 << 13);
            put(start, 0x24, 1 << 15);
        }
        fake.borrow_mut().set(0x300C, 3 << 16);
        let mut chip = Chip::new(Pci::new(board), Model::Rtl8852c, SPARE);
        chip.start(&file::whole(Model::Rtl8852c)).unwrap();
        let own = fake.borrow();
        let half = |start: u32, at: u32| {
            let place = start + at * 2;
            own.register(place) >> ((place & 2) * 8) & 0xFFFF
        };
        assert_eq!(own.register(0x300C) >> 16 & 3, 3);
        let is_known = speed < 3;
        for start in PARTS {
            assert_eq!(half(start, 0x09) >> 4 & 1, u32::from(is_known), "{speed}");
            assert_eq!(
                half(start, 0x03) >> 1 & 0x1F,
                if is_known { 0x15 } else { 0 }
            );
            assert_eq!(half(start, 0x0B) >> 5 & 0xF, if is_known { 0xA } else { 0 });
            assert_eq!(half(start, 0x0D) >> 13 & 1, u32::from(!is_known));
        }
        for (start, own) in PARTS.into_iter().zip([1, 2]) {
            let is_used = is_known && (speed == own || own == 1);
            assert_eq!(half(start, 0x0C) >> 15, u32::from(is_used), "{speed}");
        }
        // 0b00101 is 6 in the code of Gray.
        let level = half(PARTS[1], 0x24) >> 2 & 0x1F;
        assert_eq!(level, if speed == 2 { 6 } else { 0 });
    }
}

/// And that of wifi 7, in its own places. If it has already been done, it is left as it is.
#[test]
fn the_link_of_the_newest_one() {
    const PARTS: [u32; 2] = [0x3800, 0x3900];
    const SLEEPS: u32 = 0x300C;
    for is_done in [false, true] {
        let (board, _, fake) = slot(Model::Rtl8922a);
        for start in PARTS {
            let mut own = fake.borrow_mut();
            // 0x15 of one thing and 0xA of another, and how it is at the beginning.
            own.set((start + 0x1F * 2) & !3, (0x15 << 8 | 0xA << 4) << 16);
            own.set((start + 0x0D * 2) & !3, 1 << 13 << 16);
            own.set(start + 0x10 * 2, 1 << 5);
            own.set((start + 0x09 * 2) & !3, u32::from(is_done) << 4 << 16);
        }
        fake.borrow_mut().set(SLEEPS, 3 << 16);
        let mut chip = Chip::new(Pci::new(board), Model::Rtl8922a, SPARE);
        chip.start(&file::whole(Model::Rtl8922a)).unwrap();
        let own = fake.borrow();
        for start in PARTS {
            let half = |at: u32| {
                let place = start + at * 2;
                own.register(place & !3) >> ((place & 2) * 8) & 0xFFFF
            };
            let found = [
                half(0x09) >> 4 & 1,
                half(0x03) >> 1 & 0x1F,
                half(0x0B) >> 5 & 0xF,
            ];
            let expected = if is_done { [1, 0, 0] } else { [1, 0x15, 0xA] };
            assert_eq!(found, expected);
            assert_eq!(half(0x0D) >> 13 & 1, u32::from(is_done));
        }
        // It can sleep as before.
        assert_eq!(own.register(SLEEPS) >> 16 & 3, 3);
    }
}

#[test]
fn known_sticks() {
    for (vendor, product, model) in [
        (0x0BDA, 0xB851, Model::Rtl8851b),
        (0x3625, 0x010B, Model::Rtl8851b),
        (0x2357, 0x0141, Model::Rtl8852a),
        (0x0BDA, 0xB832, Model::Rtl8852b),
        (0x35BC, 0x0102, Model::Rtl8852c),
        (0x0BDA, 0x8912, Model::Rtl8922a),
        (0x7392, 0x5822, Model::Rtl8922a),
    ] {
        assert_eq!(usb::find(vendor, product), Some(model));
    }
    assert_eq!(usb::find(0x0BDA, 0xC820), None);
    // This one is only for another thing.
    assert_eq!(usb::find(0x28DE, 0x2432), None);
    assert_eq!(usb::find(0x10EC, 0xB852), None);
}

/// What is only for USB, as each port needs it.
#[test]
fn how_a_port_is_left() {
    for model in sticks() {
        for (packet, kind) in [(1024, 0), (512, 1), (64, 2)] {
            let (stick, port, fake) = port(model);
            port.borrow_mut().packet = packet;
            let is_fast = packet == 1024;
            // It has already been told to go faster, and it cannot.
            fake.borrow_mut().set(0xC4, 0xF << 8);
            let mut chip = Chip::new(Usb::new(stick), model, SPARE);
            // Now and then a request is lost.
            port.borrow_mut().stalls = 3;
            chip.start(&file::whole(model)).unwrap();
            let own = fake.borrow();
            let mut ends: Vec<_> = own.bursts.iter().map(|(&one, &many)| (one, many)).collect();
            ends.sort();
            if model == Model::Rtl8922a {
                // It knows by itself how its port is.
                assert_eq!(ends, []);
                assert_eq!(own.register(0x6004), 0x1F);
            } else {
                assert_eq!(own.register(0x8908) & 0xFF, kind);
                assert_eq!(ends, [5, 6, 7, 9, 10, 11, 12].map(|one| (one, 1)));
            }
            let together = match model {
                Model::Rtl8852c | Model::Rtl8922a => own.register(0x6000),
                _ => own.register(0x8900),
            };
            let expected = match model {
                Model::Rtl8852c | Model::Rtl8922a if is_fast => 0x80FF_0114,
                Model::Rtl8852c | Model::Rtl8922a => 0x80FF_2014,
                _ => 0x8000_2005,
            };
            assert_eq!(together, expected, "{model:?} {packet}");
            // How many pages of its memory the first queue can have, at least and at most.
            let (place, least, most) = match model {
                Model::Rtl8851b => (0x8A10, 18, 210),
                Model::Rtl8852a => (0x8A10, 22, 402),
                Model::Rtl8852b => (0x8A10, 18, 210),
                Model::Rtl8852bt => unreachable!(),
                Model::Rtl8922a if is_fast => (0xB718, 54, 311),
                Model::Rtl8922a => (0xB718, 24, 196),
                Model::Rtl8852c => (0x1710, 18, 344),
            };
            assert_eq!(
                own.register(place) & 0x1FFF_1FFF,
                most << 16 | least,
                "{model:?}"
            );
        }
    }
}

#[test]
fn a_port_that_can_go_faster() {
    for model in sticks() {
        let (stick, port, fake) = port(model);
        port.borrow_mut().can_go_faster = true;
        let mut chip = Chip::new(Usb::new(stick), model, SPARE);
        let result = chip.start(&file::whole(model));
        if model == Model::Rtl8851b {
            assert_eq!(result, Ok(()));
            continue;
        }
        // It goes away, to come back as another one.
        assert_eq!(result, Err(Failure::Bus(Stall)));
        assert!(!fake.borrow().works());
    }
}

/// It was a disk with its own program for Windows, and it has been left on.
#[test]
fn one_that_was_something_else() {
    for model in sticks() {
        let (mut chip, fake) = off::<Usb<Stick>>(model);
        leave_on(&mut fake.borrow_mut());
        chip.start(&file::whole(model)).unwrap();
    }
}

/// Something that only remembers what goes.
#[derive(Default)]
struct Notes(Vec<(usize, Vec<u8>)>, usize);

impl Clock for &mut Notes {
    fn now(&self) -> u64 {
        0
    }
    fn rest(&mut self, _waited: u64) {}
    fn sleep(&mut self, _milliseconds: u64) {}
}

impl Bus for &mut Notes {
    type Error = Stall;
    fn control(&mut self, _request: [u8; 8], data: &mut [u8]) -> Result<usize, Stall> {
        Ok(data.len())
    }
    fn outputs(&self) -> usize {
        self.1
    }
    fn packet(&self) -> usize {
        512
    }
    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Stall> {
        self.0.push((output, data.into()));
        Ok(())
    }
    fn receive(&mut self) -> Result<Option<Vec<u8>>, Stall> {
        Ok(None)
    }
}

#[test]
fn what_fills_its_packets() {
    for (model, before, place) in [
        (Model::Rtl8852b, 24, 8),
        (Model::Rtl8852c, 16, 0),
        (Model::Rtl8922a, 24, 0),
    ] {
        let mut notes = Notes(Vec::new(), 7);
        let mut wire = Usb::new(&mut notes);
        assert_eq!(
            wire.send(Queue::Orders, &[], &[]),
            Err(Failure::SwitchedOff)
        );
        wire.prepare(model, 1).unwrap();
        let mut start = vec![0; before];
        let data = vec![7; 1024 - before];
        start[place..place + 2].copy_from_slice(&(data.len() as u16).to_le_bytes());
        // An order has a little more after it.
        wire.send(Queue::Orders, &start, &data).unwrap();
        // The others say with nothing that they have ended.
        wire.send(Queue::Management, &start, &data).unwrap();
        let [(2, order), (0, frame), (0, end)] = &notes.0[..] else {
            panic!("{:?}", notes.0.len());
        };
        assert_eq!((order.len(), frame.len(), end.len()), (1028, 1024, 0));
        assert_eq!(order[1024..], [0; 4]);
        let said = u16::from_le_bytes([order[place], order[place + 1]]);
        assert_eq!(usize::from(said), data.len() + 4);
    }
    // One without the output that something needs says it.
    let mut notes = Notes(Vec::new(), 6);
    let mut wire = Usb::new(&mut notes);
    wire.prepare(Model::Rtl8852b, 1).unwrap();
    let sent = wire.send(Queue::Voice, &[0; 48], b"hello");
    assert_eq!(sent, Err(Failure::Nonsense));
}
