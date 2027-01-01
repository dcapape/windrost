//! TraceLogging: the events that carry what they have inside with them, as `TraceLoggingProvider.h`
//! writes it.

use crate::Guid;
use crate::schema::{
    Amount, Descriptor, Kind, Property, Schema, source, usual_level, usual_opcode,
};
use comun::mof::{input, output};

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn short(&mut self) -> Option<u16> {
        let (first, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u16::from_le_bytes(*first))
    }

    fn text(&mut self) -> Option<String> {
        let end = self.0.iter().position(|one| *one == 0)?;
        let text = String::from_utf8_lossy(&self.0[..end]).into_owned();
        self.0 = &self.0[end + 1..];
        Some(text)
    }

    /// 28 bits, seven in each byte, and the last ones only if they are not zero.
    fn tag(&mut self) -> Option<u32> {
        let mut tag = 0;
        for shift in [21, 14, 7, 0] {
            let byte = self.byte()?;
            tag |= u32::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                break;
            }
        }
        Some(tag)
    }

    /// The size goes first, with itself.
    fn sized(data: &'a [u8]) -> Option<Self> {
        let size = Self(data).short()? as usize;
        Some(Self(data.get(2..size)?))
    }
}

struct Field {
    property: Property,
    members: Vec<Field>,
}

/// How it is shown, with the numbers of `TDH_OUT_TYPE`.
fn output_of(kind: u16, shown: u8) -> u16 {
    match shown {
        1 => output::NO_PRINT,
        2 => output::STRING,
        3 => output::BOOLEAN,
        4 => match kind {
            input::INT8 | input::UINT8 => output::HEX8,
            input::INT16 | input::UINT16 => output::HEX16,
            input::INT32 | input::UINT32 | input::HEX32 => output::HEX32,
            input::BINARY | input::MANIFEST_COUNTED_BINARY => output::HEX_BINARY,
            _ => output::HEX64,
        },
        5 => output::PID,
        6 => output::TID,
        7 => output::PORT,
        8 => output::IPV4,
        9 => output::IPV6,
        10 => output::SOCKET_ADDRESS,
        11 => output::XML,
        12 => output::JSON,
        13 => output::WIN32_ERROR,
        14 => output::NT_STATUS,
        15 => output::HRESULT,
        16 => output::DATE_TIME,
        17 => match kind {
            input::INT8 | input::UINT8 => output::BYTE,
            input::INT16 | input::UINT16 => output::SHORT,
            input::INT32 | input::UINT32 | input::HEX32 => output::INT,
            _ => output::LONG,
        },
        18 => match kind {
            input::INT8 | input::UINT8 => output::UNSIGNED_BYTE,
            input::INT16 | input::UINT16 => output::UNSIGNED_SHORT,
            input::INT32 | input::UINT32 | input::HEX32 => output::UNSIGNED_INT,
            _ => output::UNSIGNED_LONG,
        },
        33..=38 => shown.into(),
        _ => output::NONE,
    }
}

/// How deep some structures can be inside others.
const DEEPEST: usize = 16;

fn field(reader: &mut Reader, level: usize, target: &mut Vec<Field>) -> Option<()> {
    const STRUCT: u8 = 24;
    const FIXED: u8 = 0x20;
    const VARIABLE: u8 = 0x40;
    const CUSTOM: u8 = 0x60;
    const GOES_ON: u8 = 0x80;
    let name = reader.text()?;
    let kind = reader.byte()?;
    let shown = match kind & GOES_ON {
        0 => 0,
        _ => reader.byte()?,
    };
    let tag = match shown & GOES_ON {
        0 => 0,
        _ => reader.tag()?,
    };
    let shown = shown & !GOES_ON;
    let hidden = |suffix: &str| Field {
        property: Property::value(name.clone() + suffix, input::UINT16, output::NO_PRINT),
        members: Vec::new(),
    };
    // The numbers that go before are properties too. Here, how many places back they are.
    let count = match kind & CUSTOM {
        FIXED => Amount::Fixed(reader.short()?),
        VARIABLE => {
            target.push(hidden(".Count"));
            Amount::Other(1)
        }
        CUSTOM => {
            // How it is written inside is only known by whoever wrote it.
            let size = reader.short()? as usize;
            reader.0 = reader.0.get(size..)?;
            Amount::Unknown
        }
        _ => Amount::Unknown,
    };
    let is_custom = kind & CUSTOM == CUSTOM;
    let mut one = match kind & 0x1F {
        STRUCT if level < DEEPEST => {
            let mut members = Vec::new();
            for _ in 0..shown {
                field(reader, level + 1, &mut members)?;
            }
            let mut property = Property::value(name, 0, 0);
            property.kind = Kind::Struct(0, 0);
            Field { property, members }
        }
        STRUCT => return None,
        kind => {
            let mut kind = u16::from(kind);
            let mut length = Amount::Unknown;
            if kind == input::BINARY || is_custom {
                // In a list, each one would need its own.
                if count != Amount::Unknown {
                    return None;
                }
                target.push(hidden(".Length"));
                length = Amount::Other(1);
                kind = input::BINARY;
            }
            let shown = output_of(kind, shown);
            let kind = match kind {
                input::MANIFEST_COUNTED_STRING => input::COUNTED_STRING,
                input::MANIFEST_COUNTED_ANSI_STRING => input::COUNTED_ANSI_STRING,
                other => other,
            };
            if !matches!(
                kind,
                1..=21 | 25 | input::COUNTED_STRING | input::COUNTED_ANSI_STRING
            ) {
                return None;
            }
            let mut property = Property::value(name, kind, shown);
            property.length = length;
            Field {
                property,
                members: Vec::new(),
            }
        }
    };
    (one.property.count, one.property.tag) = (count, tag);
    target.push(one);
    Some(())
}

/// The members of each structure go after all those of its level.
fn flatten(fields: Vec<Field>, target: &mut Vec<Property>) {
    let start = target.len();
    let mut inside = Vec::new();
    for Field {
        mut property,
        members,
    } in fields
    {
        let own = target.len();
        for amount in [&mut property.count, &mut property.length] {
            if let Amount::Other(back) = amount {
                *back = own - *back;
            }
        }
        target.push(property);
        inside.push(members);
    }
    for (index, members) in inside.into_iter().enumerate() {
        if let Kind::Struct(..) = target[start + index].kind {
            target[start + index].kind = Kind::Struct(target.len(), members.len());
            flatten(members, target);
        }
    }
}

pub fn schema(
    provider: Guid,
    descriptor: Descriptor,
    event: &[u8],
    traits: Option<&[u8]>,
) -> Option<Schema> {
    let mut reader = Reader::sized(event)?;
    let tag = reader.tag()?;
    let name = reader.text()?;
    let mut fields = Vec::new();
    while !reader.0.is_empty() {
        field(&mut reader, 0, &mut fields)?;
    }
    let top = fields.len();
    let mut properties = Vec::new();
    flatten(fields, &mut properties);
    let provider_name = traits.and_then(|data| Reader::sized(data)?.text());
    Some(Schema {
        provider,
        descriptor,
        source: source::TRACE_LOGGING,
        provider_name,
        level: usual_level(descriptor.level).map(Into::into),
        opcode: usual_opcode(descriptor.opcode).map(Into::into),
        task: Some(name.clone()),
        name: Some(name),
        tag,
        properties,
        top,
        ..Schema::default()
    })
}
