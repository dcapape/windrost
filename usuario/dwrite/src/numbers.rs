//! The digits of each language (`IDWriteNumberSubstitution`).

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, S_OK, text};
use unicode_script::{Script, UnicodeScript};

const NUMBERS: u128 = 0x14885CC9_BAB0_4F90_B6ED_5C366A2CD03D;

/// The zero of each language's own. The other digits follow it.
const ZEROS: [(&str, u32); 21] = [
    ("ar", 0x660),
    ("fa", 0x6F0),
    ("ur", 0x6F0),
    ("ps", 0x6F0),
    ("hi", 0x966),
    ("mr", 0x966),
    ("ne", 0x966),
    ("kok", 0x966),
    ("bn", 0x9E6),
    ("as", 0x9E6),
    ("pa", 0xA66),
    ("gu", 0xAE6),
    ("or", 0xB66),
    ("ta", 0xBE6),
    ("te", 0xC66),
    ("kn", 0xCE6),
    ("ml", 0xD66),
    ("th", 0xE50),
    ("lo", 0xED0),
    ("my", 0x1040),
    ("km", 0x17E0),
];

/// The ones that separate decimals with a comma and thousands with a point.
const COMMAS: [&str; 19] = [
    "es", "de", "it", "pt-br", "nl", "id", "tr", "da", "el", "hr", "sl", "sr", "bs", "ro", "is",
    "vi", "ca", "gl", "eu",
];
/// And with a point, even though their language usually does it with a comma.
const POINTS: [&str; 10] = [
    "es-mx", "es-us", "es-gt", "es-hn", "es-sv", "es-ni", "es-pa", "es-do", "es-pr", "de-ch",
];
/// The ones that separate thousands with a space.
const SPACES: [&str; 17] = [
    "fr", "ru", "pl", "cs", "sk", "uk", "sv", "nb", "nn", "fi", "hu", "bg", "lt", "lv", "et", "pt",
    "be",
];

pub struct Numbers {
    /// Whether only the ones after an Arabic letter change.
    pub is_contextual: bool,
    /// Whether they never change.
    pub is_none: bool,
    zero: u32,
    /// What replaces `.`, `,` and `%`.
    signs: [char; 3],
}

const PLAIN: [char; 3] = ['.', ',', '%'];
const ARABIC: [char; 3] = ['.', ',', '\u{66A}'];
const PERSIAN: [char; 3] = ['\u{66B}', '\u{66C}', '\u{66A}'];

impl Numbers {
    pub fn change(&self, c: char) -> char {
        if let Some(digit) = c.to_digit(10) {
            return char::from_u32(self.zero + digit).unwrap_or(c);
        }
        let at = PLAIN.iter().position(|&own| own == c);
        at.map_or(c, |at| self.signs[at])
    }
}

type Substitution = Object<Numbers>;

static TABLE: Table<3> = Table([
    query_numbers as *const (),
    Substitution::add_reference as *const (),
    Substitution::release as *const (),
]);

pub unsafe fn numbers<'a>(object: u64) -> &'a Numbers {
    unsafe { &Substitution::at(object).data }
}

/// `CreateNumberSubstitution`.
pub unsafe extern "system" fn create(
    _: u64,
    method: u32,
    locale: *const u16,
    _ignores_user: i32,
    target: *mut u64,
) -> i32 {
    const FROM_CULTURE: u32 = 0;
    const CONTEXTUAL: u32 = 1;
    const NONE: u32 = 2;
    const TRADITIONAL: u32 = 4;
    unsafe { *target = 0 };
    if method > TRADITIONAL {
        return E_INVALIDARG;
    }
    let locale = unsafe { text::read(locale) }.to_ascii_lowercase();
    let language = locale.split(['-', '_']).next().unwrap_or_default();
    let is_any = |list: &[&str]| list.contains(&language) || list.contains(&locale.as_str());
    let own = ZEROS.iter().find(|(name, _)| *name == language);
    let zero = own.map_or('0' as u32, |(_, zero)| *zero);
    let is_arabic = matches!(zero, 0x660 | 0x6F0);
    let signs = match language {
        "ar" => ARABIC,
        "fa" | "ps" => PERSIAN,
        _ if is_any(&POINTS) => PLAIN,
        _ if is_any(&COMMAS) => [',', '.', '%'],
        _ if is_any(&SPACES) => [',', '\u{A0}', '%'],
        _ => PLAIN,
    };
    let numbers = Numbers {
        is_contextual: matches!(method, FROM_CULTURE | CONTEXTUAL),
        is_none: match method {
            FROM_CULTURE => !is_arabic,
            NONE => true,
            _ => false,
        },
        zero,
        signs,
    };
    unsafe { *target = Substitution::create(&TABLE, numbers) };
    S_OK
}

unsafe extern "system" fn query_numbers(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[NUMBERS]) }
}

/// Where there are numbers: the digits, with the signs they have inside and the percent sign. With
/// `is_contextual`, only the ones that follow an Arabic letter.
pub fn runs(
    text: &[u16],
    is_contextual: bool,
    mut is_after_arabic: bool,
) -> alloc::vec::Vec<[usize; 2]> {
    let mut runs = alloc::vec::Vec::new();
    let is_digit = |at: usize| {
        let unit = text.get(at).copied().unwrap_or(0);
        (b'0' as u16..=b'9' as u16).contains(&unit)
    };
    let is = |at: usize, sign: char| text.get(at).copied() == Some(sign as u16);
    let mut at = 0;
    while at < text.len() {
        if !is_digit(at) {
            let c = char::decode_utf16(text[at..].iter().copied()).next();
            let c = c
                .and_then(Result::ok)
                .unwrap_or(char::REPLACEMENT_CHARACTER);
            if crate::shape::is_own(c.script()) {
                is_after_arabic = c.script() == Script::Arabic;
            }
            at += c.len_utf16();
            continue;
        }
        let start = at;
        while is_digit(at) || (is(at, '.') || is(at, ',')) && is_digit(at + 1) {
            at += 1;
        }
        at += is(at, '%') as usize;
        if !is_contextual || is_after_arabic {
            runs.push([start, at - start]);
        }
    }
    runs
}
