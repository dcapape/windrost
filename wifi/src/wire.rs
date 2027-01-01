//! What a card is told and what it answers, one byte after another: for the made-up card of the
//! tests, which is on the other side of a serial port.

use crate::station::{Action, Heard, Key, KeyKind};
use crate::{Band, Channel, Mac};
use alloc::vec::Vec;

/// Each message starts with it, its kind and its size.
const MARK: u8 = 0xA5;
const HEADER: usize = 4;

mod kind {
    // From the card.
    pub const HELLO: u8 = 1;
    pub const FRAME: u8 = 2;
    pub const SCANNED: u8 = 3;
    pub const LOST: u8 = 4;
    // To the card.
    pub const START: u8 = 0x81;
    pub const SCAN: u8 = 0x82;
    pub const JOIN: u8 = 0x83;
    pub const SEND: u8 = 0x84;
    pub const ENTER: u8 = 0x85;
    pub const INSTALL: u8 = 0x86;
    pub const LEAVE: u8 = 0x87;
}

/// What a card tells.
#[derive(Clone, Debug)]
pub enum Report {
    /// It is there, with that address. The made-up one repeats it until it is told to start.
    Hello(Mac),
    Frame(Vec<u8>, Heard),
    Scanned,
    /// The network is no longer heard.
    Lost,
}

/// What the made-up card is told.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    Start,
    Scan(Vec<u8>),
    Join(Mac, Channel),
    Send { frame: Vec<u8>, is_protected: bool },
    Enter(u16),
    Install(Key),
    Leave,
}

fn message(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let size: usize = parts.iter().map(|part| part.len()).sum();
    let mut message = Vec::with_capacity(HEADER + size);
    message.extend([MARK, kind]);
    message.extend((size as u16).to_le_bytes());
    parts.iter().for_each(|part| message.extend(*part));
    message
}

pub fn start() -> Vec<u8> {
    message(kind::START, &[])
}

pub fn write_action(action: &Action) -> Vec<u8> {
    match action {
        Action::Scan(name) => message(kind::SCAN, &[name]),
        Action::Join(network) => {
            let Channel { band, number } = network.channel;
            message(kind::JOIN, &[&network.mac, &[band as u8, number]])
        }
        Action::Send {
            frame,
            is_protected,
        } => message(kind::SEND, &[&[u8::from(*is_protected)], frame]),
        Action::Enter { number, .. } => message(kind::ENTER, &[&number.to_le_bytes()]),
        Action::Install(key) => {
            let start = [key.kind as u8, key.number];
            let signing = key.signing.as_ref().map_or(&[][..], |signing| signing);
            message(kind::INSTALL, &[&start, &key.key, &key.sequence, signing])
        }
        Action::Leave => message(kind::LEAVE, &[]),
    }
}

pub fn write_report(report: &Report) -> Vec<u8> {
    match report {
        Report::Hello(mac) => message(kind::HELLO, &[mac]),
        Report::Frame(frame, heard) => {
            let Channel { band, number } = heard.channel;
            let start = [
                band as u8,
                number,
                heard.signal as u8,
                u8::from(heard.was_protected),
            ];
            message(kind::FRAME, &[&start, frame])
        }
        Report::Scanned => message(kind::SCANNED, &[]),
        Report::Lost => message(kind::LOST, &[]),
    }
}

fn channel(band: u8, number: u8) -> Option<Channel> {
    let all = [Band::Two, Band::Five, Band::Six];
    let band = *all.get(usize::from(band))?;
    Some(Channel { band, number })
}

fn read_report(kind: u8, body: &[u8]) -> Option<Report> {
    Some(match (kind, body) {
        (kind::HELLO, _) => Report::Hello(body.try_into().ok()?),
        (kind::FRAME, &[band, number, signal, was_protected, ref frame @ ..]) => {
            let heard = Heard {
                channel: channel(band, number)?,
                signal: signal as i8,
                was_protected: was_protected != 0,
            };
            Report::Frame(frame.into(), heard)
        }
        (kind::SCANNED, []) => Report::Scanned,
        (kind::LOST, []) => Report::Lost,
        _ => return None,
    })
}

fn read_told(kind: u8, body: &[u8]) -> Option<Told> {
    Some(match (kind, body) {
        (kind::START, []) => Told::Start,
        (kind::SCAN, name) => Told::Scan(name.into()),
        (kind::JOIN, &[ref mac @ .., band, number]) => {
            Told::Join(mac.try_into().ok()?, channel(band, number)?)
        }
        (kind::SEND, [is_protected, frame @ ..]) => Told::Send {
            frame: frame.into(),
            is_protected: *is_protected != 0,
        },
        (kind::ENTER, &[low, high]) => Told::Enter(u16::from_le_bytes([low, high])),
        (kind::INSTALL, &[kind, number, ref rest @ ..]) => {
            let kinds = [KeyKind::Pairwise, KeyKind::Group, KeyKind::Management];
            let (key, rest) = rest.split_first_chunk::<16>()?;
            let (sequence, signing) = rest.split_first_chunk::<6>()?;
            let signing = match signing {
                [] => None,
                _ => Some(signing.try_into().ok()?),
            };
            Told::Install(Key {
                kind: *kinds.get(usize::from(kind))?,
                number,
                key: *key,
                signing,
                sequence: *sequence,
            })
        }
        (kind::LEAVE, []) => Told::Leave,
        _ => return None,
    })
}

/// Joins the bytes as they arrive.
#[derive(Default)]
pub struct Joiner {
    bytes: Vec<u8>,
}

impl Joiner {
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
    }

    /// The first greeting that is whole, and what comes after it. What was left halfway before it, as
    /// when the computer is restarted, says that it is longer than it is: waiting for its end would
    /// swallow the greetings. The address cannot have a mark: it would be that of the next one.
    pub fn take_hello(&mut self) -> Option<Mac> {
        const START: [u8; HEADER] = [MARK, kind::HELLO, size_of::<Mac>() as u8, 0];
        const SIZE: usize = HEADER + size_of::<Mac>();
        let read = |one: &[u8]| -> Option<Mac> {
            let mac: Mac = one.strip_prefix(&START)?.try_into().ok()?;
            (!mac.contains(&MARK)).then_some(mac)
        };
        let mut all = self.bytes.windows(SIZE).enumerate();
        let (at, mac) = all.find_map(|(at, one)| Some((at, read(one)?)))?;
        self.bytes.drain(..at + SIZE);
        Some(mac)
    }

    /// The same for the card: if it is told to start, what came before no longer matters.
    pub fn skip_to_start(&mut self) {
        let start = start();
        let mut all = self.bytes.windows(start.len());
        if let Some(at) = all.position(|one| one == start) {
            self.bytes.drain(..at);
        }
    }

    fn take(&mut self) -> Option<(u8, Vec<u8>)> {
        // What is before the mark is of something that was already half sent.
        let start = self.bytes.iter().position(|&byte| byte == MARK);
        self.bytes.drain(..start.unwrap_or(self.bytes.len()));
        let &[_, kind, low, high, ..] = &self.bytes[..] else {
            return None;
        };
        let end = HEADER + usize::from(u16::from_le_bytes([low, high]));
        if self.bytes.len() < end {
            return None;
        }
        let body = self.bytes[HEADER..end].into();
        self.bytes.drain(..end);
        Some((kind, body))
    }

    pub fn take_report(&mut self) -> Option<Report> {
        loop {
            let (kind, body) = self.take()?;
            if let Some(report) = read_report(kind, &body) {
                return Some(report);
            }
        }
    }

    pub fn take_told(&mut self) -> Option<Told> {
        loop {
            let (kind, body) = self.take()?;
            if let Some(told) = read_told(kind, &body) {
                return Some(told);
            }
        }
    }
}
