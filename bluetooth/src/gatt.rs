//! What a low energy device has (ATT and GATT), and using it as a keyboard or a mouse (HOGP). Only in
//! the simple mode: what a device says in its own way is not understood.

use crate::wire::{Reader, Write};
use alloc::vec::Vec;

const ERROR: u8 = 0x01;
const SIZE: u8 = 0x02;
const SIZE_ANSWER: u8 = 0x03;
const FIND: u8 = 0x04;
const FOUND: u8 = 0x05;
const BY_KIND: u8 = 0x08;
const BY_KIND_ANSWER: u8 = 0x09;
#[cfg(any(test, feature = "simulator"))]
const READ: u8 = 0x0A;
#[cfg(any(test, feature = "simulator"))]
const READ_ANSWER: u8 = 0x0B;
const BY_GROUP: u8 = 0x10;
const BY_GROUP_ANSWER: u8 = 0x11;
const WRITE: u8 = 0x12;
const WRITE_ANSWER: u8 = 0x13;
const NOTICE: u8 = 0x1B;
const INDICATION: u8 = 0x1D;
const CONFIRMATION: u8 = 0x1E;
const WRITE_ONLY: u8 = 0x52;

const SERVICE: u16 = 0x2800;
const CHARACTERISTIC: u16 = 0x2803;
const NOTIFY: u16 = 0x2902;

const DEVICE_NAME: u16 = 0x2A00;
const BOOT_KEYBOARD: u16 = 0x2A22;
const BOOT_MOUSE: u16 = 0x2A33;
const MODE: u16 = 0x2A4E;

use crate::service::HUMAN_INTERFACE_LOW;

/// The largest message there is if nobody says anything, and it is enough.
const ROOM: u16 = 23;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Services,
    Name,
    Characteristics,
    /// Where the switch of a characteristic is.
    Switches,
    Writing,
    Ready,
}

#[derive(Debug, PartialEq)]
pub enum News {
    /// These are its services and its name, if it says it.
    Known(Vec<u16>, Option<Vec<u8>>),
    /// It can already be used as a keyboard or a mouse, or not.
    Ready(bool),
    Keyboard(Vec<u8>),
    Mouse(Vec<u8>),
}

/// The conversation with a device, which is asked one thing at a time.
pub struct Client {
    state: State,
    services: Vec<(u16, u16, u16)>,
    /// Where each one is, where it ends and what it is.
    characteristics: Vec<(u16, u16, u16)>,
    /// The end of what is being looked at.
    end: u16,
    keyboard: Option<u16>,
    mouse: Option<u16>,
    /// What has to be written, and where: first the ones that are not answered.
    writes: Vec<(u16, Vec<u8>)>,
}

impl Client {
    pub fn start() -> (Self, Vec<u8>) {
        let client = Self {
            state: State::Services,
            services: Vec::new(),
            characteristics: Vec::new(),
            end: 0,
            keyboard: None,
            mouse: None,
            writes: Vec::new(),
        };
        (client, ask(BY_GROUP, 1, 0xFFFF, SERVICE))
    }

    pub fn is_ready(&self) -> bool {
        self.state == State::Ready && (self.keyboard.is_some() || self.mouse.is_some())
    }

    /// Returns what has to be sent and what has been learnt.
    pub fn receive(&mut self, data: &[u8]) -> (Vec<Vec<u8>>, Option<News>) {
        let mut out = Vec::new();
        let news = self.read(data, &mut out);
        (out, news)
    }

    fn read(&mut self, data: &[u8], out: &mut Vec<Vec<u8>>) -> Option<News> {
        let mut reader = Reader(data);
        let code = reader.u8()?;
        match code {
            NOTICE | INDICATION => {
                if code == INDICATION {
                    out.push([CONFIRMATION].into());
                }
                let place = reader.u16();
                return match place {
                    _ if place == self.keyboard => Some(News::Keyboard(reader.0.into())),
                    _ if place == self.mouse => Some(News::Mouse(reader.0.into())),
                    _ => None,
                };
            }
            SIZE => {
                out.push(Vec::from([SIZE_ANSWER]).put(ROOM.to_le_bytes()));
                return None;
            }
            // There is nothing here to be looked at.
            _ if code & 1 == 0 && code != CONFIRMATION && code < WRITE_ONLY => {
                const NOT_FOUND: u8 = 0x0A;
                out.push([ERROR, code, 0, 0, NOT_FOUND].into());
                return None;
            }
            _ => {}
        }
        match (self.state, code) {
            (State::Services, BY_GROUP_ANSWER) => {
                let size = reader.u8()? as usize;
                let mut last = 0;
                for service in reader.0.chunks_exact(size.max(6)) {
                    let mut service = Reader(service);
                    let (start, end) = (service.u16()?, service.u16()?);
                    last = end;
                    // The long ones are of each maker.
                    if let &[low, high] = service.0 {
                        let class = u16::from_le_bytes([low, high]);
                        self.services.push((start, end, class));
                    }
                }
                if last == 0 || last == 0xFFFF {
                    return self.named(out);
                }
                out.push(ask(BY_GROUP, last + 1, 0xFFFF, SERVICE));
            }
            (State::Services, ERROR) => return self.named(out),
            (State::Name, BY_KIND_ANSWER) => {
                let name = reader.0.get(3..).map(Into::into);
                return Some(self.known(name, out));
            }
            (State::Name, ERROR) => return Some(self.known(None, out)),
            (State::Characteristics, BY_KIND_ANSWER) => {
                let size = reader.u8()? as usize;
                let mut last = 0;
                for one in reader.0.chunks_exact(size.max(7)) {
                    let mut one = Reader(one);
                    let place = one.u16()?;
                    let (_properties, value) = (one.u8()?, one.u16()?);
                    last = place;
                    if let Some(before) = self.characteristics.last_mut() {
                        before.1 = place - 1;
                    }
                    let class = match one.0 {
                        &[low, high] => u16::from_le_bytes([low, high]),
                        _ => 0,
                    };
                    self.characteristics.push((value, self.end, class));
                }
                if last == 0 || last >= self.end {
                    return self.look_for_switches(out);
                }
                out.push(ask(BY_KIND, last + 1, self.end, CHARACTERISTIC));
            }
            (State::Characteristics, ERROR) => return self.look_for_switches(out),
            (State::Switches, FOUND) => {
                const SHORT: u8 = 1;
                if reader.u8()? == SHORT {
                    for one in reader.0.as_chunks::<4>().0 {
                        let mut one = Reader(one);
                        let (place, kind) = (one.u16()?, one.u16()?);
                        if kind == NOTIFY {
                            self.writes.push((place, [1, 0].into()));
                            break;
                        }
                    }
                }
                self.characteristics.pop();
                return self.next_switch(out);
            }
            (State::Switches, ERROR) => {
                self.characteristics.pop();
                return self.next_switch(out);
            }
            (State::Writing, WRITE_ANSWER) => return self.write_next(out),
            (State::Writing, ERROR) => return self.end(false),
            _ => {}
        }
        None
    }

    fn named(&mut self, out: &mut Vec<Vec<u8>>) -> Option<News> {
        self.state = State::Name;
        out.push(ask(BY_KIND, 1, 0xFFFF, DEVICE_NAME));
        None
    }

    fn known(&mut self, name: Option<Vec<u8>>, out: &mut Vec<Vec<u8>>) -> News {
        let input = self
            .services
            .iter()
            .find(|service| service.2 == HUMAN_INTERFACE_LOW);
        match input {
            Some(&(start, end, _)) => {
                self.state = State::Characteristics;
                self.end = end;
                out.push(ask(BY_KIND, start, end, CHARACTERISTIC));
            }
            None => self.state = State::Ready,
        }
        News::Known(
            self.services.iter().map(|service| service.2).collect(),
            name,
        )
    }

    fn look_for_switches(&mut self, out: &mut Vec<Vec<u8>>) -> Option<News> {
        self.state = State::Switches;
        let place = |class: u16| {
            let found = self.characteristics.iter().find(|one| one.2 == class);
            found.map(|one| one.0)
        };
        (self.keyboard, self.mouse) = (place(BOOT_KEYBOARD), place(BOOT_MOUSE));
        if let Some(mode) = place(MODE) {
            const SIMPLE: u8 = 0;
            out.push(
                Vec::from([WRITE_ONLY])
                    .put(mode.to_le_bytes())
                    .put([SIMPLE]),
            );
        }
        self.characteristics
            .retain(|one| [BOOT_KEYBOARD, BOOT_MOUSE].contains(&one.2));
        self.next_switch(out)
    }

    fn next_switch(&mut self, out: &mut Vec<Vec<u8>>) -> Option<News> {
        while let Some(&(value, end, _)) = self.characteristics.last() {
            if value < end {
                let message = Vec::from([FIND])
                    .put((value + 1).to_le_bytes())
                    .put(end.to_le_bytes());
                out.push(message);
                return None;
            }
            self.characteristics.pop();
        }
        self.state = State::Writing;
        match self.writes.is_empty() {
            true => self.end(false),
            false => self.write_next(out),
        }
    }

    fn write_next(&mut self, out: &mut Vec<Vec<u8>>) -> Option<News> {
        let Some((place, value)) = self.writes.pop() else {
            return self.end(true);
        };
        out.push(Vec::from([WRITE]).put(place.to_le_bytes()).put(value));
        None
    }

    fn end(&mut self, works: bool) -> Option<News> {
        self.state = State::Ready;
        if !works {
            (self.keyboard, self.mouse) = (None, None);
        }
        Some(News::Ready(works))
    }
}

fn ask(code: u8, start: u16, end: u16, kind: u16) -> Vec<u8> {
    Vec::from([code])
        .put(start.to_le_bytes())
        .put(end.to_le_bytes())
        .put(kind.to_le_bytes())
}

/// The other side: what is there, one attribute after another from the number one, each one with its
/// kind and its value. Only for the made-up devices.
#[cfg(any(test, feature = "simulator"))]
pub struct Server(pub Vec<(u16, Vec<u8>)>);

/// A characteristic: its class, its value and whether it notifies.
#[cfg(any(test, feature = "simulator"))]
pub type Characteristic<'a> = (u16, &'a [u8], bool);

#[cfg(any(test, feature = "simulator"))]
impl Server {
    /// Services with their characteristics.
    pub fn new(services: &[(u16, &[Characteristic])]) -> Self {
        let mut all = Vec::new();
        for (class, characteristics) in services {
            all.push((SERVICE, class.to_le_bytes().into()));
            for (class, value, notifies) in *characteristics {
                let place = all.len() as u16 + 2;
                let declared = Vec::from([if *notifies { 0x12 } else { 0x06 }])
                    .put(place.to_le_bytes())
                    .put(class.to_le_bytes());
                all.push((CHARACTERISTIC, declared));
                all.push((*class, (*value).into()));
                if *notifies {
                    all.push((NOTIFY, [0, 0].into()));
                }
            }
        }
        Self(all)
    }

    /// What is sent when a characteristic changes, if someone has asked for it.
    pub fn notify(&self, class: u16, value: &[u8]) -> Option<Vec<u8>> {
        let at = self.0.iter().position(|(kind, _)| *kind == class)?;
        (self.0.get(at + 1)? == &(NOTIFY, [1, 0].into())).then(|| {
            Vec::from([NOTICE])
                .put((at as u16 + 1).to_le_bytes())
                .put(value)
        })
    }

    pub fn answer(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let mut reader = Reader(data);
        let code = reader.u8()?;
        let start = reader.u16()?;
        let fail = |reason: u8| {
            Some(
                Vec::from([ERROR, code])
                    .put(start.to_le_bytes())
                    .put([reason]),
            )
        };
        const NOT_FOUND: u8 = 0x0A;
        match code {
            WRITE | WRITE_ONLY => {
                let Some((_, value)) = self.0.get_mut((start as usize).wrapping_sub(1)) else {
                    return fail(1);
                };
                *value = reader.0.into();
                (code == WRITE).then(|| [WRITE_ANSWER].into())
            }
            READ => match self.0.get((start as usize).wrapping_sub(1)) {
                Some((_, value)) => Some(Vec::from([READ_ANSWER]).put(value)),
                None => fail(1),
            },
            BY_GROUP | BY_KIND | FIND => {
                let end = reader.u16()?;
                let kind = reader.u16();
                let place = |at: usize| at as u16 + 1;
                let is_inside = |at: usize| (start..=end).contains(&place(at));
                let found = self.0.iter().enumerate().filter(|(at, (own, _))| {
                    is_inside(*at) && (code == FIND || Some(*own) == kind)
                });
                let mut answer = Vec::from([code + 1]);
                let mut size = 0;
                for (at, (own, value)) in found {
                    let mut one = Vec::from(place(at).to_le_bytes());
                    match code {
                        BY_GROUP => {
                            let next = self.0[at + 1..]
                                .iter()
                                .position(|(kind, _)| *kind == SERVICE);
                            let last = next.map_or(self.0.len(), |next| at + 1 + next);
                            one.extend((last as u16).to_le_bytes());
                            one.extend(value);
                        }
                        BY_KIND => one.extend(value),
                        _ => one.extend(own.to_le_bytes()),
                    }
                    one.truncate(ROOM as usize - 2);
                    if size == 0 {
                        size = one.len();
                        answer.push(if code == FIND { 1 } else { size as u8 });
                    }
                    if one.len() != size || answer.len() + size > ROOM as usize {
                        break;
                    }
                    answer.extend(one);
                }
                if size == 0 {
                    fail(NOT_FOUND)
                } else {
                    Some(answer)
                }
            }
            _ => fail(6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keyboard_and_a_sensor() {
        let input: &[Characteristic] = &[
            (0x2A4D, &[], true),
            (MODE, &[1], false),
            (BOOT_KEYBOARD, &[], true),
            (0x2A32, &[0], false),
            (BOOT_MOUSE, &[], true),
        ];
        let name: &[Characteristic] = &[(DEVICE_NAME, b"Teclado", false)];
        let battery: &[Characteristic] = &[(0x2A19, &[77], true)];
        for (server, services, works) in [
            (
                Server::new(&[(0x1800, name), (0x180F, battery), (0x1812, input)]),
                &[0x1800, 0x180F, 0x1812][..],
                Some(true),
            ),
            (
                Server::new(&[(0x1800, name), (0x1812, &input[..2])]),
                &[0x1800, 0x1812],
                Some(false),
            ),
            (Server::new(&[(0x180F, battery)]), &[0x180F], None),
        ] {
            let mut server = server;
            let (mut client, first) = Client::start();
            let mut waiting = Vec::from([first]);
            let mut all = Vec::new();
            while !waiting.is_empty() {
                let answer = server.answer(&waiting.remove(0));
                if let Some(answer) = answer {
                    let (out, news) = client.receive(&answer);
                    waiting.extend(out);
                    all.extend(news);
                }
            }
            let has_name = services[0] == 0x1800;
            let mut expected = Vec::from([News::Known(
                services.into(),
                has_name.then(|| b"Teclado".into()),
            )]);
            expected.extend(works.map(News::Ready));
            assert_eq!(all, expected);
            assert_eq!(client.is_ready(), works == Some(true));
            if works == Some(true) {
                let notice = server.notify(BOOT_KEYBOARD, &[0, 0, 4]).unwrap();
                assert_eq!(
                    client.receive(&notice).1,
                    Some(News::Keyboard([0, 0, 4].into()))
                );
                assert_eq!(server.notify(0x2A4D, &[1]), None);
                let mode = server.0.iter().find(|one| one.0 == MODE).unwrap();
                assert_eq!(mode.1, [0]);
            }
        }
    }
}
