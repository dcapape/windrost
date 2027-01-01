//! From the file to its sections, with the texts in their place.

use crate::{Inf, Line, Section};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// They are in UTF-16, in UTF-8 or in the code page of whoever wrote them, of which only the first
/// 256 characters are known.
fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units = rest.as_chunks::<2>().0.iter();
        let units = units.map(|&pair| u16::from_le_bytes(pair));
        return char::decode_utf16(units)
            .map(|one| one.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match core::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

/// Splits a line, which may already have the start of it in `line`. Returns whether it goes on in
/// the next one.
fn split(text: &str, line: &mut Line, has_key: &mut bool) -> bool {
    let mut field = String::new();
    // Up to where it does not lose the spaces of the end.
    let mut kept = 0;
    let mut letters = text.trim().chars().peekable();
    let end = |line: &mut Line, field: &mut String, kept: &mut usize| {
        let whole = field.trim_end().len().max(*kept);
        field.truncate(whole);
        line.fields.push(core::mem::take(field));
        *kept = 0;
    };
    while let Some(letter) = letters.next() {
        match letter {
            '"' => loop {
                match letters.next() {
                    Some('"') if letters.peek() == Some(&'"') => {
                        letters.next();
                        field.push('"');
                    }
                    // Without the last one, it goes up to the end.
                    Some('"') | None => {
                        kept = field.len();
                        break;
                    }
                    Some(other) => field.push(other),
                }
            },
            ';' => break,
            ',' => end(line, &mut field, &mut kept),
            '=' if !*has_key && line.fields.is_empty() => {
                let whole = field.trim_end().len().max(kept);
                field.truncate(whole);
                line.key = core::mem::take(&mut field);
                (*has_key, kept) = (true, 0);
            }
            '\\' if is_end(letters.clone()) => {
                if !field.trim().is_empty() {
                    end(line, &mut field, &mut kept);
                }
                return true;
            }
            ' ' | '\t' if field.is_empty() && kept == 0 => {}
            other => field.push(other),
        }
    }
    if !field.is_empty() || !line.fields.is_empty() || *has_key {
        end(line, &mut field, &mut kept);
    }
    false
}

/// Nothing but a comment is left.
fn is_end(mut letters: impl Iterator<Item = char>) -> bool {
    letters
        .find(|letter| !letter.is_whitespace())
        .is_none_or(|letter| letter == ';')
}

pub fn read(bytes: &[u8], language: u16) -> Inf {
    let text = decode(bytes);
    let mut sections: Vec<Section> = Vec::new();
    let mut current = None;
    let (mut line, mut has_key, mut goes_on) = (Line::default(), false, false);
    for text in text.lines() {
        let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{1A}');
        if !goes_on {
            if let Some(name) = text.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
                let name = name.0.trim();
                let same = |one: &Section| one.name.eq_ignore_ascii_case(name);
                // One that is there twice is the same one.
                current = Some(sections.iter().position(same).unwrap_or_else(|| {
                    sections.push(Section {
                        name: name.into(),
                        lines: Vec::new(),
                    });
                    sections.len() - 1
                }));
                continue;
            }
            (line, has_key) = (Line::default(), false);
        }
        goes_on = split(text, &mut line, &mut has_key);
        if !goes_on
            && (!line.fields.is_empty() || has_key)
            && let Some(at) = current
        {
            sections[at].lines.push(core::mem::take(&mut line));
        }
    }
    let texts = texts(&sections, language);
    for section in &mut sections {
        if section
            .name
            .get(..7)
            .is_some_and(|name| name.eq_ignore_ascii_case("strings"))
        {
            continue;
        }
        for line in &mut section.lines {
            line.key = put_texts(&line.key, &texts);
            for field in &mut line.fields {
                *field = put_texts(field, &texts);
            }
        }
    }
    Inf { sections }
}

/// Those of the language, then those of another country, then the ones of always.
fn texts(sections: &[Section], language: u16) -> Vec<(String, String)> {
    let find = |name: &str| {
        let mut all = sections.iter();
        all.find(|section| section.name.eq_ignore_ascii_case(name))
    };
    let own = find(&format!("Strings.{language:04X}"));
    let near = || {
        let mut all = sections.iter();
        all.find(|section| {
            let number = section.name.get(8..);
            let number = number.and_then(|text| u16::from_str_radix(text, 16).ok());
            section.name.len() == 12 && number.is_some_and(|one| one & 0x3FF == language & 0x3FF)
        })
    };
    let chosen = [own.or_else(near), find("Strings")];
    let lines = chosen
        .into_iter()
        .flatten()
        .flat_map(|section| &section.lines);
    let texts = lines.map(|line| (line.key.clone(), line.fields.join(",")));
    texts.collect()
}

/// `%%` becomes a percent sign. The names that are not known stay: they may be the number of a folder.
fn put_texts(text: &str, texts: &[(String, String)]) -> String {
    replace(text, |name| {
        let known = texts.iter().find(|one| one.0.eq_ignore_ascii_case(name));
        match known {
            _ if name.is_empty() => Some("%".into()),
            known => known.map(|(_, text)| text.clone()),
        }
    })
}

/// Changes each `%name%` that has something in its place.
pub fn replace(text: &str, find: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let found = after.split_once('%');
        match found.and_then(|(name, after)| Some((find(name)?, after))) {
            Some((text, after)) => {
                out.push_str(&text);
                rest = after;
            }
            None => {
                // The next one may be the start of another.
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}
