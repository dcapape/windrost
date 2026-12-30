//! Certificate names written as text.

use crate::certificate::Certificate;
use crate::der::{self, Item, Reader};
use crate::memory::give_narrow;
use crate::{Blob, ansi};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

/// One piece of data of a name: `CN=Pepe`.
struct Part<'a> {
    id: String,
    value: Item<'a>,
}

const COMMON_NAME: &str = "2.5.4.3";
const EMAIL: &str = "1.2.840.113549.1.9.1";

/// Each group usually has a single piece of data. What is not understood is left out.
fn parse(name: &[u8]) -> Vec<Vec<Part<'_>>> {
    let mut groups = Vec::new();
    let Some(name) = Reader(name).expect(der::SEQUENCE) else {
        return groups;
    };
    let mut list = Reader(name.content);
    while let Some(group) = list.next() {
        let mut parts = Vec::new();
        let mut fields = Reader(group.content);
        while let Some(part) = fields.next() {
            let mut part = Reader(part.content);
            if let Some(id) = part.expect(der::OID)
                && let Some(mut id) = der::oid_to_text(id.content)
                && let Some(value) = part.next()
            {
                id.pop();
                parts.push(Part { id, value });
            }
        }
        groups.push(parts);
    }
    groups
}

pub fn value(item: Item) -> String {
    const UTF8: u8 = 0x0C;
    const LATIN: [u8; 5] = [0x12, 0x13, 0x14, 0x16, 0x1A];
    const FOUR_BYTES: u8 = 0x1C;
    const TWO_BYTES: u8 = 0x1E;
    let content = item.content;
    match item.tag {
        UTF8 => String::from_utf8_lossy(content).into_owned(),
        TWO_BYTES => {
            let units = content.as_chunks().0.iter().map(|&u| u16::from_be_bytes(u));
            String::from_utf16_lossy(&units.collect::<Vec<_>>())
        }
        FOUR_BYTES => {
            let codes = content.as_chunks().0.iter().map(|&c| u32::from_be_bytes(c));
            let characters = codes.map(|code| char::from_u32(code).unwrap_or('\u{FFFD}'));
            characters.collect()
        }
        tag if LATIN.contains(&tag) => content.iter().map(|&byte| byte as char).collect(),
        // What is not text, in hexadecimal.
        _ => {
            let digits = content.iter().map(|byte| format!("{byte:02X}"));
            core::iter::once("#".into()).chain(digits).collect()
        }
    }
}

/// The letters a piece of data is written with.
fn letters(id: &str) -> Option<&'static str> {
    Some(match id {
        COMMON_NAME => "CN",
        EMAIL => "E",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "SERIALNUMBER",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "S",
        "2.5.4.9" => "STREET",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "T",
        "2.5.4.13" => "Description",
        "2.5.4.17" => "PostalCode",
        "2.5.4.18" => "POBox",
        "2.5.4.20" => "Phone",
        "2.5.4.42" => "G",
        "2.5.4.43" => "I",
        "0.9.2342.19200300.100.1.25" => "DC",
        _ => return None,
    })
}

fn quoted(text: String) -> String {
    let special = |c: char| ",+=\"\n\r<>#;".contains(c);
    // What goes in hexadecimal already starts like this.
    let is_edge = |c: Option<char>| c.is_none_or(char::is_whitespace);
    match is_edge(text.chars().next()) || is_edge(text.chars().last()) || text.contains(special) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text,
    }
}

/// `kind` says how it is written, with the separator options.
fn write(name: &[u8], kind: u32) -> String {
    const SIMPLE: u32 = 1;
    const NUMBERS: u32 = 2;
    const SEMICOLONS: u32 = 0x4000_0000;
    const NO_PLUS: u32 = 0x2000_0000;
    const NO_QUOTES: u32 = 0x1000_0000;
    const LINES: u32 = 0x0800_0000;
    const REVERSED: u32 = 0x0200_0000;
    let part = |part: &Part| {
        let is_text = !matches!(part.value.tag, der::OCTET_STRING | der::BIT_STRING);
        let mut text = value(part.value);
        if is_text && kind & NO_QUOTES == 0 {
            text = quoted(text);
        }
        match kind & 0xFFFF {
            SIMPLE => text,
            NUMBERS => format!("{}={text}", part.id),
            _ => match letters(&part.id) {
                Some(letters) => format!("{letters}={text}"),
                None => format!("OID.{}={text}", part.id),
            },
        }
    };
    let plus = if kind & NO_PLUS != 0 { " " } else { " + " };
    let separator = match kind {
        _ if kind & LINES != 0 => "\r\n",
        _ if kind & SEMICOLONS != 0 => "; ",
        _ => ", ",
    };
    let groups = parse(name);
    let groups = groups.iter().map(|group| {
        let parts: Vec<String> = group.iter().map(part).collect();
        parts.join(plus)
    });
    let mut groups: Vec<String> = groups.collect();
    if kind & REVERSED != 0 {
        groups.reverse();
    }
    groups.join(separator)
}

/// Copies what fits with its null and says how much it is, also with the null. Without room, what
/// would be needed.
unsafe fn give(text: &str, target: *mut u16, size: u32) -> u32 {
    let mut units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    if target.is_null() || size == 0 {
        return units.len() as u32;
    }
    if units.len() > size as usize {
        units.truncate(size as usize - 1);
        units.push(0);
    }
    // SAFETY: caben `size`.
    unsafe { target.copy_from_nonoverlapping(units.as_ptr(), units.len()) };
    units.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertNameToStrW(
    _encoding: u32,
    name: *const Blob,
    kind: u32,
    target: *mut u16,
    size: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = name.read_unaligned();
        let name = match name.data.is_null() {
            true => &[][..],
            false => slice::from_raw_parts(name.data, name.size as usize),
        };
        give(&write(name, kind), target, size)
    }
}

/// The whole name, for a person.
pub fn whole(name: &[u8]) -> String {
    const X500: u32 = 3;
    const NO_QUOTES: u32 = 0x1000_0000;
    write(name, X500 | NO_QUOTES)
}

/// The same, for finding a piece of it.
pub fn searchable(name: &[u8]) -> String {
    whole(name).to_lowercase()
}

/// The alternative names of a kind: 1 is an email; 2, a server, and 6, an address.
fn alternative(names: Option<&[u8]>, kind: u8) -> Option<String> {
    const CONTEXT: u8 = 0x80;
    let mut list = Reader(Reader(names?).expect(der::SEQUENCE)?.content);
    let found = core::iter::from_fn(|| list.next()).find(|item| item.tag == CONTEXT | kind)?;
    Some(String::from_utf8_lossy(found.content).into_owned())
}

fn find(name: &[u8], id: &str) -> Option<String> {
    let groups = parse(name);
    let found = groups.iter().flatten().find(|part| part.id == id)?;
    Some(value(found.value))
}

/// A name of a certificate: the one that best describes it, one of its pieces of data or the whole.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetNameStringW(
    certificate: *const Certificate,
    kind: u32,
    flags: u32,
    parameter: *const u8,
    target: *mut u16,
    size: u32,
) -> u32 {
    const OF_ISSUER: u32 = 1;
    const MAIL: u32 = 1;
    const WHOLE: u32 = 2;
    const ATTRIBUTE: u32 = 3;
    const DISPLAY: u32 = 4;
    const FRIENDLY: u32 = 5;
    const SERVER: u32 = 6;
    const URL: u32 = 7;
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(certificate) = certificate.as_ref() else {
            return give("", target, size);
        };
        let data = &certificate.data;
        let (name, others) = match flags & OF_ISSUER {
            0 => (data.subject(), "2.5.29.17"),
            _ => (data.issuer(), "2.5.29.18"),
        };
        let others = data.extension(others);
        let text = match kind {
            MAIL => alternative(others, 1).or_else(|| find(name, EMAIL)),
            WHOLE => {
                let simple = 1;
                let kind = parameter.cast::<u32>().as_ref().unwrap_or(&simple);
                Some(write(name, *kind))
            }
            ATTRIBUTE => {
                let id = match parameter.is_null() {
                    true => COMMON_NAME,
                    false => core::str::from_utf8(ansi(parameter)).unwrap_or_default(),
                };
                find(name, id)
            }
            FRIENDLY if data.properties.friendly_name().is_some() => {
                data.properties.friendly_name()
            }
            DISPLAY | FRIENDLY => [COMMON_NAME, "2.5.4.11", "2.5.4.10", EMAIL]
                .into_iter()
                .find_map(|id| find(name, id))
                .or_else(|| parse(name).iter().flatten().next().map(|p| value(p.value)))
                .or_else(|| {
                    [1, 2, 6]
                        .into_iter()
                        .find_map(|kind| alternative(others, kind))
                }),
            SERVER => alternative(others, 2).or_else(|| find(name, COMMON_NAME)),
            URL => alternative(others, 6),
            _ => None,
        };
        give(&text.unwrap_or_default(), target, size)
    }
}

// --- With other characters ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertNameToStrA(
    _encoding: u32,
    name: *const Blob,
    kind: u32,
    target: *mut u8,
    size: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { give_narrow(&write((*name).bytes(), kind), target, size) }
}

/// The kinds of text (`CERT_RDN_*`) and how they are tagged in a certificate.
const KINDS: [(u32, u8); 12] = [
    (2, der::OCTET_STRING),
    (3, 0x12),
    (4, der::PRINTABLE_STRING),
    (5, 0x14),
    (6, 0x15),
    (7, der::IA5_STRING),
    (8, 0x19),
    (9, 0x1A),
    (10, 0x1B),
    (11, 0x1C),
    (12, der::TWO_BYTE_STRING),
    (13, der::UTF8_STRING),
];

pub fn text_kind(tag: u8) -> u32 {
    const ENCODED: u32 = 1;
    let known = KINDS.iter().find(|(_, known)| *known == tag);
    known.map_or(ENCODED, |&(kind, _)| kind)
}

pub fn text_tag(kind: u32) -> u8 {
    let known = KINDS.iter().find(|(known, _)| *known == kind & 0xFF);
    known.map_or(der::UTF8_STRING, |&(_, tag)| tag)
}

/// A text with that kind or, if it is zero, with the simplest one it fits in.
pub fn write_value(text: &str, kind: u32) -> Vec<u8> {
    let plain = |c: char| c.is_ascii_alphanumeric() || " '()+,-./:=?".contains(c);
    let tag = match kind & 0xFF {
        0 if text.chars().all(plain) => der::PRINTABLE_STRING,
        0 => der::UTF8_STRING,
        kind => text_tag(kind),
    };
    match tag {
        der::TWO_BYTE_STRING => {
            let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
            der::item(tag, &[&units])
        }
        _ => der::item(tag, &[text.as_bytes()]),
    }
}

fn plain_value(kind: u32, value: &Blob) -> String {
    let content = unsafe { value.bytes() };
    super::names::value(Item {
        tag: text_tag(kind),
        whole: content,
        content,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRDNValueToStrW(
    kind: u32,
    value: *const Blob,
    target: *mut u16,
    size: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { give(&plain_value(kind, &*value), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertRDNValueToStrA(
    kind: u32,
    value: *const Blob,
    target: *mut u8,
    size: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { give_narrow(&plain_value(kind, &*value), target, size) }
}

/// A written name, `CN=Pepe, O="Una, y otra"`, as it goes in a certificate.
fn parse_text(text: &str, kind: u32) -> Option<Vec<u8>> {
    const SEMICOLONS: u32 = 0x4000_0000;
    const COMMAS: u32 = 0x0400_0000;
    const LINES: u32 = 0x0800_0000;
    const NO_PLUS: u32 = 0x2000_0000;
    const REVERSED: u32 = 0x0200_0000;
    let separates = |c: char| match kind & (SEMICOLONS | COMMAS | LINES) {
        SEMICOLONS => c == ';',
        COMMAS => c == ',',
        LINES => c == '\r' || c == '\n',
        _ => c == ',' || c == ';',
    };
    let mut groups: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut group = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start_matches(' ');
        let (value, after) = match after.strip_prefix('"') {
            Some(quoted) => {
                let mut value = String::new();
                let mut left = quoted;
                loop {
                    let (part, next) = left.split_once('"')?;
                    value.push_str(part);
                    // Two quotes in a row are one.
                    match next.strip_prefix('"') {
                        Some(next) => {
                            value.push('"');
                            left = next;
                        }
                        None => break (value, next.trim_start_matches(' ')),
                    }
                }
            }
            None => {
                let ends = |c: char| separates(c) || c == '+' && kind & NO_PLUS == 0;
                let end = after.find(ends).unwrap_or(after.len());
                (after[..end].trim_end().into(), &after[end..])
            }
        };
        let id = identifier(name.trim())?;
        let id = der::item(der::OID, &[&der::oid_from_text(&id)?]);
        let forced = match name.trim() {
            "E" | "DC" => 7,
            _ => 0,
        };
        group.push(der::item(
            der::SEQUENCE,
            &[&id, &write_value(&value, forced)],
        ));
        let is_joined = after.starts_with('+') && kind & NO_PLUS == 0;
        let ends = |c: char| separates(c) || c == '+' || c == ' ';
        rest = after.trim_start_matches(ends);
        if !is_joined {
            group.sort();
            groups.push(core::mem::take(&mut group));
        }
    }
    if kind & REVERSED != 0 {
        groups.reverse();
    }
    let groups = groups
        .iter()
        .map(|group| der::item(der::SET, &[&group.concat()]));
    Some(der::item(
        der::SEQUENCE,
        &[&groups.collect::<Vec<_>>().concat()],
    ))
}

/// The identifier of some letters: `CN`, or already written with numbers.
fn identifier(name: &str) -> Option<String> {
    const OTHERS: [(&str, &str); 6] = [
        ("Email", EMAIL),
        ("ST", "2.5.4.8"),
        ("Title", "2.5.4.12"),
        ("GivenName", "2.5.4.42"),
        ("Initials", "2.5.4.43"),
        ("DomainComponent", "0.9.2342.19200300.100.1.25"),
    ];
    let known = KNOWN
        .iter()
        .find(|&&id| letters(id).is_some_and(|own| own.eq_ignore_ascii_case(name)));
    if let Some(&id) = known {
        return Some(id.into());
    }
    let other = OTHERS
        .iter()
        .find(|(own, _)| own.eq_ignore_ascii_case(name));
    if let Some((_, id)) = other {
        return Some((*id).into());
    }
    let number = name
        .strip_prefix("OID.")
        .or(name.strip_prefix("oid."))
        .unwrap_or(name);
    let is_number = number.starts_with(|c: char| c.is_ascii_digit());
    is_number.then(|| number.into())
}

const KNOWN: [&str; 18] = [
    COMMON_NAME,
    EMAIL,
    "2.5.4.4",
    "2.5.4.5",
    "2.5.4.6",
    "2.5.4.7",
    "2.5.4.8",
    "2.5.4.9",
    "2.5.4.10",
    "2.5.4.11",
    "2.5.4.12",
    "2.5.4.13",
    "2.5.4.17",
    "2.5.4.18",
    "2.5.4.20",
    "2.5.4.42",
    "2.5.4.43",
    "0.9.2342.19200300.100.1.25",
];

unsafe fn give_name(text: &str, kind: u32, target: *mut u8, size: *mut u32) -> crate::Bool {
    crate::finish(match parse_text(text, kind) {
        // SAFETY: the caller guarantees it.
        Some(name) => unsafe { crate::layout::give(&name, target, size) },
        None => Err(crate::error::INVALID_NAME),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertStrToNameW(
    _encoding: u32,
    text: *const u16,
    kind: u32,
    _reserved: u64,
    target: *mut u8,
    size: *mut u32,
    wrong: *mut *const u16,
) -> crate::Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let plain = String::from_utf16_lossy(slice::from_raw_parts(text, length));
        let done = give_name(&plain, kind, target, size);
        if !wrong.is_null() {
            *wrong = if done != 0 { core::ptr::null() } else { text };
        }
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertStrToNameA(
    _encoding: u32,
    text: *const u8,
    kind: u32,
    _reserved: u64,
    target: *mut u8,
    size: *mut u32,
    wrong: *mut *const u8,
) -> crate::Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let plain = String::from_utf8_lossy(ansi(text)).into_owned();
        let done = give_name(&plain, kind, target, size);
        if !wrong.is_null() {
            *wrong = if done != 0 { core::ptr::null() } else { text };
        }
        done
    }
}

/// The same, in UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetNameStringA(
    certificate: *const Certificate,
    kind: u32,
    flags: u32,
    parameter: *const u8,
    target: *mut u8,
    size: u32,
) -> u32 {
    unsafe {
        let count = |target, size| {
            CertGetNameStringW(certificate, kind, flags, parameter, target, size) as usize
        };
        let mut units = alloc::vec![0u16; count(core::ptr::null_mut(), 0)];
        let length = count(units.as_mut_ptr(), units.len() as u32);
        let mut text = String::from_utf16_lossy(&units[..length.saturating_sub(1)]);
        if target.is_null() || size == 0 {
            return text.len() as u32 + 1;
        }
        let mut end = text.len().min(size as usize - 1);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        target.copy_from_nonoverlapping(text.as_ptr(), end);
        *target.add(end) = 0;
        end as u32 + 1
    }
}
