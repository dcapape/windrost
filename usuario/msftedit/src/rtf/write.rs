//! Escribe RTF.

use crate::document::{END, LINE, TAB};
use crate::format::{Letter, Paragraph, align, effect, number};
use crate::layout::number_text;
use crate::rich::Rich;
use alloc::vec::Vec;
use core::fmt::Write;

struct Output(Vec<u8>);

impl Write for Output {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

/// What is used, in the order in which it is numbered.
struct Tables {
    fonts: Vec<(u16, u8, u8)>,
    colors: Vec<u32>,
}

/// Which part of a link is being written.
#[derive(Clone, Copy, PartialEq)]
enum Field {
    None,
    Instruction,
    Result,
}

/// Writes the text between two positions.
pub fn write(rich: &Rich, from: usize, to: usize) -> Vec<u8> {
    let document = &rich.document;
    let mut tables = Tables {
        fonts: Vec::new(),
        colors: Vec::new(),
    };
    for (_, _, letter) in document.letters(from, to) {
        tables.font(&letter);
        for (color, auto) in [
            (letter.color, effect::AUTO_COLOR),
            (letter.back, effect::AUTO_BACK),
        ] {
            if !letter.has(auto) && !tables.colors.contains(&color) {
                tables.colors.push(color);
            }
        }
    }
    if tables.fonts.is_empty() {
        tables.font(&rich.normal);
    }
    let mut output = Output(Vec::new());
    // Writing to memory does not fail.
    let _ = output.all(rich, &tables, from, to);
    output.0
}

impl Tables {
    fn font(&mut self, letter: &Letter) -> usize {
        let key = (letter.face, letter.charset, letter.pitch);
        let at = self.fonts.iter().position(|&font| font == key);
        at.unwrap_or_else(|| {
            self.fonts.push(key);
            self.fonts.len() - 1
        })
    }

    /// Colors start at 1: zero is that of the window.
    fn color(&self, color: u32) -> usize {
        let at = self.colors.iter().position(|&other| other == color);
        at.map_or(0, |at| at + 1)
    }
}

impl Output {
    fn all(&mut self, rich: &Rich, tables: &Tables, from: usize, to: usize) -> core::fmt::Result {
        let document = &rich.document;
        write!(self, "{{\\rtf1\\ansi\\ansicpg1252\\deff0{{\\fonttbl")?;
        for (index, &(face, charset, pitch)) in tables.fonts.iter().enumerate() {
            let family = match pitch >> 4 {
                1 => "froman",
                2 => "fswiss",
                3 => "fmodern",
                4 => "fscript",
                5 => "fdecor",
                _ => "fnil",
            };
            write!(self, "{{\\f{index}\\{family}")?;
            if pitch & 3 != 0 {
                write!(self, "\\fprq{}", pitch & 3)?;
            }
            write!(self, "\\fcharset{charset} ")?;
            let name = rich.faces.name(face);
            let end = name
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(name.len());
            self.text(&name[..end])?;
            write!(self, ";}}")?;
        }
        write!(self, "}}\r\n")?;
        if !tables.colors.is_empty() {
            write!(self, "{{\\colortbl ;")?;
            for color in &tables.colors {
                let [red, green, blue, _] = color.to_le_bytes();
                write!(self, "\\red{red}\\green{green}\\blue{blue};")?;
            }
            write!(self, "}}\r\n")?;
        }
        write!(self, "{{\\*\\generator msftedit de windrost;}}\\uc1\r\n")?;

        let mut place = from;
        while place < to {
            let index = document.paragraph_of(place);
            let end = document.paragraph_end(index).min(to);
            let format = document.paragraph(index);
            if format.numbering != number::NONE && document.starts_paragraph(place) {
                // For whoever does not understand lists. This is where Windows gets how the numbers
                // are written.
                write!(self, "{{\\pntext\\f0 ")?;
                self.text(&number_text(document, index))?;
                write!(self, "\\tab}}")?;
            }
            self.paragraph(format)?;
            self.letters(rich, tables, place, end)?;
            if document.text()[end - 1] == END {
                write!(self, "\\par\r\n")?;
            }
            place = end;
        }
        write!(self, "}}\r\n")
    }

    fn paragraph(&mut self, format: &Paragraph) -> core::fmt::Result {
        write!(self, "\\pard")?;
        if format.numbering != number::NONE {
            let kind = match format.numbering {
                _ if format.number_style & 0xF00 == number::HIDDEN => "lvlcont",
                number::BULLET => "lvlblt",
                number::LOWER_LETTER => "lvlbody\\pnlcltr",
                number::UPPER_LETTER => "lvlbody\\pnucltr",
                number::LOWER_ROMAN => "lvlbody\\pnlcrm",
                number::UPPER_ROMAN => "lvlbody\\pnucrm",
                _ => "lvlbody\\pndec",
            };
            write!(self, "{{\\*\\pn\\pn{kind}\\pnindent{}", format.number_tab)?;
            if format.number_start != 0 {
                write!(self, "\\pnstart{}", format.number_start)?;
            }
            let (before, after) = match (format.numbering, format.number_style & 0xF00) {
                (number::BULLET, _) => ("\\'B7", ""),
                (_, number::PARENTHESIS) => ("", ")"),
                (_, number::PARENTHESES) => ("(", ")"),
                (_, number::PERIOD) => ("", "."),
                _ => ("", ""),
            };
            if !before.is_empty() {
                write!(self, "{{\\pntxtb{before}}}")?;
            }
            if !after.is_empty() {
                write!(self, "{{\\pntxta{after}}}")?;
            }
            write!(self, "}}")?;
        }
        for (word, value) in [
            ("fi", -format.offset),
            ("li", format.start + format.offset),
            ("ri", format.right),
            ("sb", format.before),
            ("sa", format.after),
        ] {
            if value != 0 {
                write!(self, "\\{word}{value}")?;
            }
        }
        match format.rule {
            1 => write!(self, "\\sl360\\slmult1")?,
            2 => write!(self, "\\sl480\\slmult1")?,
            3 if format.line > 0 => write!(self, "\\sl{}\\slmult0", format.line)?,
            4 if format.line > 0 => write!(self, "\\sl-{}\\slmult0", format.line)?,
            5 if format.line > 0 => write!(self, "\\sl{}\\slmult1", format.line * 12)?,
            _ => {}
        }
        for &tab in &format.tabs {
            match tab >> 24 & 0xF {
                1 => write!(self, "\\tqc")?,
                2 => write!(self, "\\tqr")?,
                3 => write!(self, "\\tqdec")?,
                _ => {}
            }
            write!(self, "\\tx{}", tab & 0xFF_FFFF)?;
        }
        match format.alignment {
            align::RIGHT => write!(self, "\\qr"),
            align::CENTER => write!(self, "\\qc"),
            align::JUSTIFY => write!(self, "\\qj"),
            _ => Ok(()),
        }
    }

    fn letters(
        &mut self,
        rich: &Rich,
        tables: &Tables,
        from: usize,
        to: usize,
    ) -> core::fmt::Result {
        let document = &rich.document;
        let mut field = Field::None;
        for (from, to, letter) in document.letters(from, to) {
            let is_fixed = letter.has(effect::FIXED_LINK);
            let next = match (is_fixed, letter.has(effect::HIDDEN), field) {
                (true, true, _) => Field::Instruction,
                // The visible part of a partial link is left as ordinary text.
                (true, false, Field::Instruction | Field::Result) => Field::Result,
                _ => Field::None,
            };
            if next != field {
                match (field, next) {
                    (Field::Instruction, Field::Result) => write!(self, "}}}}{{\\fldrslt{{")?,
                    (Field::Instruction, _) => write!(self, "}}}}}}")?,
                    (Field::Result, _) => write!(self, "}}}}}}")?,
                    _ => {}
                }
                if next == Field::Instruction {
                    write!(self, "{{\\field{{\\*\\fldinst{{")?;
                }
            }
            field = next;
            let text = &document.text()[from..to];
            // The end of the paragraph is written by the caller.
            let text = text.strip_suffix(&[END]).unwrap_or(text);
            if field == Field::Instruction {
                self.text(text)?;
                continue;
            }
            self.letter(tables, &letter)?;
            self.text(text)?;
        }
        match field {
            Field::None => Ok(()),
            Field::Instruction => write!(self, "}}}}}}"),
            Field::Result => write!(self, "}}}}}}"),
        }
    }

    fn letter(&mut self, tables: &Tables, letter: &Letter) -> core::fmt::Result {
        const UNDERLINES: [&str; 19] = [
            "ul",
            "ul",
            "ulw",
            "uldb",
            "uld",
            "uldash",
            "uldashd",
            "uldashdd",
            "ulwave",
            "ulth",
            "ulhair",
            "ululdbwave",
            "ulhwave",
            "ulthd",
            "ulthdash",
            "ulthdashd",
            "ulthdashdd",
            "ulldash",
            "ulthldash",
        ];
        let key = (letter.face, letter.charset, letter.pitch);
        let font = tables.fonts.iter().position(|&font| font == key);
        write!(
            self,
            "\\plain\\f{}\\fs{}",
            font.unwrap_or(0),
            (letter.height + 5) / 10
        )?;
        for (effect, word) in [
            (effect::BOLD, "b"),
            (effect::ITALIC, "i"),
            (effect::STRIKE_OUT, "strike"),
            (effect::PROTECTED, "protect"),
            (effect::HIDDEN, "v"),
            (effect::CAPITALS, "caps"),
            (effect::SMALL_CAPITALS, "scaps"),
            (effect::SUPERSCRIPT, "super"),
            (effect::SUBSCRIPT, "sub"),
        ] {
            if letter.has(effect) {
                write!(self, "\\{word}")?;
            }
        }
        if letter.has(effect::UNDERLINE) {
            let word = UNDERLINES.get(letter.underline as usize);
            write!(self, "\\{}", word.copied().unwrap_or("ul"))?;
        }
        if !letter.has(effect::AUTO_COLOR) {
            write!(self, "\\cf{}", tables.color(letter.color))?;
        }
        if !letter.has(effect::AUTO_BACK) {
            write!(self, "\\highlight{}", tables.color(letter.back))?;
        }
        match letter.offset / 10 {
            0 => {}
            up @ 1.. => write!(self, "\\up{up}")?,
            down => write!(self, "\\dn{}", -down)?,
        }
        if letter.spacing != 0 {
            write!(self, "\\expndtw{}", letter.spacing)?;
        }
        if letter.kerning != 0 {
            write!(self, "\\kerning{}", letter.kerning / 10)?;
        }
        if letter.language != 0 {
            write!(self, "\\lang{}", letter.language & 0xFFFF)?;
        }
        write!(self, " ")
    }

    fn text(&mut self, text: &[u16]) -> core::fmt::Result {
        for &unit in text {
            match unit {
                END => write!(self, "\\par ")?,
                LINE => write!(self, "\\line ")?,
                TAB => write!(self, "\\tab ")?,
                0x5C | 0x7B | 0x7D => write!(self, "\\{}", unit as u8 as char)?,
                0x20..0x7F => self.0.push(unit as u8),
                0..0x20 => {}
                // With a sign for whoever cannot read them.
                _ => write!(self, "\\u{}?", unit as i16)?,
            }
        }
        Ok(())
    }
}
