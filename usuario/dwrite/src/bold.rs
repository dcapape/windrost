//! The bold of a font that has none of its own.

use crate::fonts::Font;
use crate::thick::{PART, thick};
use ttf_parser::{GlyphId, OutlineBuilder};

/// The outline of a glyph, thickened if it has to be simulated.
pub fn outline(font: &Font, glyph: u16, target: &mut dyn OutlineBuilder) {
    let glyph = GlyphId(glyph);
    match font.is_bold_simulated {
        true => thick(&font.face, glyph, target),
        false => {
            font.face.outline_glyph(glyph, &mut Builder(target));
        }
    }
}

struct Builder<'a>(&'a mut dyn OutlineBuilder);

impl OutlineBuilder for Builder<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.curve_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

/// How much it grows, in units of the file.
pub fn growth(font: &Font) -> u16 {
    match font.is_bold_simulated {
        true => (font.units() / PART + 0.5) as u16,
        false => 0,
    }
}

/// And in pixels, which are always whole.
pub fn pixels(font: &Font, scale: f32) -> i32 {
    match font.is_bold_simulated {
        true => ((font.units() / PART * scale + 0.5) as i32).max(1),
        false => 0,
    }
}
