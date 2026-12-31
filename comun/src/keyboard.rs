//! Keyboard layouts: what each key is and what it types. The kernel uses them for what is typed, and
//! `user32` to answer what each key would give.
//!
//! A layout is a series of 16-bit words: a header, with where each table starts and how many rows it
//! has, and the tables. `cargo xtask` extracts them from the Windows where windrost is prepared, and
//! leaves them all in [`FILE`]. The Spanish one is also here: it is the one there is without that file.

/// Where they are installed: how many there are, a [`Listed`] for each one, and the layouts.
pub const FILE: &str = r"C:\Windows\System32\keyboards.dat";

/// One of those of the file, in 32-bit words.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Listed {
    /// Its number in Windows, such as `0x0000040A`.
    pub id: u32,
    /// Where it starts, from the start of the file, and how much it takes up, in bytes.
    pub start: u32,
    pub size: u32,
}

/// One of those that can be typed with.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Chosen {
    /// The number of its layout.
    pub id: u32,
    /// Its `HKL`: the language in the low half and the device in the high one. When asking for it,
    /// only the language counts, and with zero it is the usual one.
    pub handle: u32,
    /// Until powering off, because a program has asked for it.
    pub is_temporary: u32,
}

impl Chosen {
    pub fn language(&self) -> u16 {
        self.handle as u16
    }
}

/// How the keyboard behaves. The flags are those of Windows in `STICKYKEYS`, `TOGGLEKEYS` and
/// `FILTERKEYS`, and the times are in milliseconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyboardOptions {
    /// Until a held key starts to repeat: from 0, a quarter of a second, to 3, one second.
    pub delay: u32,
    /// From 0, twice per second, to 31, thirty times.
    pub speed: u32,
    /// Those that go with others can be pressed before them.
    pub sticky: u32,
    /// The locks sound.
    pub toggle: u32,
    /// Short or repeated presses are left out.
    pub filter: u32,
    /// What a key has to be held for.
    pub wait: u32,
    /// Until it repeats, and between one repetition and the next. With zero it does not repeat.
    pub repeat_delay: u32,
    pub repeat: u32,
    /// What has to go by before the same key counts again.
    pub bounce: u32,
}

/// How many numbers there are in `KeyboardOptions`.
pub const OPTIONS: usize = 9;

impl KeyboardOptions {
    pub const USUAL: Self = Self {
        delay: 1,
        speed: 31,
        sticky: flag::AVAILABLE | flag::LOCKS | flag::TOGETHER_OFF,
        toggle: flag::AVAILABLE,
        filter: flag::AVAILABLE,
        wait: 0,
        repeat_delay: 1000,
        repeat: 500,
        bounce: 0,
    };

    pub const fn numbers(&self) -> [u32; OPTIONS] {
        [
            self.delay,
            self.speed,
            self.sticky,
            self.toggle,
            self.filter,
            self.wait,
            self.repeat_delay,
            self.repeat,
            self.bounce,
        ]
    }

    pub const fn from_numbers(numbers: [u32; OPTIONS]) -> Self {
        let [
            delay,
            speed,
            sticky,
            toggle,
            filter,
            wait,
            repeat_delay,
            repeat,
            bounce,
        ] = numbers;
        Self {
            delay,
            speed,
            sticky,
            toggle,
            filter,
            wait,
            repeat_delay,
            repeat,
            bounce,
        }
    }

    pub fn is_valid(&self) -> bool {
        const LONGEST: u32 = 20_000;
        let times = [self.wait, self.repeat_delay, self.repeat, self.bounce];
        self.delay <= 3
            && self.speed <= 31
            && times.iter().all(|&ms| ms <= LONGEST)
            // As in Windows: waiting and forgetting the repeated ones do not go together.
            && (self.wait == 0 || self.bounce == 0)
    }
}

pub mod flag {
    pub const ON: u32 = 1;
    pub const AVAILABLE: u32 = 2;
    /// Twice in a row, it stays until the third.
    pub const LOCKS: u32 = 0x80;
    /// Pressing two at once turns it off.
    pub const TOGETHER_OFF: u32 = 0x100;
}

/// The next and the previous one, instead of an `HKL`.
pub const NEXT: u32 = 1;
pub const PREVIOUS: u32 = 0;

/// What it gives nothing with, and what a list is filled with.
pub const NOTHING: u16 = 0xF000;

/// Bits of the keys that go with others.
pub mod with {
    pub const SHIFT: u8 = 1;
    pub const CONTROL: u8 = 2;
    pub const ALT: u8 = 4;
}

/// What goes in a key together with its number, in the tables that give the key of a code.
pub mod mark {
    pub const EXTENDED: u16 = 0x100;
    /// On the numeric keypad: with its lock it is a number.
    pub const NUMERIC: u16 = 0x800;
}

pub mod header {
    pub const MAGIC: u16 = 0x4B31;
    /// How many words there are in total.
    pub const SIZE: usize = 1;
    /// The number of the layout, the low half first.
    pub const ID: usize = 2;
    /// How it is known to programs (`HKL`): the language it is used with, and its device.
    pub const LANGUAGE: usize = 4;
    pub const DEVICE: usize = 5;
    pub const FLAGS: usize = 6;
    /// How many characters each row of `KEYS` has, and how many each row of `SEVERAL`.
    pub const COLUMNS: usize = 7;
    pub const LONGEST: usize = 8;
    /// The first word and the number of rows of each table.
    pub const TABLES: usize = 9;
    pub const ALL: usize = TABLES + super::table::COUNT * 2;

    /// The Alt on the right is Control and Alt at once.
    pub const HAS_ALT_GR: u16 = 1;
    /// Shift releases the capitals lock, which its own key only sets.
    pub const SHIFT_UNLOCKS: u16 = 2;
}

pub mod table {
    /// The column of each combination of keys that go with others, or `NO_COLUMN`.
    pub const COMBINATIONS: usize = 0;
    /// `(key, bit)`
    pub const HELD: usize = 1;
    /// The key of each code, from zero.
    pub const CODES: usize = 2;
    /// `(code, key)`, for those that come after an `E0`.
    pub const EXTENDED: usize = 3;
    /// `(key and attributes, kind of each column, its characters)`. The kinds take two bits each, in
    /// two words.
    pub const KEYS: usize = 4;
    /// `(accent, letter, both, whether it is still an accent)`
    pub const ACCENTS: usize = 5;
    /// `(key, column, its characters)`, for the keys that type more than one.
    pub const SEVERAL: usize = 6;
    /// Words with the names of the keys: `(code, length)` and the text. The extended ones carry
    /// `mark::EXTENDED`.
    pub const NAMES: usize = 7;
    /// The name of the layout, in the language of the system and in English.
    pub const TITLE: usize = 8;
    pub const ENGLISH: usize = 9;
    pub const COUNT: usize = 10;

    pub const NO_COLUMN: u16 = 0x0F;
}

/// Attributes of a key, in the high byte.
pub mod attribute {
    /// The capitals lock is like Shift.
    pub const CAPITALS: u16 = 0x100;
    /// And with the Alt on the right too.
    pub const CAPITALS_ALT_GR: u16 = 0x400;
    /// What the key gives with the capitals lock. The normal row comes before it.
    pub const LOCKED: u16 = 0x8000;
}

pub mod kind {
    pub const CHARACTER: u32 = 0;
    pub const ACCENT: u32 = 1;
    pub const SEVERAL: u32 = 2;
    pub const NOTHING: u32 = 3;
}

/// What a key gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Given<'a> {
    Nothing,
    Character(u16),
    /// It waits for the next one.
    Accent(u16),
    Several(&'a [u16]),
}

#[derive(Clone, Copy)]
pub struct Layout<'a>(&'a [u16]);

impl<'a> Layout<'a> {
    /// `None` if it is not one. What its tables say is checked as it is read: it may come from any
    /// program.
    pub fn new(words: &'a [u16]) -> Option<Self> {
        let size = *words.get(header::SIZE)? as usize;
        let is_one = words[0] == header::MAGIC && size >= header::ALL;
        let columns = *words.get(header::COLUMNS)?;
        let is_one = is_one && (1..=16).contains(&columns);
        is_one.then_some(Self(words.get(..size)?))
    }

    pub fn words(&self) -> &'a [u16] {
        self.0
    }

    fn word(&self, at: usize) -> u16 {
        self.0.get(at).copied().unwrap_or_default()
    }

    pub fn id(&self) -> u32 {
        self.word(header::ID) as u32 | (self.word(header::ID + 1) as u32) << 16
    }

    /// The `HKL` it has for programs.
    pub fn handle(&self) -> u32 {
        self.word(header::LANGUAGE) as u32 | (self.word(header::DEVICE) as u32) << 16
    }

    pub fn has(&self, flag: u16) -> bool {
        self.word(header::FLAGS) & flag != 0
    }

    fn rows(&self, table: usize, width: usize) -> impl Iterator<Item = &'a [u16]> + use<'a> {
        let start = self.word(header::TABLES + table * 2) as usize;
        let count = self.word(header::TABLES + table * 2 + 1) as usize;
        let words = self.0.get(start..start + count * width);
        words.unwrap_or_default().chunks_exact(width)
    }

    /// A table that is only words.
    pub fn list(&self, table: usize) -> &'a [u16] {
        let start = self.word(header::TABLES + table * 2) as usize;
        let count = self.word(header::TABLES + table * 2 + 1) as usize;
        self.0.get(start..start + count).unwrap_or_default()
    }

    /// The key of a code, with its marks, or zero.
    pub fn key(&self, code: u8, is_extended: bool) -> u16 {
        if !is_extended {
            let codes = self.list(table::CODES);
            let key = codes.get(code as usize).copied().unwrap_or_default();
            return if key as u8 == 0xFF { 0 } else { key };
        }
        let mut rows = self.rows(table::EXTENDED, 2);
        rows.find(|row| row[0] == code as u16)
            .map_or(0, |row| row[1])
    }

    /// The code of a key, the normal one if it has several, and whether it is one of the extended.
    pub fn code(&self, key: u8) -> Option<(u8, bool)> {
        let is_it = |other: u16| other as u8 == key && key != 0;
        let codes = self.list(table::CODES);
        let normal = codes.iter().position(|&other| is_it(other));
        let extended = || {
            let mut rows = self.rows(table::EXTENDED, 2);
            rows.find(|row| is_it(row[1]))
                .map(|row| (row[0] as u8, true))
        };
        normal.map(|code| (code as u8, false)).or_else(extended)
    }

    /// The keys that go with others that are held, as bits.
    pub fn combination(&self, is_held: impl Fn(u8) -> bool) -> u8 {
        let rows = self.rows(table::HELD, 2);
        let held = rows.filter(|row| is_held(row[0] as u8));
        held.fold(0, |all, row| all | row[1] as u8)
    }

    fn column(&self, combination: u8) -> Option<usize> {
        let columns = self.list(table::COMBINATIONS);
        let column = *columns.get(combination as usize)?;
        (column != table::NO_COLUMN).then_some(column as usize)
    }

    fn row(&self, key: u8, is_locked: bool) -> Option<&'a [u16]> {
        let width = 3 + self.word(header::COLUMNS) as usize;
        let mut rows = self.rows(table::KEYS, width);
        let wanted =
            |row: &&[u16]| row[0] as u8 == key && (row[0] & attribute::LOCKED != 0) == is_locked;
        rows.find(wanted)
    }

    fn cell(&self, row: &[u16], column: usize) -> Given<'a> {
        let Some(&character) = row.get(3 + column) else {
            return Given::Nothing;
        };
        let kinds = row[1] as u32 | (row[2] as u32) << 16;
        match kinds >> (column * 2) & 3 {
            kind::CHARACTER => Given::Character(character),
            kind::ACCENT => Given::Accent(character),
            kind::SEVERAL => {
                let width = 2 + self.word(header::LONGEST) as usize;
                let mut rows = self.rows(table::SEVERAL, width);
                let is_it = |own: &&[u16]| (own[0], own[1]) == (row[0] & 0xFF, column as u16);
                rows.find(is_it).map_or(Given::Nothing, |own| {
                    let units = &own[2..];
                    let size = units.iter().position(|&unit| unit == NOTHING);
                    Given::Several(&units[..size.unwrap_or(units.len())])
                })
            }
            _ => Given::Nothing,
        }
    }

    /// What a key gives with those that go with it and the capitals lock.
    pub fn give(&self, key: u8, combination: u8, has_capitals: bool) -> Given<'a> {
        const ALT_GR: u8 = with::CONTROL | with::ALT;
        let Some(mut row) = self.row(key, false) else {
            return control(key, combination);
        };
        // Alt on its own only says that it is for a menu.
        let mut combination = if combination & !with::SHIFT == with::ALT {
            combination & with::SHIFT
        } else {
            combination
        };
        if has_capitals {
            let others = combination & !with::SHIFT;
            if others == 0
                && let Some(locked) = self.row(key, true)
            {
                row = locked;
            } else if others == 0 && row[0] & attribute::CAPITALS != 0
                || others == ALT_GR && row[0] & attribute::CAPITALS_ALT_GR != 0
            {
                combination ^= with::SHIFT;
            }
        }
        let given = self
            .column(combination)
            .map_or(Given::Nothing, |column| self.cell(row, column));
        match given {
            Given::Nothing => control(key, combination),
            given => given,
        }
    }

    /// An accent with the letter that comes after it: what they are together, and whether that is
    /// still an accent.
    pub fn compose(&self, accent: u16, letter: u16) -> Option<(u16, bool)> {
        let mut rows = self.rows(table::ACCENTS, 4);
        let row = rows.find(|row| (row[0], row[1]) == (accent, letter))?;
        Some((row[2], row[3] != 0))
    }

    /// The key that types a character, and what goes with it.
    pub fn find(&self, character: u16) -> Option<(u8, u8)> {
        let width = 3 + self.word(header::COLUMNS) as usize;
        let combinations = 0..self.list(table::COMBINATIONS).len() as u8;
        let mut found = combinations.filter_map(|combination| {
            let column = self.column(combination)?;
            let mut rows = self.rows(table::KEYS, width);
            let row = rows.find(|row| {
                let is_it = match self.cell(row, column) {
                    Given::Character(own) | Given::Accent(own) => own == character,
                    _ => false,
                };
                is_it && row[0] & attribute::LOCKED == 0
            })?;
            Some((row[0] as u8, combination))
        });
        found.next()
    }

    /// What is written on a key that has no character.
    pub fn name(&self, code: u8, is_extended: bool) -> Option<&'a [u16]> {
        let wanted = code as u16 | if is_extended { mark::EXTENDED } else { 0 };
        let mut names = self.list(table::NAMES);
        loop {
            let (&[own, size], rest) = names.split_first_chunk()?;
            let (name, rest) = rest.split_at_checked(size as usize)?;
            if own == wanted {
                return Some(name);
            }
            names = rest;
        }
    }
}

/// Control with a letter gives characters 1 to 26, in all layouts.
fn control(key: u8, combination: u8) -> Given<'static> {
    match key {
        b'A'..=b'Z' if combination & !with::SHIFT == with::CONTROL => {
            Given::Character((key & 0x1F) as u16)
        }
        _ => Given::Nothing,
    }
}

/// The language a layout is used with if nobody says another one. That of Spain has two numbers, and
/// the layout has the old one.
pub const fn usual_language(id: u32) -> u16 {
    match id as u16 {
        0x040A => 0x0C0A,
        other => other,
    }
}

/// A character that waits for the next letter.
const fn dead(c: char) -> char {
    // In the Unicode private use area, which no key uses.
    match char::from_u32(0xE000 + c as u32) {
        Some(c) => c,
        None => c,
    }
}

/// The key gives nothing this way.
const NONE: char = '\0';

/// Virtual key, and character alone, with Shift and with AltGr, for each code, on
/// the Spanish keyboard.
#[rustfmt::skip]
const SPANISH_KEYS: [(u8, u16, [char; 3]); 49] = [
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
    (0x39, 0x20, [' ', ' ', NONE]),
];

/// What the others give: alone and with Control.
const SAME: [(u16, char, char); 20] = [
    (0x03, '\x03', '\x03'),
    (0x08, '\x08', '\x7F'),
    (0x09, '\t', NONE),
    (0x0D, '\r', '\n'),
    (0x1B, '\x1B', '\x1B'),
    (0x60, '0', NONE),
    (0x61, '1', NONE),
    (0x62, '2', NONE),
    (0x63, '3', NONE),
    (0x64, '4', NONE),
    (0x65, '5', NONE),
    (0x66, '6', NONE),
    (0x67, '7', NONE),
    (0x68, '8', NONE),
    (0x69, '9', NONE),
    (0x6A, '*', NONE),
    (0x6B, '+', NONE),
    (0x6D, '-', NONE),
    (0x6E, '.', NONE),
    (0x6F, '/', NONE),
];

/// The keys that are in the same place on all keyboards, from code 0x3A onwards.
#[rustfmt::skip]
const REST: [u16; 0x20] = [
    0x14, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x90, 0x91,
    0x24 | mark::NUMERIC, 0x26 | mark::NUMERIC, 0x21 | mark::NUMERIC, 0x6D,
    0x25 | mark::NUMERIC, 0x0C | mark::NUMERIC, 0x27 | mark::NUMERIC, 0x6B,
    0x23 | mark::NUMERIC, 0x28 | mark::NUMERIC, 0x22 | mark::NUMERIC,
    0x2D | mark::NUMERIC, 0x2E | mark::NUMERIC, 0x2C, 0, 0xE2, 0x7A, 0x7B, 0,
];
const FIRST_KEYS: [(usize, u16); 9] = [
    (0x01, 0x1B),
    (0x0E, 0x08),
    (0x0F, 0x09),
    (0x1C, 0x0D),
    (0x1D, 0xA2),
    (0x2A, 0xA0),
    (0x36, 0xA1),
    (0x37, 0x6A),
    (0x38, 0xA4),
];
#[rustfmt::skip]
const FAR_KEYS: [(u16, u16); 19] = [
    (0x1C, 0x0D), (0x1D, 0xA3), (0x35, 0x6F), (0x37, 0x2C), (0x38, 0xA5), (0x46, 0x03),
    (0x47, 0x24), (0x48, 0x26), (0x49, 0x21), (0x4B, 0x25), (0x4D, 0x27), (0x4F, 0x23),
    (0x50, 0x28), (0x51, 0x22), (0x52, 0x2D), (0x53, 0x2E), (0x5B, 0x5B), (0x5C, 0x5C),
    (0x5D, 0x5D),
];

/// And one more, with Shift too.
const FAR_CONTROL: (u16, u16) = (0x36, 0x1E);

/// Those of the ASCII code that come after the letters, with Control.
const CONTROLS: [(u16, u16); 5] = [
    (0x20, 0x20),
    (0xBA, 0x1B),
    (0xBB, 0x1D),
    (0xBF, 0x1C),
    (0xE2, 0x1C),
];

const VOWELS: [char; 10] = ['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U'];
const ACCENTED: [(char, [char; 10]); 4] = [
    ('´', ['á', 'é', 'í', 'ó', 'ú', 'Á', 'É', 'Í', 'Ó', 'Ú']),
    ('`', ['à', 'è', 'ì', 'ò', 'ù', 'À', 'È', 'Ì', 'Ò', 'Ù']),
    ('^', ['â', 'ê', 'î', 'ô', 'û', 'Â', 'Ê', 'Î', 'Ô', 'Û']),
    ('¨', ['ä', 'ë', 'ï', 'ö', 'ü', 'Ä', 'Ë', 'Ï', 'Ö', 'Ü']),
];
const ALSO_ACCENTED: [(char, char, char); 14] = [
    ('´', 'y', 'ý'),
    ('´', 'Y', 'Ý'),
    ('¨', 'y', 'ÿ'),
    ('~', 'a', 'ã'),
    ('~', 'n', 'ñ'),
    ('~', 'o', 'õ'),
    ('~', 'A', 'Ã'),
    ('~', 'N', 'Ñ'),
    ('~', 'O', 'Õ'),
    ('´', ' ', '´'),
    ('`', ' ', '`'),
    ('^', ' ', '^'),
    ('¨', ' ', '¨'),
    ('~', ' ', '~'),
];

const SPANISH_SIZE: usize = 1024;
const COLUMNS: usize = 5;
const SPANISH_ID: u32 = 0x0000_040A;

/// The Spanish layout.
pub static SPANISH: [u16; SPANISH_SIZE] = spanish();

/// Writes the tables one after the other.
struct Writer {
    words: [u16; SPANISH_SIZE],
    at: usize,
}

impl Writer {
    const fn push(&mut self, word: u16) {
        self.words[self.at] = word;
        self.at += 1;
    }

    /// The table that starts here.
    const fn table(&mut self, table: usize, rows: usize) {
        self.words[header::TABLES + table * 2] = self.at as u16;
        self.words[header::TABLES + table * 2 + 1] = rows as u16;
    }

    /// A key with its characters: alone, with Shift, with Control, with the Alt on the right, and with
    /// Shift and Control.
    const fn key(&mut self, key: u16, characters: [char; COLUMNS]) {
        let mut kinds = 0;
        let mut plain = [NOTHING; COLUMNS];
        let mut at = 0;
        while at < COLUMNS {
            let c = characters[at] as u32;
            let (kind, unit) = match c {
                0 => (kind::NOTHING, NOTHING),
                0xE000..0xE100 => (kind::ACCENT, (c - 0xE000) as u16),
                _ => (kind::CHARACTER, c as u16),
            };
            kinds |= (kind as u16) << (at * 2);
            plain[at] = unit;
            at += 1;
        }
        self.push(key);
        self.push(kinds);
        self.push(0);
        at = 0;
        while at < COLUMNS {
            self.push(plain[at]);
            at += 1;
        }
    }
}

const fn spanish() -> [u16; SPANISH_SIZE] {
    let mut to = Writer {
        words: [0; SPANISH_SIZE],
        at: header::ALL,
    };
    to.words[0] = header::MAGIC;
    to.words[header::ID] = SPANISH_ID as u16;
    to.words[header::ID + 1] = (SPANISH_ID >> 16) as u16;
    to.words[header::LANGUAGE] = usual_language(SPANISH_ID);
    to.words[header::DEVICE] = SPANISH_ID as u16;
    to.words[header::FLAGS] = header::HAS_ALT_GR;
    to.words[header::COLUMNS] = COLUMNS as u16;

    to.table(table::COMBINATIONS, 7);
    let columns = [0, 1, 2, 4, table::NO_COLUMN, table::NO_COLUMN, 3];
    let mut at = 0;
    while at < columns.len() {
        to.push(columns[at]);
        at += 1;
    }

    to.table(table::HELD, 3);
    let held = [
        (0x10, with::SHIFT),
        (0x11, with::CONTROL),
        (0x12, with::ALT),
    ];
    at = 0;
    while at < held.len() {
        to.push(held[at].0);
        to.push(held[at].1 as u16);
        at += 1;
    }

    let codes = to.at;
    to.table(table::CODES, 0x3A + REST.len());
    to.at += 0x3A;
    at = 0;
    while at < REST.len() {
        to.push(REST[at]);
        at += 1;
    }
    at = 0;
    while at < FIRST_KEYS.len() {
        to.words[codes + FIRST_KEYS[at].0] = FIRST_KEYS[at].1;
        at += 1;
    }
    at = 0;
    while at < SPANISH_KEYS.len() {
        to.words[codes + SPANISH_KEYS[at].0 as usize] = SPANISH_KEYS[at].1;
        at += 1;
    }

    to.table(table::EXTENDED, FAR_KEYS.len());
    at = 0;
    while at < FAR_KEYS.len() {
        to.push(FAR_KEYS[at].0);
        to.push(FAR_KEYS[at].1 | mark::EXTENDED);
        at += 1;
    }

    to.table(table::KEYS, SPANISH_KEYS.len() + SAME.len());
    at = 0;
    while at < SPANISH_KEYS.len() {
        let (_, key, [plain, shifted, special]) = SPANISH_KEYS[at];
        let mut control = NONE;
        let mut other = 0;
        while other < CONTROLS.len() {
            if CONTROLS[other].0 == key {
                control = CONTROLS[other].1 as u8 as char;
            }
            other += 1;
        }
        let attributes = match plain {
            'a'..='z' | 'ñ' | 'ç' => attribute::CAPITALS,
            _ => 0,
        };
        let far = if key == FAR_CONTROL.0 {
            FAR_CONTROL.1 as u8 as char
        } else {
            NONE
        };
        to.key(key | attributes, [plain, shifted, control, special, far]);
        at += 1;
    }
    at = 0;
    while at < SAME.len() {
        let (key, plain, control) = SAME[at];
        // With Shift, the numbers are for moving the cursor.
        let shifted = if matches!(key, 0x60..=0x69) {
            NONE
        } else {
            plain
        };
        to.key(key, [plain, shifted, control, NONE, NONE]);
        at += 1;
    }

    to.table(
        table::ACCENTS,
        ACCENTED.len() * VOWELS.len() + ALSO_ACCENTED.len(),
    );
    at = 0;
    while at < ACCENTED.len() {
        let mut letter = 0;
        while letter < VOWELS.len() {
            to.push(ACCENTED[at].0 as u16);
            to.push(VOWELS[letter] as u16);
            to.push(ACCENTED[at].1[letter] as u16);
            to.push(0);
            letter += 1;
        }
        at += 1;
    }
    at = 0;
    while at < ALSO_ACCENTED.len() {
        let (accent, letter, both) = ALSO_ACCENTED[at];
        to.push(accent as u16);
        to.push(letter as u16);
        to.push(both as u16);
        to.push(0);
        at += 1;
    }
    at = 0;
    to.table(table::TITLE, 7);
    let title = ['E', 's', 'p', 'a', 'ñ', 'o', 'l'];
    while at < title.len() {
        to.push(title[at] as u16);
        at += 1;
    }
    to.table(table::ENGLISH, 7);
    let title = b"Spanish";
    at = 0;
    while at < title.len() {
        to.push(title[at] as u16);
        at += 1;
    }
    to.words[header::SIZE] = to.at as u16;
    to.words
}
