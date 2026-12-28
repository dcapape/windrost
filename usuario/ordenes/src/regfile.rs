//! The `.reg` files: those of version 5, in UTF-16, and the old ones (`REGEDIT4`).

use crate::registry::{
    self, Answer, DWORD, EXPAND_SZ, Key, MULTI_SZ, Path, READ, SZ, WRITE, units,
};
use std::fmt::Write;

const HEADER: &str = "Windows Registry Editor Version 5.00";
const OLD_HEADER: &str = "REGEDIT4";
/// Bytes that do not fit in a line this long continue on the one below.
const WIDTH: usize = 80;

/// What a file orders to be done, in order.
#[derive(Debug, PartialEq)]
pub enum Order {
    Create(Path),
    DeleteKey(Path),
    /// In the last key that was created.
    Set {
        name: String,
        kind: u32,
        data: Vec<u8>,
    },
    DeleteValue(String),
}

#[derive(Debug, Default)]
pub struct Script {
    pub orders: Vec<Order>,
    /// Lines that are not understood, starting at one. Windows skips them.
    pub wrong: Vec<usize>,
}

/// The text of a file, in any of the encodings in use.
pub fn decode(data: &[u8]) -> String {
    match data {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&units(rest)),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match std::str::from_utf8(data) {
            Ok(text) => text.to_owned(),
            // The old ones are in the machine's code page, which here is the Western one.
            Err(_) => data.iter().map(|&byte| byte as char).collect(),
        },
    }
}

/// As Windows writes it.
pub fn encode(text: &str) -> Vec<u8> {
    let units = [0xFEFF].into_iter().chain(text.encode_utf16());
    units.flat_map(u16::to_le_bytes).collect()
}

// --- Leer ---

/// Reads a quoted text and returns what follows it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut result = String::new();
    let mut letters = text.strip_prefix('"')?.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((result, &text[at + 2..])),
            '\\' => match letters.next()?.1 {
                'n' => result.push('\n'),
                'r' => result.push('\r'),
                other => result.push(other),
            },
            other => result.push(other),
        }
    }
    None
}

/// The bytes after `hex:`, without spaces or line breaks.
fn bytes(text: &str) -> Option<Vec<u8>> {
    let parts = text.trim_end_matches(',').split(',').map(str::trim);
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    parts
        .map(|part| u8::from_str_radix(part, 16).ok())
        .collect()
}

/// In old files texts have one byte per letter.
fn widen(data: &[u8]) -> Vec<u8> {
    let text = decode(data);
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn value(text: &str, old: bool) -> Option<Order> {
    let (name, rest) = match text.strip_prefix('@') {
        Some(rest) => (String::new(), rest),
        None => quoted(text)?,
    };
    let text = rest.trim_start().strip_prefix('=')?.trim();
    if text.starts_with('"') {
        let (text, rest) = quoted(text)?;
        let data = registry::text_data(&text);
        let kind = SZ;
        let is_end = rest.trim().is_empty() || rest.trim_start().starts_with(';');
        return is_end.then_some(Order::Set { name, kind, data });
    }
    let text = text.split(';').next()?.trim().to_lowercase();
    if text == "-" {
        return Some(Order::DeleteValue(name));
    }
    if let Some(number) = text.strip_prefix("dword:") {
        let number = u32::from_str_radix(number.trim(), 16).ok()?;
        return Some(Order::Set {
            name,
            kind: DWORD,
            data: number.to_le_bytes().to_vec(),
        });
    }
    let (kind, data) = text.strip_prefix("hex")?.split_once(':')?;
    let kind = match kind {
        "" => registry::BINARY,
        kind => {
            let kind = kind.strip_prefix('(')?.strip_suffix(')')?;
            u32::from_str_radix(kind, 16).ok()?
        }
    };
    let mut data = bytes(data)?;
    if old && matches!(kind, EXPAND_SZ | MULTI_SZ) {
        data = widen(&data);
    }
    Some(Order::Set { name, kind, data })
}

/// Reads a file. `None` if it is not one: the first line is missing.
pub fn parse(text: &str) -> Option<Script> {
    let mut lines = text.lines().map(str::trim).enumerate();
    let (_, header) = lines.find(|(_, line)| !line.is_empty())?;
    let old = match header {
        HEADER => false,
        OLD_HEADER => true,
        _ => return None,
    };
    let mut script = Script::default();
    // The values that follow a key that is not understood do not belong to the previous one.
    let mut has_key = false;
    while let Some((number, line)) = lines.next() {
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let order = if let Some(rest) = line.strip_prefix('[') {
            // The name can also contain brackets.
            let path = rest.rfind(']').map(|end| &rest[..end]);
            let order = path.and_then(|path| match path.strip_prefix('-') {
                Some(path) => Path::parse(path).map(Order::DeleteKey),
                None => Path::parse(path).map(Order::Create),
            });
            has_key = matches!(order, Some(Order::Create(_)));
            order
        } else {
            let mut whole = line.to_owned();
            // Long data continues on the line below.
            while whole.ends_with('\\') {
                whole.pop();
                whole += lines.next().map_or("", |(_, line)| line);
            }
            value(&whole, old).filter(|_| has_key)
        };
        match order {
            Some(order) => script.orders.push(order),
            None => script.wrong.push(number + 1),
        }
    }
    Some(script)
}

/// Does what a file orders. What fails does not prevent the rest: returns how many things could not
/// be done and the first error.
pub fn run(script: &Script, view: u32) -> (usize, Option<u32>) {
    let mut failed = (0, None);
    let mut current: Option<Key> = None;
    for order in &script.orders {
        let result = match order {
            Order::Create(path) => {
                current = None;
                path.create(READ | WRITE | view)
                    .map(|(key, _)| current = Some(key))
            }
            Order::DeleteKey(path) => {
                current = None;
                match registry::delete(path, view) {
                    Err(registry::FILE_NOT_FOUND) => Ok(()),
                    other => other,
                }
            }
            // The key could not be opened, and it is already counted.
            _ if current.is_none() => continue,
            Order::Set { name, kind, data } => match &current {
                Some(key) => key.set(name, *kind, data),
                None => Ok(()),
            },
            Order::DeleteValue(name) => match current.as_ref().map(|key| key.delete_value(name)) {
                Some(Err(registry::FILE_NOT_FOUND)) | None => Ok(()),
                Some(other) => other,
            },
        };
        if let Err(code) = result {
            failed.0 += 1;
            failed.1.get_or_insert(code);
        }
    }
    failed
}

// --- Escribir ---

fn escaped(text: &str) -> String {
    text.replace('\\', r"\\").replace('"', "\\\"")
}

/// The text of a value, if it can be written in quotes without losing anything.
fn plain(kind: u32, data: &[u8]) -> Option<String> {
    let units = units(data);
    let (null, text) = units.split_last()?;
    let is_plain = kind == SZ && data.len() % 2 == 0 && *null == 0;
    let breaks = [0, b'\r' as u16, b'\n' as u16];
    if !is_plain || text.iter().any(|unit| breaks.contains(unit)) {
        return None;
    }
    String::from_utf16(text).ok()
}

/// The line or lines of a value, with their line break.
pub fn line(name: &str, kind: u32, data: &[u8]) -> String {
    let mut line = match name {
        "" => "@=".to_owned(),
        name => format!("\"{}\"=", escaped(name)),
    };
    if let Some(text) = plain(kind, data) {
        return format!("{line}\"{}\"\r\n", escaped(&text));
    }
    if let (DWORD, Some(number)) = (kind, registry::number(kind, data)) {
        return format!("{line}dword:{number:08x}\r\n");
    }
    match kind {
        registry::BINARY => line += "hex:",
        kind => {
            let _ = write!(line, "hex({kind:x}):");
        }
    }
    let mut column = line.chars().count();
    for (index, byte) in data.iter().enumerate() {
        if index > 0 {
            line.push(',');
            column += 1;
            if column + 4 > WIDTH {
                line += "\\\r\n  ";
                column = 2;
            }
        }
        let _ = write!(line, "{byte:02x}");
        column += 2;
    }
    line + "\r\n"
}

fn export_key(text: &mut String, path: &Path, key: &Key, view: u32) -> Answer {
    let _ = write!(text, "[{path}]\r\n");
    for value in key.values()? {
        *text += &line(&value.name, value.kind, &value.data);
    }
    *text += "\r\n";
    for name in key.children()? {
        match key.open(&name, READ | view) {
            Ok(child) => export_key(text, &path.child(&name), &child, view)?,
            // What cannot be read, or is no longer there, is left out.
            Err(registry::ACCESS_DENIED | registry::FILE_NOT_FOUND) => {}
            Err(code) => return Err(code),
        }
    }
    Ok(())
}

/// What is in a key, with those inside it.
pub fn export(path: &Path, view: u32) -> Answer<String> {
    let key = path.open(READ | view)?;
    let mut text = format!("{HEADER}\r\n\r\n");
    export_key(&mut text, path, &key, view)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{BINARY, multi_data, text_data};

    fn read(text: &str) -> Script {
        parse(&format!("{HEADER}\r\n\r\n[HKCU\\a]\r\n{text}")).unwrap()
    }

    #[test]
    fn lo_escrito_se_lee_igual() {
        let long: Vec<u8> = (0..=255).collect();
        let cases: [(&str, u32, Vec<u8>); 12] = [
            ("", SZ, text_data("por \"defecto\" \\ñ€😀")),
            ("a\"b\\c=d", SZ, text_data("")),
            ("saltos", SZ, text_data("uno\r\ndos")),
            ("sin nulo", SZ, vec![b'a', 0]),
            ("nulo dentro", SZ, vec![b'a', 0, 0, 0, b'b', 0, 0, 0]),
            ("impar", SZ, vec![1, 2, 3]),
            ("varios", MULTI_SZ, multi_data(["uno", "dos"])),
            ("número", DWORD, vec![0x2a, 0, 0, 0]),
            ("número corto", DWORD, vec![1]),
            ("bytes", BINARY, long.clone()),
            ("vacío", BINARY, vec![]),
            ("raro", 0xFFFF_0001, long),
        ];
        for (name, kind, data) in cases {
            let text = line(name, kind, &data);
            assert!(text.lines().all(|line| line.chars().count() <= WIDTH));
            let script = read(&text);
            assert_eq!(script.wrong, [0; 0], "{text}");
            let name = name.to_owned();
            assert_eq!(script.orders[1..], [Order::Set { name, kind, data }]);
        }
    }

    #[test]
    fn corta_las_lineas_como_windows() {
        let data = multi_data(["uno", "dos", "tres"]);
        assert_eq!(
            line("varios", MULTI_SZ, &data),
            "\"varios\"=hex(7):75,00,6e,00,6f,00,00,00,64,00,6f,00,73,00,00,00,74,00,72,00,65,\\\r\n  \
             00,73,00,00,00,00,00\r\n"
        );
    }

    #[test]
    fn se_salta_lo_que_no_entiende() {
        let script = read(
            "; nota\r\n\"mal\"=dword:zz\r\n  \"bien\" = \"sí\" ; nota\r\n\"x\"\r\n\"q\"=-\r\n\
             [HKXX\\b]\r\n\"huérfano\"=\"\"\r\n[-HKLM\\c]d]\r\n",
        );
        assert_eq!(script.wrong, [5, 7, 9, 10]);
        assert_eq!(
            script.orders[1..],
            [
                Order::Set {
                    name: "bien".into(),
                    kind: SZ,
                    data: text_data("sí")
                },
                Order::DeleteValue("q".into()),
                Order::DeleteKey(Path::parse("HKLM\\c]d").unwrap()),
            ]
        );
        assert!(parse("otra cosa").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn lee_los_antiguos() {
        let file =
            b"REGEDIT4\n\n[HKEY_CURRENT_USER\\a]\n\"e\"=hex(2):25,41,25,00\n\"\xf1\"=\"\xe1\"\n";
        let script = parse(&decode(file)).unwrap();
        let set = |name: &str, kind, data| Order::Set {
            name: name.into(),
            kind,
            data,
        };
        assert_eq!(
            script.orders[1..],
            [
                set("e", EXPAND_SZ, text_data("%A%")),
                set("ñ", SZ, text_data("á"))
            ]
        );
    }

    #[test]
    fn las_codificaciones() {
        for text in ["áé😀", ""] {
            assert_eq!(decode(&encode(text)), text);
            assert_eq!(decode(text.as_bytes()), text);
        }
    }
}
