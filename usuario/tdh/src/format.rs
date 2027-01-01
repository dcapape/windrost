//! How the values are shown.

use comun::date::Date;
use comun::mof::{input, output};
use std::net::{Ipv4Addr, Ipv6Addr};

/// What each value of a property is called.
pub struct Map {
    pub is_bits: bool,
    pub entries: Vec<(u32, String)>,
}

impl Map {
    fn show(&self, value: u32) -> Option<String> {
        if !self.is_bits {
            let found = self.entries.iter().find(|one| one.0 == value)?;
            return Some(found.1.trim_end().into());
        }
        let is_on = |one: &&(u32, String)| one.0 != 0 && one.0 & value == one.0;
        let names: Vec<_> = self.entries.iter().filter(is_on).collect();
        let names: Vec<_> = names.iter().map(|one| one.1.trim_end()).collect();
        (!names.is_empty()).then(|| names.join(" | "))
    }
}

fn number(data: &[u8]) -> u64 {
    let mut bytes = [0; 8];
    let size = data.len().min(8);
    bytes[..size].copy_from_slice(&data[..size]);
    u64::from_le_bytes(bytes)
}

fn signed(data: &[u8]) -> i64 {
    let unused = 64 - 8 * data.len().clamp(1, 8) as u32;
    (number(data) << unused) as i64 >> unused
}

fn wide(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks()
        .0
        .iter()
        .map(|one| u16::from_le_bytes(*one))
        .collect();
    let end = units.iter().position(|unit| *unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

fn narrow(data: &[u8], shown: u16) -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            page: u32,
            flags: u32,
            from: *const u8,
            size: i32,
            to: *mut u16,
            room: i32,
        ) -> i32;
    }
    let end = data.iter().position(|byte| *byte == 0);
    let data = &data[..end.unwrap_or(data.len())];
    if matches!(shown, output::UTF8 | output::JSON | output::XML) {
        return String::from_utf8_lossy(data).into_owned();
    }
    let mut units = vec![0; data.len()];
    let size = data.len() as i32;
    // SAFETY: there are never more units than bytes. An empty one gives an error, which is zero.
    let count = unsafe { MultiByteToWideChar(0, 0, data.as_ptr(), size, units.as_mut_ptr(), size) };
    String::from_utf16_lossy(&units[..count.max(0) as usize])
}

pub fn guid(data: &[u8]) -> String {
    let at = |range: std::ops::Range<usize>| number(&data[range]);
    let rest: String = data[10..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{rest}}}",
        at(0..4),
        at(4..6),
        at(6..8),
        data[8],
        data[9],
    )
}

fn sid(data: &[u8]) -> Option<String> {
    let authority = data
        .get(2..8)?
        .iter()
        .fold(0_u64, |sum, byte| sum << 8 | u64::from(*byte));
    let mut text = format!("S-{}-{authority}", data[0]);
    for one in data.get(8..8 + 4 * data[1] as usize)?.as_chunks::<4>().0 {
        text += &format!("-{}", u32::from_le_bytes(*one));
    }
    Some(text)
}

fn date(one: &Date, milliseconds: u16) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{milliseconds:03}Z",
        one.year, one.month, one.day, one.hour, one.minute, one.second
    )
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn socket_address(data: &[u8]) -> String {
    let port = |data: &[u8]| u16::from_be_bytes([data[2], data[3]]);
    match (data.first_chunk(), data.len()) {
        (Some([2, 0]), 8..) => {
            let ip = Ipv4Addr::from(*data[4..].first_chunk::<4>().unwrap_or(&[0; 4]));
            format!("{ip}:{}", port(data))
        }
        (Some([23, 0]), 24..) => {
            let ip = Ipv6Addr::from(*data[8..].first_chunk::<16>().unwrap_or(&[0; 16]));
            format!("[{ip}]:{}", port(data))
        }
        _ => hex(data),
    }
}

/// The text that the system has for an error.
fn error_text(code: u32, shown: u16) -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FormatMessageW(
            flags: u32,
            source: usize,
            code: u32,
            language: u32,
            target: *mut u16,
            room: u32,
            arguments: usize,
        ) -> u32;
        fn GetModuleHandleW(name: *const u16) -> usize;
    }
    const IGNORE_INSERTS: u32 = 0x200;
    const FROM_MODULE: u32 = 0x800;
    const FROM_SYSTEM: u32 = 0x1000;
    let (flags, kind) = match shown {
        output::NT_STATUS => (FROM_MODULE, "NTSTATUS"),
        output::HRESULT => (FROM_SYSTEM, "HResult"),
        _ => (FROM_SYSTEM, "Win32"),
    };
    let name: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    let mut text = [0; 512];
    // SAFETY: there is room, and the name ends in a null.
    let count = unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        let (target, room) = (text.as_mut_ptr(), text.len() as u32);
        FormatMessageW(flags | IGNORE_INSERTS, module, code, 0, target, room, 0)
    };
    match String::from_utf16_lossy(&text[..count as usize]).trim_end() {
        "" => format!("Unknown {kind} Error code: 0x{code:X}"),
        text => text.into(),
    }
}

/// An integer: `kind` says whether it has a sign.
fn integer(kind: u16, shown: u16, data: &[u8]) -> String {
    let value = number(data);
    let letter = |value: u64| String::from_utf16_lossy(&[value as u16]);
    let has_sign = match shown {
        output::BYTE | output::SHORT | output::INT | output::LONG => true,
        output::UNSIGNED_BYTE
        | output::UNSIGNED_SHORT
        | output::UNSIGNED_INT
        | output::UNSIGNED_LONG => false,
        _ => matches!(
            kind,
            input::INT8 | input::INT16 | input::INT32 | input::INT64
        ),
    };
    match shown {
        output::HEX8
        | output::HEX16
        | output::HEX32
        | output::HEX64
        | output::HEX_BINARY
        | output::ERROR_CODE
        | output::CODE_POINTER => format!("0x{value:X}"),
        output::STRING if data.len() == 1 => narrow(data, shown),
        output::STRING if data.len() == 2 => letter(value),
        output::BOOLEAN => (value != 0).to_string(),
        output::PORT => (value as u16).swap_bytes().to_string(),
        output::IPV4 => Ipv4Addr::from((value as u32).to_le_bytes()).to_string(),
        output::WIN32_ERROR | output::NT_STATUS | output::HRESULT => {
            error_text(value as u32, shown)
        }
        output::DATE_TIME | output::PLAIN_DATE_TIME | output::DATE_TIME_UTC if data.len() == 8 => {
            date_of(value as i64)
        }
        // By default, those that are kept as such.
        output::NONE if matches!(kind, input::HEX32 | input::HEX64 | input::POINTER) => {
            format!("0x{value:X}")
        }
        _ if has_sign => signed(data).to_string(),
        _ => value.to_string(),
    }
}

fn date_of(units: i64) -> String {
    const UNITS_PER_MILLISECOND: i64 = 10_000;
    let milliseconds = units.div_euclid(UNITS_PER_MILLISECOND).rem_euclid(1000);
    date(&Date::from_units(units), milliseconds as u16)
}

/// A value, with all its bytes. Nothing if they are not as they should.
pub fn show(
    kind: u16,
    shown: u16,
    data: &[u8],
    pointer: usize,
    map: Option<&Map>,
) -> Option<String> {
    let is_integer = matches!(
        kind,
        input::INT8..=input::UINT64 | input::HEX32 | input::HEX64
    );
    if shown == output::NO_PRINT {
        return Some(String::new());
    }
    if let Some(map) = map
        && is_integer
        && let Some(text) = map.show(number(data) as u32)
    {
        return Some(text);
    }
    Some(match kind {
        input::NONE => String::new(),
        input::UNICODE_STRING | input::REST_STRING => wide(data),
        input::ANSI_STRING | input::REST_ANSI_STRING => narrow(data, shown),
        input::COUNTED_STRING | input::MANIFEST_COUNTED_STRING | input::REVERSED_COUNTED_STRING => {
            wide(data.get(2..)?)
        }
        input::COUNTED_ANSI_STRING
        | input::MANIFEST_COUNTED_ANSI_STRING
        | input::REVERSED_COUNTED_ANSI_STRING => narrow(data.get(2..)?, shown),
        input::UNICODE_CHAR => wide(data),
        input::ANSI_CHAR => narrow(data, shown),
        input::FLOAT => format!("{:.6}", f32::from_le_bytes(*data.first_chunk()?)),
        input::DOUBLE => format!("{:.6}", f64::from_le_bytes(*data.first_chunk()?)),
        input::BOOLEAN => (number(data) != 0).to_string(),
        input::GUID if data.len() == 16 => guid(data),
        input::SID => sid(data)?,
        input::WBEM_SID if data.len() == 4 => String::new(),
        input::WBEM_SID => sid(data.get(2 * pointer..)?)?,
        input::FILE_TIME => date_of(number(data) as i64),
        input::SYSTEM_TIME => {
            let units: Vec<u16> = data
                .as_chunks()
                .0
                .iter()
                .map(|one| u16::from_le_bytes(*one))
                .collect();
            let [year, month, _, day, hour, minute, second, milliseconds] = *units.first_chunk()?;
            format!(
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milliseconds:03}Z"
            )
        }
        input::BINARY | input::MANIFEST_COUNTED_BINARY | input::HEX_DUMP => {
            let data = match kind {
                input::BINARY => data,
                input::HEX_DUMP => data.get(4..)?,
                _ => data.get(2..)?,
            };
            match (shown, data.first_chunk::<16>()) {
                (output::IPV6, Some(address)) => Ipv6Addr::from(*address).to_string(),
                (output::SOCKET_ADDRESS, _) => socket_address(data),
                _ => hex(data),
            }
        }
        // `TDH_INTYPE_SIZET` is shown as a number, and a pointer as an address.
        _ if is_integer || matches!(kind, input::POINTER | input::SIZE_T) => {
            integer(kind, shown, data)
        }
        _ => return None,
    })
}
