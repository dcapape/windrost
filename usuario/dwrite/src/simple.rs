//! Which text is laid out by putting one glyph after another, without analyzing anything.

use crate::features::Usual;
use crate::fonts::Font;
use crate::shape::{self, Kind};
use alloc::vec::Vec;
use unicode_script::{Script, UnicodeScript};

/// What is known about a font in order to tell.
pub struct Judge {
    font: &'static Font,
    /// The features of each script that has already come up. The first three are always there.
    usual: Vec<(Script, Usual)>,
}

impl Judge {
    pub fn new(font: &'static Font) -> Self {
        let usual = [Script::Latin, Script::Greek, Script::Cyrillic]
            .map(|script| (script, Usual::of(font, script)));
        Self {
            font,
            usual: usual.into(),
        }
    }

    /// The glyph of a character, if nothing changes or moves it.
    pub fn glyph(&mut self, c: char) -> Option<u16> {
        let glyph = self.font.glyph(c as u32);
        let at = SIMPLE.partition_point(|(_, last)| *last < c as u32);
        let is_known = SIMPLE.get(at).is_some_and(|(first, _)| *first <= c as u32);
        if glyph == 0 || !is_known || shape::kind(c as u32) != Kind::Glyph {
            return None;
        }
        let script = c.script();
        let is_touched = match script {
            Script::Common => self.usual.iter().take(3).any(|(_, own)| own.touches(glyph)),
            _ => {
                if self.usual.iter().all(|(own, _)| *own != script) {
                    self.usual.push((script, Usual::of(self.font, script)));
                }
                let mut own = self.usual.iter().filter(|(own, _)| *own == script);
                own.any(|(_, own)| own.touches(glyph))
            }
        };
        (!is_touched).then_some(glyph)
    }
}

/// The characters known to need nothing: those that do not join, do not change place and go from
/// left to right.
static SIMPLE: [(u32, u32); 99] = [
    (0x20, 0x7E),
    (0xA0, 0xAC),
    (0xAE, 0x2AF),
    (0x370, 0x377),
    (0x37A, 0x37E),
    (0x384, 0x38A),
    (0x38C, 0x38C),
    (0x38E, 0x3A1),
    (0x3A3, 0x482),
    (0x48A, 0x527),
    (0x531, 0x556),
    (0x561, 0x587),
    (0x589, 0x589),
    (0x10A0, 0x10C5),
    (0x10D0, 0x10FC),
    (0x13A0, 0x13F4),
    (0x1400, 0x169C),
    (0x16A0, 0x16F0),
    (0x18B0, 0x18F5),
    (0x1D00, 0x1DBF),
    (0x1E00, 0x1F15),
    (0x1F18, 0x1F1D),
    (0x1F20, 0x1F45),
    (0x1F48, 0x1F4D),
    (0x1F50, 0x1F57),
    (0x1F59, 0x1F59),
    (0x1F5B, 0x1F5B),
    (0x1F5D, 0x1F5D),
    (0x1F5F, 0x1F7D),
    (0x1F80, 0x1FB4),
    (0x1FB6, 0x1FC4),
    (0x1FC6, 0x1FD3),
    (0x1FD6, 0x1FDB),
    (0x1FDD, 0x1FEF),
    (0x1FF2, 0x1FF4),
    (0x1FF6, 0x1FFE),
    (0x2000, 0x200A),
    (0x2010, 0x2027),
    (0x202F, 0x205F),
    (0x2070, 0x2071),
    (0x2074, 0x208E),
    (0x2090, 0x209C),
    (0x20A0, 0x20BA),
    (0x2100, 0x2189),
    (0x2190, 0x23F3),
    (0x2400, 0x2426),
    (0x2440, 0x244A),
    (0x2460, 0x26FF),
    (0x2701, 0x27CA),
    (0x27CC, 0x27CC),
    (0x27CE, 0x2B4C),
    (0x2B50, 0x2B59),
    (0x2C60, 0x2CEE),
    (0x2CF9, 0x2CFF),
    (0x2E00, 0x2E31),
    (0x2E80, 0x2E99),
    (0x2E9B, 0x2EF3),
    (0x2F00, 0x2FD5),
    (0x2FF0, 0x2FFB),
    (0x3000, 0x3029),
    (0x3030, 0x303F),
    (0x3041, 0x3096),
    (0x309B, 0x30FF),
    (0x3105, 0x312D),
    (0x3131, 0x318E),
    (0x3190, 0x31BA),
    (0x31C0, 0x31E3),
    (0x31F0, 0x321E),
    (0x3220, 0x32FE),
    (0x3300, 0x4DB5),
    (0x4DC0, 0x9FCB),
    (0xA000, 0xA48C),
    (0xA490, 0xA4C6),
    (0xA4D0, 0xA62B),
    (0xA640, 0xA66E),
    (0xA673, 0xA673),
    (0xA67E, 0xA67E),
    (0xA680, 0xA697),
    (0xA720, 0xA78E),
    (0xA790, 0xA791),
    (0xA7A0, 0xA7A9),
    (0xA7FA, 0xA7FF),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFA2D),
    (0xFA30, 0xFA6D),
    (0xFA70, 0xFAD9),
    (0xFB00, 0xFB06),
    (0xFB13, 0xFB17),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE52),
    (0xFE54, 0xFE66),
    (0xFE68, 0xFE6B),
    (0xFF01, 0xFFBE),
    (0xFFC2, 0xFFC7),
    (0xFFCA, 0xFFCF),
    (0xFFD2, 0xFFD7),
    (0xFFDA, 0xFFDC),
    (0xFFE0, 0xFFE6),
    (0xFFE8, 0xFFEE),
];
