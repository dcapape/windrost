//! Palabras y búsquedas.

use crate::document::END;
use crate::layout::upper;

/// `EM_FINDWORDBREAK`: de qué clase es una letra. En la mitad baja va el tipo.
pub mod class {
    pub const LETTER: u8 = 0;
    pub const SIGN: u8 = 1;
    pub const SPACE: u8 = 0x32;
    pub const FIXED_SPACE: u8 = 0x12;
    pub const TAB: u8 = 0x13;
    pub const END: u8 = 0x14;
    /// Un guion, por el que se puede partir la línea.
    pub const HYPHEN: u8 = 0x41;

    pub const IS_WHITE: u8 = 0x10;
    pub const IS_BREAK: u8 = 0x20;
    pub const KIND: u8 = 0x0F;
}

pub fn classify(unit: u16) -> u8 {
    match unit {
        0x20 | 0x2000..=0x200A | 0x3000 => class::SPACE,
        0xA0 => class::FIXED_SPACE,
        0x09 => class::TAB,
        END | 0x0B | 0x0C => class::END,
        0x2D | 0x2010 => class::HYPHEN,
        0x21..=0x2F | 0x3A..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E => class::SIGN,
        0xA1..=0xA9 | 0xAB..=0xB1 | 0xB4 | 0xB6..=0xB8 | 0xBB..=0xBF | 0xD7 | 0xF7 => class::SIGN,
        0x2011..=0x2060 | 0x3001..=0x3003 | 0x3008..=0x3011 => class::SIGN,
        _ => class::LETTER,
    }
}

pub fn is_white(unit: u16) -> bool {
    unit != END && classify(unit) & class::IS_WHITE != 0
}

fn is_like(one: u16, other: u16) -> bool {
    // Cada salto va por su cuenta.
    let kind = |unit| classify(unit) & class::KIND;
    kind(one) == kind(other) && kind(one) != class::END & class::KIND
        || is_white(one) && is_white(other)
}

/// Las letras del mismo tipo que hay alrededor de una.
pub fn around(text: &[u16], at: usize) -> (usize, usize) {
    let Some(&unit) = text.get(at) else {
        return (at, at);
    };
    let before = text[..at].iter().rev();
    let start = at - before.take_while(|&&other| is_like(unit, other)).count();
    let after = text[at + 1..].iter();
    let end = at + 1 + after.take_while(|&&other| is_like(unit, other)).count();
    (start, end)
}

/// El principio de la palabra que hay antes de un sitio.
pub fn left(text: &[u16], at: usize) -> usize {
    let spaces = text[..at].iter().rev();
    let last = at - spaces.take_while(|&&unit| is_white(unit)).count();
    match last {
        0 => 0,
        _ => around(text, last - 1).0,
    }
}

/// El principio de la palabra que hay después de un sitio.
pub fn right(text: &[u16], at: usize) -> usize {
    let end = around(text, at).1;
    let spaces = text[end..].iter();
    match text[at..end].last() {
        Some(&END) => end,
        _ => end + spaces.take_while(|&&unit| is_white(unit)).count(),
    }
}

fn fold(unit: u16) -> u16 {
    match unit {
        0x61..=0x7A => unit - 0x20,
        0..0x80 => unit,
        _ => upper(unit),
    }
}

/// Opciones de `EM_FINDTEXT`.
pub mod search {
    pub const DOWN: u64 = 1;
    pub const WHOLE_WORD: u64 = 2;
    pub const MATCH_CASE: u64 = 4;
}

/// Busca entre dos sitios, hacia abajo si el segundo es mayor. Un final de -1 es el del
/// texto.
pub fn find(text: &[u16], wanted: &[u16], options: u64, first: i32, last: i32) -> Option<usize> {
    let length = text.len() - 1;
    let is_down = options & search::DOWN != 0;
    let (from, to) = match is_down {
        true if last < 0 => (first.max(0) as usize, length),
        true => (first.max(0) as usize, (last as usize).min(length)),
        false if first < last || first < 0 => return None,
        false => (last.max(0) as usize, (first as usize).min(length)),
    };
    if wanted.is_empty() || from + wanted.len() > to {
        return None;
    }
    let is_same = |one: u16, other: u16| match options & search::MATCH_CASE {
        0 => fold(one) == fold(other),
        _ => one == other,
    };
    let limits = |at: usize| {
        let is_letter = |at: usize| classify(text[at]) == class::LETTER;
        let end = at + wanted.len();
        (at == 0 || !is_letter(at - 1)) && !is_letter(end)
    };
    let mut places = from..=to - wanted.len();
    let is_it = |&at: &usize| {
        let mut pairs = text[at..].iter().zip(wanted);
        pairs.all(|(&one, &other)| is_same(one, other))
            && (options & search::WHOLE_WORD == 0 || limits(at))
    };
    match is_down {
        true => places.find(is_it),
        false => places.rev().find(is_it),
    }
}
