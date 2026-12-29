//! Letters that the program places one by one.

use crate::brush::Brush;
use crate::font::Font;
use crate::graphics::Graphics;
use crate::matrix::{Matrix, or_same};
use crate::path::{Path, WINDING};
use crate::string::add_glyph;
use crate::{Point, Rect, Result, api, at, list, put};
use alloc::vec::Vec;

/// `DriverStringOptions`: the text has characters, not numbers of the letters of the font.
const CHARACTERS: i32 = 1;
const VERTICAL: i32 = 2;
/// Only the place of the first one is given.
pub const REALIZED: i32 = 4;

struct Placed<'a> {
    font: &'a Font,
    size: f32,
    /// The number of each letter, and where its pen goes.
    glyphs: Vec<(u16, Point)>,
    is_vertical: bool,
    matrix: Matrix,
}

impl<'a> Placed<'a> {
    /// There have to be as many places as `count_of` says.
    fn new(
        units: &[u16],
        font: &'a Font,
        density: f32,
        places: &[Point],
        flags: i32,
        matrix: Matrix,
    ) -> Self {
        let size = font.pixels(density);
        let is_chained = flags & REALIZED != 0;
        let mut pen = places.first().copied().unwrap_or_default();
        let place = |(index, &unit): (usize, &u16)| {
            let glyph = match flags & CHARACTERS {
                0 => unit,
                _ => font.face.glyph(unit as u32),
            };
            let place = if is_chained { pen } else { places[index] };
            pen.x += font.face.advance(glyph) as f32 * size / font.face.units();
            (glyph, place)
        };
        Self {
            font,
            size,
            glyphs: units.iter().enumerate().map(place).collect(),
            is_vertical: flags & VERTICAL != 0,
            // It is only for the letters, not for where they are.
            matrix,
        }
    }

    fn scale(&self) -> f32 {
        self.size / self.font.face.units()
    }

    /// How a letter that is at the origin is seen in its place.
    fn placed(&self, place: Point) -> Matrix {
        // Lying down, the middle of the line is what goes through its place.
        let (ascent, descent, _) = self.font.face.line();
        let middle = (ascent as f32 - descent as f32) * self.scale() / 2.0;
        let turned = match self.is_vertical {
            true => Matrix::moving(0.0, middle).then(&Matrix::turning(90.0)),
            false => Matrix::SAME,
        };
        turned
            .then(&self.matrix)
            .then(&Matrix::moving(place.x, place.y))
    }

    fn path(&self) -> Path {
        let mut path = Path::new(WINDING);
        for &(glyph, place) in &self.glyphs {
            let mut own = Path::new(WINDING);
            add_glyph(&mut own, self.font, glyph, self.scale());
            own.transform(&self.placed(place));
            path.append(&own, false);
        }
        path
    }

    fn bounds(&self) -> Rect {
        let (ascent, descent, _) = self.font.face.line();
        let [ascent, descent] = [ascent, descent].map(|units| units as f32 * self.scale());
        let corners = self.glyphs.iter().flat_map(|&(glyph, place)| {
            let advance = self.font.face.advance(glyph) as f32 * self.scale();
            let placed = self.placed(place);
            [
                (0.0, -ascent),
                (advance, -ascent),
                (advance, descent),
                (0.0, descent),
            ]
            .map(|(x, y)| placed.apply(Point::new(x, y)))
        });
        Rect::around(corners)
    }
}

/// How many places are given for some letters.
fn count_of(length: usize, flags: i32) -> usize {
    match flags & REALIZED {
        0 => length,
        _ => length.min(1),
    }
}

pub fn draw(
    graphics: &mut Graphics,
    text: &[u16],
    font: &Font,
    brush: &Brush,
    places: &[Point],
    flags: i32,
    matrix: &Matrix,
) -> Result {
    if places.len() < count_of(text.len(), flags) {
        return Err(crate::Failure::InvalidParameter);
    }
    if graphics.is_recording() {
        return graphics.record(
            |recorder| recorder.glyphs(text, font, brush, places, flags, matrix),
            |shadow| draw(shadow, text, font, brush, places, flags, matrix),
        );
    }
    let placed = Placed::new(text, font, graphics.density, places, flags, *matrix);
    graphics.fill_text(&placed.path(), brush)
}

api! {
    fn GdipDrawDriverString(
        graphics: *mut Graphics, text: *const u16, length: i32, font: *mut Font,
        brush: *mut Brush, places: *const Point, flags: i32, matrix: *const Matrix,
    ) {
        let (graphics, brush, font) = (at(graphics)?, at(brush)?, at(font)?);
        let text = match length {
            -1 => crate::string::units(text, length)?,
            _ => list(text, length)?,
        };
        let places = list(places, count_of(text.len(), flags) as i32)?;
        draw(graphics, text, font, brush, places, flags, &or_same(matrix))?;
    }

    fn GdipMeasureDriverString(
        graphics: *mut Graphics, text: *const u16, length: i32, font: *mut Font,
        places: *const Point, flags: i32, matrix: *const Matrix, target: *mut Rect,
    ) {
        let density = at(graphics)?.density;
        let text = match length {
            -1 => crate::string::units(text, length)?,
            _ => list(text, length)?,
        };
        let places = list(places, count_of(text.len(), flags) as i32)?;
        let placed = Placed::new(text, at(font)?, density, places, flags, or_same(matrix));
        put(target, placed.bounds())?;
    }
}
