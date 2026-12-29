//! From the preprocessed text to its words, numbers and signs.
//!
//! It comes from `d3dcompiler/lex.rs` of WIE, changed: it follows the file of each `#line`, knows
//! texts between quotes and which integers are unsigned, and hexadecimals only start with `0x`.

use super::{At, Problem, Result};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The longest go first when one starts like another.
const SIGNS: [&str; 45] = [
    "<<=", ">>=", "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=",
    "<<", ">>", "&=", "|=", "^=", "::", "(", ")", "{", "}", "[", "]", ";", ",", ".", ":", "?", "+",
    "-", "*", "/", "%", "=", "<", ">", "!", "&", "|", "^", "~",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Word(String),
    /// And whether it is unsigned.
    Integer(u32, bool),
    Real(f32),
    Text(String),
    Sign(&'static str),
    /// `#pragma pack_matrix`: whether rows go first.
    PackRows(bool),
    End,
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub token: Token,
    pub at: At,
}

pub fn lex(text: &str, files: &mut Vec<String>) -> Result<Vec<Placed>> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let (mut file, mut line, mut start) = (0u16, 1u32, 0);
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b'\n' {
            at += 1;
            line += 1;
            start = at;
            continue;
        }
        if byte.is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let place = At {
            file,
            line,
            column: (at - start + 1) as u32,
        };
        if byte == b'#' {
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            let directive = &text[at..end];
            if let Some(rest) = directive.strip_prefix("#line ") {
                let (number, name) = rest.split_once(' ').unwrap_or((rest, ""));
                line = number.trim().parse::<u32>().unwrap_or(1).wrapping_sub(1);
                let name = &super::preprocess::name_in(name)[..];
                let known = files.iter().position(|one| one == name);
                file = known.unwrap_or_else(|| {
                    files.push(name.to_string());
                    files.len() - 1
                }) as u16;
            } else if directive.starts_with("#pragma pack_matrix") {
                let is_rows = directive.contains("row_major");
                tokens.push(Placed {
                    token: Token::PackRows(is_rows),
                    at: place,
                });
            }
            at = end;
            continue;
        }
        let token = if byte.is_ascii_alphabetic() || byte == b'_' {
            let is_part = |byte: &&u8| byte.is_ascii_alphanumeric() || **byte == b'_';
            let length = bytes[at..].iter().take_while(is_part).count();
            at += length;
            Token::Word(text[at - length..at].to_string())
        } else if byte == b'"' {
            let Some(length) = text[at + 1..].find('"') else {
                return Err(Problem::new(place, "X3000", "unterminated string"));
            };
            at += length + 2;
            Token::Text(text[at - length - 1..at - 1].to_string())
        } else if byte.is_ascii_digit()
            || byte == b'.' && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
        {
            let (token, end) = number(text, at)
                .ok_or_else(|| Problem::new(place, "X3000", "syntax error: invalid number"))?;
            at = end;
            token
        } else {
            let Some(sign) = SIGNS.iter().find(|sign| text[at..].starts_with(**sign)) else {
                let character = text[at..].chars().next().unwrap_or(' ');
                let message = alloc::format!("syntax error: unexpected character '{character}'");
                return Err(Problem::new(place, "X3000", message));
            };
            at += sign.len();
            Token::Sign(sign)
        };
        tokens.push(Placed { token, at: place });
    }
    tokens.push(Placed {
        token: Token::End,
        at: At {
            file,
            line,
            column: (at - start + 1) as u32,
        },
    });
    Ok(tokens)
}

/// The number that starts there, and where it ends.
fn number(text: &str, start: usize) -> Option<(Token, usize)> {
    let bytes = text.as_bytes();
    let digits = |from: usize, is: fn(&u8) -> bool| {
        from + bytes[from..].iter().take_while(|byte| is(byte)).count()
    };
    let suffix = |mut at: usize| {
        let mut is_unsigned = false;
        while let Some(letter @ (b'u' | b'U' | b'l' | b'L')) = bytes.get(at) {
            is_unsigned |= matches!(letter, b'u' | b'U');
            at += 1;
        }
        (is_unsigned, at)
    };
    if bytes[start] == b'0' && matches!(bytes.get(start + 1), Some(b'x' | b'X')) {
        let end = digits(start + 2, u8::is_ascii_hexdigit);
        let value = u64::from_str_radix(&text[start + 2..end], 16).ok()?;
        let (is_unsigned, end) = suffix(end);
        return Some((Token::Integer(value as u32, is_unsigned), end));
    }
    let mut end = digits(start, u8::is_ascii_digit);
    let mut is_real = false;
    if bytes.get(end) == Some(&b'.') {
        is_real = true;
        end = digits(end + 1, u8::is_ascii_digit);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        exponent += matches!(bytes.get(exponent), Some(b'+' | b'-')) as usize;
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            is_real = true;
            end = digits(exponent, u8::is_ascii_digit);
        }
    }
    let written = &text[start..end];
    if matches!(bytes.get(end), Some(b'f' | b'F' | b'h' | b'H')) {
        return Some((Token::Real(written.parse().ok()?), end + 1));
    }
    if is_real {
        end += matches!(bytes.get(end), Some(b'l' | b'L')) as usize;
        return Some((Token::Real(written.parse().ok()?), end));
    }
    let (is_unsigned, end) = suffix(end);
    // With a zero in front it is octal.
    let value = match written.len() > 1 && written.starts_with('0') {
        true => u64::from_str_radix(written, 8).ok()?,
        false => written.parse::<u64>().ok()?,
    };
    Some((Token::Integer(value as u32, is_unsigned), end))
}
