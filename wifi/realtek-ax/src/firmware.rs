//! The file of the program. It has several, for different versions of the chip and different uses, and
//! after them the lists of registers and of powers that this model needs.

use crate::fuse::Lock;
use alloc::vec::Vec;

/// One of the pieces of a program.
#[derive(Clone, Copy)]
struct Section<'a> {
    kind: u32,
    data: &'a [u8],
    /// What goes over its end: the signature that this chip asks for.
    signature: Option<&'a [u8]>,
    /// What is said of its length, when it is not the real one.
    length: Option<usize>,
}

/// What each of the small computers of the chip needs.
pub(crate) struct Code {
    /// What is sent before everything else.
    pub header: Vec<u8>,
    pub sections: Vec<Vec<u8>>,
    /// The greatest piece in which it is sent.
    pub piece: usize,
    /// How its two memories are shared.
    share: u32,
}

pub(crate) struct Program<'a> {
    pub code: Code,
    /// In those of wifi 7, the one of the part that speaks by radio.
    pub radio: Option<Code>,
    /// Its four numbers, the first one above.
    pub version: u32,
    /// How its two memories are shared.
    pub share: u32,
    /// The rest of the file.
    pub elements: Vec<Element<'a>>,
}

/// One of the lists that go after the programs.
#[derive(Clone, Copy)]
pub(crate) struct Element<'a> {
    pub kind: u32,
    /// Those that are only for some of the chips say which.
    pub only_for: u16,
    /// Eight bytes whose meaning depends on the kind.
    pub about: &'a [u8],
    pub body: &'a [u8],
}

/// What the sum of something takes up, when it goes after it.
const SUM: usize = 8;

/// The usual piece, and the greatest one for which there is room.
pub(crate) const PIECE: usize = 2020;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn half(bytes: &[u8], at: usize) -> Option<usize> {
    let two = *bytes.get(at..)?.first_chunk()?;
    Some(u16::from_le_bytes(two).into())
}

/// The program for that version of the chip, or `None` if the file is not as it should be.
///
/// `has_newer` is of the models that prefer the other kind of program if there is one, and `is_seven`
/// of those of wifi 7, whose programs begin in another way.
pub(crate) fn read<'a>(
    file: &'a [u8],
    cut: u8,
    has_newer: bool,
    lock: Option<Lock>,
    shortens: bool,
    is_seven: bool,
) -> Option<Program<'a>> {
    const USUAL: u8 = 1;
    const NEWER: u8 = 5;
    let start = file.first_chunk::<HEADER>()?;
    const HEADER: usize = 16;
    const EACH: usize = 16;
    const SEVERAL: u8 = 0xFF;
    if start[0] != SEVERAL || start[1] == 0 {
        return None;
    }
    let list = file.get(HEADER..HEADER + usize::from(start[1]) * EACH)?;
    let list = list.as_chunks::<EACH>().0;
    let place = |one: &[u8; EACH]| {
        let at = word(one, 4)? as usize;
        let size = word(one, 8)? as usize;
        file.get(at..at.checked_add(size)?)
    };
    let choose = |kind: u8| {
        let mut best: Option<&[u8; EACH]> = None;
        for one in list {
            let is_for_factory = one[2] != 0;
            let is_for_it = one[1] == kind && one[0] <= cut && !is_for_factory;
            if is_for_it && best.is_none_or(|best| best[0] < one[0]) {
                best = Some(one);
            }
        }
        best
    };
    let newer = if has_newer { choose(NEWER) } else { None };
    let code = place(newer.or_else(|| choose(USUAL))?)?;

    let last = list.last()?;
    let end = (word(last, 4)? as usize).checked_add(word(last, 8)? as usize)?;
    let elements = read_elements(file, end)?;
    let (code, version) = (
        read_program(code, lock, shortens, is_seven)?,
        word(code, 4)?.swap_bytes(),
    );
    // There is one for each version of the chip, the newest one first.
    const RADIO: u32 = 0;
    let radio = elements
        .iter()
        .find(|one| is_seven && one.kind == RADIO && one.about[0] <= cut);
    let radio = match radio {
        Some(one) => Some(read_program(one.body, lock, false, true)?),
        None if is_seven => return None,
        None => None,
    };
    Some(Program {
        share: code.share,
        code,
        radio,
        version,
        elements,
    })
}

fn read_elements(file: &[u8], end: usize) -> Option<Vec<Element<'_>>> {
    const ALIGNED: usize = 16;
    const HEADER: usize = 32;
    const ABOUT: usize = 24;
    let mut elements = Vec::new();
    let mut at = end.checked_next_multiple_of(ALIGNED)?;
    while let Some(header) = file.get(at..).and_then(|rest| rest.first_chunk::<HEADER>()) {
        let size = word(header, 4)? as usize;
        let start = at + HEADER;
        let next = start.checked_add(size)?;
        // Cut in the middle of one.
        let body = file.get(start..next)?;
        elements.push(Element {
            kind: word(header, 0)?,
            only_for: u16::from_le_bytes([header[12], header[13]]),
            about: file.get(at + ABOUT..start)?,
            body,
        });
        at = next.checked_next_multiple_of(ALIGNED)?;
    }
    Some(elements)
}

fn read_program(code: &[u8], lock: Option<Lock>, shortens: bool, is_seven: bool) -> Option<Code> {
    const START: usize = 32;
    const EACH: usize = 16;
    const MOST: usize = 10;
    const SECURITY: u32 = 9;
    const HAS_SUM: u32 = 1 << 28;
    const SIZE: u32 = 0xFF_FFFF;
    let start = code.first_chunk::<START>()?;
    let about = word(start, 12)?;
    let options = word(start, 28)?;
    // The second form of the header is of the chips of wifi 7.
    if about >> 24 != u32::from(is_seven) {
        return None;
    }
    let first = if is_seven { 48 } else { START };
    let has_sums = is_seven && start[27] & 1 != 0;
    let count = usize::from(start[25]);
    if !(1..=MOST).contains(&count) {
        return None;
    }
    let short = first + count * EACH;
    let list = code.get(first..short)?.as_chunks::<EACH>().0;
    const HAS_MORE: u32 = 1 << 16;
    let mut at = short;
    if options & HAS_MORE != 0 {
        at = match is_seven {
            true => half(start, 22)?,
            false => (about >> 16 & 0xFF) as usize,
        };
        let more = at.checked_sub(short)?;
        if word(code, short)? as usize != more {
            return None;
        }
    }

    let piece = match is_seven {
        true => (options & 0xFFFF) as usize,
        false => PIECE,
    };
    if !(1..=PIECE).contains(&piece) {
        return None;
    }

    let mut header = Vec::from(&code[..first]);
    let mut has_security = false;
    let mut sections = Vec::new();
    for one in list {
        let kind = word(one, 4)?;
        let mut size = (kind & SIZE) as usize;
        if kind & HAS_SUM != 0 {
            size += SUM;
        }
        let data = code.get(at..at.checked_add(size)?)?;
        let mut section = Section {
            kind: kind >> 24 & 0xF,
            data,
            signature: None,
            length: None,
        };
        at += size;
        if section.kind == SECURITY {
            let signatures = read_signatures(code.get(at..)?, data, word(one, 8)?, lock, has_sums)?;
            section.signature = signatures.own;
            at = at.checked_add(signatures.size)?;
            // What is after that, the start of this model does not want.
            const SHORT: usize = 960;
            section.length = (lock.is_some() && shortens && size >= SHORT).then_some(SHORT);
            // Of those with an index there may be several, and only one is for this chip.
            let is_extra = signatures.is_pool && (has_security || !signatures.is_for_it);
            if is_seven && is_extra {
                continue;
            }
            has_security = true;
        }
        header.extend_from_slice(one);
        sections.push(section);
    }
    if at != code.len() {
        return None;
    }

    header[25] = sections.len() as u8;
    header[28..30].copy_from_slice(&(piece as u16).to_le_bytes());
    for (number, section) in sections.iter().enumerate() {
        if let Some(length) = section.length {
            let place = first + number * EACH + 4;
            header[place..place + 3].copy_from_slice(&(length as u32).to_le_bytes()[..3]);
        }
    }
    let whole = |section: &Section| {
        let mut data = Vec::from(section.data);
        data.truncate(section.length.unwrap_or(data.len()));
        if let Some(signature) = section.signature
            && data.len() <= piece
            && let Some(place) = data.len().checked_sub(signature.len())
        {
            data[place..].copy_from_slice(signature);
        }
        data
    };
    let share = options >> 18 & 0xF;
    Some(Code {
        header,
        sections: sections.iter().map(whole).collect(),
        piece,
        share,
    })
}

struct Signatures<'a> {
    /// How much all of them take up.
    size: usize,
    own: Option<&'a [u8]>,
    is_pool: bool,
    /// Whether the section is for this chip.
    is_for_it: bool,
}

/// Those that go after the section of the security, of which a chip that asks for one wants its own.
fn read_signatures<'a>(
    rest: &'a [u8],
    section: &[u8],
    count: u32,
    lock: Option<Lock>,
    has_sums: bool,
) -> Option<Signatures<'a>> {
    const EACH: usize = 512;
    let sum = if has_sums { SUM } else { 0 };
    const IS_POOL: u32 = 0xFF;
    if count & IS_POOL == IS_POOL {
        return read_pool(rest, section, lock, sum);
    }
    let count = usize::try_from(count).ok()?;
    let size = count.checked_mul(EACH + sum)?;
    let own = match lock {
        // As the guide: without signatures it does not start, and it is better to say it already.
        Some(lock) if lock.place >= count => return None,
        Some(lock) => rest.get(lock.place * EACH..(lock.place + 1) * EACH),
        None => None,
    };
    rest.get(..size)?;
    Some(Signatures {
        size,
        own,
        is_pool: false,
        is_for_it: true,
    })
}

/// Those with an index, where each bit says whether there is a signature for a kind of maker.
fn read_pool<'a>(
    rest: &'a [u8],
    section: &[u8],
    lock: Option<Lock>,
    sum: usize,
) -> Option<Signatures<'a>> {
    const NAME: &[u8] = b"MSSKPOOL";
    const HEADER: usize = 32;
    const USUAL: usize = 8;
    let header = rest.first_chunk::<HEADER>()?;
    // Only one way of writing the index is known.
    if !header.starts_with(NAME) || header[20] != 0 {
        return None;
    }
    let keys_at = word(header, 12)? as usize;
    let has_usual = header[16] != 0;
    let kinds = usize::from(header[21]);
    let count = half(header, 22)?;
    let makers = half(header, 24)?;
    let keys = half(header, 26)?;
    let mut index_size = keys.checked_mul(makers)?.checked_mul(kinds)? >> 3;
    if has_usual {
        index_size += USUAL;
    }
    if index_size + HEADER != keys_at {
        return None;
    }
    let index = rest.get(HEADER..keys_at)?;
    const LENGTH: usize = 60;
    let each = match half(section, LENGTH)? >> 2 {
        0 => 512,
        each => each,
    } + sum;
    let size = keys_at.checked_add(count.checked_mul(each)?)?;
    let pool = rest.get(..size)?;

    let none = Signatures {
        size,
        own: None,
        is_pool: true,
        is_for_it: lock.is_none(),
    };
    // Some are for the chips with a certain seal, and the others for all.
    const SEAL: usize = 58;
    let Some(lock) = lock else {
        return Some(none);
    };
    let is_sealed = |seal| ![0, lock.seal].contains(&seal);
    let Some(maker) = lock
        .maker
        .filter(|_| !word(section, SEAL).is_none_or(is_sealed))
    else {
        return Some(none);
    };
    let mut bit = maker.number * keys + maker.key;
    match maker.kind {
        Some(kind) => {
            bit += kind * keys * makers;
            if has_usual {
                bit += USUAL * 8;
            }
        }
        None if !has_usual => return Some(none),
        None => {}
    }
    let own = index.get(bit / 8).and_then(|&byte| {
        let has_it = byte & 1 << (bit % 8) != 0;
        let below = (byte & ((1 << (bit % 8)) - 1)).count_ones();
        let before: u32 = index[..bit / 8].iter().map(|byte| byte.count_ones()).sum();
        let at = keys_at + (before + below) as usize * each;
        pool.get(at..at + each).filter(|_| has_it)
    });
    Some(Signatures {
        own,
        is_for_it: own.is_some(),
        ..none
    })
}
