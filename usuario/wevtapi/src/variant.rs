//! `EVT_VARIANT`: a value of any type. What the pointers point to goes behind them, in the same
//! block.

use super::{Answer, INVALID_PARAMETER, give};

pub enum Value {
    Null,
    Text(String),
    Byte(u8),
    Short(u16),
    Number(u32),
    Long(u64),
    Flag(bool),
    Time(u64),
    /// Bits, which are shown in hexadecimal.
    Bits(u64),
    /// `S-1-…`.
    User(String),
    /// `{…}`.
    Guid(String),
    Texts(Vec<String>),
    Handle(usize),
}

const SIZE: usize = 16;

fn wide(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn sid(text: &str) -> Option<Vec<u8>> {
    let mut parts = text.strip_prefix("S-1-")?.split('-');
    let authority: u64 = parts.next()?.parse().ok()?;
    let numbers: Vec<u32> = parts.map(|part| part.parse().ok()).collect::<Option<_>>()?;
    let mut sid = vec![1, numbers.len() as u8];
    sid.extend(&authority.to_be_bytes()[2..]);
    sid.extend(numbers.iter().flat_map(|one| one.to_le_bytes()));
    Some(sid)
}

fn guid(text: &str) -> Option<Vec<u8>> {
    let digits: String = text.chars().filter(char::is_ascii_hexdigit).collect();
    let number = u128::from_str_radix(&digits, 16).ok()?;
    let mut bytes = number.to_be_bytes();
    // The first three parts are numbers.
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    (digits.len() == 32).then(|| bytes.to_vec())
}

impl Value {
    /// The number, its type and what there is behind, if it is a pointer.
    fn parts(&self) -> (u64, u32, Vec<u8>) {
        let pointed = |kind, data: Option<Vec<u8>>| match data {
            Some(data) => (0, kind, data),
            None => (0, 0, Vec::new()),
        };
        match self {
            Self::Null | Self::Texts(_) => (0, 0, Vec::new()),
            Self::Text(text) => (0, 1, wide(text)),
            Self::Byte(number) => (*number as u64, 4, Vec::new()),
            Self::Short(number) => (*number as u64, 6, Vec::new()),
            Self::Number(number) => (*number as u64, 8, Vec::new()),
            Self::Long(number) => (*number, 10, Vec::new()),
            Self::Flag(flag) => (*flag as u64, 13, Vec::new()),
            Self::Guid(text) => pointed(15, guid(text)),
            Self::Time(time) => (*time, 17, Vec::new()),
            Self::User(text) => pointed(19, sid(text)),
            Self::Bits(bits) => (*bits, 21, Vec::new()),
            Self::Handle(handle) => (*handle as u64, 32, Vec::new()),
        }
    }
}

/// Writes some of them.
///
/// # Safety
///
/// `target` has to have that room.
pub unsafe fn write(values: &[Value], room: u32, target: *mut u8, used: *mut u32) -> Answer {
    const TEXT: u32 = 1;
    const IS_LIST: u32 = 128;
    let base = target as u64;
    let mut data = vec![0; values.len() * SIZE];
    for (at, value) in values.iter().enumerate() {
        let (mut number, mut kind, mut count) = (0, 0, 0);
        data.resize(data.len().next_multiple_of(8), 0);
        let start = data.len() as u64;
        match value {
            Value::Texts(texts) => {
                (number, kind) = (base.wrapping_add(start), TEXT | IS_LIST);
                count = texts.len() as u32;
                let mut place = start + 8 * texts.len() as u64;
                let texts: Vec<Vec<u8>> = texts.iter().map(|text| wide(text)).collect();
                for text in &texts {
                    data.extend(base.wrapping_add(place).to_le_bytes());
                    place += text.len() as u64;
                }
                texts.iter().for_each(|text| data.extend(text));
            }
            value => {
                let (own, own_kind, behind) = value.parts();
                (number, kind) = (number + own, kind + own_kind);
                if !behind.is_empty() {
                    number = base.wrapping_add(start);
                    if own_kind == TEXT {
                        count = behind.len() as u32 / 2 - 1;
                    }
                    data.extend(behind);
                }
            }
        }
        let own = &mut data[at * SIZE..][..SIZE];
        own[..8].copy_from_slice(&number.to_le_bytes());
        own[8..12].copy_from_slice(&count.to_le_bytes());
        own[12..].copy_from_slice(&kind.to_le_bytes());
    }
    // SAFETY: the caller guarantees it.
    unsafe { give(&data, room, target, used) }
}

/// Reads one that a program gives, if it is a number or a yes or no.
///
/// # Safety
///
/// It has to be one.
pub unsafe fn number(value: *const u8) -> Answer<u64> {
    if value.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let (number, kind) = unsafe {
        let numbers = value.cast::<u32>();
        (
            value.cast::<u64>().read_unaligned(),
            numbers.add(3).read_unaligned(),
        )
    };
    match kind {
        7 | 8 | 13 | 20 => Ok(number & 0xFFFF_FFFF),
        9 | 10 | 21 => Ok(number),
        _ => Err(INVALID_PARAMETER),
    }
}
