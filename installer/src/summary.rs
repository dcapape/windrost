//! The summary of a package, which is that of any compound document (`\5SummaryInformation`).

use crate::encoding;
use std::collections::BTreeMap;

pub const NAME: &str = "\u{5}SummaryInformation";

pub mod id {
    pub const CODEPAGE: u32 = 1;
    pub const TITLE: u32 = 2;
    /// The processor and the languages. In a patch, the products that it is for.
    pub const TEMPLATE: u32 = 7;
    /// In a patch, its transforms.
    pub const LAST_AUTHOR: u32 = 8;
    /// The code of the package. In a transform, those of the products that it is for.
    pub const REVISION: u32 = 9;
    pub const PAGE_COUNT: u32 = 14;
    pub const WORD_COUNT: u32 = 15;
    /// In a transform, what is checked before and what is forgiven.
    pub const CHARACTER_COUNT: u32 = 16;
    pub const LAST: u32 = 19;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Property {
    Short(i16),
    Int(i32),
    Text(String),
    /// Like a `FILETIME`.
    Time(u64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary(pub BTreeMap<u32, Property>);

/// That of the summaries of OLE: {F29F85E0-4FF9-1068-AB91-08002B27B3D9}.
const FORMAT: [u8; 16] = [
    0xE0, 0x85, 0x9F, 0xF2, 0xF9, 0x4F, 0x68, 0x10, 0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9,
];

fn long(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

impl Summary {
    pub fn text(&self, id: u32) -> &str {
        match self.0.get(&id) {
            Some(Property::Text(text)) => text,
            _ => "",
        }
    }

    pub fn number(&self, id: u32) -> Option<i32> {
        match self.0.get(&id)? {
            Property::Short(number) => Some((*number).into()),
            Property::Int(number) => Some(*number),
            _ => None,
        }
    }

    pub fn page(&self) -> u32 {
        self.number(id::CODEPAGE)
            .map_or(0, |page| page as u16 as u32)
    }

    pub fn read(data: &[u8]) -> Option<Self> {
        const HEADER: usize = 28;
        if data.get(..2)? != [0xFE, 0xFF] {
            return None;
        }
        let start = long(data, HEADER + 16)? as usize;
        let section = data.get(start..)?;
        let count = long(section, 4)? as usize;
        let mut places = Vec::new();
        for index in 0..count.min(section.len() / 8) {
            let at = 8 + index * 8;
            places.push((long(section, at)?, long(section, at + 4)? as usize));
        }
        // The page is needed for the texts.
        places.sort();
        let mut summary = Self::default();
        for (id, at) in places {
            let value = at.checked_add(4)?;
            let property = match long(section, at)? & 0xFFFF {
                2 => Property::Short(long(section, value)? as i16),
                3 => Property::Int(long(section, value)? as i32),
                30 => {
                    let size = long(section, value)? as usize;
                    let bytes = section.get(value + 4..(value + 4).checked_add(size)?)?;
                    let bytes = bytes.split(|&byte| byte == 0).next().unwrap_or(bytes);
                    Property::Text(encoding::decode(summary.page(), bytes))
                }
                64 => {
                    let low = long(section, value)? as u64;
                    Property::Time(low | (long(section, value + 4)? as u64) << 32)
                }
                _ => continue,
            };
            summary.0.insert(id, property);
        }
        Some(summary)
    }

    pub fn write(&self) -> Vec<u8> {
        let (mut places, mut values) = (Vec::new(), Vec::new());
        let start = 8 + 8 * self.0.len();
        for (id, property) in &self.0 {
            places.extend(id.to_le_bytes());
            places.extend(((start + values.len()) as u32).to_le_bytes());
            let kind: u32 = match property {
                Property::Short(_) => 2,
                Property::Int(_) => 3,
                Property::Text(_) => 30,
                Property::Time(_) => 64,
            };
            values.extend(kind.to_le_bytes());
            match property {
                Property::Short(number) => values.extend((*number as i32).to_le_bytes()),
                Property::Int(number) => values.extend(number.to_le_bytes()),
                Property::Time(time) => values.extend(time.to_le_bytes()),
                Property::Text(text) => {
                    let bytes = encoding::encode(self.page(), text);
                    values.extend((bytes.len() as u32 + 1).to_le_bytes());
                    values.extend(&bytes);
                    values.push(0);
                    values.resize(values.len().next_multiple_of(4), 0);
                }
            }
        }
        // The mark, the version of the format and that of Windows.
        let mut data = vec![0xFE, 0xFF, 0, 0, 0, 0, 2, 0];
        data.extend([0; 16]);
        data.extend(1u32.to_le_bytes());
        data.extend(FORMAT);
        data.extend(48u32.to_le_bytes());
        data.extend(((start + values.len()) as u32).to_le_bytes());
        data.extend((self.0.len() as u32).to_le_bytes());
        data.extend(places);
        data.extend(values);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let summary = Summary(BTreeMap::from([
            (1, Property::Short(1252)),
            (2, Property::Text("Un año".into())),
            (12, Property::Time(0x1234_5678_9ABC_DEF0)),
            (15, Property::Int(-2)),
        ]));
        let data = summary.write();
        assert_eq!(Summary::read(&data).unwrap(), summary);
        for end in 0..data.len() {
            // Damaged, it does not fail in another way.
            let _ = Summary::read(&data[..end]);
        }
    }
}
