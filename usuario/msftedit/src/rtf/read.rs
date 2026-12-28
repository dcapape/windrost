//! Reads RTF.
//!
//! RTF is a tree of groups in braces. What is changed in a group ends with it, so a copy of the
//! state is saved on opening it.

use crate::document::{END, LINE, Piece, TAB};
use crate::format::{Face, Letter, Paragraph, align, effect, number};
use crate::pages;
use crate::rich::Rich;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// What has been read.
pub struct Read {
    pub piece: Piece,
    /// The format it ends with.
    pub last: Letter,
    /// Whether it ends as it should.
    pub is_closed: bool,
}

/// Where the text of a group goes.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Body,
    /// Not used.
    Nowhere,
    Fonts,
    Colors,
    /// The command of a field.
    Instruction,
    /// An object, of which only how it looks matters.
    Object,
    /// The old numbering, with what goes before and after the number.
    Numbering,
    Before,
    After,
    Lists,
    LevelText,
    Overrides,
}

/// What is restored on closing a group.
#[derive(Clone)]
struct State {
    place: Place,
    letter: Letter,
    paragraph: Paragraph,
    /// Indent of all the lines, and how far the first one is offset.
    left: i32,
    first: i32,
    /// Line spacing, and whether it is a multiple.
    line: i32,
    is_multiple: bool,
    /// What kind the next tab stop is.
    tab: i32,
    /// The list of the paragraph and its level.
    list: (i32, usize),
    /// How many characters stand in for each `\u`.
    fallback: usize,
    is_link: bool,
    is_field: bool,
}

struct Font {
    number: i32,
    face: u16,
    name: Vec<u16>,
    charset: u8,
    pitch: u8,
}

/// A level of a list.
#[derive(Clone, Copy, Default)]
struct Level {
    numbering: u16,
    style: u16,
    start: u16,
}

#[derive(Default)]
struct List {
    id: i32,
    levels: Vec<Level>,
}

struct Reader<'a> {
    rich: &'a mut Rich,
    data: &'a [u8],
    at: usize,
    state: State,
    stack: Vec<State>,
    /// The code page of the document.
    page: u32,
    /// The format `\plain` goes back to, and its font if it says so.
    plain: Letter,
    default_font: Option<i32>,
    fonts: Vec<Font>,
    /// `None` is the color of the window.
    colors: Vec<Option<u32>>,
    color: Option<[u8; 3]>,
    lists: Vec<List>,
    /// Which list each `\ls` uses.
    overrides: Vec<(i32, i32)>,
    /// Bytes still to be converted to Unicode.
    pending: Vec<u8>,
    /// Characters to skip after a `\u`.
    skipped: usize,
    /// A `\*` has gone by: if what follows is unknown, it is not read.
    is_optional: bool,
    instruction: Vec<u16>,
    has_link: bool,
    /// What goes before and after the number.
    around: (bool, u16),
    level_text: Vec<u16>,
    /// The tab between two cells is missing.
    is_cell: bool,
    piece: Piece,
}

/// The size of the characters if none is given.
const USUAL_SIZE: i32 = 240;

/// Reads a text. `None` if it is not RTF.
pub fn read(data: &[u8], rich: &mut Rich) -> Option<Read> {
    if !super::is_rtf(data) {
        return None;
    }
    let normal = rich.normal;
    let mut reader = Reader {
        rich,
        data,
        at: 0,
        state: State {
            place: Place::Body,
            letter: normal,
            paragraph: Paragraph::default(),
            left: 0,
            first: 0,
            line: 0,
            is_multiple: false,
            tab: 0,
            list: (0, 0),
            fallback: 1,
            is_link: false,
            is_field: false,
        },
        stack: Vec::new(),
        page: pages::LATIN,
        plain: Letter {
            height: USUAL_SIZE,
            ..normal
        },
        default_font: None,
        fonts: Vec::new(),
        colors: Vec::new(),
        color: None,
        lists: Vec::new(),
        overrides: Vec::new(),
        pending: Vec::new(),
        skipped: 0,
        is_optional: false,
        instruction: Vec::new(),
        has_link: false,
        around: (false, 0),
        level_text: Vec::new(),
        is_cell: false,
        piece: Piece {
            text: Vec::new(),
            letters: Vec::new(),
            paragraphs: Vec::new(),
        },
    };
    let is_closed = reader.run();
    let last = reader.format();
    reader.piece.paragraphs.push(Rc::new(last));
    Some(Read {
        last: reader.letter(),
        piece: reader.piece,
        is_closed,
    })
}

impl Reader<'_> {
    /// Reads until the first group is closed. Says whether it was closed.
    fn run(&mut self) -> bool {
        while let Some(&byte) = self.data.get(self.at) {
            self.at += 1;
            match byte {
                b'{' => {
                    self.flush();
                    self.skipped = 0;
                    self.is_optional = false;
                    self.stack.push(self.state.clone());
                }
                b'}' => {
                    self.flush();
                    self.skipped = 0;
                    self.is_optional = false;
                    let Some(old) = self.stack.pop() else {
                        return true;
                    };
                    let ended = core::mem::replace(&mut self.state, old);
                    self.close(&ended);
                    if self.stack.is_empty() {
                        return true;
                    }
                }
                b'\\' => self.control(),
                b'\r' | b'\n' | 0 => {}
                _ => self.byte(byte),
            }
        }
        self.flush();
        false
    }

    /// A group that has just been closed.
    fn close(&mut self, ended: &State) {
        let now = self.state.place;
        let is_over = |place| ended.place == place && now != place;
        if is_over(Place::Instruction) {
            self.end_instruction();
        }
        if is_over(Place::LevelText) {
            self.end_level_text();
        }
        if is_over(Place::Fonts) {
            self.end_fonts();
        }
        if is_over(Place::Numbering) && self.state.place == Place::Body {
            // What is inside belongs to the paragraph it is in.
            let (from, to) = (&ended.paragraph, &mut self.state.paragraph);
            to.numbering = from.numbering;
            to.number_start = from.number_start;
            to.number_tab = from.number_tab;
            to.number_style = match (from.numbering, self.around) {
                _ if from.number_style == number::HIDDEN => number::HIDDEN,
                (number::NONE | number::BULLET, _) => 0,
                (_, (true, _)) => number::PARENTHESES,
                (_, (_, sign)) => style_of(sign),
            };
        }
        if ended.is_field && !self.state.is_field {
            self.has_link = false;
        }
    }

    /// What follows a backslash.
    fn control(&mut self) {
        let Some(&byte) = self.data.get(self.at) else {
            return;
        };
        if byte.is_ascii_alphabetic() {
            let rest = &self.data[self.at..];
            let length = rest.iter().take_while(|b| b.is_ascii_alphabetic()).count();
            let word = &rest[..length];
            let mut at = length;
            let is_negative =
                rest.get(at) == Some(&b'-') && rest.get(at + 1).is_some_and(u8::is_ascii_digit);
            at += is_negative as usize;
            let digits = rest[at..].iter().take_while(|b| b.is_ascii_digit()).count();
            let value = rest[at..at + digits].iter().fold(0i32, |value, digit| {
                value
                    .saturating_mul(10)
                    .saturating_add((digit - b'0') as i32)
            });
            let value = if is_negative { -value } else { value };
            at += digits;
            // The separating space is not part of the text.
            at += (rest.get(at) == Some(&b' ')) as usize;
            self.at += at;
            if word == b"bin" {
                self.flush();
                self.at = (self.at + value.max(0) as usize).min(self.data.len());
                return;
            }
            if self.skipped > 0 && word != b"u" {
                self.skipped -= 1;
                return;
            }
            self.flush();
            self.word(word, (digits > 0).then_some(value));
            return;
        }
        self.at += 1;
        match byte {
            b'\'' => {
                let digit = |at: usize| {
                    let digit = self.data.get(at).copied().unwrap_or(0) as char;
                    digit.to_digit(16)
                };
                if let (Some(high), Some(low)) = (digit(self.at), digit(self.at + 1)) {
                    self.at += 2;
                    self.byte((high << 4 | low) as u8);
                }
            }
            b'*' => self.is_optional = true,
            b'\\' | b'{' | b'}' => self.byte(byte),
            b'\r' | b'\n' => {
                self.flush();
                // An escaped line break is a paragraph.
                self.at += (byte == b'\r' && self.data.get(self.at) == Some(&b'\n')) as usize;
                self.unit(END);
            }
            b'~' => self.sign(0xA0),
            b'_' => self.sign(0x2011),
            b'-' => self.sign(0xAD),
            _ => {}
        }
    }

    fn sign(&mut self, unit: u16) {
        self.flush();
        match self.skipped {
            0 => self.unit(unit),
            _ => self.skipped -= 1,
        }
    }

    fn byte(&mut self, byte: u8) {
        match self.skipped {
            0 => self.pending.push(byte),
            _ => self.skipped -= 1,
        }
    }

    /// Converts to Unicode any pending bytes, with the code page of the font in use.
    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let bytes = core::mem::take(&mut self.pending);
        let page = pages::of_charset(self.state.letter.charset);
        let page = match self.state.place {
            Place::Body if self.default_font.is_some() || !self.fonts.is_empty() => page,
            Place::Fonts => self
                .fonts
                .last()
                .and_then(|font| pages::of_charset(font.charset)),
            _ => None,
        };
        // The name of a symbol font is written with ordinary characters.
        let page = page.filter(|&page| page != pages::SYMBOL || self.state.place == Place::Body);
        for unit in pages::decode(page.unwrap_or(self.page), &bytes) {
            self.unit(unit);
        }
    }

    /// A character, which goes wherever the group says.
    fn unit(&mut self, unit: u16) {
        const SEMICOLON: u16 = b';' as u16;
        match self.state.place {
            Place::Body => self.write(unit),
            Place::Instruction => self.instruction.push(unit),
            Place::LevelText => self.level_text.push(unit),
            Place::Fonts if unit != SEMICOLON => {
                if let Some(font) = self.fonts.last_mut() {
                    font.name.push(unit);
                }
            }
            Place::Colors if unit == SEMICOLON => {
                let color = self.color.take();
                let packed = |[r, g, b]: [u8; 3]| u32::from_le_bytes([r, g, b, 0]);
                self.colors.push(color.map(packed));
            }
            Place::Before => self.around.0 |= unit == b'(' as u16,
            Place::After if unit != 0x20 => self.around.1 = unit,
            _ => {}
        }
    }

    fn letter(&self) -> Letter {
        let mut letter = self.state.letter;
        if self.state.is_link {
            letter.set(effect::LINK | effect::FIXED_LINK, true);
        }
        letter
    }

    fn write(&mut self, unit: u16) {
        if core::mem::take(&mut self.is_cell) {
            self.write(TAB);
        }
        let letter = self.letter();
        self.put(unit, letter);
        if unit == END {
            let format = self.format();
            self.piece.paragraphs.push(Rc::new(format));
        }
    }

    fn put(&mut self, unit: u16, letter: Letter) {
        self.piece.text.push(unit);
        match self.piece.letters.last_mut() {
            Some(run) if run.1 == letter => run.0 += 1,
            _ => self.piece.letters.push((1, letter)),
        }
    }

    /// The paragraph formatting, with what RTF says in another way.
    fn format(&self) -> Paragraph {
        const SINGLE: i32 = 240;
        let state = &self.state;
        let mut format = state.paragraph.clone();
        format.start = state.left + state.first;
        format.offset = -state.first;
        (format.line, format.rule) = match (state.line, state.is_multiple) {
            (0, _) | (SINGLE, true) => (0, 0),
            // In twentieths of a line.
            (line, true) => (line.abs() / 12, 5),
            (line @ 1.., false) => (line, 3),
            (line, false) => (-line, 4),
        };
        let (list, level) = state.list;
        let id = self.overrides.iter().find(|pair| pair.0 == list);
        let list = id.and_then(|&(_, id)| self.lists.iter().find(|list| list.id == id));
        if let Some(level) = list.and_then(|list| list.levels.get(level)) {
            format.numbering = level.numbering;
            format.number_style = level.style;
            format.number_start = level.start;
        }
        format
    }

    fn end_instruction(&mut self) {
        const COMMAND: &str = "HYPERLINK";
        let text = core::mem::take(&mut self.instruction);
        let start = text.iter().position(|&unit| unit > 0x20).unwrap_or(0);
        let end = text
            .iter()
            .rposition(|&unit| unit > 0x20)
            .map_or(0, |at| at + 1);
        let text = &text[start.min(end)..end];
        let is_link = text.len() > COMMAND.len()
            && COMMAND
                .encode_utf16()
                .zip(text)
                .all(|(one, &other)| one == other);
        if !is_link || self.state.place != Place::Body {
            return;
        }
        self.has_link = true;
        let mut letter = self.state.letter;
        letter.set(effect::LINK | effect::FIXED_LINK | effect::HIDDEN, true);
        for &unit in text {
            self.put(unit, letter);
        }
    }

    fn end_fonts(&mut self) {
        for font in &mut self.fonts {
            let mut name: Face = [0; 32];
            let start = font.name.iter().position(|&unit| unit != 0x20).unwrap_or(0);
            let units = font.name[start..].iter().take(31);
            name.iter_mut()
                .zip(units)
                .for_each(|(to, &unit)| *to = unit);
            font.face = self.rich.faces.number(&name);
        }
        if let Some(number) = self.default_font {
            let mut plain = self.plain;
            self.set_font(number, &mut plain);
            self.plain = plain;
            let mut letter = self.state.letter;
            self.set_font(number, &mut letter);
            self.state.letter = letter;
        }
    }

    fn set_font(&self, number: i32, letter: &mut Letter) {
        if let Some(font) = self.fonts.iter().find(|font| font.number == number)
            && !font.name.is_empty()
        {
            (letter.face, letter.charset, letter.pitch) = (font.face, font.charset, font.pitch);
        }
    }

    fn end_level_text(&mut self) {
        let text = core::mem::take(&mut self.level_text);
        let Some(level) = self
            .lists
            .last_mut()
            .and_then(|list| list.levels.last_mut())
        else {
            return;
        };
        if level.numbering > number::BULLET {
            let has = |sign: u8| text.contains(&(sign as u16));
            let last = text
                .iter()
                .rev()
                .find(|&&unit| unit > 0x20 && unit != b';' as u16);
            level.style = match has(b'(') && has(b')') {
                true => number::PARENTHESES,
                false => style_of(last.copied().unwrap_or(0)),
            };
        }
    }

    /// What changes where the text of a group goes. Says whether the word was one of those.
    fn destination(&mut self, word: &[u8]) -> bool {
        let place = match word {
            b"fonttbl" => Place::Fonts,
            b"colortbl" => Place::Colors,
            b"fldinst" => {
                self.instruction.clear();
                Place::Instruction
            }
            b"fldrslt" => {
                self.state.is_link = self.has_link;
                Place::Body
            }
            b"object" => Place::Object,
            b"result" if self.state.place == Place::Object => Place::Body,
            b"pn" => {
                self.around = (false, 0);
                self.state.paragraph.number_style = 0;
                Place::Numbering
            }
            b"pntxtb" => Place::Before,
            b"pntxta" => Place::After,
            b"listtable" => Place::Lists,
            b"leveltext" => {
                self.level_text.clear();
                Place::LevelText
            }
            b"listoverridetable" => Place::Overrides,
            b"stylesheet" | b"info" | b"pict" | b"header" | b"headerl" | b"headerr"
            | b"headerf" | b"footer" | b"footerl" | b"footerr" | b"footerf" | b"footnote"
            | b"annotation" | b"pntext" | b"listtext" | b"nonshppict" | b"shpinst" | b"falt"
            | b"panose" | b"levelnumbers" | b"listname" | b"filetbl" | b"revtbl" | b"xe"
            | b"tc" | b"bkmkstart" | b"bkmkend" => Place::Nowhere,
            _ => return false,
        };
        self.state.place = place;
        true
    }

    fn word(&mut self, word: &[u8], value: Option<i32>) {
        let is_optional = core::mem::take(&mut self.is_optional);
        if self.state.place == Place::Nowhere || self.destination(word) {
            return;
        }
        if is_optional {
            self.state.place = Place::Nowhere;
            return;
        }
        let number = value.unwrap_or(0);
        match self.state.place {
            Place::Fonts => return self.font_word(word, number),
            Place::Colors => {
                let color = self.color.get_or_insert_default();
                match word {
                    b"red" => color[0] = number as u8,
                    b"green" => color[1] = number as u8,
                    b"blue" => color[2] = number as u8,
                    _ => {}
                }
                return;
            }
            Place::Lists => return self.list_word(word, number),
            Place::Overrides => {
                match word {
                    b"listoverride" => self.overrides.push((0, 0)),
                    b"listid" => self.overrides.last_mut().unwrap_or(&mut (0, 0)).1 = number,
                    b"ls" => self.overrides.last_mut().unwrap_or(&mut (0, 0)).0 = number,
                    _ => {}
                }
                return;
            }
            Place::Numbering => return self.numbering_word(word, number),
            _ => {}
        }
        match word {
            b"ansicpg" if number > 0 => self.page = number as u32,
            b"mac" => self.page = 10000,
            b"pc" => self.page = 437,
            b"pca" => self.page = 850,
            b"deff" => {
                self.default_font = Some(number);
                self.state.letter.height = USUAL_SIZE;
            }
            b"uc" => self.state.fallback = number.clamp(0, 100) as usize,
            b"u" => {
                match self.skipped {
                    0 => self.unit(number as u16),
                    _ => self.skipped -= 1,
                }
                self.skipped = self.state.fallback;
            }
            b"field" => {
                self.state.is_field = true;
                self.has_link = false;
            }
            _ => {
                if !self.sign_word(word) && !self.letter_word(word, value) {
                    self.paragraph_word(word, number);
                }
            }
        }
    }

    /// The words that are a character.
    fn sign_word(&mut self, word: &[u8]) -> bool {
        let unit = match word {
            b"par" | b"sect" | b"page" => END,
            b"row" | b"nestrow" => {
                self.is_cell = false;
                END
            }
            b"cell" | b"nestcell" => {
                if core::mem::replace(&mut self.is_cell, true) {
                    self.write(TAB);
                    self.is_cell = true;
                }
                return true;
            }
            b"line" => LINE,
            b"tab" => TAB,
            b"emdash" => 0x2014,
            b"endash" => 0x2013,
            b"emspace" => 0x2003,
            b"enspace" => 0x2002,
            b"qmspace" => 0x2005,
            b"lquote" => 0x2018,
            b"rquote" => 0x2019,
            b"ldblquote" => 0x201C,
            b"rdblquote" => 0x201D,
            b"bullet" => 0x2022,
            b"zwj" => 0x200D,
            b"zwnj" => 0x200C,
            b"ltrmark" => 0x200E,
            b"rtlmark" => 0x200F,
            _ => return false,
        };
        self.unit(unit);
        true
    }

    fn color_at(&self, index: i32) -> Option<u32> {
        self.colors.get(index as usize).copied().flatten()
    }

    fn letter_word(&mut self, word: &[u8], value: Option<i32>) -> bool {
        const OUTLINE: u32 = 0x200;
        const SHADOW: u32 = 0x400;
        const EMBOSS: u32 = 0x800;
        const IMPRINT: u32 = 0x1000;
        let number = value.unwrap_or(0);
        // Without a number it means yes.
        let on = value != Some(0);
        let mut letter = self.state.letter;
        let underline = |kind: u8| if on { kind } else { 0 };
        match word {
            b"plain" => letter = self.plain,
            b"f" => self.set_font(number, &mut letter),
            b"fs" => letter.height = (value.unwrap_or(24) * 10).clamp(20, 1638 * 20),
            b"b" => letter.set_weight(if on { 700 } else { 400 }),
            b"i" => letter.set(effect::ITALIC, on),
            b"strike" | b"striked" => letter.set(effect::STRIKE_OUT, on),
            b"v" => letter.set(effect::HIDDEN, on),
            b"protect" => letter.set(effect::PROTECTED, on),
            b"caps" => letter.set(effect::CAPITALS, on),
            b"scaps" => letter.set(effect::SMALL_CAPITALS, on),
            b"outl" => letter.set(OUTLINE, on),
            b"shad" => letter.set(SHADOW, on),
            b"embo" => letter.set(EMBOSS, on),
            b"impr" => letter.set(IMPRINT, on),
            b"super" => {
                letter.set(effect::RAISED, false);
                letter.set(effect::SUPERSCRIPT, on);
            }
            b"sub" => {
                letter.set(effect::RAISED, false);
                letter.set(effect::SUBSCRIPT, on);
            }
            b"nosupersub" => letter.set(effect::RAISED, false),
            // In half points.
            b"up" => letter.offset = value.unwrap_or(6) * 10,
            b"dn" => letter.offset = value.unwrap_or(6) * -10,
            b"ul" => letter.set_underline(underline(1)),
            b"ulw" => letter.set_underline(underline(2)),
            b"uldb" => letter.set_underline(underline(3)),
            b"uld" => letter.set_underline(underline(4)),
            b"uldash" => letter.set_underline(underline(5)),
            b"uldashd" => letter.set_underline(underline(6)),
            b"uldashdd" => letter.set_underline(underline(7)),
            b"ulwave" => letter.set_underline(underline(8)),
            b"ulth" => letter.set_underline(underline(9)),
            b"ulhair" => letter.set_underline(underline(10)),
            b"ululdbwave" => letter.set_underline(underline(11)),
            b"ulhwave" => letter.set_underline(underline(12)),
            b"ulthd" => letter.set_underline(underline(13)),
            b"ulthdash" => letter.set_underline(underline(14)),
            b"ulthdashd" => letter.set_underline(underline(15)),
            b"ulthdashdd" => letter.set_underline(underline(16)),
            b"ulldash" => letter.set_underline(underline(17)),
            b"ulthldash" => letter.set_underline(underline(18)),
            b"ulnone" => letter.set_underline(0),
            b"cf" => letter.set_color(self.color_at(number)),
            b"highlight" | b"cb" | b"chcbpat" => letter.set_back(self.color_at(number)),
            b"lang" => letter.language = number as u32,
            b"expndtw" => letter.spacing = number as i16,
            b"expnd" => letter.spacing = (number * 5) as i16,
            b"kerning" => letter.kerning = (number * 10) as u16,
            _ => return false,
        }
        self.state.letter = letter;
        true
    }

    fn paragraph_word(&mut self, word: &[u8], number: i32) {
        const RIGHT: i32 = 2;
        const CENTER: i32 = 1;
        const DECIMAL: i32 = 3;
        let state = &mut self.state;
        match word {
            b"pard" => {
                state.paragraph = Paragraph::default();
                (state.left, state.first) = (0, 0);
                (state.line, state.is_multiple) = (0, false);
                state.tab = 0;
                state.list = (0, 0);
            }
            b"ql" => state.paragraph.alignment = align::LEFT,
            b"qr" => state.paragraph.alignment = align::RIGHT,
            b"qc" => state.paragraph.alignment = align::CENTER,
            b"qj" => state.paragraph.alignment = align::JUSTIFY,
            b"li" | b"lin" => state.left = number,
            b"fi" => state.first = number,
            b"ri" | b"rin" => state.paragraph.right = number,
            b"sb" => state.paragraph.before = number.max(0),
            b"sa" => state.paragraph.after = number.max(0),
            b"sl" => state.line = number,
            b"slmult" => state.is_multiple = number != 0,
            b"tqr" => state.tab = RIGHT,
            b"tqc" => state.tab = CENTER,
            b"tqdec" => state.tab = DECIMAL,
            b"tx" if state.paragraph.tabs.len() < 32 => {
                let kind = core::mem::take(&mut state.tab);
                state.paragraph.tabs.push(number & 0xFF_FFFF | kind << 24);
            }
            b"ls" => state.list.0 = number,
            b"ilvl" => state.list.1 = number.max(0) as usize,
            _ => {}
        }
    }

    fn font_word(&mut self, word: &[u8], value: i32) {
        if word == b"f" {
            self.fonts.push(Font {
                number: value,
                face: 0,
                name: Vec::new(),
                charset: 0,
                pitch: 0,
            });
            return;
        }
        let Some(font) = self.fonts.last_mut() else {
            return;
        };
        const FAMILY: u8 = 0xF0;
        let family = |pitch: u8, family: u8| pitch & !FAMILY | family;
        match word {
            b"fcharset" => font.charset = value as u8,
            b"fprq" => font.pitch = font.pitch & FAMILY | value as u8 & 3,
            b"froman" => font.pitch = family(font.pitch, 0x10),
            b"fswiss" => font.pitch = family(font.pitch, 0x20),
            b"fmodern" => font.pitch = family(font.pitch, 0x30),
            b"fscript" => font.pitch = family(font.pitch, 0x40),
            b"fdecor" => font.pitch = family(font.pitch, 0x50),
            _ => {}
        }
    }

    fn numbering_word(&mut self, word: &[u8], value: i32) {
        let format = &mut self.state.paragraph;
        match word {
            b"pnlvlblt" => format.numbering = number::BULLET,
            b"pnlvlbody" | b"pnlvl" => format.numbering = number::ARABIC,
            b"pnlvlcont" => {
                (format.numbering, format.number_style) = (number::BULLET, number::HIDDEN);
            }
            b"pndec" => format.numbering = number::ARABIC,
            b"pnlcltr" => format.numbering = number::LOWER_LETTER,
            b"pnucltr" => format.numbering = number::UPPER_LETTER,
            b"pnlcrm" => format.numbering = number::LOWER_ROMAN,
            b"pnucrm" => format.numbering = number::UPPER_ROMAN,
            b"pnstart" => format.number_start = value as u16,
            b"pnindent" => format.number_tab = value as u16,
            _ => {}
        }
    }

    fn list_word(&mut self, word: &[u8], value: i32) {
        if word == b"list" {
            self.lists.push(List::default());
        }
        let Some(list) = self.lists.last_mut() else {
            return;
        };
        match word {
            b"listid" => list.id = value,
            b"listlevel" => list.levels.push(Level::default()),
            b"levelnfc" | b"levelnfcn" => {
                if let Some(level) = list.levels.last_mut() {
                    level.numbering = match value {
                        0 => number::ARABIC,
                        1 => number::UPPER_ROMAN,
                        2 => number::LOWER_ROMAN,
                        3 => number::UPPER_LETTER,
                        4 => number::LOWER_LETTER,
                        255 => number::NONE,
                        _ => number::BULLET,
                    };
                }
            }
            b"levelstartat" => {
                if let Some(level) = list.levels.last_mut() {
                    level.start = value as u16;
                }
            }
            _ => {}
        }
    }
}

/// How a number is written depending on what follows it.
fn style_of(sign: u16) -> u16 {
    match char::from_u32(sign as u32) {
        Some(')') => number::PARENTHESIS,
        Some('.') => number::PERIOD,
        _ => number::PLAIN,
    }
}
