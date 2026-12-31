//! Permissions and identifiers (`SID`) written as text, and `IsTextUnicode`.
//!
//! The permission language is in "Security Descriptor String Format", from Microsoft's
//! documentation. Everything is understood except the rules that refer to an object type (`OA`,
//! `OD`…) or that have conditions, which give `ERROR_NOT_SUPPORTED`. In mi-os the result is not
//! applied to anything, but programs prepare it all the same.

use crate::memory::{LocalAlloc, LocalFree};
use crate::security::{ConvertSidToStringSidW, IsValidSid};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::string::String;
use alloc::vec::Vec;

const UNKNOWN_REVISION: u32 = 1305;
const INVALID_ACL: u32 = 1336;
const INVALID_SID: u32 = 1337;
const INVALID_DATATYPE: u32 = 1804;

type Result<T> = core::result::Result<T, u32>;

/// Leaves a copy in a block that is freed with `LocalFree`.
unsafe fn give(data: &[u8], target: *mut *mut u8) -> Bool {
    let block = LocalAlloc(0, data.len());
    if block.is_null() {
        return FALSE;
    }
    unsafe {
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        *target = block;
    }
    TRUE
}

// --- Identificadores ---

/// Those with a two-letter name: the authority and the numbers. Those of a domain are not here,
/// because there is none; in Windows they are not valid without one either.
const ALIASES: [(&str, u8, &[u32]); 52] = [
    ("AA", 5, &[32, 579]),
    ("AC", 15, &[2, 1]),
    ("AN", 5, &[7]),
    ("AO", 5, &[32, 548]),
    ("AS", 18, &[1]),
    ("AU", 5, &[11]),
    ("BA", 5, &[32, 544]),
    ("BG", 5, &[32, 546]),
    ("BO", 5, &[32, 551]),
    ("BU", 5, &[32, 545]),
    ("CD", 5, &[32, 574]),
    ("CG", 3, &[1]),
    ("CO", 3, &[0]),
    ("CY", 5, &[32, 569]),
    ("ED", 5, &[9]),
    ("ER", 5, &[32, 573]),
    ("ES", 5, &[32, 576]),
    ("HA", 5, &[32, 578]),
    ("HI", 16, &[12288]),
    ("HO", 5, &[32, 584]),
    ("IS", 5, &[32, 568]),
    ("IU", 5, &[4]),
    ("LA", 5, &[21, 0, 0, 0, 500]),
    ("LG", 5, &[21, 0, 0, 0, 501]),
    ("LS", 5, &[19]),
    ("LU", 5, &[32, 559]),
    ("LW", 16, &[4096]),
    ("ME", 16, &[8192]),
    ("MP", 16, &[8448]),
    ("MS", 5, &[32, 577]),
    ("MU", 5, &[32, 558]),
    ("NO", 5, &[32, 556]),
    ("NS", 5, &[20]),
    ("NU", 5, &[2]),
    ("OW", 3, &[4]),
    ("PO", 5, &[32, 550]),
    ("PS", 5, &[10]),
    ("PU", 5, &[32, 547]),
    ("RA", 5, &[32, 575]),
    ("RC", 5, &[12]),
    ("RD", 5, &[32, 555]),
    ("RE", 5, &[32, 552]),
    ("RM", 5, &[32, 580]),
    ("RU", 5, &[32, 554]),
    ("SI", 16, &[16384]),
    ("SO", 5, &[32, 549]),
    ("SS", 18, &[2]),
    ("SU", 5, &[6]),
    ("SY", 5, &[18]),
    ("UD", 5, &[84, 0, 0, 0, 0, 0]),
    ("WD", 1, &[0]),
    ("WR", 5, &[33]),
];

/// A number in decimal, in hexadecimal with `0x` or, if requested, in octal with a zero.
fn number(text: &str, octal: bool) -> Option<u64> {
    let (digits, radix) = match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(digits) => (digits, 16),
        None if octal && text.len() > 1 && text.starts_with('0') => (text, 8),
        None => (text, 10),
    };
    // `from_str_radix` would accept a sign.
    let valid = !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
    valid.then(|| u64::from_str_radix(digits, radix).unwrap_or(u64::MAX))
}

fn build_sid(authority: u64, numbers: &[u32]) -> Vec<u8> {
    let mut sid = alloc::vec![1, numbers.len() as u8];
    sid.extend(&authority.to_be_bytes()[2..]);
    sid.extend(numbers.iter().flat_map(|number| number.to_le_bytes()));
    sid
}

fn parse_sid(text: &str) -> Result<Vec<u8>> {
    const MAX_NUMBERS: usize = 15;
    let mut aliases = ALIASES.iter();
    if let Some((_, authority, numbers)) =
        aliases.find(|(alias, ..)| alias.eq_ignore_ascii_case(text))
    {
        return Ok(build_sid(*authority as u64, numbers));
    }
    let mut parts = text.split('-');
    let start = (parts.next(), parts.next());
    if !matches!(start, (Some("S" | "s"), Some("1"))) {
        return Err(INVALID_SID);
    }
    let authority = parts.next().and_then(|part| number(part, false));
    let authority = authority.filter(|&a| a < 1 << 48).ok_or(INVALID_SID)?;
    let numbers: Option<Vec<u32>> = parts
        .map(|part| Some(number(part, false)?.min(u32::MAX as u64) as u32))
        .collect();
    match numbers {
        Some(numbers) if (1..=MAX_NUMBERS).contains(&numbers.len()) => {
            Ok(build_sid(authority, &numbers))
        }
        _ => Err(INVALID_SID),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSidToSidW(
    text: *const u16,
    target: *mut *mut u8,
) -> Bool {
    if text.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    match parse_sid(&String::from_utf16_lossy(unsafe { wide(text) })) {
        Ok(sid) => unsafe { give(&sid, target) },
        Err(code) => fail(code),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSidToStringSidA(sid: *const u8, target: *mut *mut u8) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if unsafe { IsValidSid(sid) } == FALSE {
        return fail(INVALID_SID);
    }
    let mut text = core::ptr::null_mut();
    unsafe {
        if ConvertSidToStringSidW(sid, &mut text) == FALSE {
            return FALSE;
        }
        let mut narrow = String::from_utf16_lossy(wide(text)).into_bytes();
        LocalFree(text.cast());
        narrow.push(0);
        give(&narrow, target)
    }
}

// --- Permisos ---

/// The permissions that can be named with two letters.
const RIGHTS: [(&str, u32); 29] = [
    ("GA", 0x1000_0000),
    ("GX", 0x2000_0000),
    ("GW", 0x4000_0000),
    ("GR", 0x8000_0000),
    ("RC", 0x2_0000),
    ("SD", 0x1_0000),
    ("WD", 0x4_0000),
    ("WO", 0x8_0000),
    ("CC", 1),
    ("DC", 2),
    ("LC", 4),
    ("SW", 8),
    ("RP", 0x10),
    ("WP", 0x20),
    ("DT", 0x40),
    ("LO", 0x80),
    ("CR", 0x100),
    ("FA", 0x1F_01FF),
    ("FR", 0x12_0089),
    ("FW", 0x12_0116),
    ("FX", 0x12_00A0),
    ("KA", 0xF_003F),
    ("KR", 0x2_0019),
    ("KW", 0x2_0006),
    ("KX", 0x2_0019),
    // Those of the integrity labels.
    ("NW", 1),
    ("NR", 2),
    ("NX", 4),
    ("AS", 0x100),
];

const RULE_FLAGS: [(&str, u32); 7] = [
    ("OI", 1),
    ("CI", 2),
    ("NP", 4),
    ("IO", 8),
    ("ID", 0x10),
    ("SA", 0x40),
    ("FA", 0x80),
];

/// Adds up the values of a list of two-letter names without separators.
fn combine(text: &str, names: &[(&str, u32)]) -> Option<u32> {
    let letters = text.as_bytes().chunks(2);
    letters
        .map(|pair| {
            let mut names = names.iter();
            let found = names.find(|(name, _)| name.as_bytes() == pair)?;
            Some(found.1)
        })
        .try_fold(0, |all, value| Some(all | value?))
}

/// A rule, without its parentheses: `tipo;opciones;permisos;objeto;objeto;a quién`.
fn parse_rule(text: &str) -> Result<Vec<u8>> {
    let fields: Vec<&str> = text.split(';').collect();
    let [kind, flags, rights, object, inherited, who] = fields[..] else {
        return Err(if fields.len() > 6 {
            error::NOT_SUPPORTED
        } else {
            error::INVALID_PARAMETER
        });
    };
    let kind = match kind {
        "A" => 0,
        "D" => 1,
        "AU" => 2,
        "ML" => 0x11,
        "OA" | "OD" | "OU" | "XA" | "XD" | "XU" | "ZA" | "RA" | "SP" | "TL" | "FL" => {
            return Err(error::NOT_SUPPORTED);
        }
        _ => return Err(INVALID_DATATYPE),
    };
    if !object.is_empty() || !inherited.is_empty() {
        return Err(error::NOT_SUPPORTED);
    }
    let flags = combine(flags, &RULE_FLAGS).ok_or(INVALID_ACL)?;
    let rights = match number(rights, true) {
        Some(number) => number as u32,
        None => combine(rights, &RIGHTS).ok_or(INVALID_ACL)?,
    };
    let who = parse_sid(who)?;
    let mut rule = alloc::vec![kind, flags as u8];
    rule.extend((8 + who.len() as u16).to_le_bytes());
    rule.extend(rights.to_le_bytes());
    rule.extend(who);
    Ok(rule)
}

/// A list of rules and its options, as they end up in the control field. No list means that
/// everything is allowed.
struct List {
    control: u16,
    data: Option<Vec<u8>>,
}

fn parse_list(text: &str) -> Result<List> {
    const REVISION: u16 = 2;
    const HEADER: usize = 8;
    const PROTECTED: u16 = 0x1000;
    const AUTO_INHERITED: u16 = 0x400;
    const INHERIT_REQUESTED: u16 = 0x100;
    let start = text.find('(').unwrap_or(text.len());
    let (flags, mut rest) = text.split_at(start);
    let mut flags = flags.trim();
    let mut control = 0;
    if flags == "NO_ACCESS_CONTROL" {
        return Ok(List {
            control,
            data: None,
        });
    }
    while !flags.is_empty() {
        let options = [
            ("P", PROTECTED),
            ("AI", AUTO_INHERITED),
            ("AR", INHERIT_REQUESTED),
        ];
        let mut options = options.into_iter();
        let found = options.find_map(|(name, bit)| Some((flags.strip_prefix(name)?, bit)));
        let (after, bit) = found.ok_or(error::INVALID_PARAMETER)?;
        (flags, control) = (after, control | bit);
    }
    let (mut rules, mut count) = (Vec::new(), 0_u16);
    while !rest.trim_start().is_empty() {
        let rule = rest.trim_start().strip_prefix('(');
        let (rule, after) = rule.and_then(|r| r.split_once(')')).ok_or(INVALID_ACL)?;
        rules.extend(parse_rule(rule)?);
        (rest, count) = (after, count + 1);
    }
    let size = u16::try_from(HEADER + rules.len()).map_err(|_| INVALID_ACL)?;
    let header = [REVISION, size, count, 0];
    let mut data: Vec<u8> = header.iter().flat_map(|n| n.to_le_bytes()).collect();
    data.extend(rules);
    Ok(List {
        control,
        data: Some(data),
    })
}

fn parse_descriptor(text: &str) -> Result<Vec<u8>> {
    const HEADER: usize = 20;
    const SELF_RELATIVE: u16 = 0x8000;
    const LIST_PRESENT: u16 = 4;
    // The options of the audit list go one bit higher.
    const AUDIT_PRESENT: u16 = 0x10;
    let (mut owner, mut group, mut list, mut audit) = (None, None, None, None);
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let (part, value) = rest.split_once(':').ok_or(error::INVALID_PARAMETER)?;
        // Reaches up to the letter that precedes the next colon.
        let end = value
            .find(':')
            .map_or(value.len(), |at| at.saturating_sub(1));
        let (value, after) = value
            .split_at_checked(end)
            .ok_or(error::INVALID_PARAMETER)?;
        let is_new = match part {
            "O" => owner.replace(parse_sid(value.trim())?).is_none(),
            "G" => group.replace(parse_sid(value.trim())?).is_none(),
            "D" => list.replace(parse_list(value)?).is_none(),
            "S" => audit.replace(parse_list(value)?).is_none(),
            _ => false,
        };
        if !is_new {
            return Err(error::INVALID_PARAMETER);
        }
        rest = after;
    }
    let mut control = SELF_RELATIVE;
    if let Some(list) = &list {
        control |= LIST_PRESENT | list.control;
    }
    if let Some(audit) = &audit {
        control |= AUDIT_PRESENT | audit.control << 1;
    }
    let mut body = Vec::new();
    let mut place = |data: Option<Vec<u8>>| {
        data.map_or(0, |data| {
            let at = HEADER + body.len();
            body.extend(data);
            at as u32
        })
    };
    let audit = place(audit.and_then(|audit| audit.data));
    let list = place(list.and_then(|list| list.data));
    let (owner, group) = (place(owner), place(group));
    let mut data = alloc::vec![1, 0];
    data.extend(control.to_le_bytes());
    for position in [owner, group, audit, list] {
        data.extend(position.to_le_bytes());
    }
    data.extend(body);
    Ok(data)
}

/// A descriptor with only the parts that are asked for, as the functions that query it do.
///
/// # Safety
/// `target` has `size` bytes, and `needed` can be written, if it is not null.
pub unsafe fn give_text(
    text: &str,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const LABEL: u32 = 0x10;
    let parts = text;
    let wanted = |part: &str| match part.as_bytes() {
        [b'O', ..] => wanted & 1 != 0,
        [b'G', ..] => wanted & 2 != 0,
        [b'D', ..] => wanted & 4 != 0,
        _ => wanted & LABEL != 0,
    };
    // Each part starts with the letter that goes before a colon.
    let mut starts: Vec<usize> = parts.match_indices(':').map(|(at, _)| at - 1).collect();
    starts.push(parts.len());
    let chosen = starts.windows(2).map(|ends| &parts[ends[0]..ends[1]]);
    let chosen: String = chosen.filter(|part| wanted(part)).collect();
    let data = match parse_descriptor(&chosen) {
        Ok(data) => data,
        Err(code) => return fail(code),
    };
    unsafe {
        if !needed.is_null() {
            *needed = data.len() as u32;
        }
        if target.is_null() || (size as usize) < data.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
    text: *const u16,
    revision: u32,
    target: *mut *mut u8,
    size: *mut u32,
) -> Bool {
    if text.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    if revision != 1 {
        return fail(UNKNOWN_REVISION);
    }
    match parse_descriptor(&String::from_utf16_lossy(unsafe { wide(text) })) {
        Ok(data) => unsafe {
            if !size.is_null() {
                *size = data.len() as u32;
            }
            give(&data, target)
        },
        Err(code) => fail(code),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertStringSecurityDescriptorToSecurityDescriptorA(
    text: *const u8,
    revision: u32,
    target: *mut *mut u8,
    size: *mut u32,
) -> Bool {
    unsafe {
        let text = to_wide(text);
        let text = pointer(&text);
        ConvertStringSecurityDescriptorToSecurityDescriptorW(text, revision, target, size)
    }
}

// --- The other way round: from data to text ---

/// With its two-letter name, if it has one.
pub fn show_sid(sid: &[u8]) -> String {
    let own = |(_, authority, numbers): &&(&str, u8, &[u32])| {
        build_sid(*authority as u64, numbers) == sid
    };
    if let Some((alias, ..)) = ALIASES.iter().find(own) {
        return (*alias).into();
    }
    let authority = sid[2..8]
        .iter()
        .fold(0u64, |all, &byte| all << 8 | byte as u64);
    let mut text = match u32::try_from(authority) {
        Ok(authority) => alloc::format!("S-{}-{authority}", sid[0]),
        Err(_) => alloc::format!("S-{}-0x{authority:X}", sid[0]),
    };
    for number in sid[8..].as_chunks::<4>().0 {
        text += &alloc::format!("-{}", u32::from_le_bytes(*number));
    }
    text
}

/// The options of a list, which are in the control field.
pub fn show_options(control: u16) -> String {
    let options = [("P", 0x1000), ("AR", 0x100), ("AI", 0x400)];
    let options = options.iter().filter(|(_, bit)| control & bit != 0);
    options.map(|(name, _)| *name).collect()
}

/// The names that add up to exactly a value.
fn split(value: u32, names: &[(&str, u32)]) -> Option<String> {
    let used = names.iter().filter(|(_, bit)| value & bit != 0);
    let all = used.clone().fold(0, |all, (_, bit)| all | bit);
    (all == value).then(|| used.map(|(name, _)| *name).collect())
}

/// A rule, with its parentheses.
pub fn show_rule(rule: &[u8]) -> Result<String> {
    /// Those that are a single permission, those that are several and those of the labels.
    const SINGLE: usize = 17;
    const SEVERAL: usize = 25;
    const LABEL: u8 = 0x11;
    let kind = match rule[0] {
        0 => "A",
        1 => "D",
        2 => "AU",
        LABEL => "ML",
        _ => return Err(error::NOT_SUPPORTED),
    };
    let flags = split(rule[1] as u32, &RULE_FLAGS).ok_or(INVALID_ACL)?;
    let rights = u32::from_le_bytes([rule[4], rule[5], rule[6], rule[7]]);
    let name = if rule[0] == LABEL {
        split(rights, &RIGHTS[SEVERAL..])
    } else {
        let mut whole = RIGHTS[SINGLE..SEVERAL].iter();
        let whole = whole.find(|(_, value)| *value == rights);
        let single = || split(rights, &RIGHTS[..SINGLE]);
        whole.map(|(name, _)| (*name).into()).or_else(single)
    };
    let name = name.filter(|name| !name.is_empty());
    let rights = name.unwrap_or_else(|| alloc::format!("0x{rights:x}"));
    let who = show_sid(&rule[8..]);
    Ok(alloc::format!("({kind};{flags};{rights};;;{who})"))
}

// --- Is it UTF-16? ---

const ASCII: u32 = 1;
const STATISTICS: u32 = 2;
const CONTROLS: u32 = 4;
const SIGNATURE: u32 = 8;
const REVERSE_SIGNATURE: u32 = 0x80;
const ILLEGAL: u32 = 0x100;
const ODD_LENGTH: u32 = 0x200;
const NULL_BYTES: u32 = 0x1000;
/// What indicates that it is not, or that it is byte-swapped.
const AGAINST: u32 = 0x0FF0;

/// What can be seen in some characters.
fn examine(units: &[u16]) -> u32 {
    let mut found = 0;
    if units.iter().all(|&unit| (1..0x80).contains(&unit)) {
        found |= ASCII;
    }
    if units
        .iter()
        .any(|unit| [9, 10, 13, 0x20, 0x3000].contains(unit))
    {
        found |= CONTROLS;
    }
    // In a text, the high byte changes much less than the low one.
    let change = |shift: u32| -> u32 {
        let bytes = units.iter().map(|unit| (unit >> shift) as u8);
        let pairs = bytes.clone().zip(bytes.skip(1));
        pairs.map(|(a, b)| a.abs_diff(b) as u32).sum()
    };
    if change(8) * 3 < change(0) {
        found |= STATISTICS;
    }
    found
}

/// Guesses whether some bytes are UTF-16 text. It is a guess in Windows too, with known failures.
/// `wanted` comes in with the tests that are wanted and goes out with those that it passes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsTextUnicode(data: *const u8, size: i32, wanted: *mut u32) -> Bool {
    /// The beginning is enough.
    const LIMIT: usize = 512;
    let size = if data.is_null() {
        0
    } else {
        size.max(0) as usize
    };
    let bytes = if size == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(data, size.min(LIMIT)) }
    };
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    let mut found = match units.first() {
        Some(0xFEFF) => SIGNATURE,
        Some(0xFFFE) => REVERSE_SIGNATURE,
        _ => 0,
    };
    if units.len() > 1 {
        found |= match examine(&units) {
            0 => {
                let swapped: Vec<u16> = units.iter().map(|unit| unit.swap_bytes()).collect();
                examine(&swapped) << 4
            }
            seen => seen,
        };
    }
    // The last one is a line ending of a text with one byte per character.
    if units
        .iter()
        .any(|unit| [0xFFFF, 0xFFFE, 0x0A0D].contains(unit))
    {
        found |= ILLEGAL;
    }
    if !size.is_multiple_of(2) {
        found |= ODD_LENGTH;
    }
    if bytes.contains(&0) {
        found |= NULL_BYTES;
    }
    if !wanted.is_null() {
        unsafe {
            found &= *wanted;
            *wanted = found;
        }
    }
    (found & AGAINST == 0 && found & (ASCII | STATISTICS | SIGNATURE | CONTROLS) != 0) as Bool
}
