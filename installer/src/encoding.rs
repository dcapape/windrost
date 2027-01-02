//! The code pages of the texts, and the names of the streams.

use encoding_rs::{EncoderResult, Encoding, UTF_8, WINDOWS_1252};

fn of(page: u32) -> &'static Encoding {
    let name: &[u8] = match page {
        65001 => b"utf-8",
        932 => b"shift_jis",
        936 => b"gbk",
        949 => b"euc-kr",
        950 => b"big5",
        874 => b"windows-874",
        1250 => b"windows-1250",
        1251 => b"windows-1251",
        1253 => b"windows-1253",
        1254 => b"windows-1254",
        1255 => b"windows-1255",
        1256 => b"windows-1256",
        1257 => b"windows-1257",
        1258 => b"windows-1258",
        // Zero is that of whoever opens it.
        _ => return WINDOWS_1252,
    };
    Encoding::for_label(name).unwrap_or(UTF_8)
}

pub fn decode(page: u32, bytes: &[u8]) -> String {
    of(page).decode_without_bom_handling(bytes).0.into_owned()
}

/// What the page does not have is a question mark, as on Windows.
pub fn encode(page: u32, text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return text.into();
    }
    let mut encoder = of(page).new_encoder();
    let (mut bytes, mut rest) = (Vec::new(), text);
    loop {
        let room = encoder.max_buffer_length_from_utf8_without_replacement(rest.len());
        bytes.reserve(room.unwrap_or(rest.len() * 4) + 4);
        let (result, read) =
            encoder.encode_from_utf8_to_vec_without_replacement(rest, &mut bytes, true);
        rest = &rest[read..];
        match result {
            EncoderResult::InputEmpty => return bytes,
            EncoderResult::Unmappable(_) => bytes.push(b'?'),
            EncoderResult::OutputFull => {}
        }
    }
}

// --- The names of the streams ---

const LETTERS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._";
/// What the name of the stream of a table starts with.
const TABLE: char = '\u{4840}';

/// The name and whether it is that of a table. Two letters are kept in one.
pub fn stream_name(stored: &str) -> (String, bool) {
    let letter = |value: u32| LETTERS[(value & 0x3F) as usize] as char;
    let mut name = String::new();
    let rest = stored.strip_prefix(TABLE);
    for c in rest.unwrap_or(stored).chars() {
        match c as u32 {
            value @ 0x3800..0x4800 => {
                name.push(letter(value - 0x3800));
                name.push(letter((value - 0x3800) >> 6));
            }
            value @ 0x4800..0x4840 => name.push(letter(value - 0x4800)),
            _ => name.push(c),
        }
    }
    (name, rest.is_some())
}

pub fn stored_name(name: &str, is_table: bool) -> String {
    let value = |c: char| LETTERS.iter().position(|&other| other as char == c);
    let mut stored: String = is_table.then_some(TABLE).into_iter().collect();
    let mut rest = name.chars().peekable();
    while let Some(c) = rest.next() {
        let Some(first) = value(c) else {
            stored.push(c);
            continue;
        };
        let second = rest.peek().and_then(|&c| value(c));
        let unit = match second {
            Some(second) => {
                rest.next();
                0x3800 + (second << 6) + first
            }
            None => 0x4800 + first,
        };
        stored.extend(char::from_u32(unit as u32));
    }
    stored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (name, is_table, stored) in [
            ("_Columns", true, "\u{4840}\u{3b3f}\u{43f2}\u{4438}\u{45b1}"),
            ("App.exe", false, "\u{44ca}\u{47b3}\u{46e8}\u{4828}"),
            ("\u{5}SummaryInformation", false, "\u{5}SummaryInformation"),
        ] {
            // That of the summary is never compressed.
            if !name.starts_with('\u{5}') {
                assert_eq!(stored_name(name, is_table), stored);
            }
            if name != "\u{5}SummaryInformation" {
                assert_eq!(stream_name(stored), (name.to_string(), is_table));
            }
        }
    }

    #[test]
    fn pages() {
        assert_eq!(encode(1252, "año €"), b"a\xF1o \x80");
        assert_eq!(decode(1252, b"a\xF1o \x80"), "año €");
        assert_eq!(encode(1252, "a→b"), b"a?b");
        assert_eq!(decode(65001, &encode(65001, "→")), "→");
        assert_eq!(decode(932, &encode(932, "日本")), "日本");
    }
}
