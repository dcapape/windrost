//! UTF-7: mail that only lets ASCII through. The letters that do not fit in it go in base 64,
//! between `+` and `-`.

pub const PAGE: u32 = 65000;
/// What one letter can take: `+AAAA-`.
pub const MOST: u32 = 5;
/// What cannot be understood.
const LOST: u16 = 0xFFFD;

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn digit(byte: u8) -> Option<u32> {
    let at = DIGITS.iter().position(|&digit| digit == byte);
    at.map(|at| at as u32)
}

/// Those that Windows writes as they are.
fn goes_plain(unit: u16) -> bool {
    let Ok(byte) = u8::try_from(unit) else {
        return false;
    };
    byte.is_ascii_alphanumeric() || b"\0\t\n\r '(),-./:?".contains(&byte)
}

pub fn encode(units: impl IntoIterator<Item = u16>, mut put: impl FnMut(u8)) {
    let mut units = units.into_iter().peekable();
    while let Some(unit) = units.next() {
        if goes_plain(unit) {
            put(unit as u8);
            continue;
        }
        put(b'+');
        if unit == b'+' as u16 {
            put(b'-');
            continue;
        }
        let (mut bits, mut count) = (0_u32, 0);
        let mut next = Some(unit);
        while let Some(unit) = next {
            bits = bits << 16 | unit as u32;
            count += 16;
            while count >= 6 {
                count -= 6;
                put(DIGITS[(bits >> count) as usize & 63]);
            }
            bits &= 63;
            next = units.next_if(|&unit| !goes_plain(unit));
        }
        if count > 0 {
            put(DIGITS[(bits << (6 - count)) as usize & 63]);
        }
        put(b'-');
    }
}

#[derive(Clone, Copy, Default)]
enum Place {
    #[default]
    Plain,
    /// Right after a `+`.
    Start,
    Digits {
        bits: u32,
        count: u32,
    },
}

/// Goes byte by byte, and remembers where it was: what follows can arrive later.
#[derive(Clone, Copy, Default)]
pub struct Decoder(Place);

impl Decoder {
    pub const NEW: Self = Self(Place::Plain);

    /// Says whether the byte could be there. Each one gives at most one unit.
    pub fn push(&mut self, byte: u8, mut put: impl FnMut(u16)) -> bool {
        let (bits, count) = match self.0 {
            Place::Plain => return self.plain(byte, put),
            Place::Start if byte == b'-' => {
                self.0 = Place::Plain;
                put(b'+' as u16);
                return true;
            }
            Place::Start => (0, 0),
            Place::Digits { bits, count } => (bits, count),
        };
        let Some(digit) = digit(byte) else {
            // It ends with a dash, or with anything that is not a digit, which is then a letter.
            self.0 = Place::Plain;
            return byte == b'-' || self.plain(byte, put);
        };
        let (mut bits, mut count) = (bits << 6 | digit, count + 6);
        if count >= 16 {
            count -= 16;
            put((bits >> count) as u16);
            bits &= (1 << count) - 1;
        }
        self.0 = Place::Digits { bits, count };
        true
    }

    fn plain(&mut self, byte: u8, mut put: impl FnMut(u16)) -> bool {
        match byte {
            b'+' => self.0 = Place::Start,
            _ if byte.is_ascii() => put(byte as u16),
            _ => put(LOST),
        }
        byte.is_ascii()
    }
}
