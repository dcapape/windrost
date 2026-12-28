//! `StrCmpLogicalW`: the Explorer order, in which `a2` goes before `a10`.

use crate::text::units;
use alloc::vec::Vec;
use core::cmp::{Ordering, Reverse};

/// Symbols in Windows order, which go before digits and letters.
const SYMBOLS: &str = " !\"#$%&()*,./:;?@[\\]^_`{|}~+<=>";

/// Decorated letters: they count as the first one, and only decide if everything else is equal.
const VARIANTS: [&str; 18] = [
    "aáàâäăāãåą",
    "cćċĉčç",
    "dďđð",
    "eéèėêëěĕēę",
    "gġĝğģ",
    "hĥħ",
    "iıíìîïĭīĩį",
    "jĵ",
    "kķ",
    "lĺŀľļł",
    "nńňņñ",
    "oóòôöŏōõőø",
    "rŕřŗ",
    "sśŝšş",
    "tťţŧ",
    "uúùûüŭūũůųű",
    "yýŷÿ",
    "zźżž",
];

/// What decides the order, from most to least important.
#[derive(Default)]
struct Key {
    /// Class (symbol, number or letter) and value. A number is how many digits it has, each one of
    /// them and, at the end, the leading zeros: the one with more goes first.
    main: Vec<(u8, u32)>,
    variants: Vec<u32>,
    /// Hyphens and apostrophes. The earlier they appear, the later the text goes.
    ignored: Vec<(Reverse<usize>, bool)>,
}

const SYMBOL: u8 = 1;
const NUMBER: u8 = 2;
const LETTER: u8 = 3;

fn key(text: &[u16]) -> Key {
    let mut key = Key::default();
    let mut rest = text;
    while let [first, after @ ..] = rest {
        let digit = |c: &u16| (b'0' as u16..=b'9' as u16).contains(c);
        if digit(first) {
            let length = rest.iter().take_while(|&c| digit(c)).count();
            let (number, after) = rest.split_at(length);
            let zeros = number.iter().take_while(|&&c| c == b'0' as u16).count();
            // Zero is a number too.
            let zeros = zeros.min(length - 1);
            key.main.push((NUMBER, (length - zeros) as u32));
            let digits = number[zeros..].iter().map(|&c| (NUMBER, c as u32));
            key.main.extend(digits);
            key.main.push((NUMBER, u32::MAX - zeros as u32));
            rest = after;
            continue;
        }
        rest = after;
        let c = char::from_u32(*first as u32).unwrap_or('\u{FFFD}');
        let c = c.to_lowercase().next().unwrap_or(c);
        let mut letter = |c: char, variant| {
            key.main.push((LETTER, c as u32));
            key.variants.push(variant);
        };
        match c {
            '-' | '\'' => {
                key.ignored.push((Reverse(key.main.len()), c == '-'));
                continue;
            }
            '\u{300}'..='\u{36F}' => continue,
            'ß' => ['s', 's'].map(|c| letter(c, 0)),
            'æ' => ['a', 'e'].map(|c| letter(c, 0)),
            'œ' => ['o', 'e'].map(|c| letter(c, 0)),
            _ => {
                if let Some(at) = SYMBOLS.find(c) {
                    key.main.push((SYMBOL, at as u32));
                    continue;
                }
                let group = VARIANTS.iter().find(|group| group.contains(c));
                let (base, variant) = match group {
                    Some(group) => (
                        group.chars().next().unwrap_or(c),
                        group.chars().position(|other| other == c).unwrap_or(0) as u32,
                    ),
                    None => (c, 0),
                };
                letter(base, variant);
                continue;
            }
        };
    }
    key
}

/// Case-insensitive.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32 {
    let (a, b) = unsafe { (key(units(a)), key(units(b))) };
    let order = a.main.cmp(&b.main);
    let order = order.then_with(|| a.variants.cmp(&b.variants));
    match order.then_with(|| a.ignored.cmp(&b.ignored)) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}
