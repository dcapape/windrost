//! Hubs that are made up, with what is plugged into them, and where each thing is.

use usb::hub::Hub;
use usb::{Place, Speed, Talk, Translator, Wrong};

#[derive(Debug, PartialEq)]
enum Failure {
    Refused([u8; 8]),
    Wrong(Wrong),
}

impl From<Wrong> for Failure {
    fn from(wrong: Wrong) -> Self {
        Self::Wrong(wrong)
    }
}

#[derive(Default, Clone)]
struct Port {
    has_power: bool,
    device: Option<Device>,
    is_enabled: bool,
    changes: u16,
    /// When it ends being reset.
    ready_at: Option<u64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Device {
    Works(Speed),
    /// It never ends being reset.
    Stuck,
    /// It is taken out while it is being reset.
    Leaves,
}

struct Fake {
    speed: Speed,
    now: u64,
    depth: Option<u8>,
    ports: Vec<Port>,
    own_changes: u8,
    descriptor: Vec<u8>,
}

impl Fake {
    fn new(speed: Speed, count: u8) -> Self {
        let kind = if speed == Speed::Super { 0x2A } else { 0x29 };
        let mut descriptor = vec![9, kind, count, 0b0100_0000, 0, 75, 100, 0, 0xFF];
        if speed == Speed::Super {
            descriptor = vec![12, kind, count, 0, 0, 75, 100, 4, 0, 0, 0, 0];
        }
        Self {
            speed,
            now: 0,
            depth: None,
            ports: vec![Port::default(); count.into()],
            own_changes: 0,
            descriptor,
        }
    }

    fn plug(&mut self, port: u8, device: Option<Device>) {
        let port = &mut self.ports[usize::from(port) - 1];
        port.device = device;
        port.changes |= 1;
        port.is_enabled = false;
    }

    fn state(&self, port: &Port) -> u16 {
        let is_fast = self.speed == Speed::Super;
        let mut state = u16::from(port.has_power) << if is_fast { 9 } else { 8 };
        // Without power it does not see anything.
        if let Some(device) = port.device
            && port.has_power
        {
            state |= 1 | u16::from(port.is_enabled) << 1 | u16::from(port.ready_at.is_some()) << 4;
            state |= match device {
                Device::Works(Speed::Low) => 1 << 9,
                Device::Works(Speed::High) => 1 << 10,
                _ => 0,
            };
        }
        state
    }
}

impl Talk for Fake {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Failure> {
        let refused = Err(Failure::Refused(request));
        assert_eq!(usize::from(request[6]), data.len());
        let is_fast = self.speed == Speed::Super;
        let mut answer = |what: &[u8]| {
            let size = what.len().min(data.len());
            data[..size].copy_from_slice(&what[..size]);
            Ok(size)
        };
        match request {
            [0x20, 12, depth, 0, 0, 0, 0, 0] if is_fast => self.depth = Some(depth),
            [0xA0, 6, 0, kind, 0, 0, _, 0] if kind == self.descriptor[1] => {
                assert_eq!(self.depth.is_some(), is_fast);
                return answer(&self.descriptor);
            }
            [0xA0, 0, 0, 0, 0, 0, 4, 0] => return answer(&[0, 0, self.own_changes, 0]),
            [0x20, 1, which @ 0..2, 0, 0, 0, 0, 0] => self.own_changes &= !(1 << which),
            [0xA3 | 0x23, how, what, 0, number, 0, ..] => {
                let Some(at) = usize::from(number).checked_sub(1) else {
                    return refused;
                };
                if at >= self.ports.len() {
                    return refused;
                }
                if (how, what) == (0, 0) {
                    let port = &self.ports[at];
                    let all = [self.state(port).to_le_bytes(), port.changes.to_le_bytes()];
                    return answer(&all.concat());
                }
                let port = &mut self.ports[at];
                match (how, what) {
                    (3, 8) => port.has_power = true,
                    (3, 4) if port.device.is_some() && port.has_power => {
                        port.ready_at = Some(self.now + 25);
                    }
                    (1, 1) if !is_fast => port.is_enabled = false,
                    (1, 16..=20) => port.changes &= !(1 << (what - 16)),
                    (1, 29) if is_fast => port.changes &= !(1 << 5),
                    (1, 25) if is_fast => port.changes &= !(1 << 6),
                    (1, 26) if is_fast => port.changes &= !(1 << 7),
                    _ => return refused,
                }
            }
            _ => return refused,
        }
        Ok(0)
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.now += milliseconds;
        for port in &mut self.ports {
            if port.ready_at.is_none_or(|at| at > self.now) {
                continue;
            }
            match port.device {
                Some(Device::Works(_)) => {
                    port.ready_at = None;
                    port.is_enabled = true;
                    port.changes |= 1 << 4;
                }
                Some(Device::Leaves) => {
                    *port = Port {
                        has_power: true,
                        changes: 1,
                        ..Port::default()
                    };
                }
                Some(Device::Stuck) | None => {}
            }
        }
    }
}

const SPEEDS: [Speed; 3] = [Speed::Full, Speed::High, Speed::Super];

fn started(speed: Speed) -> (Hub, Fake) {
    let mut fake = Fake::new(speed, 4);
    let hub = Hub::read(&mut fake, speed, &Place::of_computer(3)).unwrap();
    hub.start(&mut fake).unwrap();
    assert!(fake.ports.iter().all(|one| one.has_power) && fake.now >= 150);
    (hub, fake)
}

#[test]
fn what_it_is_like() {
    for speed in SPEEDS {
        let (hub, fake) = started(speed);
        // Only the fast ones speak to the slow ones in another way.
        let think = if speed == Speed::High { 2 } else { 0 };
        assert_eq!((hub.count, hub.think), (4, think));
        assert_eq!(fake.depth, (speed == Speed::Super).then_some(0));
    }
    let behind = Place::of_computer(1).inside(2, 1, Speed::Super).unwrap();
    let mut fake = Fake::new(Speed::Super, 4);
    Hub::read(&mut fake, Speed::Super, &behind).unwrap();
    assert_eq!(fake.depth, Some(1));
    // There is no way to say more ports than that.
    let mut fake = Fake::new(Speed::High, 20);
    let hub = Hub::read(&mut fake, Speed::High, &behind).unwrap();
    assert_eq!(hub.count, 15);
}

#[test]
fn one_that_says_nonsense() {
    let changes: [fn(&mut Vec<u8>); 2] = [|all| all[2] = 0, |all| all.truncate(6)];
    for change in changes {
        let mut fake = Fake::new(Speed::High, 4);
        change(&mut fake.descriptor);
        let read = Hub::read(&mut fake, Speed::High, &Place::of_computer(1));
        assert_eq!(read, Err(Failure::Wrong(Wrong::Nonsense)));
    }
}

#[test]
fn plugging_and_unplugging() {
    for speed in SPEEDS {
        let (hub, mut fake) = started(speed);
        assert_eq!(hub.look(&mut fake, 2), Ok((false, false)));
        fake.plug(2, Some(Device::Works(speed)));
        fake.own_changes = 0b11;
        assert_eq!(hub.look(&mut fake, 2), Ok((true, true)));
        assert_eq!(hub.reset(&mut fake, 2), Ok(speed));
        // Nothing is left to say, or it would say it forever.
        hub.look_at_itself(&mut fake).unwrap();
        assert_eq!((fake.ports[1].changes, fake.own_changes), (0, 0));
        assert_eq!(hub.look(&mut fake, 2), Ok((true, false)));
        // Another one, before looking.
        fake.plug(2, None);
        fake.plug(2, Some(Device::Works(speed)));
        assert_eq!(hub.look(&mut fake, 2), Ok((true, true)));
        fake.plug(2, None);
        assert_eq!(hub.look(&mut fake, 2), Ok((false, true)));
        assert_eq!(hub.look(&mut fake, 1), Ok((false, false)));

        // Anything else that has changed is also cleared.
        fake.ports[2].changes = if speed == Speed::Super { 0xF8 } else { 0x1E };
        assert_eq!(hub.look(&mut fake, 3), Ok((false, false)));
        assert_eq!(fake.ports[2].changes, 0);
    }
}

#[test]
fn how_fast_each_one_goes() {
    let (hub, mut fake) = started(Speed::High);
    for speed in [Speed::Low, Speed::Full, Speed::High] {
        fake.plug(1, Some(Device::Works(speed)));
        assert_eq!(hub.reset(&mut fake, 1), Ok(speed));
    }
    hub.silence(&mut fake, 1).unwrap();
    assert!(!fake.ports[0].is_enabled);
    let (hub, mut fake) = started(Speed::Super);
    fake.plug(1, Some(Device::Works(Speed::Super)));
    assert_eq!(hub.reset(&mut fake, 1), Ok(Speed::Super));
    // Those are not asked for it: they would refuse.
    hub.silence(&mut fake, 1).unwrap();
}

#[test]
fn those_that_do_not_work() {
    for speed in SPEEDS {
        let (hub, mut fake) = started(speed);
        fake.plug(1, Some(Device::Stuck));
        fake.plug(2, Some(Device::Leaves));
        for port in [1, 2] {
            hub.look(&mut fake, port).unwrap();
        }
        let start = fake.now;
        let failed = |wrong| Err(Failure::Wrong(wrong));
        assert_eq!(hub.reset(&mut fake, 1), failed(Wrong::Silent));
        assert!((500..2000).contains(&(fake.now - start)));
        assert_eq!(hub.reset(&mut fake, 2), failed(Wrong::Gone));
        // That it is gone is still to be seen.
        assert_eq!(hub.look(&mut fake, 2), Ok((false, true)));
    }
}

#[test]
fn places() {
    let computer = Place::of_computer(3);
    let first = computer.inside(1, 7, Speed::High).unwrap();
    let second = first.inside(4, 9, Speed::Full).unwrap();
    assert_eq!([computer, first, second].map(|one| one.depth()), [0, 1, 2]);
    assert_eq!([computer, first, second].map(|one| one.route), [0, 1, 0x41]);
    assert_eq!(second.to_string(), "3.1.4");
    // Behind a slow hub, whoever speaks to it is still the fast one.
    let translator = Some(Translator { slot: 7, port: 1 });
    assert_eq!([first, second].map(|one| one.translator), [translator; 2]);
    // And another fast one speaks to its own.
    let third = first.inside(2, 8, Speed::High).unwrap();
    assert_eq!(third.translator, Some(Translator { slot: 8, port: 2 }));
    // From a slow hub to the computer nobody has to speak in another way.
    assert_eq!(computer.inside(1, 1, Speed::Full).unwrap().translator, None);

    assert!(first.is_behind(&computer) && second.is_behind(&computer));
    assert!(second.is_behind(&first) && !first.is_behind(&second));
    assert!(!first.is_behind(&first) && !first.is_behind(&Place::of_computer(2)));
    let other = computer.inside(2, 7, Speed::High).unwrap();
    assert!(!second.is_behind(&other));
    let (hub, port) = second.hub().unwrap();
    assert!(hub.is_same(&first) && port == 4);
    assert_eq!(computer.hub(), None);

    // There is no room for more.
    let mut last = computer;
    for _ in 0..5 {
        last = last.inside(15, 1, Speed::High).unwrap();
    }
    assert_eq!((last.route, last.depth()), (0xF_FFFF, 5));
    assert_eq!(last.inside(1, 1, Speed::High), None);
    assert_eq!(computer.inside(0, 1, Speed::High), None);
    assert_eq!(computer.inside(16, 1, Speed::High), None);
}
