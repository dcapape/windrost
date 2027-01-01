//! Where each property is in the data of an event: there is no other way than going through those
//! before it.

use crate::schema::{Amount, Kind, Schema, fixed_size};
use comun::mof::{input, output};

const ADDRESS: usize = 16;

/// How much a value takes up. `length` is in letters for the texts, and in bytes for the rest; zero
/// if it is not known. Nothing if it does not fit.
pub fn size_of(kind: u16, shown: u16, length: usize, data: &[u8], pointer: usize) -> Option<usize> {
    let short = |bytes: fn([u8; 2]) -> u16| Some(bytes(*data.first_chunk()?) as usize + 2);
    let sid = |data: &[u8]| Some(8 + 4 * *data.get(1)? as usize);
    let size = match kind {
        input::NONE => 0,
        input::UNICODE_STRING if length != 0 => 2 * length,
        input::ANSI_STRING | input::BINARY if length != 0 => length,
        // The last one may not have its null.
        input::UNICODE_STRING => {
            let units = data.as_chunks::<2>().0;
            let end = units.iter().position(|unit| *unit == [0; 2]);
            2 * end.map_or(units.len(), |at| at + 1)
        }
        input::ANSI_STRING => {
            let end = data.iter().position(|byte| *byte == 0);
            end.map_or(data.len(), |at| at + 1)
        }
        input::BINARY if shown == output::IPV6 => ADDRESS,
        input::BINARY => 0,
        input::SID => sid(data)?,
        input::WBEM_SID if data.first_chunk() == Some(&[0; 4]) => 4,
        input::WBEM_SID => 2 * pointer + sid(data.get(2 * pointer..)?)?,
        input::MANIFEST_COUNTED_STRING
        | input::MANIFEST_COUNTED_ANSI_STRING
        | input::MANIFEST_COUNTED_BINARY
        | input::COUNTED_STRING
        | input::COUNTED_ANSI_STRING => short(u16::from_le_bytes)?,
        input::REVERSED_COUNTED_STRING | input::REVERSED_COUNTED_ANSI_STRING => {
            short(u16::from_be_bytes)?
        }
        input::REST_STRING | input::REST_ANSI_STRING => data.len(),
        input::HEX_DUMP => 4 + u32::from_le_bytes(*data.first_chunk()?) as usize,
        _ => fixed_size(kind, pointer)?,
    };
    (size <= data.len()).then_some(size)
}

/// What is looked for: a property, and which one of the list.
pub struct Wanted {
    pub name: String,
    pub index: Option<usize>,
}

struct Walk<'a> {
    schema: &'a Schema,
    data: &'a [u8],
    pointer: usize,
    at: usize,
    /// The numbers that there have been, for the lengths.
    numbers: Vec<usize>,
}

/// Where it starts and ends, once it is found.
type Found = Option<(usize, usize)>;

impl Walk<'_> {
    fn amount(&self, amount: Amount) -> Option<usize> {
        match amount {
            Amount::Unknown => None,
            Amount::Fixed(fixed) => Some(fixed.into()),
            Amount::Other(index) => self.numbers.get(index).copied(),
        }
    }

    /// Goes through some properties. The error is that the data is not as it should.
    fn go(&mut self, from: usize, count: usize, wanted: &[Wanted]) -> Result<Found, ()> {
        let schema = self.schema;
        for index in from..from + count {
            let one = schema.properties.get(index).ok_or(())?;
            let wanted = match wanted {
                [first, ..] if first.name == one.name => wanted,
                _ => &[],
            };
            let start = self.at;
            let times = self.amount(one.count).unwrap_or(1);
            if let [
                Wanted {
                    index: Some(at), ..
                },
                ..,
            ] = wanted
                && *at >= times
            {
                return Ok(None);
            }
            for time in 0..times {
                let own = self.at;
                match &one.kind {
                    Kind::Struct(first, members) => {
                        let is_it = wanted
                            .first()
                            .is_some_and(|one| one.index.unwrap_or(0) == time);
                        let inside = match is_it {
                            true => &wanted[1..],
                            false => &[],
                        };
                        let found = self.go(*first, *members, inside)?;
                        if found.is_some() || !inside.is_empty() {
                            return Ok(found);
                        }
                    }
                    Kind::Value(input, output, _) => {
                        let length = self.amount(one.length).unwrap_or(0);
                        let rest = &self.data[self.at..];
                        // One whose length is said to be zero has nothing.
                        let size = match (one.length, length) {
                            (Amount::Other(_), 0) => 0,
                            _ => size_of(*input, *output, length, rest, self.pointer).ok_or(())?,
                        };
                        if times == 1 && size <= 8 {
                            let mut bytes = [0; 8];
                            bytes[..size].copy_from_slice(&rest[..size]);
                            self.numbers[index] = u64::from_le_bytes(bytes) as usize;
                        }
                        self.at += size;
                    }
                }
                if let [
                    Wanted {
                        index: Some(at), ..
                    },
                ] = wanted
                    && *at == time
                {
                    return Ok(Some((own, self.at)));
                }
                // The rest of those that take up nothing are where this one is.
                if self.at == own {
                    if let [Wanted { index: Some(_), .. }] = wanted {
                        return Ok(Some((own, own)));
                    }
                    break;
                }
            }
            if let [Wanted { index: None, .. }] = wanted {
                return Ok(Some((start, self.at)));
            }
        }
        Ok(None)
    }
}

/// Where a property is. The error is that the data is not as it should.
pub fn find(schema: &Schema, data: &[u8], pointer: usize, wanted: &[Wanted]) -> Result<Found, ()> {
    let mut walk = Walk {
        schema,
        data,
        pointer,
        at: 0,
        numbers: vec![0; schema.properties.len()],
    };
    walk.go(0, schema.top, wanted)
}
