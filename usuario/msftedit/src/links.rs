//! Links: those found automatically in the text, and which address they lead to.

use crate::document::{Document, LINE, TAB};
use crate::format::effect;
use alloc::vec::Vec;

/// An address starts with these words.
const SCHEMES: [&str; 14] = [
    "http://",
    "https://",
    "ftp://",
    "file:",
    "mailto:",
    "news:",
    "nntp:",
    "telnet:",
    "tel:",
    "wais:",
    "gopher:",
    "prospero:",
    "sip:",
    "outlook:",
];
/// And with these, without saying what type it is.
const PLAIN: [&str; 3] = ["www.", "ftp.", "\\\\"];

fn starts_with(text: &[u16], word: &str) -> bool {
    let is_same =
        |(&unit, letter): (&u16, u8)| unit < 128 && (unit as u8).eq_ignore_ascii_case(&letter);
    text.len() >= word.len() && text.iter().zip(word.bytes()).all(is_same)
}

fn is(unit: u16, signs: &str) -> bool {
    signs.encode_utf16().any(|sign| sign == unit)
}

fn is_letter(unit: u16) -> bool {
    char::from_u32(unit as u32).is_none_or(char::is_alphanumeric)
}

/// The pieces of a paragraph that are addresses.
pub fn find(text: &[u16]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let is_start = at == 0 || !is_letter(text[at - 1]);
        let mut words = SCHEMES.iter().chain(&PLAIN);
        let word = words.find(|word| is_start && starts_with(rest, word));
        let Some(word) = word else {
            at += 1;
            continue;
        };
        let is_quoted = at > 0 && text[at - 1] == b'<' as u16;
        let end = at + length(rest, is_quoted);
        // Something has to remain after the word.
        match end > at + word.len() {
            true => {
                found.push((at, end));
                at = end;
            }
            false => at += word.len(),
        }
    }
    found
}

/// How long an address that starts a text is.
fn length(text: &[u16], is_quoted: bool) -> usize {
    let is_end = |&unit: &u16| match unit {
        0x20 | 0xA0 => !is_quoted,
        TAB | LINE | 0..0x20 => true,
        _ => is(unit, "<>"),
    };
    let mut end = text.iter().position(is_end).unwrap_or(text.len());
    if is_quoted && text.get(end) != Some(&(b'>' as u16)) {
        // It is not closed: it is valid up to the space.
        return length(&text[..end], false);
    }
    // What at the end belongs to the sentence and not to the address.
    while end > 0 {
        let last = text[end - 1];
        let count = |sign: char| {
            let units = text[..end].iter();
            units.filter(|&&unit| unit == sign as u16).count()
        };
        let is_loose = match char::from_u32(last as u32) {
            Some(')') => count(')') > count('('),
            Some(']') => count(']') > count('['),
            Some('}') => count('}') > count('{'),
            _ => is(last, ".,;:!?\"'`«»“”‘’"),
        };
        if !is_loose {
            break;
        }
        end -= 1;
    }
    end
}

pub fn mark_all(document: &mut Document) {
    let count = document.paragraph_count();
    mark(document, 0, count);
}

/// Marks the links of some paragraphs.
pub fn mark(document: &mut Document, first: usize, count: usize) {
    for index in first..first + count {
        let (start, end) = (
            document.paragraph_start(index),
            document.paragraph_end(index),
        );
        let links = find(&document.text()[start..end]);
        let has_old = document
            .letters(start, end)
            .any(|(_, _, letter)| letter.has(effect::LINK) && !letter.has(effect::FIXED_LINK));
        if links.is_empty() && !has_old {
            continue;
        }
        let mut place = start;
        for (from, to) in links {
            set(document, place, start + from, false);
            set(document, start + from, start + to, true);
            place = start + to;
        }
        set(document, place, end, false);
    }
}

fn set(document: &mut Document, from: usize, to: usize, on: bool) {
    if from < to {
        document.change_letters(from, to, |letter| {
            if !letter.has(effect::FIXED_LINK) {
                letter.set(effect::LINK, on);
            }
        });
    }
}

/// The link at a position, and where its address is written.
pub fn address_at(document: &Document, at: usize) -> Option<(usize, usize)> {
    const QUOTE: u16 = b'"' as u16;
    let letter = document.letter(at);
    if !letter.has(effect::LINK) {
        return None;
    }
    let is_fixed = letter.has(effect::FIXED_LINK);
    let is_same = |at: usize| {
        let other = document.letter(at);
        other.has(effect::LINK) && other.has(effect::FIXED_LINK) == is_fixed
    };
    let (mut start, mut end) = (at, at + 1);
    if !is_fixed {
        while start > 0 && is_same(start - 1) {
            start -= 1;
        }
        while end < document.length() && is_same(end) {
            end += 1;
        }
        return Some((start, end));
    }
    // What is visible goes after the command, which is hidden and carries the address.
    while start > 0 && is_same(start) && !document.is_hidden(start) {
        start -= 1;
    }
    end = start + 1;
    while start > 0 && is_same(start - 1) && document.is_hidden(start - 1) {
        start -= 1;
    }
    let text = &document.text()[start..end];
    let first = text.iter().position(|&unit| unit == QUOTE)? + 1;
    let last = text.iter().rposition(|&unit| unit == QUOTE)?;
    (first < last).then_some((start + first, start + last))
}
