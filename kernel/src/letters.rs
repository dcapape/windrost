//! The letters of the console. `build.rs` draws them at compile time; those that are not in the
//! font, and the box-drawing ones, come from `comun::font`.

use comun::font;

pub const WIDTH: usize = 8;
pub const HEIGHT: usize = 16;

/// How much the letter covers each pixel of its cell, from 0 to 255.
pub type Shape = [[u8; WIDTH]; HEIGHT];

static CHARS: &[char] = &include!(concat!(env!("OUT_DIR"), "/letras.rs"));
static SHAPES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/letras.bin"));

pub fn shape(c: char) -> Shape {
    let (rows, _) = SHAPES.as_chunks::<WIDTH>();
    let (shapes, _) = rows.as_chunks::<HEIGHT>();
    if let Ok(index) = CHARS.binary_search(&c) {
        return shapes[index];
    }
    // Each row of that font, which is 8x8, counts as two.
    let bits = font::glyph(c);
    core::array::from_fn(|y| core::array::from_fn(|x| (bits[y / 2] >> x & 1) * 255))
}
