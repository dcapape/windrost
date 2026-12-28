//! Reading a type file. The format, that of `CreateTypeLib2`, is not described by Microsoft: it has
//! been worked out from what others have published about it and from looking at files.
//!
//! It starts with a header and a list of segments. The first has each type, with where its
//! functions and variables start; the others store the names, the texts, the identifiers and
//! everything that is repeated, and are referred to by their place in the segment.

use super::model::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// `TYPE_E_INVDATAREAD` and `TYPE_E_UNSUPFORMAT`.
pub const INVALID: i32 = 0x8002_8018_u32 as i32;
pub const UNSUPPORTED: i32 = 0x8002_8019_u32 as i32;

pub const MAGIC: u32 = u32::from_le_bytes(*b"MSFT");
/// The format from before 1995.
const OLD_MAGIC: u32 = u32::from_le_bytes(*b"SLTG");
pub const VERSION: u32 = 0x1_0002;
pub const HEADER_SIZE: usize = 0x54;

/// The segments, in their order.
pub mod part {
    pub const TYPES: usize = 0;
    pub const IMPORTS: usize = 1;
    pub const SOURCES: usize = 2;
    pub const BASES: usize = 3;
    pub const ID_HASHES: usize = 4;
    pub const IDS: usize = 5;
    pub const NAME_HASHES: usize = 6;
    pub const NAMES: usize = 7;
    pub const TEXTS: usize = 8;
    pub const KINDS: usize = 9;
    pub const TABLES: usize = 10;
    pub const VALUES: usize = 11;
    pub const CUSTOM: usize = 12;
    pub const COUNT: usize = 15;
}

type Result<T> = core::result::Result<T, i32>;

struct Reader<'a> {
    data: &'a [u8],
    parts: [(usize, usize); part::COUNT],
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Result<[u8; N]> {
    let end = at.checked_add(N).ok_or(INVALID)?;
    Ok(data.get(at..end).ok_or(INVALID)?.try_into().unwrap())
}

fn word(data: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(data, at)?))
}

fn half(data: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(bytes(data, at)?))
}

/// A place in a segment. Instead of one, there can be a -1.
fn place(number: u32) -> Option<usize> {
    (number as i32 >= 0).then_some(number as usize)
}

impl<'a> Reader<'a> {
    fn part(&self, which: usize) -> &'a [u8] {
        let (start, size) = self.parts[which];
        &self.data[start..start + size]
    }

    fn name(&self, at: u32) -> Result<Option<Text>> {
        let Some(at) = place(at) else {
            return Ok(None);
        };
        let names = self.part(part::NAMES);
        let length = word(names, at + 8)? as u8 as usize;
        let text = names.get(at + 12..at + 12 + length).ok_or(INVALID)?;
        Ok(Some(decode(text)))
    }

    fn text(&self, at: u32) -> Result<Option<Text>> {
        let Some(at) = place(at) else {
            return Ok(None);
        };
        let texts = self.part(part::TEXTS);
        let length = half(texts, at)? as usize;
        let text = texts.get(at + 2..at + 2 + length).ok_or(INVALID)?;
        Ok(Some(decode(text)))
    }

    fn id(&self, at: u32) -> Result<Id> {
        match place(at) {
            Some(at) => bytes(self.part(part::IDS), at),
            None => Ok(NO_ID),
        }
    }

    /// A type: if it is negative, it is a simple one; if not, it is in its segment.
    fn kind(&self, number: u32, depth: usize) -> Result<Kind> {
        const DEEPEST: usize = 32;
        let Some(at) = place(number) else {
            return Ok(Kind::Simple(number as u16 & 0x0FFF));
        };
        if depth > DEEPEST {
            return Err(INVALID);
        }
        let kinds = self.part(part::KINDS);
        let (first, second) = (half(kinds, at)?, word(kinds, at + 4)?);
        let inner = |number| self.kind(number, depth + 1).map(Box::new);
        Ok(match first {
            only::POINTER => Kind::Pointer(inner(second)?),
            only::LIST => Kind::List(inner(second)?),
            only::NAMED => Kind::Named(second),
            only::TABLE => {
                let tables = self.part(part::TABLES);
                let at = place(second).ok_or(INVALID)?;
                let count = half(tables, at + 4)? as usize;
                let limits = (0..count)
                    .map(|one| {
                        let at = at + 8 + one * 8;
                        Ok((word(tables, at)?, word(tables, at + 4)? as i32))
                    })
                    .collect::<Result<_>>()?;
                Kind::Table(inner(word(tables, at)?)?, limits)
            }
            simple => Kind::Simple(simple),
        })
    }

    /// A value: small ones go in the number itself, with the type in front.
    fn constant(&self, number: u32) -> Result<Constant> {
        let Some(at) = place(number) else {
            const SMALL: u32 = 0x03FF_FFFF;
            let kind = (number >> 26) as u16 & 0x1F;
            return Ok(Constant::Number(kind, (number & SMALL) as u64));
        };
        let values = self.part(part::VALUES);
        let kind = half(values, at)?;
        Ok(match kind {
            crate::variant::kind::BSTR => {
                let length = word(values, at + 2)?;
                // Without text, the size is -1.
                let length = place(length).unwrap_or(0);
                let end = (at + 6).checked_add(length).ok_or(INVALID)?;
                Constant::Text(decode(values.get(at + 6..end).ok_or(INVALID)?))
            }
            5 | 6 | 7 | 20 | 21 => {
                Constant::Number(kind, u64::from_le_bytes(bytes(values, at + 2)?))
            }
            _ => Constant::Number(kind, word(values, at + 2)? as u64),
        })
    }

    fn custom(&self, first: u32) -> Result<Custom> {
        let records = self.part(part::CUSTOM);
        let mut found = Custom::new();
        let mut next = first;
        while let Some(at) = place(next) {
            // More than those that fit means they go in circles.
            if found.len() > records.len() / 12 {
                return Err(INVALID);
            }
            let id = self.id(word(records, at)?)?;
            found.push((id, self.constant(word(records, at + 4)?)?));
            next = word(records, at + 8)?;
        }
        Ok(found)
    }

    fn function(&self, record: &[u8], id: u32, name: u32) -> Result<Function> {
        const FIXED: usize = 0x18;
        const PARAMETER: usize = 12;
        const HAS_CUSTOM: u32 = 0x80;
        const HAS_DEFAULTS: u32 = 0x1000;
        const BY_NUMBER: u32 = 0x2000;
        let codes = word(record, 0x10)?;
        let count = half(record, 0x14)? as usize;
        let parameters = record.len().checked_sub(count * PARAMETER);
        let parameters = parameters.filter(|&at| at >= FIXED).ok_or(INVALID)?;
        let defaults = match codes & HAS_DEFAULTS {
            0 => None,
            _ => Some(parameters.checked_sub(count * 4).ok_or(INVALID)?),
        };
        // What is in the middle can end at any point.
        let more = &record[FIXED..defaults.unwrap_or(parameters).max(FIXED)];
        let extra = |at: usize| word(more, at * 4).ok();
        let absent = u32::MAX;
        let custom = |at: usize| match codes & HAS_CUSTOM {
            0 => Ok(Custom::new()),
            _ => self.custom(extra(at).unwrap_or(absent)),
        };
        let parameters = (0..count)
            .map(|one| {
                let at = parameters + one * PARAMETER;
                let default = match defaults {
                    Some(defaults) => word(record, defaults + one * 4)?,
                    None => absent,
                };
                Ok(Parameter {
                    kind: self.kind(word(record, at)?, 0)?,
                    name: self.name(word(record, at + 4)?)?,
                    flags: half(record, at + 8)?,
                    default: match default == absent {
                        true => None,
                        false => Some(self.constant(default)?),
                    },
                    custom: custom(7 + one)?,
                })
            })
            .collect::<Result<_>>()?;
        let entry = extra(2).unwrap_or(absent);
        Ok(Function {
            id: id as i32,
            name: self.name(name)?,
            kind: codes & 7,
            how: codes >> 3 & 0xF,
            convention: codes >> 8 & 0xF,
            returns: self.kind(word(record, 4)?, 0)?,
            parameters,
            optional: half(record, 0x16)? as i16,
            // The first bit says something else.
            place: half(record, 0xC)? & !1,
            flags: word(record, 8)?,
            help: Help {
                topic: extra(0).unwrap_or(0),
                text: self.text(extra(1).unwrap_or(absent))?,
                text_number: extra(5).unwrap_or(0),
            },
            library: self.text(extra(4).unwrap_or(absent))?,
            entry: match codes & BY_NUMBER {
                0 => self.text(entry)?.map(Entry::Name),
                _ => Some(Entry::Number(entry as u16)),
            },
            custom: custom(6)?,
        })
    }

    fn variable(&self, record: &[u8], id: u32, name: u32) -> Result<Variable> {
        const FIXED: usize = 0x14;
        let extra = |at: usize| word(record, FIXED + at * 4).ok();
        let absent = u32::MAX;
        let value = word(record, 0x10)?;
        let storage = half(record, 0xC)? as u32;
        Ok(Variable {
            id: id as i32,
            name: self.name(name)?,
            kind: self.kind(word(record, 4)?, 0)?,
            storage,
            place: match storage {
                how::CONSTANT => Place::Constant(self.constant(value)?),
                _ => Place::Offset(value),
            },
            flags: word(record, 8)?,
            help: Help {
                topic: extra(0).unwrap_or(0),
                text: self.text(extra(1).unwrap_or(absent))?,
                text_number: extra(4).unwrap_or(0),
            },
            custom: self.custom(extra(3).unwrap_or(absent))?,
        })
    }

    /// The functions and variables of a type: first all of them and then three lists, with their
    /// numbers, their names and where each one starts.
    fn members(&self, start: usize, functions: usize, all: usize) -> Result<Members> {
        let (mut first, mut second) = (Vec::new(), Vec::new());
        if all == 0 {
            return Ok((first, second));
        }
        let size = word(self.data, start)? as usize;
        let records = start + 4;
        let end = records.checked_add(size).ok_or(INVALID)?;
        let data = self.data.get(records..end).ok_or(INVALID)?;
        for at in 0..all {
            let list = |which: usize| word(self.data, end + (which * all + at) * 4);
            let (id, name, record) = (list(0)?, list(1)?, list(2)? as usize);
            let size = half(data, record)? as usize;
            let record = data.get(record..record + size).ok_or(INVALID)?;
            match at < functions {
                true => first.push(self.function(record, id, name)?),
                false => second.push(self.variable(record, id, name)?),
            }
        }
        Ok((first, second))
    }

    /// The interfaces of a class, each with where the next one is.
    fn bases(&self, first: u32, count: usize) -> Result<Vec<Base>> {
        let records = self.part(part::BASES);
        let mut next = first;
        let mut found = Vec::new();
        while let (Some(at), true) = (place(next), found.len() < count) {
            found.push(Base {
                number: word(records, at)?,
                flags: word(records, at + 4)?,
                custom: self.custom(word(records, at + 8)?)?,
            });
            next = word(records, at + 12)?;
        }
        Ok(found)
    }

    fn one(&self, record: &[u8], dispatch: Option<u32>) -> Result<Type> {
        let read = |at| word(record, at);
        let first = read(0)?;
        let which = first & 0xF;
        let (functions, variables) = (half(record, 0x18)? as usize, half(record, 0x1A)? as usize);
        let all = functions + variables;
        let (functions, variables) = self.members(read(4)? as usize, functions, all)?;
        let bases = half(record, 0x4C)? as usize;
        let more = read(0x54)?;
        let base = |number| Base {
            number,
            flags: 0,
            custom: Custom::new(),
        };
        let version = read(0x38)?;
        Ok(Type {
            name: self.name(read(0x34)?)?.unwrap_or_default(),
            which,
            flags: read(0x30)?,
            id: self.id(read(0x2C)?)?,
            version: (version as u16, (version >> 16) as u16),
            help: Help {
                text: self.text(read(0x3C)?)?,
                text_number: read(0x40)?,
                topic: read(0x44)?,
            },
            custom: self.custom(read(0x48)?)?,
            align: (first >> 11 & 0x1F) as u16,
            size: read(0x50)?,
            table_size: half(record, 0x4E)?,
            functions,
            variables,
            bases: match which {
                which::CLASS => self.bases(more, bases)?,
                // Those that only go by name all derive from `IDispatch`.
                which::DISPATCH if more == u32::MAX => {
                    dispatch.map(base).into_iter().take(bases).collect()
                }
                which::INTERFACE | which::DISPATCH if more != u32::MAX && bases > 0 => {
                    alloc::vec![base(more)]
                }
                _ => Vec::new(),
            },
            alias: match which {
                which::ALIAS => Some(self.kind(more, 0)?),
                _ => None,
            },
            library: match which {
                which::MODULE => self.text(more)?,
                _ => None,
            },
        })
    }

    fn sources(&self) -> Result<(Vec<usize>, Vec<Source>)> {
        const FIXED: usize = 14;
        let records = self.part(part::SOURCES);
        let (mut places, mut found) = (Vec::new(), Vec::new());
        let mut at = 0;
        while at + FIXED <= records.len() {
            let length = (half(records, at + 12)? >> 2) as usize;
            let name = records.get(at + FIXED..at + FIXED + length);
            places.push(at);
            found.push(Source {
                id: self.id(word(records, at)?)?,
                language: word(records, at + 4)?,
                version: (half(records, at + 8)?, half(records, at + 10)?),
                file: decode(name.ok_or(INVALID)?),
            });
            at = (at + FIXED + length).next_multiple_of(4);
        }
        Ok((places, found))
    }

    fn imports(&self, places: &[usize]) -> Result<Vec<Import>> {
        const BY_ID: u32 = 0x1_0000;
        let read = |record: &[u8; IMPORT_SIZE as usize]| {
            let (first, file, third) = (word(record, 0)?, word(record, 4)?, word(record, 8)?);
            Ok(Import {
                source: places
                    .iter()
                    .position(|&at| at == file as usize)
                    .ok_or(INVALID)?,
                which: first >> 24 & 0xF,
                sought: match first & BY_ID {
                    0 => Sought::Index(third),
                    _ => Sought::Id(self.id(third)?),
                },
            })
        };
        let records = self.part(part::IMPORTS);
        records
            .as_chunks::<{ IMPORT_SIZE as usize }>()
            .0
            .iter()
            .map(read)
            .collect()
    }
}

type Members = (Vec<Function>, Vec<Variable>);

pub fn read(data: &[u8]) -> Result<Library> {
    const HAS_HELP_FILE: u32 = 0x10;
    const HAS_TEXT_FILE: u32 = 0x100;
    let header = |at| word(data, at);
    match header(0)? {
        MAGIC => {}
        OLD_MAGIC => return Err(UNSUPPORTED),
        _ => return Err(UNSUPPORTED),
    }
    let flags = header(0x14)?;
    let count = header(0x20)? as usize;
    let mut at = HEADER_SIZE;
    let text_file = match flags & HAS_TEXT_FILE {
        0 => u32::MAX,
        _ => {
            at += 4;
            header(HEADER_SIZE)?
        }
    };
    // Before the segments there is a list with the place of each type, which is already known.
    at = at
        .checked_add(count.checked_mul(4).ok_or(INVALID)?)
        .ok_or(INVALID)?;
    let mut parts = [(0, 0); part::COUNT];
    for (which, part) in parts.iter_mut().enumerate() {
        let (start, size) = (header(at + which * 16)?, header(at + which * 16 + 4)?);
        if let Some(start) = place(start) {
            let end = start.checked_add(size as usize).ok_or(INVALID)?;
            if end > data.len() {
                return Err(INVALID);
            }
            *part = (start, size as usize);
        }
    }
    let reader = Reader { data, parts };
    let (places, sources) = reader.sources()?;
    let dispatch = Some(header(0x4C)?).filter(|&number| number != u32::MAX);
    let records = reader.part(part::TYPES);
    let version = header(0x18)?;
    if records.len() / (TYPE_SIZE as usize) < count {
        return Err(INVALID);
    }
    Ok(Library {
        name: reader.name(header(0x38)?)?,
        id: reader.id(header(8)?)?,
        language: header(0x10)?,
        system: flags & 0xF,
        version: (version as u16, (version >> 16) as u16),
        // It is said of those that are in a file.
        flags: header(0x1C)? as u16 | HAS_DISK_IMAGE,
        help: Help {
            text: reader.text(header(0x24)?)?,
            text_number: header(0x28)?,
            topic: header(0x2C)?,
        },
        help_file: match flags & HAS_HELP_FILE {
            0 => None,
            _ => reader.text(header(0x3C)?)?,
        },
        text_file: reader.text(text_file)?,
        custom: reader.custom(header(0x40)?)?,
        types: records
            .as_chunks::<{ TYPE_SIZE as usize }>()
            .0
            .iter()
            .take(count)
            .map(|record| Ok(Arc::new(reader.one(record, dispatch)?)))
            .collect::<Result<_>>()?,
        imports: reader.imports(&places)?,
        sources,
        dispatch,
        names: (header(0x30)?, header(0x34)?),
    })
}
