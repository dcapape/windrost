//! What an event has inside, wherever it is known from, and how it is told to the programs.

use crate::Guid;
use comun::mof::{input, output};

/// `EVENT_DESCRIPTOR`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Descriptor {
    pub id: u16,
    pub version: u8,
    pub channel: u8,
    pub level: u8,
    pub opcode: u8,
    pub task: u16,
    pub keyword: u64,
}

/// `DECODING_SOURCE`
pub mod source {
    pub const MANIFEST: u32 = 0;
    pub const CLASS: u32 = 1;
    pub const TRACE_LOGGING: u32 = 3;
    pub const MOST: u32 = 4;
}

/// How many there are, or how much it takes up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Amount {
    #[default]
    Unknown,
    /// Said by whoever describes it.
    Fixed(u16),
    /// What another property says, which goes before.
    Other(usize),
}

#[derive(Clone, Debug)]
pub enum Kind {
    /// How it is kept, how it is shown and its map.
    Value(u16, u16, Option<String>),
    /// Where its members start, and how many there are.
    Struct(usize, usize),
}

#[derive(Clone, Debug)]
pub struct Property {
    pub name: String,
    pub kind: Kind,
    /// Unknown if it is not a list.
    pub count: Amount,
    pub length: Amount,
    pub tag: u32,
}

impl Property {
    pub fn value(name: impl Into<String>, input: u16, output: u16) -> Self {
        Self {
            name: name.into(),
            kind: Kind::Value(input, output, None),
            count: Amount::Unknown,
            length: Amount::Unknown,
            tag: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub provider: Guid,
    /// That of the class.
    pub event: Guid,
    pub descriptor: Descriptor,
    pub source: u32,
    pub provider_name: Option<String>,
    pub provider_message: Option<String>,
    pub level: Option<String>,
    pub channel: Option<String>,
    pub keywords: Vec<String>,
    pub task: Option<String>,
    pub opcode: Option<String>,
    pub message: Option<String>,
    pub name: Option<String>,
    pub tag: u32,
    /// First those that are not inside any other, which are `top`.
    pub properties: Vec<Property>,
    pub top: usize,
}

/// How much one always takes up. Nothing if it depends on what there is.
pub fn fixed_size(kind: u16, pointer: usize) -> Option<usize> {
    Some(match kind {
        input::INT8 | input::UINT8 | input::ANSI_CHAR => 1,
        input::INT16 | input::UINT16 | input::UNICODE_CHAR => 2,
        input::INT32 | input::UINT32 | input::HEX32 | input::FLOAT | input::BOOLEAN => 4,
        input::INT64 | input::UINT64 | input::HEX64 | input::DOUBLE | input::FILE_TIME => 8,
        input::GUID | input::SYSTEM_TIME => 16,
        input::POINTER | input::SIZE_T => pointer,
        _ => return None,
    })
}

/// Something with texts at the end, whose places are written down before.
#[derive(Default)]
pub struct Block {
    data: Vec<u8>,
    texts: Vec<(usize, Vec<u16>)>,
}

impl Block {
    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.data.extend_from_slice(bytes);
        self
    }

    pub fn number(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn short(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn descriptor(&mut self, one: &Descriptor) -> &mut Self {
        self.short(one.id)
            .bytes(&[one.version, one.channel, one.level, one.opcode])
            .short(one.task)
            .bytes(&one.keyword.to_le_bytes())
    }

    /// Where it will be, or zero if there is none.
    pub fn text(&mut self, text: Option<&str>) -> &mut Self {
        if let Some(text) = text {
            let units = text.encode_utf16().chain([0]).collect();
            self.texts.push((self.data.len(), units));
        }
        self.number(0)
    }

    /// Several, and another null after the last one.
    fn list(&mut self, texts: &[String]) -> &mut Self {
        match texts {
            [] => self.number(0),
            _ => self.text(Some(&(texts.join("\0") + "\0"))),
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        for (place, units) in self.texts {
            let at = self.data.len() as u32;
            self.data[place..place + 4].copy_from_slice(&at.to_le_bytes());
            let bytes = units.into_iter().flat_map(u16::to_le_bytes);
            self.data.extend(bytes);
        }
        self.data
    }
}

impl Schema {
    /// `TRACE_EVENT_INFO`
    pub fn write(&self) -> Vec<u8> {
        let mut block = Block::default();
        block
            .bytes(&self.provider)
            .bytes(&self.event)
            .descriptor(&self.descriptor)
            .number(self.source)
            .text(self.provider_name.as_deref())
            .text(self.level.as_deref())
            .text(self.channel.as_deref())
            .list(&self.keywords)
            .text(self.task.as_deref())
            .text(self.opcode.as_deref())
            .text(self.message.as_deref())
            .text(self.provider_message.as_deref())
            .number(0)
            .number(0)
            .text(self.name.as_deref())
            .number(0)
            .number(self.properties.len() as u32)
            .number(self.top as u32)
            // The first four bits are flags.
            .number(self.tag << 4);
        for one in &self.properties {
            write_property(&mut block, one);
        }
        block.finish()
    }
}

/// `EVENT_PROPERTY_INFO`
fn write_property(block: &mut Block, one: &Property) {
    const STRUCT: u32 = 0x1;
    const OTHER_LENGTH: u32 = 0x2;
    const OTHER_COUNT: u32 = 0x4;
    const FIXED_LENGTH: u32 = 0x10;
    const FIXED_COUNT: u32 = 0x20;
    const HAS_TAG: u32 = 0x40;
    let (mut flags, mut count, mut length) = (0, 1, 0);
    match one.count {
        Amount::Unknown => {}
        Amount::Fixed(fixed) => {
            flags |= FIXED_COUNT;
            count = fixed;
        }
        Amount::Other(index) => {
            flags |= OTHER_COUNT;
            count = index as u16;
        }
    }
    match (one.length, &one.kind) {
        (Amount::Fixed(fixed), _) => {
            flags |= FIXED_LENGTH;
            length = fixed;
        }
        (Amount::Other(index), _) => {
            flags |= OTHER_LENGTH;
            length = index as u16;
        }
        (Amount::Unknown, Kind::Value(input, ..)) => {
            length = fixed_size(*input, 8).unwrap_or(0) as u16;
        }
        (Amount::Unknown, Kind::Struct(..)) => {}
    }
    if one.tag != 0 {
        flags |= HAS_TAG;
    }
    if matches!(one.kind, Kind::Struct(..)) {
        flags |= STRUCT;
    }
    block.number(flags).text(Some(&one.name));
    match &one.kind {
        Kind::Value(input, output, map) => {
            block.short(*input).short(*output).text(map.as_deref());
        }
        Kind::Struct(start, members) => {
            block.short(*start as u16).short(*members as u16).number(0);
        }
    }
    block.short(count).short(length).number(one.tag);
}

/// The names that Windows has for everyone.
pub fn usual_level(value: u8) -> Option<&'static str> {
    Some(match value {
        1 => "Critical",
        2 => "Error",
        3 => "Warning",
        4 => "Information",
        5 => "Verbose",
        _ => return None,
    })
}

pub fn usual_opcode(value: u8) -> Option<&'static str> {
    Some(match value {
        0 => "Info",
        1 => "Start",
        2 => "Stop",
        3 => "DCStart",
        4 => "DCStop",
        5 => "Extension",
        6 => "Reply",
        7 => "Resume",
        8 => "Suspend",
        9 => "Send",
        240 => "Receive",
        _ => return None,
    })
}

/// How each one is shown if nobody says so.
pub fn usual_output(kind: u16) -> u16 {
    match kind {
        input::UNICODE_STRING | input::ANSI_STRING | input::SID | input::WBEM_SID => output::STRING,
        input::INT8 => output::BYTE,
        input::UINT8 => output::UNSIGNED_BYTE,
        input::INT16 => output::SHORT,
        input::UINT16 => output::UNSIGNED_SHORT,
        input::INT32 => output::INT,
        input::UINT32 => output::UNSIGNED_INT,
        input::INT64 => output::LONG,
        input::UINT64 => output::UNSIGNED_LONG,
        input::FLOAT => output::FLOAT,
        input::DOUBLE => output::DOUBLE,
        input::BOOLEAN => output::BOOLEAN,
        input::BINARY | input::MANIFEST_COUNTED_BINARY => output::HEX_BINARY,
        input::GUID => output::GUID,
        input::POINTER | input::HEX64 => output::HEX64,
        input::FILE_TIME | input::SYSTEM_TIME => output::DATE_TIME,
        input::HEX32 => output::HEX32,
        _ => output::STRING,
    }
}
