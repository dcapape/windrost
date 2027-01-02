//! What is asked of the endpoint mapper: the interface `epmp` of C706 (appendix O), with its
//! arguments written by hand, since it is used from both sides.

use crate::tower::Tower;
use crate::{Result, Syntax, error};
use alloc::string::String;
use alloc::vec::Vec;

/// e1af8308-5d1f-11c9-91a4-08002b14a0fa, version 3.
pub const INTERFACE: Syntax = Syntax {
    id: [
        0x08, 0x83, 0xAF, 0xE1, 0x1F, 0x5D, 0xC9, 0x11, 0x91, 0xA4, 0x08, 0x00, 0x2B, 0x14, 0xA0,
        0xFA,
    ],
    major: 3,
    minor: 0,
};

/// Where it is, in each protocol.
pub const LOCAL: &str = "epmapper";
pub const PIPE: &str = r"\pipe\epmapper";
pub const PORT: &str = "135";

pub mod operation {
    pub const INSERT: u32 = 0;
    pub const DELETE: u32 = 1;
    pub const LOOKUP: u32 = 2;
    pub const MAP: u32 = 3;
    pub const FREE: u32 = 4;
    pub const COUNT: u32 = 5;
}

pub mod status {
    pub const OK: u32 = 0;
    /// There are no more, or there never were.
    pub const NOT_REGISTERED: u32 = 0x16C9_A0D6;
}

/// What a server has said: an interface, perhaps only for an object, and where it is attended.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub object: [u8; 16],
    pub tower: Tower,
    pub annotation: String,
}

/// The longest text, with its null.
const ANNOTATION: usize = 64;
/// More than what is asked for at once.
const MANY: u32 = 500;

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn number(&mut self, value: u32) -> &mut Self {
        self.align();
        self.0.extend(value.to_le_bytes());
        self
    }

    fn put(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend(bytes);
        self
    }

    fn align(&mut self) {
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }

    /// `twr_t`, which is a size and as many bytes.
    fn tower(&mut self, tower: &Tower) -> &mut Self {
        let bytes = tower.write();
        let size = bytes.len() as u32;
        self.number(size).number(size).put(&bytes)
    }

    fn entries(&mut self, entries: &[Entry]) -> &mut Self {
        for (at, entry) in entries.iter().enumerate() {
            self.align();
            self.put(&entry.object).number(at as u32 + 1);
            let text = entry.annotation.as_bytes();
            let text = &text[..text.len().min(ANNOTATION - 1)];
            self.number(0).number(text.len() as u32 + 1);
            self.put(text).put(&[0]);
        }
        for entry in entries {
            self.tower(&entry.tower);
        }
        self
    }

    fn take(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.0)
    }
}

struct Reader<'a> {
    all: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(size).ok_or(error::BAD_STUB_DATA)?;
        let found = self.all.get(self.at..end).ok_or(error::BAD_STUB_DATA)?;
        self.at = end;
        Ok(found)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.at = self.at.next_multiple_of(4);
        self.take(N)?.try_into().map_err(|_| error::BAD_STUB_DATA)
    }

    fn number(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn tower(&mut self) -> Result<Tower> {
        let (most, size) = (self.number()?, self.number()?);
        match most == size {
            true => Tower::read(self.take(size as usize)?),
            false => Err(error::BAD_STUB_DATA),
        }
    }

    fn entries(&mut self, count: u32) -> Result<Vec<Entry>> {
        if count > MANY {
            return Err(error::BAD_STUB_DATA);
        }
        let mut heads = Vec::new();
        for _ in 0..count {
            let (object, id) = (self.array()?, self.number()?);
            let (first, size) = (self.number()?, self.number()?);
            if id == 0 || first != 0 || size as usize > ANNOTATION {
                return Err(error::BAD_STUB_DATA);
            }
            let text = self.take(size as usize)?;
            let text = text.strip_suffix(&[0]).unwrap_or(text);
            heads.push((object, String::from_utf8_lossy(text).into_owned()));
        }
        let entry = |(object, annotation)| {
            Ok(Entry {
                object,
                annotation,
                tower: self.tower()?,
            })
        };
        heads.into_iter().map(entry).collect()
    }
}

/// What a program asks.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Insert {
        entries: Vec<Entry>,
        replaces: bool,
    },
    Delete {
        entries: Vec<Entry>,
    },
    Lookup(Lookup),
    Map {
        object: [u8; 16],
        tower: Tower,
        /// Where the previous one ended.
        handle: [u8; 20],
        most: u32,
    },
    Free {
        handle: [u8; 20],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lookup {
    /// All, by interface, by object or by both: from 0 to 3.
    pub kind: u32,
    pub object: [u8; 16],
    pub interface: Syntax,
    /// How the version has to be: from 1 to 5.
    pub version: u32,
    pub handle: [u8; 20],
    pub most: u32,
}

impl Request {
    pub fn write(&self) -> (u32, Vec<u8>) {
        let mut writer = Writer::default();
        let number = match self {
            Self::Insert { entries, replaces } => {
                let count = entries.len() as u32;
                writer.number(count).number(count).entries(entries);
                writer.number((*replaces).into());
                operation::INSERT
            }
            Self::Delete { entries } => {
                let count = entries.len() as u32;
                writer.number(count).number(count).entries(entries);
                operation::DELETE
            }
            Self::Lookup(ask) => {
                writer.number(ask.kind);
                writer.number(1).put(&ask.object);
                writer.number(2).put(&ask.interface.bytes());
                writer.number(ask.version).put(&ask.handle).number(ask.most);
                operation::LOOKUP
            }
            Self::Map {
                object,
                tower,
                handle,
                most,
            } => {
                writer.number(1).put(object).number(2).tower(tower);
                writer.align();
                writer.put(handle).number(*most);
                operation::MAP
            }
            Self::Free { handle } => {
                writer.put(handle);
                operation::FREE
            }
        };
        (number, writer.take())
    }

    pub fn read(number: u32, data: &[u8]) -> Result<Self> {
        let mut reader = Reader { all: data, at: 0 };
        let array = |reader: &mut Reader| {
            let (count, most) = (reader.number()?, reader.number()?);
            match count == most {
                true => reader.entries(count),
                false => Err(error::BAD_STUB_DATA),
            }
        };
        // Each of these may be missing.
        fn object(reader: &mut Reader) -> Result<[u8; 16]> {
            match reader.number()? {
                0 => Ok([0; 16]),
                _ => reader.array(),
            }
        }
        Ok(match number {
            operation::INSERT => Self::Insert {
                entries: array(&mut reader)?,
                replaces: reader.number()? != 0,
            },
            operation::DELETE => Self::Delete {
                entries: array(&mut reader)?,
            },
            operation::LOOKUP => Self::Lookup(Lookup {
                kind: reader.number()?,
                object: object(&mut reader)?,
                interface: match reader.number()? {
                    0 => Syntax::default(),
                    _ => Syntax::read(&reader.array()?),
                },
                version: reader.number()?,
                handle: reader.array()?,
                most: reader.number()?,
            }),
            operation::MAP => {
                let object = object(&mut reader)?;
                if reader.number()? == 0 {
                    return Err(error::BAD_STUB_DATA);
                }
                Self::Map {
                    object,
                    tower: reader.tower()?,
                    handle: reader.array()?,
                    most: reader.number()?,
                }
            }
            operation::FREE => Self::Free {
                handle: reader.array()?,
            },
            _ => return Err(error::PROCNUM_OUT_OF_RANGE),
        })
    }
}

/// What the mapper answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// Of inserting and deleting.
    Done(u32),
    Entries {
        handle: [u8; 20],
        most: u32,
        entries: Vec<Entry>,
        status: u32,
    },
    Towers {
        handle: [u8; 20],
        most: u32,
        towers: Vec<Tower>,
        status: u32,
    },
    Freed(u32),
}

impl Answer {
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer::default();
        match self {
            Self::Done(status) => _ = writer.number(*status),
            Self::Entries {
                handle,
                most,
                entries,
                status,
            } => {
                let count = entries.len() as u32;
                writer.put(handle).number(count);
                writer.number(*most).number(0).number(count);
                writer.entries(entries).number(*status);
            }
            Self::Towers {
                handle,
                most,
                towers,
                status,
            } => {
                let count = towers.len() as u32;
                writer.put(handle).number(count);
                writer.number(*most).number(0).number(count);
                for at in 0..count {
                    writer.number(at + 1);
                }
                for tower in towers {
                    writer.tower(tower);
                }
                writer.number(*status);
            }
            Self::Freed(status) => _ = writer.put(&[0; 20]).number(*status),
        }
        writer.take()
    }

    pub fn read(number: u32, data: &[u8]) -> Result<Self> {
        let mut reader = Reader { all: data, at: 0 };
        match number {
            operation::INSERT | operation::DELETE => return Ok(Self::Done(reader.number()?)),
            operation::FREE => {
                reader.take(20)?;
                return Ok(Self::Freed(reader.number()?));
            }
            _ => {}
        }
        let (handle, count, most) = (reader.array()?, reader.number()?, reader.number()?);
        let (first, actual) = (reader.number()?, reader.number()?);
        if first != 0 || count != actual || count > most || count > MANY {
            return Err(error::BAD_STUB_DATA);
        }
        if number == operation::LOOKUP {
            return Ok(Self::Entries {
                handle,
                most,
                entries: reader.entries(count)?,
                status: reader.number()?,
            });
        }
        let known: Result<Vec<u32>> = (0..count).map(|_| reader.number()).collect();
        let towers = known?.into_iter().filter(|&id| id != 0);
        let towers = towers.map(|_| reader.tower()).collect::<Result<_>>()?;
        Ok(Self::Towers {
            handle,
            most,
            towers,
            status: reader.number()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tower::Protocol;
    use alloc::vec;

    fn entry(annotation: &str) -> Entry {
        Entry {
            object: [6; 16],
            tower: Tower {
                interface: INTERFACE,
                format: Syntax::NDR,
                protocol: Protocol::Local,
                endpoint: "LRPC-77".into(),
                address: [0; 4],
            },
            annotation: annotation.into(),
        }
    }

    #[test]
    fn there_and_back() {
        let entries = vec![entry("one"), entry(""), entry("three")];
        for request in [
            Request::Insert {
                entries: entries.clone(),
                replaces: true,
            },
            Request::Delete {
                entries: entries.clone(),
            },
            Request::Lookup(Lookup {
                kind: 1,
                object: [1; 16],
                interface: INTERFACE,
                version: 2,
                handle: [3; 20],
                most: 9,
            }),
            Request::Map {
                object: [0; 16],
                tower: entry("").tower,
                handle: [0; 20],
                most: 4,
            },
            Request::Free { handle: [5; 20] },
        ] {
            let (number, data) = request.write();
            assert_eq!(Request::read(number, &data).unwrap(), request);
            for size in 0..data.len() {
                assert!(Request::read(number, &data[..size]).is_err());
            }
        }
        for (number, answer) in [
            (operation::INSERT, Answer::Done(0)),
            (operation::FREE, Answer::Freed(3)),
            (
                operation::LOOKUP,
                Answer::Entries {
                    handle: [1; 20],
                    most: 10,
                    entries: entries.clone(),
                    status: 0,
                },
            ),
            (
                operation::MAP,
                Answer::Towers {
                    handle: [0; 20],
                    most: 4,
                    towers: entries.iter().map(|one| one.tower.clone()).collect(),
                    status: status::NOT_REGISTERED,
                },
            ),
        ] {
            assert_eq!(Answer::read(number, &answer.write()).unwrap(), answer);
        }
    }
}
