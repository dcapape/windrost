//! What a device offers (SDP): the lists of its services, and asking for them.

use crate::wire::{Reader, Write};
use alloc::vec::Vec;

/// The short numbers stand for the beginning of this long one.
const BASE: u128 = 0x0000_0000_0000_1000_8000_0080_5F9B_34FB;

pub const PUBLIC: u16 = 0x1002;
const L2CAP: u16 = 0x0100;

pub mod attribute {
    pub const HANDLE: u16 = 0x0000;
    pub const CLASSES: u16 = 0x0001;
    pub const PROTOCOLS: u16 = 0x0004;
    pub const BROWSE_GROUPS: u16 = 0x0005;
    pub const PROFILES: u16 = 0x0009;
    pub const NAME: u16 = 0x0100;
    pub const HID_BOOT: u16 = 0x020E;
}

#[derive(Clone, PartialEq, Debug)]
pub enum Element {
    Nothing,
    /// With how many bytes it is written.
    Unsigned(u128, u8),
    Signed(i128, u8),
    Identifier(u128),
    Text(Vec<u8>),
    Truth(bool),
    Sequence(Vec<Element>),
    Alternative(Vec<Element>),
    Address(Vec<u8>),
}

/// How many levels a list can have inside others.
const DEEPEST: usize = 8;

impl Element {
    pub const fn short(number: u16) -> Self {
        Self::Identifier(BASE | (number as u128) << 96)
    }

    pub fn parse(reader: &mut Reader) -> Option<Self> {
        Self::parse_at(reader, 0)
    }

    /// The size of the header and of what follows it, and its kind.
    pub fn measure(bytes: &[u8]) -> Option<(usize, usize, u8)> {
        let mut reader = Reader(bytes);
        let first = reader.u8()?;
        let (kind, size) = (first >> 3, first & 7);
        let (header, size) = match size {
            0 if kind == 0 => (1, 0),
            0..=4 => (1, 1 << size),
            5 => (2, reader.u8()? as usize),
            6 => (3, reader.high_u16()? as usize),
            _ => (5, u32::from_be_bytes(reader.array()?) as usize),
        };
        Some((header, size, kind))
    }

    fn parse_at(reader: &mut Reader, depth: usize) -> Option<Self> {
        let (header, size, kind) = Self::measure(reader.0)?;
        reader.take(header)?;
        let bytes = reader.take(size)?;
        let number = || {
            (bytes.len() <= 16).then(|| {
                let add = |sum: u128, &byte: &u8| sum << 8 | byte as u128;
                bytes.iter().fold(0, add)
            })
        };
        let list = || {
            let mut inside = Reader(bytes);
            let mut all = Vec::new();
            while !inside.0.is_empty() && depth < DEEPEST {
                all.push(Self::parse_at(&mut inside, depth + 1)?);
            }
            Some(all)
        };
        Some(match kind {
            0 => Self::Nothing,
            1 => Self::Unsigned(number()?, size as u8),
            2 => {
                let empty = 128 - 8 * size as u32;
                Self::Signed((number()? as i128) << empty >> empty, size as u8)
            }
            3 if size == 16 => Self::Identifier(number()?),
            3 => Self::Identifier(BASE | number()? << 96),
            4 => Self::Text(bytes.into()),
            5 => Self::Truth(number()? != 0),
            6 => Self::Sequence(list()?),
            7 => Self::Alternative(list()?),
            8 => Self::Address(bytes.into()),
            _ => return None,
        })
    }

    pub fn write(&self, target: &mut Vec<u8>) {
        let sized = |target: &mut Vec<u8>, kind: u8, bytes: &[u8]| {
            match bytes.len() {
                size @ 0..=0xFF => target.extend([kind << 3 | 5, size as u8]),
                size => {
                    target.push(kind << 3 | 6);
                    target.extend((size as u16).to_be_bytes());
                }
            }
            target.extend(bytes);
        };
        let list = |target: &mut Vec<u8>, kind: u8, all: &[Self]| {
            let mut inside = Vec::new();
            for element in all {
                element.write(&mut inside);
            }
            sized(target, kind, &inside);
        };
        let number = |target: &mut Vec<u8>, kind: u8, bytes: [u8; 16], size: u8| {
            target.push(kind << 3 | size.trailing_zeros() as u8);
            target.extend(&bytes[16 - size as usize..]);
        };
        match self {
            Self::Nothing => target.push(0),
            &Self::Unsigned(value, size) => number(target, 1, value.to_be_bytes(), size),
            &Self::Signed(value, size) => number(target, 2, value.to_be_bytes(), size),
            &Self::Identifier(value) => match short(value) {
                Some(value) => number(target, 3, (value as u128).to_be_bytes(), 2),
                None => number(target, 3, value.to_be_bytes(), 16),
            },
            Self::Text(bytes) => sized(target, 4, bytes),
            &Self::Truth(value) => target.extend([5 << 3, value.into()]),
            Self::Sequence(all) => list(target, 6, all),
            Self::Alternative(all) => list(target, 7, all),
            Self::Address(bytes) => sized(target, 8, bytes),
        }
    }

    fn list(&self) -> &[Self] {
        match self {
            Self::Sequence(all) | Self::Alternative(all) => all,
            _ => &[],
        }
    }

    /// Whether that number is in it, no matter how deep.
    fn contains(&self, identifier: u128) -> bool {
        match self {
            Self::Identifier(own) => *own == identifier,
            _ => self.list().iter().any(|inside| inside.contains(identifier)),
        }
    }
}

/// The short number of an identifier, if it has one.
pub fn short(identifier: u128) -> Option<u16> {
    let number = identifier >> 96;
    (identifier & (u128::MAX >> 32) == BASE && number <= 0xFFFF).then_some(number as u16)
}

/// A service: its attributes, in order.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Record(pub Vec<(u16, Element)>);

impl Record {
    pub fn get(&self, attribute: u16) -> Option<&Element> {
        let found = self.0.iter().find(|(own, _)| *own == attribute);
        found.map(|(_, value)| value)
    }

    /// The short numbers of its classes.
    pub fn classes(&self) -> impl Iterator<Item = u16> {
        let classes = self.get(attribute::CLASSES).map_or(&[][..], Element::list);
        classes.iter().filter_map(|class| match class {
            &Element::Identifier(class) => short(class),
            _ => None,
        })
    }

    /// One of ours, with what others look at: what it is, how it is reached and its profile.
    pub fn new(
        handle: u32,
        class: u16,
        purpose: u16,
        (profile, version): (u16, u16),
        name: &str,
    ) -> Self {
        use Element::Sequence;
        let protocol =
            Sequence([Element::short(L2CAP), Element::Unsigned(purpose.into(), 2)].into());
        let profile = Sequence(
            [
                Element::short(profile),
                Element::Unsigned(version.into(), 2),
            ]
            .into(),
        );
        Self(Vec::from([
            (attribute::HANDLE, Element::Unsigned(handle.into(), 4)),
            (attribute::CLASSES, Sequence([Element::short(class)].into())),
            (attribute::PROTOCOLS, Sequence([protocol].into())),
            (
                attribute::BROWSE_GROUPS,
                Sequence([Element::short(PUBLIC)].into()),
            ),
            (attribute::PROFILES, Sequence([profile].into())),
            (attribute::NAME, Element::Text(name.into())),
        ]))
    }

    fn parse(element: &Element) -> Self {
        let pairs = element.list().as_chunks::<2>().0.iter();
        Self(
            pairs
                .filter_map(|[name, value]| match name {
                    &Element::Unsigned(name, 2) => Some((name as u16, value.clone())),
                    _ => None,
                })
                .collect(),
        )
    }

    /// Only the attributes that are in one of those stretches.
    fn write(&self, wanted: &[(u16, u16)]) -> Element {
        let is_wanted = |name: u16| {
            wanted
                .iter()
                .any(|&(first, last)| (first..=last).contains(&name))
        };
        let pairs = self.0.iter().filter(|(name, _)| is_wanted(*name));
        let all =
            pairs.flat_map(|(name, value)| [Element::Unsigned((*name).into(), 2), value.clone()]);
        Element::Sequence(all.collect())
    }

    /// The short number of each protocol it is reached by, with its first parameter.
    pub fn protocols(&self) -> Vec<(u16, u16)> {
        let all = self
            .get(attribute::PROTOCOLS)
            .map_or(&[][..], Element::list);
        let each = all.iter().filter_map(|protocol| {
            let [Element::Identifier(name), rest @ ..] = protocol.list() else {
                return None;
            };
            let parameter = match rest.first() {
                Some(&Element::Unsigned(value, _)) => value as u16,
                _ => 0,
            };
            Some((short(*name)?, parameter))
        });
        each.collect()
    }
}

const FAILED: u8 = 1;
const SEARCH: u8 = 2;
const FOUND: u8 = 3;
const GET: u8 = 4;
const GOT: u8 = 5;
const SEARCH_AND_GET: u8 = 6;
const FOUND_AND_GOT: u8 = 7;

fn message(code: u8, number: u16, parameters: &[u8]) -> Vec<u8> {
    Vec::from([code])
        .put(number.to_be_bytes())
        .put((parameters.len() as u16).to_be_bytes())
        .put(parameters)
}

/// Asking for all the services that have to do with one number. The answer may come in several
/// pieces.
#[derive(Default)]
pub struct Question {
    wanted: u16,
    number: u16,
    received: Vec<u8>,
}

impl Question {
    /// More than any device has.
    const LARGEST: usize = 64 * 1024;

    pub fn new(wanted: u16) -> Self {
        Self {
            wanted,
            ..Self::default()
        }
    }

    pub fn ask(&mut self, rest: &[u8]) -> Vec<u8> {
        const MOST: u16 = 0x0200;
        self.number = self.number.wrapping_add(1);
        let mut parameters = Vec::new();
        Element::Sequence([Element::short(self.wanted)].into()).write(&mut parameters);
        parameters.extend(MOST.to_be_bytes());
        // All the attributes.
        Element::Sequence([Element::Unsigned(0xFFFF, 4)].into()).write(&mut parameters);
        parameters.push(rest.len() as u8);
        parameters.extend(rest);
        message(SEARCH_AND_GET, self.number, &parameters)
    }

    /// What comes back: another question, or the services once there is no more.
    pub fn answered(&mut self, answer: &[u8]) -> Result<Vec<Record>, Vec<u8>> {
        let end = |received: &[u8]| {
            let all = Element::parse(&mut Reader(received));
            let all = all.as_ref().map_or(&[][..], Element::list);
            all.iter().map(Record::parse).collect()
        };
        let read = || {
            let mut reader = Reader(answer);
            let code = reader.u8()?;
            if (code, reader.high_u16()?) != (FOUND_AND_GOT, self.number) {
                return None;
            }
            reader.high_u16()?;
            let size = reader.high_u16()? as usize;
            let piece = reader.take(size)?;
            let rest = reader.u8()? as usize;
            Some((piece, reader.take(rest)?))
        };
        let Some((piece, rest)) = read() else {
            return Ok(end(&self.received));
        };
        self.received.extend(piece);
        match rest.is_empty() || self.received.len() > Self::LARGEST {
            true => Ok(end(&self.received)),
            false => Err(self.ask(rest)),
        }
    }
}

/// Answers what others ask about our services.
pub fn answer(records: &[Record], question: &[u8], room: usize) -> Vec<u8> {
    const BAD_SYNTAX: u16 = 3;
    let mut reader = Reader(question);
    let (Some(code), Some(number), Some(_)) = (reader.u8(), reader.high_u16(), reader.high_u16())
    else {
        return message(FAILED, 0, &BAD_SYNTAX.to_be_bytes());
    };
    match reply(records, code, &mut reader, room) {
        Some(parameters) => message(code + 1, number, &parameters),
        None => message(FAILED, number, &BAD_SYNTAX.to_be_bytes()),
    }
}

fn reply(records: &[Record], code: u8, reader: &mut Reader, room: usize) -> Option<Vec<u8>> {
    const _: () = assert!(FOUND == SEARCH + 1 && GOT == GET + 1);
    let matching = |pattern: &Element| -> Vec<&Record> {
        let has_all = |record: &&Record| {
            pattern.list().iter().all(|wanted| match wanted {
                &Element::Identifier(wanted) => {
                    record.0.iter().any(|(_, value)| value.contains(wanted))
                }
                _ => false,
            })
        };
        records.iter().filter(has_all).collect()
    };
    let stretches = |list: Element| -> Vec<(u16, u16)> {
        let each = list.list().iter().filter_map(|one| match *one {
            Element::Unsigned(name, 2) => Some((name as u16, name as u16)),
            Element::Unsigned(both, 4) => Some(((both >> 16) as u16, both as u16)),
            _ => None,
        });
        each.collect()
    };
    let handle = |record: &Record| match record.get(attribute::HANDLE) {
        Some(&Element::Unsigned(handle, _)) => handle as u32,
        _ => 0,
    };
    let (whole, most) = match code {
        SEARCH => {
            let found = matching(&Element::parse(reader)?);
            let most = reader.high_u16()? as usize;
            let count = found.len().min(most) as u16;
            let handles = found.into_iter().take(most);
            let handles = handles.flat_map(|record| handle(record).to_be_bytes());
            let answer = Vec::new().put(count.to_be_bytes()).put(count.to_be_bytes());
            return Some(answer.put(handles.collect::<Vec<u8>>()).put([0]));
        }
        GET => {
            let wanted = u32::from_be_bytes(reader.array()?);
            let most = reader.high_u16()?;
            let list = stretches(Element::parse(reader)?);
            let record = records.iter().find(|record| handle(record) == wanted)?;
            (record.write(&list), most)
        }
        SEARCH_AND_GET => {
            let found = matching(&Element::parse(reader)?);
            let most = reader.high_u16()?;
            let list = stretches(Element::parse(reader)?);
            let all = found.into_iter().map(|record| record.write(&list));
            (Element::Sequence(all.collect()), most)
        }
        _ => return None,
    };
    let mut bytes = Vec::new();
    whole.write(&mut bytes);
    // Where the previous piece ended.
    let start = match reader.u8()? {
        0 => 0,
        2 => reader.high_u16()? as usize,
        _ => return None,
    };
    let rest = bytes.get(start..)?;
    let size = rest.len().min(most as usize).min(room.saturating_sub(12));
    let answer = Vec::new()
        .put((size as u16).to_be_bytes())
        .put(&rest[..size]);
    Some(match size == rest.len() {
        true => answer.put([0]),
        false => answer.put([2]).put(((start + size) as u16).to_be_bytes()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service;

    #[test]
    fn elements() {
        let bytes = [
            0x35, 0x11, 0x19, 0x11, 0x24, 0x09, 0x01, 0x00, 0x25, 0x04, b'h', b'o', b'l', b'a',
            0x28, 0x01, 0x10, 0xFF, 0x00,
        ];
        let element = Element::parse(&mut Reader(&bytes)).unwrap();
        let all = [
            Element::short(0x1124),
            Element::Unsigned(0x100, 2),
            Element::Text(b"hola".into()),
            Element::Truth(true),
            Element::Signed(-1, 1),
            Element::Nothing,
        ];
        assert_eq!(element, Element::Sequence(all.into()));
        let mut back = Vec::new();
        element.write(&mut back);
        assert_eq!(back, bytes);
        for size in 0..bytes.len() {
            assert_eq!(Element::parse(&mut Reader(&bytes[..size])), None);
        }
    }

    #[test]
    fn asking_in_pieces() {
        let name = "Un nombre bastante largo, para que la respuesta no quepa de una vez";
        let records = [
            Record::new(0x10000, service::AUDIO_SINK, 0x19, (0x110D, 0x0103), name),
            Record::new(
                0x10001,
                service::HUMAN_INTERFACE,
                0x11,
                (0x1124, 0x0101),
                "Teclas",
            ),
        ];
        for (wanted, expected) in [
            (PUBLIC, &records[..]),
            (service::HUMAN_INTERFACE, &records[1..]),
        ] {
            let mut question = Question::new(wanted);
            let mut next = question.ask(&[]);
            let mut turns = 0;
            let found = loop {
                turns += 1;
                match question.answered(&answer(&records, &next, 64)) {
                    Ok(found) => break found,
                    Err(again) => next = again,
                }
            };
            assert_eq!(found, expected);
            assert!(turns > 1);
        }
        assert_eq!(
            records[0].classes().collect::<Vec<_>>(),
            [service::AUDIO_SINK]
        );
        assert_eq!(records[0].protocols(), [(L2CAP, 0x19)]);
        assert_eq!(answer(&records, &[9, 0, 1, 0, 0], 64)[0], FAILED);
    }
}
