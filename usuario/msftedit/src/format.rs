//! Character and paragraph formatting, and the structures in which the program gives it.

use alloc::vec::Vec;

/// Character effects. The same numbers say in the mask which ones are changed.
pub mod effect {
    pub const BOLD: u32 = 0x1;
    pub const ITALIC: u32 = 0x2;
    pub const UNDERLINE: u32 = 0x4;
    pub const STRIKE_OUT: u32 = 0x8;
    pub const PROTECTED: u32 = 0x10;
    pub const LINK: u32 = 0x20;
    pub const SMALL_CAPITALS: u32 = 0x40;
    pub const CAPITALS: u32 = 0x80;
    pub const HIDDEN: u32 = 0x100;
    pub const OUTLINE: u32 = 0x200;
    pub const SHADOW: u32 = 0x400;
    pub const EMBOSS: u32 = 0x800;
    pub const IMPRINT: u32 = 0x1000;
    pub const SUBSCRIPT: u32 = 0x1_0000;
    pub const SUPERSCRIPT: u32 = 0x2_0000;
    /// A link with its address kept apart, which is not looked for in the text.
    pub const FIXED_LINK: u32 = 0x80_0000;
    /// With the background and color of the window.
    pub const AUTO_BACK: u32 = 0x400_0000;
    pub const AUTO_COLOR: u32 = 0x4000_0000;

    /// The ones that are just a yes or a no.
    pub const PLAIN: u32 = 0x7FFF & !BOLD & !UNDERLINE;
    pub const RAISED: u32 = SUBSCRIPT | SUPERSCRIPT;
}

/// Those that do not fit in `CHARFORMAT`: they are only seen from `ITextFont2`.
pub mod extra {
    pub const DOUBLE_STRIKE: u8 = 0x1;
    pub const OVERLAPPING: u8 = 0x2;
}

/// In the mask, the data that are not effects.
pub mod mask {
    /// These two cannot be requested with `CHARFORMAT`.
    pub const EXTRA: u32 = 0x8000;
    pub const COOKIE: u32 = 0x100_0000;
    pub const ANIMATION: u32 = 0x4_0000;
    pub const STYLE: u32 = 0x8_0000;
    pub const KERNING: u32 = 0x10_0000;
    pub const SPACING: u32 = 0x20_0000;
    pub const WEIGHT: u32 = 0x40_0000;
    pub const UNDERLINE_KIND: u32 = 0x80_0000;
    pub const LANGUAGE: u32 = 0x200_0000;
    pub const BACK: u32 = 0x400_0000;
    pub const CHARSET: u32 = 0x800_0000;
    pub const OFFSET: u32 = 0x1000_0000;
    pub const FACE: u32 = 0x2000_0000;
    pub const COLOR: u32 = 0x4000_0000;
    pub const SIZE: u32 = 0x8000_0000;
}

pub const NORMAL: u16 = 400;
pub const BOLD: u16 = 700;
/// From here on it counts as bold.
const BOLD_ENOUGH: u16 = 551;

/// Name of a font, ending in zero.
pub type Face = [u16; 32];

pub fn face(name: &str) -> Face {
    let mut face = [0; 32];
    let units = name.encode_utf16().take(31);
    face.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
    face
}

/// The font names that have been used. Formats carry their number.
pub struct Faces(Vec<Face>);

impl Faces {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn number(&mut self, name: &Face) -> u16 {
        let mut clean = [0; 32];
        let units = name.iter().take(31).take_while(|&&unit| unit != 0);
        clean
            .iter_mut()
            .zip(units)
            .for_each(|(to, &unit)| *to = unit);
        if let Some(at) = self.0.iter().position(|old| *old == clean) {
            return at as u16;
        }
        self.0.push(clean);
        self.0.len() as u16 - 1
    }

    pub fn name(&self, number: u16) -> &Face {
        &self.0[number as usize]
    }
}

/// Character formatting. Measurements are in twentieths of a point.
#[derive(Clone, Copy, PartialEq)]
pub struct Letter {
    pub effects: u32,
    pub height: i32,
    pub offset: i32,
    pub color: u32,
    pub back: u32,
    pub language: u32,
    pub weight: u16,
    pub spacing: i16,
    pub face: u16,
    pub kerning: u16,
    pub style: i16,
    pub charset: u8,
    pub pitch: u8,
    pub underline: u8,
    pub underline_color: u8,
    pub animation: u8,
    /// The ones in `extra`.
    pub extra: u8,
    /// A number of the program's.
    pub cookie: i32,
}

impl Letter {
    pub fn new(face: u16, height: i32) -> Self {
        Self {
            effects: effect::AUTO_COLOR | effect::AUTO_BACK,
            height,
            offset: 0,
            color: 0,
            back: 0,
            language: 0,
            weight: NORMAL,
            spacing: 0,
            face,
            kerning: 0,
            style: 0,
            charset: 0,
            pitch: 0,
            underline: 1,
            underline_color: 0,
            animation: 0,
            extra: 0,
            cookie: 0,
        }
    }

    pub fn has(&self, effect: u32) -> bool {
        self.effects & effect != 0
    }

    pub fn set(&mut self, effect: u32, on: bool) {
        self.effects = match on {
            true => self.effects | effect,
            false => self.effects & !effect,
        };
    }

    pub fn set_weight(&mut self, weight: u16) {
        self.weight = weight;
        self.set(effect::BOLD, weight >= BOLD_ENOUGH);
    }

    pub fn set_underline(&mut self, kind: u8) {
        self.set(effect::UNDERLINE, kind != 0);
        self.underline = kind.max(1);
    }

    /// `None` is that of the window.
    pub fn set_color(&mut self, color: Option<u32>) {
        self.set(effect::AUTO_COLOR, color.is_none());
        self.color = color.unwrap_or(0);
    }

    pub fn set_back(&mut self, color: Option<u32>) {
        self.set(effect::AUTO_BACK, color.is_none());
        self.back = color.unwrap_or(0);
    }

    /// What two of them differ in, as a mask.
    pub fn difference(&self, other: &Self) -> u32 {
        const EFFECTS: u32 = effect::PLAIN | effect::BOLD | effect::UNDERLINE | effect::RAISED;
        let mut different = (self.effects ^ other.effects) & EFFECTS;
        let color = |one: &Self| (one.color, one.has(effect::AUTO_COLOR));
        let back = |one: &Self| (one.back, one.has(effect::AUTO_BACK));
        for (bit, is_same) in [
            (mask::SIZE, self.height == other.height),
            (mask::OFFSET, self.offset == other.offset),
            (mask::COLOR, color(self) == color(other)),
            (mask::BACK, back(self) == back(other)),
            (mask::LANGUAGE, self.language == other.language),
            (mask::WEIGHT, self.weight == other.weight),
            (mask::SPACING, self.spacing == other.spacing),
            (mask::FACE, self.face == other.face),
            (mask::CHARSET, self.charset == other.charset),
            (mask::KERNING, self.kerning == other.kerning),
            (mask::STYLE, self.style == other.style),
            (mask::ANIMATION, self.animation == other.animation),
            (mask::UNDERLINE_KIND, self.underline == other.underline),
            (mask::EXTRA, self.extra == other.extra),
            (mask::COOKIE, self.cookie == other.cookie),
        ] {
            different |= if is_same { 0 } else { bit };
        }
        different
    }
}

/// `CHARFORMAT2`, already read: the four forms there are differ only in the name and the end.
#[derive(Clone, Copy)]
pub struct Asked {
    pub mask: u32,
    pub letter: Letter,
}

/// The sizes of `CHARFORMATA`, `CHARFORMATW`, `CHARFORMAT2A` and `CHARFORMAT2W`.
const SHORT_NARROW: u32 = 60;
const SHORT_WIDE: u32 = 92;
const LONG_NARROW: u32 = 84;
const LONG_WIDE: u32 = 116;

/// Where the name starts, and where what the long one adds starts.
const NAME: usize = 26;

unsafe fn get<T: Copy>(from: u64, at: usize) -> T {
    unsafe { ((from + at as u64) as *const T).read_unaligned() }
}

unsafe fn put<T>(to: u64, at: usize, value: T) {
    unsafe { ((to + at as u64) as *mut T).write_unaligned(value) }
}

/// Reads a `CHARFORMAT` of any form. `None` if its size is not one of the existing ones.
pub unsafe fn read_letter(from: u64, faces: &mut Faces) -> Option<Asked> {
    unsafe {
        let size: u32 = get(from, 0);
        let is_narrow = matches!(size, SHORT_NARROW | LONG_NARROW);
        if !is_narrow && !matches!(size, SHORT_WIDE | LONG_WIDE) {
            return None;
        }
        let mut given: u32 = get(from, 4);
        given &= !(mask::EXTRA | mask::COOKIE);
        let mut letter = Letter::new(0, get(from, 12));
        letter.effects = get(from, 8);
        letter.offset = get(from, 16);
        letter.color = get(from, 20);
        (letter.charset, letter.pitch) = (get(from, 24), get(from, 25));
        if given & mask::FACE != 0 {
            let mut name = [0; 32];
            for (at, unit) in name.iter_mut().enumerate() {
                *unit = match is_narrow {
                    true => get::<u8>(from, NAME + at) as u16,
                    false => get(from, NAME + 2 * at),
                };
                if *unit == 0 {
                    break;
                }
            }
            letter.face = faces.number(&name);
        }
        if matches!(size, SHORT_NARROW | SHORT_WIDE) {
            // What it does not carry.
            given &= !(mask::ANIMATION
                | mask::STYLE
                | mask::KERNING
                | mask::SPACING
                | mask::WEIGHT
                | mask::UNDERLINE_KIND
                | mask::LANGUAGE
                | mask::BACK
                | effect::RAISED);
        } else {
            let rest = size as usize - 24;
            letter.weight = get(from, rest);
            letter.spacing = get(from, rest + 2);
            letter.back = get(from, rest + 4);
            letter.language = get(from, rest + 8);
            letter.style = get(from, rest + 16);
            letter.kerning = get(from, rest + 18);
            letter.underline = get(from, rest + 20);
            letter.animation = get(from, rest + 21);
            letter.underline_color = get(from, rest + 23);
        }
        Some(Asked {
            mask: given,
            letter,
        })
    }
}

/// Fills in a `CHARFORMAT`, which already brings its size. Returns the mask, or zero if it is not
/// valid.
pub unsafe fn write_letter(to: u64, asked: &Asked, faces: &Faces) -> u32 {
    let letter = &asked.letter;
    unsafe {
        let size: u32 = get(to, 0);
        let is_narrow = matches!(size, SHORT_NARROW | LONG_NARROW);
        if !is_narrow && !matches!(size, SHORT_WIDE | LONG_WIDE) {
            return 0;
        }
        put(to, 4, asked.mask);
        put(to, 8, letter.effects);
        put(to, 12, letter.height);
        put(to, 16, letter.offset);
        put(to, 20, letter.color);
        put(to, 24, letter.charset);
        put(to, 25, letter.pitch);
        for (at, &unit) in faces.name(letter.face).iter().enumerate() {
            match is_narrow {
                true => put(to, NAME + at, if unit < 256 { unit as u8 } else { b'?' }),
                false => put(to, NAME + 2 * at, unit),
            }
        }
        if matches!(size, LONG_NARROW | LONG_WIDE) {
            let rest = size as usize - 24;
            put(to, rest, letter.weight);
            put(to, rest + 2, letter.spacing);
            put(to, rest + 4, letter.back);
            put(to, rest + 8, letter.language);
            put(to, rest + 12, 0u32);
            put(to, rest + 16, letter.style);
            put(to, rest + 18, letter.kerning);
            put(to, rest + 20, letter.underline);
            put(to, rest + 21, letter.animation);
            put(to, rest + 22, 0u8);
            put(to, rest + 23, letter.underline_color);
        }
    }
    asked.mask
}

impl Asked {
    /// Changes in a format what the mask says.
    pub fn apply(&self, letter: &mut Letter) {
        let (given, new) = (self.mask, &self.letter);
        let plain = given & effect::PLAIN;
        letter.effects = letter.effects & !plain | new.effects & plain;
        if given & effect::RAISED != 0 {
            letter.effects = letter.effects & !effect::RAISED | new.effects & effect::RAISED;
        }
        if given & effect::BOLD != 0 {
            letter.set_weight(if new.has(effect::BOLD) { BOLD } else { NORMAL });
        }
        // The kind of line only decides by itself whether there is one when nothing else says it: a
        // program may give back everything it has read, where what is not underlined has a kind.
        if given & mask::UNDERLINE_KIND != 0 {
            letter.underline = new.underline;
            letter.underline_color = new.underline_color;
            letter.set(effect::UNDERLINE, new.underline != 0);
        }
        if given & effect::UNDERLINE != 0 {
            letter.set(effect::UNDERLINE, new.has(effect::UNDERLINE));
        }
        if letter.has(effect::UNDERLINE) {
            letter.underline = letter.underline.max(1);
        }
        if given & mask::WEIGHT != 0 {
            letter.set_weight(new.weight);
        }
        if given & mask::COLOR != 0 {
            letter.set_color((!new.has(effect::AUTO_COLOR)).then_some(new.color));
        }
        if given & mask::BACK != 0 {
            letter.set_back((!new.has(effect::AUTO_BACK)).then_some(new.back));
        }
        if given & mask::SIZE != 0 {
            letter.height = new.height.clamp(20, 1638 * 20);
        }
        if given & mask::OFFSET != 0 {
            letter.offset = new.offset;
        }
        if given & mask::FACE != 0 {
            letter.face = new.face;
            letter.pitch = new.pitch;
        }
        if given & mask::CHARSET != 0 {
            letter.charset = new.charset;
        }
        if given & mask::LANGUAGE != 0 {
            letter.language = new.language;
        }
        if given & mask::SPACING != 0 {
            letter.spacing = new.spacing;
        }
        if given & mask::KERNING != 0 {
            letter.kerning = new.kerning;
        }
        if given & mask::STYLE != 0 {
            letter.style = new.style;
        }
        if given & mask::ANIMATION != 0 {
            letter.animation = new.animation;
        }
        if given & mask::EXTRA != 0 {
            letter.extra = new.extra;
        }
        if given & mask::COOKIE != 0 {
            letter.cookie = new.cookie;
        }
    }
}

// Paragraphs.

pub mod align {
    pub const LEFT: u16 = 1;
    pub const RIGHT: u16 = 2;
    pub const CENTER: u16 = 3;
    pub const JUSTIFY: u16 = 4;
}

/// What goes before the paragraphs of a list.
pub mod number {
    pub const NONE: u16 = 0;
    pub const BULLET: u16 = 1;
    pub const ARABIC: u16 = 2;
    pub const LOWER_LETTER: u16 = 3;
    pub const UPPER_LETTER: u16 = 4;
    pub const LOWER_ROMAN: u16 = 5;
    pub const UPPER_ROMAN: u16 = 6;

    /// How it is written: "1)", "(1)", "1.", "1" or nothing.
    pub const PARENTHESIS: u16 = 0;
    pub const PARENTHESES: u16 = 0x100;
    pub const PERIOD: u16 = 0x200;
    pub const PLAIN: u16 = 0x300;
    pub const HIDDEN: u16 = 0x400;
}

/// In `PARAFORMAT`, what is changed.
pub mod part {
    pub const START: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const OFFSET: u32 = 0x4;
    pub const ALIGNMENT: u32 = 0x8;
    pub const TABS: u32 = 0x10;
    pub const NUMBERING: u32 = 0x20;
    pub const BEFORE: u32 = 0x40;
    pub const AFTER: u32 = 0x80;
    pub const LINE: u32 = 0x100;
    pub const STYLE: u32 = 0x400;
    pub const BORDER: u32 = 0x800;
    pub const SHADING: u32 = 0x1000;
    pub const NUMBER_STYLE: u32 = 0x2000;
    pub const NUMBER_TAB: u32 = 0x4000;
    pub const NUMBER_START: u32 = 0x8000;
    /// These two cannot be requested with `PARAFORMAT`.
    pub const UPRIGHT: u32 = 0x100_0000;
    pub const GRID: u32 = 0x200_0000;
    pub const RELATIVE_START: u32 = 0x8000_0000;
    /// The ones that are a yes or a no go in the high half.
    pub const EFFECTS: u32 = 0x00FF_0000;
    pub const ALL: u32 = 0xD0FF_FDFF;
}

/// Formatting of a paragraph. Measurements are in twentieths of a point.
#[derive(Clone, PartialEq)]
pub struct Paragraph {
    pub numbering: u16,
    pub effects: u16,
    pub start: i32,
    pub right: i32,
    /// How far the other lines are from the first one.
    pub offset: i32,
    pub alignment: u16,
    pub tabs: Vec<i32>,
    pub before: i32,
    pub after: i32,
    pub line: i32,
    pub rule: u8,
    pub style: i16,
    pub shading: [u16; 2],
    pub number_start: u16,
    pub number_style: u16,
    pub number_tab: u16,
    pub border: [u16; 3],
    /// How characters of different heights are placed on the line.
    pub upright: u8,
    pub has_grid: bool,
}

impl Default for Paragraph {
    fn default() -> Self {
        Self {
            numbering: 0,
            effects: 0,
            start: 0,
            right: 0,
            offset: 0,
            alignment: align::LEFT,
            tabs: Vec::new(),
            before: 0,
            after: 0,
            line: 0,
            rule: 0,
            // Ninguno.
            style: -1,
            shading: [0; 2],
            number_start: 0,
            number_style: 0,
            number_tab: 0,
            border: [0; 3],
            upright: 0,
            has_grid: false,
        }
    }
}

/// The sizes of `PARAFORMAT` and `PARAFORMAT2`.
const SHORT: u32 = 156;
const LONG: u32 = 188;
const MOST_TABS: usize = 32;

/// How the program changes paragraphs.
pub struct AskedParagraph {
    mask: u32,
    new: Paragraph,
}

impl AskedParagraph {
    pub fn new(mask: u32, new: Paragraph) -> Self {
        Self { mask, new }
    }

    pub unsafe fn read(from: u64) -> Option<Self> {
        unsafe {
            let size: u32 = get(from, 0);
            if !matches!(size, SHORT | LONG) {
                return None;
            }
            let mut given: u32 = get(from, 4);
            given &= !(part::UPRIGHT | part::GRID);
            let count = get::<i16>(from, 26).clamp(0, MOST_TABS as i16) as usize;
            let mut new = Paragraph {
                numbering: get(from, 8),
                effects: get(from, 10),
                start: get(from, 12),
                right: get(from, 16),
                offset: get(from, 20),
                alignment: get(from, 24),
                ..Paragraph::default()
            };
            if given & part::TABS != 0 {
                new.tabs = (0..count).map(|at| get(from, 28 + 4 * at)).collect();
            }
            let is_aligned = (align::LEFT..=align::JUSTIFY).contains(&new.alignment);
            if given & part::ALIGNMENT != 0 && !is_aligned {
                return None;
            }
            if size == SHORT {
                given &= part::RELATIVE_START | 0x3F;
            } else {
                new.before = get(from, 156);
                new.after = get(from, 160);
                new.line = get(from, 164);
                new.style = get(from, 168);
                new.rule = get(from, 170);
                new.shading = get(from, 172);
                new.number_start = get(from, 176);
                new.number_style = get(from, 178);
                new.number_tab = get(from, 180);
                new.border = get(from, 182);
            }
            Some(Self { mask: given, new })
        }
    }

    pub fn apply(&self, to: &mut Paragraph) {
        let (new, has) = (&self.new, |bit: u32| self.mask & bit != 0);
        if has(part::RELATIVE_START) {
            to.start = (to.start + new.start).max(0);
        } else if has(part::START) {
            to.start = new.start.max(0);
        }
        if has(part::RIGHT) {
            to.right = new.right;
        }
        if has(part::OFFSET) {
            to.offset = new.offset;
        }
        if has(part::ALIGNMENT) {
            to.alignment = new.alignment;
        }
        if has(part::TABS) {
            to.tabs.clone_from(&new.tabs);
        }
        if has(part::NUMBERING) {
            to.numbering = new.numbering;
        }
        if has(part::BEFORE) {
            to.before = new.before;
        }
        if has(part::AFTER) {
            to.after = new.after;
        }
        if has(part::LINE) {
            (to.line, to.rule) = (new.line, new.rule);
        }
        if has(part::STYLE) {
            to.style = new.style;
        }
        if has(part::BORDER) {
            to.border = new.border;
        }
        if has(part::SHADING) {
            to.shading = new.shading;
        }
        if has(part::NUMBER_STYLE) {
            to.number_style = new.number_style;
        }
        if has(part::NUMBER_TAB) {
            to.number_tab = new.number_tab;
        }
        if has(part::NUMBER_START) {
            to.number_start = new.number_start;
        }
        if has(part::UPRIGHT) {
            to.upright = new.upright;
        }
        if has(part::GRID) {
            to.has_grid = new.has_grid;
        }
        let changed = ((self.mask & part::EFFECTS) >> 16) as u16;
        to.effects = to.effects & !changed | new.effects & changed;
    }
}

impl Paragraph {
    /// What two of them differ in, as a mask.
    pub fn difference(&self, other: &Self) -> u32 {
        let mut different = ((self.effects ^ other.effects) as u32) << 16 & part::EFFECTS;
        for (bit, is_same) in [
            (part::START, self.start == other.start),
            (part::RIGHT, self.right == other.right),
            (part::OFFSET, self.offset == other.offset),
            (part::ALIGNMENT, self.alignment == other.alignment),
            (part::TABS, self.tabs == other.tabs),
            (part::NUMBERING, self.numbering == other.numbering),
            (part::BEFORE, self.before == other.before),
            (part::AFTER, self.after == other.after),
            (
                part::LINE,
                (self.line, self.rule) == (other.line, other.rule),
            ),
            (part::STYLE, self.style == other.style),
            (part::BORDER, self.border == other.border),
            (part::SHADING, self.shading == other.shading),
            (part::NUMBER_STYLE, self.number_style == other.number_style),
            (part::NUMBER_TAB, self.number_tab == other.number_tab),
            (part::NUMBER_START, self.number_start == other.number_start),
            (part::UPRIGHT, self.upright == other.upright),
            (part::GRID, self.has_grid == other.has_grid),
        ] {
            different |= if is_same { 0 } else { bit };
        }
        different
    }

    /// Fills in a `PARAFORMAT` with the data of the first one, and in the mask what they all have
    /// the same.
    pub unsafe fn write<'a>(&self, to: u64, others: impl Iterator<Item = &'a Self>) -> u32 {
        let common = others.fold(part::ALL, |same, other| same & !self.difference(other));
        unsafe {
            let size: u32 = get(to, 0);
            if !matches!(size, SHORT | LONG) {
                return 0;
            }
            put(to, 4, common);
            put(to, 8, self.numbering);
            put(to, 10, self.effects);
            put(to, 12, self.start);
            put(to, 16, self.right);
            put(to, 20, self.offset);
            put(to, 24, self.alignment);
            put(to, 26, self.tabs.len().min(MOST_TABS) as u16);
            for at in 0..MOST_TABS {
                put(to, 28 + 4 * at, self.tabs.get(at).copied().unwrap_or(0));
            }
            if size == LONG {
                put(to, 156, self.before);
                put(to, 160, self.after);
                put(to, 164, self.line);
                put(to, 168, self.style);
                put(to, 170, self.rule);
                put(to, 171, 0u8);
                put(to, 172, self.shading);
                put(to, 176, self.number_start);
                put(to, 178, self.number_style);
                put(to, 180, self.number_tab);
                put(to, 182, self.border);
            }
        }
        common
    }
}
