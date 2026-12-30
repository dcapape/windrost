//! Where the pages of Windows are not those of the standards, which are the ones that `encoding_rs`
//! follows: letters that came later, places for those that each one draws, and bytes without a
//! letter that become one anyway so as not to lose them.

/// Consecutive pairs of bytes whose letters are also consecutive.
struct Area {
    page: u32,
    first: u16,
    last: u16,
    letter: u16,
}

const fn area(page: u32, first: u16, last: u16, letter: u16) -> Area {
    Area {
        page,
        first,
        last,
        letter,
    }
}

/// They are all letters for private use.
const AREAS: [Area; 21] = [
    area(932, 0xF040, 0xF9FC, 0xE000),
    area(936, 0xA2E3, 0xA2E3, 0xE76C),
    area(936, 0xA3A0, 0xA3A0, 0xE5E5),
    area(936, 0xA6D9, 0xA6DF, 0xE78D),
    area(936, 0xA6EC, 0xA6ED, 0xE794),
    area(936, 0xA6F3, 0xA6F3, 0xE796),
    area(936, 0xA8BC, 0xA8BC, 0xE7C7),
    area(936, 0xA8BF, 0xA8BF, 0xE7C8),
    area(936, 0xA989, 0xA995, 0xE7E7),
    area(936, 0xFE50, 0xFE50, 0xE815),
    area(936, 0xFE54, 0xFE6B, 0xE819),
    area(936, 0xFE6D, 0xFE75, 0xE832),
    area(936, 0xFE77, 0xFE7E, 0xE83C),
    area(936, 0xFE80, 0xFE90, 0xE844),
    area(936, 0xFE92, 0xFEA0, 0xE856),
    area(949, 0xC9A1, 0xC9FE, 0xE000),
    area(949, 0xFEA1, 0xFEFE, 0xE05E),
    area(950, 0x8140, 0x8DFE, 0xEEB8),
    area(950, 0x8E40, 0xA0FE, 0xE311),
    area(950, 0xC6A1, 0xC8FE, 0xF6B1),
    area(950, 0xFA40, 0xFEFE, 0xE000),
];

/// Between which bytes the second one is.
fn seconds(page: u32) -> [[u8; 2]; 2] {
    match page {
        932 => [[0x40, 0x7E], [0x80, 0xFC]],
        936 => [[0x40, 0x7E], [0x80, 0xFE]],
        _ => [[0x40, 0x7E], [0xA1, 0xFE]],
    }
}

/// The place of a pair among all those of its page.
fn place(page: u32, pair: u16) -> Option<u16> {
    let [low, high] = seconds(page);
    let count = |[start, end]: [u8; 2]| (end - start) as u16 + 1;
    let [first, second] = pair.to_be_bytes();
    let at = match second {
        _ if (low[0]..=low[1]).contains(&second) => (second - low[0]) as u16,
        _ if (high[0]..=high[1]).contains(&second) => count(low) + (second - high[0]) as u16,
        _ => return None,
    };
    Some((first - 0x80) as u16 * (count(low) + count(high)) + at)
}

fn pair_at(page: u32, place: u16) -> u16 {
    let [low, high] = seconds(page);
    let count = |[start, end]: [u8; 2]| (end - start) as u16 + 1;
    let row = count(low) + count(high);
    let (first, at) = (place / row + 0x80, place % row);
    let second = match at.checked_sub(count(low)) {
        None => low[0] as u16 + at,
        Some(at) => high[0] as u16 + at,
    };
    first << 8 | second
}

/// Pairs and bytes that go on their own.
const OTHERS: [(u32, u16, u16); 11] = [
    (949, 0x80, 0x80),
    (950, 0x80, 0x80),
    (950, 0xC969, 0x4EDD),
    (950, 0xF9FE, 0x2593),
    (10000, 0xBD, 0x2126),
    (10007, 0xA2, 0xA2),
    (10007, 0xB6, 0x2202),
    (10007, 0xFF, 0xA4),
    (28597, 0xA1, 0x2BD),
    (28597, 0xA2, 0x2BC),
    (28598, 0xAF, 0x203E),
];

/// `None` if it is that of the standard.
pub fn letter(page: u32, bytes: u16) -> Option<u16> {
    let mut others = OTHERS.iter();
    if let Some(other) = others.find(|other| (other.0, other.1) == (page, bytes)) {
        return Some(other.2);
    }
    let mut areas = AREAS.iter().filter(|area| area.page == page);
    let area = areas.find(|area| (area.first..=area.last).contains(&bytes))?;
    Some(area.letter + place(page, bytes)? - place(page, area.first)?)
}

/// The byte, or the pair of them, of a letter that is not where the standard says.
pub fn bytes(page: u32, letter: u16) -> Option<u16> {
    let mut others = OTHERS.iter();
    if let Some(other) = others.find(|other| (other.0, other.2) == (page, letter)) {
        return Some(other.1);
    }
    AREAS
        .iter()
        .filter(|area| area.page == page)
        .find_map(|area| {
            let start = place(page, area.first)?;
            let count = place(page, area.last)? - start;
            let at = letter.checked_sub(area.letter).filter(|&at| at <= count)?;
            Some(pair_at(page, start + at))
        })
}

/// Bytes, or pairs of them, that in Windows have no letter.
pub fn has_no_letter(page: u32, code: u16) -> bool {
    matches!(
        (page, code),
        (950, 0xA3C0..=0xA3E0) | (10000, 0xF0) | (28597, 0xA4 | 0xA5 | 0xAA) | (28598, 0xFD | 0xFE)
    )
}

/// The letter that the first byte without one becomes. Those of the others follow it.
pub fn first_without_letter(page: u32) -> Option<u16> {
    Some(match page {
        874 => 0xF8C1,
        932 => 0xF8F0,
        936 => 0xF8F5,
        949 => 0xF8F7,
        950 => 0xF8F8,
        1253 => 0xF8F9,
        1255 => 0xF88D,
        1257 => 0xF8FC,
        10000 => 0xF8FF,
        28593 => 0xF7F5,
        28596 => 0xF7C8,
        28597 => 0xF7C2,
        28598 => 0xF79C,
        _ => return None,
    })
}

/// Letters that the standard takes for others. In Windows they are only alike.
pub fn is_only_alike(page: u32, letter: char) -> bool {
    page == 932 && matches!(letter, '\u{A5}' | '\u{203E}' | '\u{2212}')
}
