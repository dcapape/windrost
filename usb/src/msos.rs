//! What a device says for Windows: that it wants to be used from a program, with WinUSB, and by which
//! GUID it is found. Based on Microsoft's public specifications (Microsoft OS Descriptors, versions
//! 1.0 and 2.0).

use alloc::string::String;
use alloc::vec::Vec;

/// The text that says that it has those of the first version.
pub const TEXT: u8 = 0xEE;

/// How to ask for them, by what that text says.
pub fn vendor_code(text: &[u8]) -> Option<u8> {
    const SIGNATURE: [u8; 14] = *b"M\0S\0F\0T\x001\x000\x000\0";
    (text.get(2..16)? == SIGNATURE).then(|| text.get(16).copied())?
}

/// The same with the second version, by the capabilities (BOS) of the device: also how much it takes
/// up.
pub fn capability(bos: &[u8]) -> Option<(u8, u16)> {
    const PLATFORM: [u8; 2] = [0x10, 5];
    const WINDOWS: [u8; 16] = [
        0xDF, 0x60, 0xDD, 0xD8, 0x89, 0x45, 0xC7, 0x4C, 0x9C, 0xD2, 0x65, 0x9D, 0x9E, 0x64, 0x8A,
        0x9F,
    ];
    let mut data = bos.get(usize::from(*bos.first()?)..)?;
    while let &[size, _, _, ..] = data
        && size >= 3
    {
        let (one, rest) = data.split_at_checked(size.into())?;
        data = rest;
        if one[1..3] == PLATFORM && one.get(4..20) == Some(&WINDOWS) {
            return Some((*one.get(26)?, number(one, 24)?));
        }
    }
    None
}

fn number(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

/// What it says of one of its interfaces, or of all of them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Interface {
    pub number: Option<u8>,
    pub is_winusb: bool,
    /// Between braces, as it writes it.
    pub guid: Option<String>,
}

fn is_winusb(id: &[u8]) -> bool {
    id.get(..6) == Some(b"WINUSB")
}

/// The first version: which interfaces want it.
pub fn compatible(data: &[u8]) -> Vec<Interface> {
    const HEAD: usize = 16;
    const EACH: usize = 24;
    let each = data.get(HEAD..).unwrap_or_default().as_chunks::<EACH>().0;
    let read = |one: &[u8; EACH]| Interface {
        number: Some(one[0]),
        is_winusb: is_winusb(&one[2..10]),
        guid: None,
    };
    each.iter().map(read).collect()
}

/// The GUID in a property, if it is that one.
fn guid(name: &[u8], value: &[u8]) -> Option<String> {
    let text = |data: &[u8]| -> String {
        let units = data.as_chunks::<2>().0.iter();
        let units = units.map(|&pair| u16::from_le_bytes(pair));
        let units = units.take_while(|&unit| unit != 0);
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    let is_it = ["DeviceInterfaceGUID", "DeviceInterfaceGUIDs"].contains(&text(name).as_str());
    let value = is_it.then(|| text(value))?;
    is_guid(&value).then_some(value)
}

/// `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`: it ends up in the name of the device.
pub fn is_guid(text: &str) -> bool {
    let is_right = |(at, byte): (usize, u8)| match at {
        0 => byte == b'{',
        37 => byte == b'}',
        9 | 14 | 19 | 24 => byte == b'-',
        _ => byte.is_ascii_hexdigit(),
    };
    text.len() == 38 && text.bytes().enumerate().all(is_right)
}

/// The first version: the GUID among the properties of an interface.
pub fn properties(data: &[u8]) -> Option<String> {
    let mut data = data.get(10..)?;
    loop {
        let size = long(data, 0).filter(|&size| size > 14)?;
        let one = data.get(..size)?;
        let name = usize::from(number(one, 8)?);
        let value = one.get(14 + name..)?;
        let value = value.get(..long(one, 10 + name)?)?;
        if let Some(found) = guid(one.get(10..10 + name)?, value) {
            return Some(found);
        }
        data = &data[size..];
    }
}

/// The second version, which says it all together.
pub fn set(data: &[u8]) -> Vec<Interface> {
    const FUNCTION: u16 = 2;
    const COMPATIBLE: u16 = 3;
    const PROPERTY: u16 = 4;
    let mut all: Vec<Interface> = Vec::new();
    let mut data = data;
    while let (Some(size), Some(kind)) = (number(data, 0), number(data, 2)) {
        let Some((one, rest)) = data.split_at_checked(size.into()) else {
            break;
        };
        if size < 4 {
            break;
        }
        data = rest;
        if kind == FUNCTION {
            all.push(Interface {
                number: one.get(4).copied(),
                ..Interface::default()
            });
            continue;
        }
        if ![COMPATIBLE, PROPERTY].contains(&kind) {
            continue;
        }
        if all.is_empty() {
            // It is of the whole device.
            all.push(Interface::default());
        }
        let Some(last) = all.last_mut() else { break };
        if kind == COMPATIBLE {
            last.is_winusb = is_winusb(one.get(4..).unwrap_or_default());
            continue;
        }
        let read = || {
            let name = usize::from(number(one, 6)?);
            let value = one.get(10 + name..)?;
            let value = value.get(..number(one, 8 + name)?.into())?;
            guid(one.get(8..8 + name)?, value)
        };
        last.guid = read().or(last.guid.take());
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUID: &str = "{6d1f1c0e-52a7-4f0f-9f4e-0a4b1c2d3e4f}";

    fn wide(text: &str) -> Vec<u8> {
        let units = text.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn first_version() {
        let mut text = [18, 3].to_vec();
        text.extend(&wide("MSFT100")[..14]);
        text.extend([0x20, 0]);
        assert_eq!(vendor_code(&text), Some(0x20));
        assert_eq!(vendor_code(&text[..10]), None);
        let mut ids = [0; 40];
        ids[16] = 3;
        ids[18..24].copy_from_slice(b"WINUSB");
        let found = compatible(&ids);
        assert_eq!((found.len(), found[0].number), (1, Some(3)));
        assert!(found[0].is_winusb);

        let (name, value) = (wide("DeviceInterfaceGUIDs"), wide(GUID));
        let mut own = [0; 10].to_vec();
        own.extend((14 + name.len() as u32 + value.len() as u32).to_le_bytes());
        own.extend(7u32.to_le_bytes());
        own.extend((name.len() as u16).to_le_bytes());
        own.extend(&name);
        own.extend((value.len() as u32).to_le_bytes());
        own.extend(&value);
        assert_eq!(properties(&own).as_deref(), Some(GUID));
        for size in 0..own.len() {
            assert_eq!(properties(&own[..size]), None);
        }
    }

    #[test]
    fn second_version() {
        let mut bos = [5, 15, 0, 0, 1, 28, 0x10, 5, 0].to_vec();
        bos.extend([
            0xDF, 0x60, 0xDD, 0xD8, 0x89, 0x45, 0xC7, 0x4C, 0x9C, 0xD2, 0x65, 0x9D, 0x9E, 0x64,
            0x8A, 0x9F, 0, 0, 3, 6, 0xB2, 0, 0x21, 0,
        ]);
        assert_eq!(capability(&bos), Some((0x21, 0xB2)));
        assert_eq!(capability(&bos[..20]), None);

        let mut data = [10, 0, 0, 0, 0, 0, 3, 6, 0, 0].to_vec();
        data.extend([8, 0, 2, 0, 1, 0, 0, 0]);
        data.extend([20, 0, 3, 0]);
        data.extend(b"WINUSB\0\0\0\0\0\0\0\0\0\0");
        let (name, value) = (wide("DeviceInterfaceGUIDs"), wide(GUID));
        data.extend((10 + name.len() as u16 + value.len() as u16).to_le_bytes());
        data.extend([4, 0, 7, 0]);
        data.extend((name.len() as u16).to_le_bytes());
        data.extend(&name);
        data.extend((value.len() as u16).to_le_bytes());
        data.extend(&value);
        let all = set(&data);
        assert_eq!((all.len(), all[0].number), (1, Some(1)));
        assert!(all[0].is_winusb);
        assert_eq!(all[0].guid.as_deref(), Some(GUID));
        (0..data.len()).for_each(|size| drop(set(&data[..size])));
        assert!(!is_guid(r"{6d1f1c0e-52a7-4f0f-9f4e-0a4b1c2d3e4\}"));
    }
}
