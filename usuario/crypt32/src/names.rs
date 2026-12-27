//! Los nombres de los certificados escritos como texto.

use crate::certificate::Certificate;
use crate::der::{self, Item, Reader};
use crate::{Blob, ansi};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::slice;

/// Un dato de un nombre: `CN=Pepe`.
struct Part<'a> {
    id: String,
    value: Item<'a>,
}

const COMMON_NAME: &str = "2.5.4.3";
const EMAIL: &str = "1.2.840.113549.1.9.1";

/// Cada grupo suele tener un solo dato. Lo que no se entiende se deja fuera.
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

fn value(item: Item) -> String {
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
        // Lo que no es un texto, en hexadecimal.
        _ => {
            let digits = content.iter().map(|byte| format!("{byte:02X}"));
            core::iter::once("#".into()).chain(digits).collect()
        }
    }
}

/// Las letras con las que se escribe un dato.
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
    // Lo que va en hexadecimal ya empieza así.
    let is_edge = |c: Option<char>| c.is_none_or(char::is_whitespace);
    match is_edge(text.chars().next()) || is_edge(text.chars().last()) || text.contains(special) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text,
    }
}

/// `kind` dice cómo se escribe, con las opciones de los separadores.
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

/// Copia lo que quepa con su nulo y dice cuánto es, también con el nulo. Sin sitio, lo
/// que haría falta.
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
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let name = name.read_unaligned();
        let name = match name.data.is_null() {
            true => &[][..],
            false => slice::from_raw_parts(name.data, name.size as usize),
        };
        give(&write(name, kind), target, size)
    }
}

/// El nombre entero, para buscar un trozo de él.
pub fn searchable(name: &[u8]) -> String {
    const X500: u32 = 3;
    const NO_QUOTES: u32 = 0x1000_0000;
    write(name, X500 | NO_QUOTES).to_lowercase()
}

/// Los nombres alternativos de una clase: 1 es un correo; 2, un servidor, y 6, una
/// dirección.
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

/// Un nombre de un certificado: el que mejor lo describe, uno de sus datos o el entero.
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
    // SAFETY: lo garantiza quien llama.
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

/// Lo mismo, en UTF-8.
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
