//! The table with which NTFS compares names. Each volume carries its own.

use alloc::vec::Vec;

pub const UNITS: usize = 1 << 16;

/// Letters that Windows leaves as they are or takes somewhere else: first, last, one of every how many,
/// and what is added to them.
const DIFFERENT: [(u16, u16, u8, u16); 57] = [
    (0x00B5, 0x00B5, 1, 0),
    (0x0131, 0x0131, 1, 0),
    (0x017F, 0x017F, 1, 0),
    (0x019B, 0x019B, 1, 0),
    (0x01C5, 0x01C5, 1, 0),
    (0x01C8, 0x01C8, 1, 0),
    (0x01CB, 0x01CB, 1, 0),
    (0x01F2, 0x01F2, 1, 0),
    (0x023F, 0x0240, 1, 0),
    (0x0252, 0x0252, 1, 0),
    (0x025C, 0x025C, 1, 0),
    (0x0261, 0x0261, 1, 0),
    (0x0264, 0x0266, 1, 0),
    (0x026A, 0x026C, 2, 0),
    (0x0277, 0x0277, 1, 0),
    (0x027C, 0x027C, 1, 0),
    (0x0282, 0x0282, 1, 0),
    (0x0287, 0x0287, 1, 0),
    (0x029D, 0x029E, 1, 0),
    (0x0345, 0x0345, 1, 0),
    (0x03C2, 0x03C2, 1, 0),
    (0x03D0, 0x03D1, 1, 0),
    (0x03D5, 0x03D6, 1, 0),
    (0x03F0, 0x03F1, 1, 0),
    (0x03F3, 0x03F5, 2, 0),
    (0x0525, 0x052F, 2, 0),
    (0x10D0, 0x10FA, 1, 0),
    (0x10FD, 0x10FF, 1, 0),
    (0x13F8, 0x13FD, 1, 0),
    (0x1C80, 0x1C88, 1, 0),
    (0x1C8A, 0x1C8A, 1, 0),
    (0x1D8E, 0x1D8E, 1, 0),
    (0x1E9B, 0x1E9B, 1, 0),
    (0x1F80, 0x1F87, 1, 8),
    (0x1F90, 0x1F97, 1, 8),
    (0x1FA0, 0x1FA7, 1, 8),
    (0x1FB3, 0x1FB3, 1, 9),
    (0x1FBE, 0x1FBE, 1, 0),
    (0x1FC3, 0x1FC3, 1, 9),
    (0x1FF3, 0x1FF3, 1, 9),
    (0x2C5F, 0x2C5F, 1, 0),
    (0x2CEC, 0x2CEE, 2, 0),
    (0x2CF3, 0x2CF3, 1, 0),
    (0x2D27, 0x2D27, 1, 0),
    (0x2D2D, 0x2D2D, 1, 0),
    (0xA661, 0xA661, 1, 0),
    (0xA699, 0xA69B, 2, 0),
    (0xA791, 0xA793, 2, 0),
    (0xA794, 0xA794, 1, 0),
    (0xA797, 0xA7A9, 2, 0),
    (0xA7B5, 0xA7C3, 2, 0),
    (0xA7C8, 0xA7CA, 2, 0),
    (0xA7CD, 0xA7DB, 2, 0),
    (0xA7F6, 0xA7F6, 1, 0),
    (0xAB4B, 0xAB4C, 1, 0),
    (0xAB53, 0xAB53, 1, 0),
    (0xAB70, 0xABBF, 1, 0),
];

/// The one of Windows, from Vista on.
pub fn table() -> Vec<u16> {
    let upper = |unit: u16| {
        let mut upper = char::from_u32(unit as u32)?.to_uppercase();
        match (upper.next(), upper.next()) {
            (Some(one), None) => u16::try_from(one as u32).ok(),
            _ => None,
        }
    };
    let mut table: Vec<u16> = (0..=u16::MAX)
        .map(|unit| upper(unit).unwrap_or(unit))
        .collect();
    for (first, last, step, added) in DIFFERENT {
        for unit in (first..=last).step_by(step as usize) {
            table[unit as usize] = unit + added;
        }
    }
    table
}
