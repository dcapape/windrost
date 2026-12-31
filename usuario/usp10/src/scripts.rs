//! Splitting a text into pieces with a single script and direction.

use crate::*;
use alloc::vec::Vec;
use unicode_bidi::utf16::BidiInfo;
use unicode_bidi::{BidiClass, Level, bidi_class};

/// The scripts that are told apart. The number is the one that programs see: zero is the one of
/// `SCRIPT_UNDEFINED`, with which any letter is accepted.
#[derive(Clone, Copy, PartialEq)]
#[repr(u16)]
pub enum Script {
    Undefined,
    Common,
    Digits,
    Control,
    Latin,
    Greek,
    Cyrillic,
    Hebrew,
    Arabic,
    Indic,
    Thai,
    Han,
    Kana,
    Hangul,
    Other,
}

const COUNT: usize = 15;

/// `SCRIPT_PROPERTIES`: the language and its traits, and the font's set of characters.
type Properties = [u32; 2];

mod trait_ {
    pub const NUMERIC: u32 = 1 << 16;
    pub const COMPLEX: u32 = 1 << 17;
    pub const BREAKS_WORDS: u32 = 1 << 18;
    pub const CARET: u32 = 1 << 19;
    pub const CONTROL: u32 = 1 << 28;
    pub const JUSTIFY_CHARACTER: u32 = 1 << 30;
    /// In the second number.
    pub const AMBIGUOUS_CHARSET: u32 = 1 << 2;
}

const fn properties(language: u32, charset: u32, traits: u32) -> Properties {
    const DEFAULT_CHARSET: u32 = 1;
    let ambiguous = if charset == DEFAULT_CHARSET {
        trait_::AMBIGUOUS_CHARSET
    } else {
        0
    };
    [language | charset << 20 | traits, ambiguous]
}

static PROPERTIES: [Properties; COUNT] = [
    properties(0, 1, 0),
    properties(0, 1, 0),
    properties(0, 1, trait_::NUMERIC),
    properties(0, 1, trait_::CONTROL),
    properties(9, 0, 0),
    properties(8, 161, 0),
    properties(0x19, 204, 0),
    properties(0x0D, 177, trait_::COMPLEX | trait_::CARET),
    properties(1, 178, trait_::COMPLEX | trait_::CARET),
    properties(0x39, 1, trait_::COMPLEX | trait_::CARET),
    properties(
        0x1E,
        222,
        trait_::COMPLEX | trait_::CARET | trait_::BREAKS_WORDS,
    ),
    properties(4, 1, trait_::JUSTIFY_CHARACTER),
    properties(0x11, 128, trait_::JUSTIFY_CHARACTER),
    properties(0x12, 129, trait_::JUSTIFY_CHARACTER),
    properties(0, 1, 0),
];

/// The table of pointers that `ScriptGetProperties` gives, which lasts as long as the DLL.
struct Pointers([&'static Properties; COUNT]);

static POINTERS: Pointers = {
    let mut all = [&PROPERTIES[0]; COUNT];
    let mut at = 0;
    while at < COUNT {
        all[at] = &PROPERTIES[at];
        at += 1;
    }
    Pointers(all)
};

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptGetProperties(
    target: *mut *const &'static Properties,
    count: *mut i32,
) -> i32 {
    if target.is_null() && count.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !target.is_null() {
            *target = POINTERS.0.as_ptr();
        }
        if !count.is_null() {
            *count = COUNT as i32;
        }
    }
    S_OK
}

impl Script {
    fn of(letter: char) -> Self {
        match letter as u32 {
            0..0x20 | 0x7F..0xA0 | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F => {
                Self::Control
            }
            0x30..=0x39 => Self::Digits,
            0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F | 0x1E00..=0x1EFF => Self::Latin,
            0x370..=0x3FF | 0x1F00..=0x1FFF => Self::Greek,
            0x400..=0x52F => Self::Cyrillic,
            0x590..=0x5FF | 0xFB1D..=0xFB4F => Self::Hebrew,
            0x600..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFC => Self::Arabic,
            0x900..=0xDFF | 0x1000..=0x109F | 0x1780..=0x17FF => Self::Indic,
            0xE00..=0xEFF => Self::Thai,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7FF => Self::Hangul,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Self::Kana,
            0x2E80..=0x2FDF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF => Self::Han,
            0x20..0x370 | 0x2000..=0x2BFF | 0x3000..=0x303F | 0xFE00..=0xFE6F | 0xFF00..=0xFFEF => {
                Self::Common
            }
            _ => Self::Other,
        }
    }

    fn is_backward(self) -> bool {
        matches!(self, Self::Hebrew | Self::Arabic)
    }

    /// May its pieces take in the signs and spaces between them?
    fn is_letters(self) -> bool {
        !matches!(self, Self::Common | Self::Digits | Self::Control)
    }

    pub fn is_control(number: u16) -> bool {
        number == Self::Control as u16
    }

    pub fn is_undefined(number: u16) -> bool {
        number == Self::Undefined as u16
    }

    /// Of the ones that any font has.
    pub fn is_simple(number: u16) -> bool {
        number <= Self::Control as u16
    }
}

/// A mark that goes on top of the previous letter.
pub fn is_mark(letter: char) -> bool {
    bidi_class(letter) == BidiClass::NSM
}

/// The characters, each with its place. A loose half counts as an unknown one.
pub fn characters(text: &[u16]) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut at = 0;
    char::decode_utf16(text.iter().copied()).map(move |letter| {
        let letter = letter.unwrap_or(char::REPLACEMENT_CHARACTER);
        let start = at;
        at += if letter as u32 > 0xFFFF { 2 } else { 1 };
        (start, letter)
    })
}

/// What `ScriptItemize` does. `level` is the direction of the whole, if it is wanted.
pub fn itemize(text: &[u16], state: Option<u16>) -> Vec<Item> {
    const OVERRIDE: u16 = 1 << 5;
    let base = state.map_or(0, |state| state & Analysis::LEVEL);
    let level = Level::new(base as u8).unwrap_or(Level::ltr());
    let levels = match state {
        // Everything in the given direction, whatever the letters say.
        Some(state) if state & OVERRIDE != 0 => alloc::vec![level; text.len()],
        Some(_) => BidiInfo::new(text, Some(level)).levels,
        None => Vec::new(),
    };
    let mut items: Vec<Item> = Vec::new();
    let mut current = (Script::Undefined, 0);
    for (at, letter) in characters(text) {
        let own = Script::of(letter);
        let level = match levels.get(at) {
            Some(level) => level.number() as u16,
            None => own.is_backward() as u16,
        };
        let (script, old) = current;
        let is_same = !items.is_empty()
            && level == old
            && (own == script || is_mark(letter) || own == Script::Common && script.is_letters());
        if is_same {
            continue;
        }
        let mut bits = own as u16;
        if level & 1 != 0 {
            bits |= Analysis::RIGHT_TO_LEFT | Analysis::LAYOUT_RIGHT_TO_LEFT;
        }
        items.push(Item {
            start: at as i32,
            analysis: Analysis {
                script: bits,
                state: state.unwrap_or(0) & !Analysis::LEVEL | level,
            },
        });
        current = (own, level);
    }
    items
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptItemize(
    text: *const u16,
    size: i32,
    room: i32,
    control: *const u32,
    state: *const u16,
    target: *mut Item,
    count: *mut i32,
) -> i32 {
    if text.is_null() || size <= 0 || target.is_null() || room < 2 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        // Without both, only the letters count.
        let state = match control.is_null() || state.is_null() {
            true => None,
            false => Some(*state),
        };
        let mut items = itemize(list(text, size), state);
        // One more, which says where the last one ends.
        let found = items.len();
        items.push(Item {
            start: size,
            analysis: Analysis::default(),
        });
        if items.len() > room as usize {
            return E_OUTOFMEMORY;
        }
        fill(target, &items);
        if !count.is_null() {
            *count = found as i32;
        }
    }
    S_OK
}

/// The order in which pieces are seen, by their level (rule L2 of UAX 9).
pub fn order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    let lowest_odd = levels.iter().copied().filter(|level| level & 1 != 0).min();
    for level in (lowest_odd.unwrap_or(u8::MAX)..=highest).rev() {
        let mut at = 0;
        while at < order.len() {
            let same = order[at..]
                .iter()
                .take_while(|&&piece| levels[piece] >= level);
            let count = same.count();
            order[at..at + count].reverse();
            at += count.max(1);
        }
    }
    order
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptLayout(
    count: i32,
    levels: *const u8,
    seen: *mut i32,
    places: *mut i32,
) -> i32 {
    if count <= 0 || levels.is_null() || seen.is_null() && places.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        for (place, piece) in order(list(levels, count)).into_iter().enumerate() {
            if !seen.is_null() {
                *seen.add(place) = piece as i32;
            }
            if !places.is_null() {
                *places.add(piece) = place as i32;
            }
        }
    }
    S_OK
}

/// Whether it is worth using this DLL for a text.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptIsComplex(text: *const u16, size: i32, flags: u32) -> i32 {
    const COMPLEX: u32 = 1;
    const DIGITS: u32 = 2;
    const NEUTRAL: u32 = 4;
    // SAFETY: the caller guarantees it.
    let text = unsafe { list(text, size) };
    let is_wanted = |letter: char| {
        let script = Script::of(letter);
        let traits = PROPERTIES[script as usize][0];
        flags & COMPLEX != 0 && (traits & trait_::COMPLEX != 0 || is_mark(letter))
            || flags & DIGITS != 0 && script == Script::Digits
            || flags & NEUTRAL != 0 && script == Script::Common
    };
    match characters(text).any(|(_, letter)| is_wanted(letter)) {
        true => S_OK,
        false => S_FALSE,
    }
}

/// `SCRIPT_DIGITSUBSTITUTE`: whether numbers are written with the digits of the language. The
/// languages of windrost use the usual ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptRecordDigitSubstitution(
    _language: u32,
    target: *mut [u32; 3],
) -> i32 {
    const NONE: u32 = 1;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = [0, NONE, 0] };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScriptApplyDigitSubstitution(
    _how: u64,
    control: *mut u32,
    state: *mut u16,
) -> i32 {
    if control.is_null() || state.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*control, *state) = (0, 0) };
    S_OK
}
