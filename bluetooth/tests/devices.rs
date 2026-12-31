//! The whole library against the made-up radio.

use bluetooth::hci::failure;
use bluetooth::hid::Input;
use bluetooth::host::{Answer, Asked, Device, Host, Power};
use bluetooth::simulator::{self as fake, Simulator};
use bluetooth::{Address, saved, service};

struct World {
    host: Host,
    radio: Simulator,
    now: u64,
    inputs: Vec<Input>,
}

fn random() -> Option<u64> {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    static LAST: AtomicU64 = AtomicU64::new(1);
    Some(LAST.fetch_add(0x9E37_79B9_7F4A_7C15, Relaxed))
}

impl World {
    fn new() -> Self {
        let mut world = Self {
            host: Host::new(random),
            radio: Simulator::default(),
            now: 1000,
            inputs: Vec::new(),
        };
        world.host.start();
        world.wait(1000);
        assert_eq!(world.host.power, Power::On);
        world
    }

    fn step(&mut self) {
        self.now += 10;
        self.radio.tick(self.now);
        self.host.tick(self.now);
        loop {
            let mut is_quiet = true;
            while let Some(packet) = self.host.send_next() {
                self.radio.receive(&packet);
                is_quiet = false;
            }
            while let Some(packet) = self.radio.send_next() {
                self.host.receive(&packet, self.now);
                is_quiet = false;
            }
            if is_quiet {
                break;
            }
        }
        self.inputs.extend(self.host.take_inputs());
    }

    fn wait(&mut self, milliseconds: u64) {
        for _ in 0..milliseconds / 10 {
            self.step();
        }
    }

    #[track_caller]
    fn until(&mut self, what: impl Fn(&Self) -> bool) {
        for _ in 0..2000 {
            if what(self) {
                return;
            }
            self.step();
        }
        panic!("{:#?}\n{:#?}", self.host.devices(), self.radio.log);
    }

    #[track_caller]
    fn device(&self, address: Address) -> &Device {
        self.host.device(address).expect("it is not there")
    }

    fn find(&mut self) {
        self.host.search(12_000);
        self.until(|world| !world.host.is_searching());
    }

    #[track_caller]
    fn pair(&mut self, address: Address) {
        assert!(self.host.pair(address));
        self.until(|world| world.device(address).task.is_none());
        assert_eq!(self.device(address).trouble, 0, "{:#?}", self.radio.log);
        assert!(self.device(address).is_paired());
    }

    /// As if the computer were turned off and on.
    fn restart(&mut self) {
        let words = self.host.save(true);
        let (_, devices) = saved::read(&words).unwrap();
        self.host = Host::new(random);
        self.host.restore(devices);
        self.host.start();
        self.wait(500);
        assert_eq!(self.host.power, Power::On);
    }
}

#[test]
fn looking_around() {
    let mut world = World::new();
    assert_eq!(world.host.radio.address, fake::RADIO);
    assert!(world.radio.log.contains(&"name windrost".into()));
    world.find();
    let mut names: Vec<_> = world
        .host
        .devices()
        .iter()
        .map(|device| device.name.as_str())
        .collect();
    names.sort_unstable();
    let expected = [
        "Altavoz de prueba",
        "Móvil de prueba",
        "Ratón antiguo",
        "Ratón de bajo consumo",
        "Teclado de prueba",
        "Termómetro",
    ];
    assert_eq!(names, expected);
    // Those that are not paired are not remembered for ever.
    world.wait(200_000);
    assert!(world.host.devices().is_empty());
}

#[test]
fn keyboard() {
    let mut world = World::new();
    world.find();
    assert!(world.host.pair(fake::KEYBOARD));
    // While it is looking for them, it stops.
    world.until(|world| world.host.question().is_some());
    let question = *world.host.question().unwrap();
    assert_eq!(
        (question.address, question.asked),
        (fake::KEYBOARD, Asked::Show(246_810))
    );
    world.until(|world| world.device(fake::KEYBOARD).is_working);
    assert_eq!(
        (world.device(fake::KEYBOARD).trouble, world.host.question()),
        (0, None)
    );
    assert_eq!(
        world.device(fake::KEYBOARD).services,
        [service::HUMAN_INTERFACE]
    );
    assert!(world.host.take_needs_saving());
    world.host.set_lights(2);
    world.radio.press(fake::KEYBOARD, 2, 0x0B, 100);
    world.wait(300);
    let key = |code, is_down| Input::Key(code, false, is_down);
    assert_eq!(
        world.inputs,
        [
            key(0x2A, true),
            key(0x23, true),
            key(0x2A, false),
            key(0x23, false)
        ]
    );
    let log = &world.radio.log;
    assert!(
        log.contains(&"Teclado de prueba control [70]".into()),
        "{log:?}"
    );
    assert!(
        log.contains(&"Teclado de prueba lights [a2, 1, 2]".into()),
        "{log:?}"
    );

    // It goes out with a key pressed, and comes back by itself.
    world.inputs.clear();
    world.radio.press(fake::KEYBOARD, 0, 0x04, 20);
    world.wait(40);
    world.radio.turn_off(fake::KEYBOARD);
    world.wait(100);
    assert_eq!(world.inputs, [key(0x1E, true), key(0x1E, false)]);
    assert!(!world.device(fake::KEYBOARD).is_connected);
    world.restart();
    world.radio.device(fake::KEYBOARD).is_on = true;
    world.radio.call(fake::KEYBOARD);
    world.until(|world| world.device(fake::KEYBOARD).is_working);

    world.host.remove(fake::KEYBOARD);
    world.wait(100);
    assert!(world.host.device(fake::KEYBOARD).is_none());
    world.radio.call(fake::KEYBOARD);
    world.wait(100);
    assert_eq!(world.radio.log.last().unwrap(), "nobody answers");
}

#[test]
fn speaker() {
    let mut world = World::new();
    world.find();
    world.pair(fake::SPEAKER);
    assert!(world.device(fake::SPEAKER).is_working && world.host.has_speaker());
    let play = |world: &mut World| {
        world.radio.sound.clear();
        for turn in 0..100 {
            let sample = |at: usize| {
                ((turn * 480 + at) as f64 * 1000.0 * std::f64::consts::TAU / 48000.0).sin()
            };
            let sound: Vec<[i16; 2]> = (0..480)
                .map(|at| [(sample(at) * 9000.0) as i16; 2])
                .collect();
            world.host.play(&sound);
            world.step();
        }
        let heard = &world.radio.sound;
        assert!(heard.len() > 45_000, "{}", heard.len());
        let mut is_up = false;
        let crossings = heard.iter().filter(|&&[left, _]| {
            let was_up = is_up;
            is_up = if was_up { left > -2000 } else { left > 2000 };
            is_up && !was_up
        });
        let crossings = crossings.count();
        let expected = heard.len() / 48;
        assert!(crossings.abs_diff(expected) <= 2, "{crossings} {expected}");
    };
    play(&mut world);
    // With nothing to be heard, it stops sending.
    for _ in 0..600 {
        world.host.play(&[[0; 2]; 480]);
        world.step();
    }
    world.radio.sound.clear();
    world.host.play(&[[0; 2]; 4800]);
    world.wait(100);
    assert!(world.radio.sound.is_empty());
    play(&mut world);

    world.host.disconnect(fake::SPEAKER);
    world.wait(100);
    assert!(!world.host.has_speaker() && !world.device(fake::SPEAKER).is_connected);
    assert!(world.host.connect(fake::SPEAKER));
    world.until(|world| world.host.has_speaker());
    // Now it is the loudspeaker that starts everything.
    world.restart();
    assert!(!world.host.has_speaker());
    world.radio.call(fake::SPEAKER);
    world.until(|world| world.host.has_speaker());
    play(&mut world);

    // It is no longer there.
    world.radio.turn_off(fake::SPEAKER);
    world.wait(50);
    assert!(world.host.connect(fake::SPEAKER));
    world.until(|world| world.device(fake::SPEAKER).task.is_none());
    assert_eq!(world.device(fake::SPEAKER).trouble, failure::PAGE_TIMEOUT);
}

#[test]
fn phone() {
    let mut world = World::new();
    world.find();
    for answer in [Answer::No, Answer::Yes] {
        assert!(world.host.pair(fake::PHONE));
        world.until(|world| world.host.question().is_some());
        assert_eq!(
            world.host.question().unwrap().asked,
            Asked::Compare(246_810)
        );
        assert!(!world.host.answer(fake::SPEAKER, Answer::Yes));
        assert!(world.host.answer(fake::PHONE, answer.clone()));
        world.until(|world| world.device(fake::PHONE).task.is_none());
        let is_good = answer == Answer::Yes;
        let device = world.device(fake::PHONE);
        assert_eq!(
            (device.is_paired(), device.trouble == 0),
            (is_good, is_good)
        );
        world.wait(200);
        // There is nothing in it that can be used here.
        assert!(!world.device(fake::PHONE).is_connected);
    }
    let services = [service::AUDIO_SOURCE, service::NETWORK_ACCESS_POINT];
    assert_eq!(world.device(fake::PHONE).services, services);
    assert!(world.host.connect(fake::PHONE));
    world.until(|world| world.device(fake::PHONE).task.is_none());
    assert_eq!(world.device(fake::PHONE).trouble, failure::NOTHING_TO_USE);
}

#[test]
fn the_phone_starts() {
    let mut world = World::new();
    world.radio.call(fake::PHONE);
    world.wait(100);
    assert_eq!(world.radio.log.last().unwrap(), "nobody answers");
    world.host.set_discoverable(true);
    world.wait(50);
    assert_eq!(world.radio.log.last().unwrap(), "visibility 3");
    world.radio.call(fake::PHONE);
    world.until(|world| world.host.question().is_some());
    // Nobody is there to answer.
    world.wait(31_000);
    assert_eq!(world.host.question(), None);
    assert!(!world.device(fake::PHONE).is_paired());
    world.radio.call(fake::PHONE);
    world.until(|world| world.host.question().is_some());
    world.host.answer(fake::PHONE, Answer::Yes);
    world.until(|world| world.device(fake::PHONE).is_paired());
}

#[test]
fn old_mouse() {
    let mut world = World::new();
    world.find();
    world.pair(fake::OLD_MOUSE);
    world.radio.move_mouse(fake::OLD_MOUSE, [1, 5, 0xFB, 1], 10);
    world.wait(50);
    assert_eq!(world.inputs, [Input::Mouse(5, -5, 1, 1)]);
}

#[test]
fn low_energy() {
    for (is_old, has_screen) in [(false, false), (false, true), (true, false), (true, true)] {
        println!("old: {is_old}, screen: {has_screen}");
        let mut world = World::new();
        (world.radio.is_low_old, world.radio.has_low_screen) = (is_old, has_screen);
        world.find();
        // Its true address is not known yet.
        assert!(world.host.pair(fake::LOW_MOUSE_SEEN));
        if has_screen {
            world.until(|world| world.host.question().is_some());
            assert_eq!(world.host.question().unwrap().asked, Asked::TypeNumber);
            world
                .host
                .answer(fake::LOW_MOUSE_SEEN, Answer::Number(135_790));
        }
        world.until(|world| {
            world
                .host
                .device(fake::LOW_MOUSE)
                .is_some_and(|device| device.is_working)
        });
        assert!(world.host.device(fake::LOW_MOUSE_SEEN).is_none());
        let moves = |world: &mut World| {
            world.inputs.clear();
            world.radio.move_mouse(fake::LOW_MOUSE, [2, 0xFF, 3, 0], 10);
            world.wait(50);
            assert_eq!(world.inputs, [Input::Mouse(-1, 3, 2, 0)]);
        };
        moves(&mut world);
        // It is found again on its own.
        world.restart();
        world.until(|world| world.device(fake::LOW_MOUSE).is_working);
        moves(&mut world);
        // Unless it has been disconnected.
        world.host.disconnect(fake::LOW_MOUSE);
        world.wait(5000);
        assert!(!world.device(fake::LOW_MOUSE).is_connected);
        assert!(world.host.connect(fake::LOW_MOUSE));
        world.until(|world| world.device(fake::LOW_MOUSE).is_working);
        // It no longer knows us, and it is not insisted on.
        world.radio.device(fake::LOW_MOUSE).forget();
        world.restart();
        world.until(|world| world.device(fake::LOW_MOUSE).trouble != 0);
        assert_eq!(world.device(fake::LOW_MOUSE).trouble, failure::KEY_MISSING);
        world.wait(3000);
        assert!(!world.device(fake::LOW_MOUSE).is_connected);
    }
}

#[test]
fn wrong_number() {
    let mut world = World::new();
    world.radio.has_low_screen = true;
    world.find();
    assert!(world.host.pair(fake::LOW_MOUSE_SEEN));
    world.until(|world| world.host.question().is_some());
    world
        .host
        .answer(fake::LOW_MOUSE_SEEN, Answer::Number(135_791));
    world.until(|world| world.device(fake::LOW_MOUSE_SEEN).task.is_none());
    let device = world.device(fake::LOW_MOUSE_SEEN);
    assert_eq!(
        (device.trouble, device.is_paired()),
        (failure::AUTHENTICATION, false)
    );
}

#[test]
fn off_and_silent() {
    let mut world = World::new();
    world.find();
    world.pair(fake::SPEAKER);
    world.host.stop();
    world.wait(100);
    assert!(!world.host.pair(fake::PHONE) && !world.host.has_speaker());
    assert_eq!(world.host.devices().len(), 1);
    world.host.start();
    // The radio is unplugged in the middle.
    for _ in 0..600 {
        world.now += 10;
        world.host.tick(world.now);
        world.host.send_next();
    }
    assert_eq!(world.host.power, Power::Broken);
    world.wait(11_000);
    assert_eq!(world.host.power, Power::On);
}

/// Nothing that comes through the air can bring it down.
#[test]
fn noise() {
    use bluetooth::hci::{Kind, Packet};
    let mut world = World::new();
    world.find();
    world.pair(fake::SPEAKER);
    world.pair(fake::OLD_MOUSE);
    let mut state = 12345u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for turn in 0..300_000u64 {
        let kind = if next() & 1 == 0 {
            Kind::Event
        } else {
            Kind::Data
        };
        let size = next() as usize % 40;
        let mut data: Vec<u8> = (0..size).map(|_| next() as u8).collect();
        if kind == Kind::Data && size > 12 {
            // As if it came from one of those that are connected.
            let inside = size as u16 - 4;
            let channel = [1u16, 0x40, 0x41, 0x42, 0x43, 4, 6][next() as usize % 7];
            data[0] = 0x41 + (next() % 4) as u8;
            data[1] = 0x20;
            data[2..4].copy_from_slice(&inside.to_le_bytes());
            data[4..6].copy_from_slice(&(inside - 4).to_le_bytes());
            data[6..8].copy_from_slice(&channel.to_le_bytes());
        } else if size > 2 {
            data[1] = size as u8 - 2;
        }
        world.host.receive(&Packet { kind, data }, world.now + turn);
        world.host.tick(world.now + turn);
        while world.host.send_next().is_some() {}
        world.host.play(&[[turn as i16; 2]; 48]);
    }
}
