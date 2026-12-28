//! The Spanish keyboard layout. It is used by the kernel, which provides the characters of what is
//! typed, and by `user32`, which answers what each key would give.

/// A character that waits for the next letter.
pub const fn dead(c: char) -> char {
    // In the Unicode private use area, which no key uses.
    match char::from_u32(0xE000 + c as u32) {
        Some(c) => c,
        None => c,
    }
}

/// The key gives nothing this way.
pub const NONE: char = '\0';

/// Virtual key, and character alone, with Shift and with AltGr, for each code.
#[rustfmt::skip]
pub static LAYOUT: [(u8, u16, [char; 3]); 49] = [
    (0x29, 0xDC, ['º', 'ª', '\\']),
    (0x02, 0x31, ['1', '!', '|']),
    (0x03, 0x32, ['2', '"', '@']),
    (0x04, 0x33, ['3', '·', '#']),
    (0x05, 0x34, ['4', '$', dead('~')]),
    (0x06, 0x35, ['5', '%', '€']),
    (0x07, 0x36, ['6', '&', '¬']),
    (0x08, 0x37, ['7', '/', NONE]),
    (0x09, 0x38, ['8', '(', NONE]),
    (0x0A, 0x39, ['9', ')', NONE]),
    (0x0B, 0x30, ['0', '=', NONE]),
    (0x0C, 0xDB, ['\'', '?', NONE]),
    (0x0D, 0xDD, ['¡', '¿', NONE]),
    (0x10, 0x51, ['q', 'Q', NONE]),
    (0x11, 0x57, ['w', 'W', NONE]),
    (0x12, 0x45, ['e', 'E', '€']),
    (0x13, 0x52, ['r', 'R', NONE]),
    (0x14, 0x54, ['t', 'T', NONE]),
    (0x15, 0x59, ['y', 'Y', NONE]),
    (0x16, 0x55, ['u', 'U', NONE]),
    (0x17, 0x49, ['i', 'I', NONE]),
    (0x18, 0x4F, ['o', 'O', NONE]),
    (0x19, 0x50, ['p', 'P', NONE]),
    (0x1A, 0xBA, [dead('`'), dead('^'), '[']),
    (0x1B, 0xBB, ['+', '*', ']']),
    (0x1E, 0x41, ['a', 'A', NONE]),
    (0x1F, 0x53, ['s', 'S', NONE]),
    (0x20, 0x44, ['d', 'D', NONE]),
    (0x21, 0x46, ['f', 'F', NONE]),
    (0x22, 0x47, ['g', 'G', NONE]),
    (0x23, 0x48, ['h', 'H', NONE]),
    (0x24, 0x4A, ['j', 'J', NONE]),
    (0x25, 0x4B, ['k', 'K', NONE]),
    (0x26, 0x4C, ['l', 'L', NONE]),
    (0x27, 0xC0, ['ñ', 'Ñ', NONE]),
    (0x28, 0xDE, [dead('´'), dead('¨'), '{']),
    (0x2B, 0xBF, ['ç', 'Ç', '}']),
    (0x56, 0xE2, ['<', '>', NONE]),
    (0x2C, 0x5A, ['z', 'Z', NONE]),
    (0x2D, 0x58, ['x', 'X', NONE]),
    (0x2E, 0x43, ['c', 'C', NONE]),
    (0x2F, 0x56, ['v', 'V', NONE]),
    (0x30, 0x42, ['b', 'B', NONE]),
    (0x31, 0x4E, ['n', 'N', NONE]),
    (0x32, 0x4D, ['m', 'M', NONE]),
    (0x33, 0xBC, [',', ';', NONE]),
    (0x34, 0xBE, ['.', ':', NONE]),
    (0x35, 0xBD, ['-', '_', NONE]),
    (0x39, 0x20, [' ', ' ', ' ']),
];
