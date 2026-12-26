//! Las letras de la consola. Las dibuja `build.rs` al compilar; las que no están en
//! la fuente, y los recuadros, salen de `comun::font`.

use comun::font;

pub const WIDTH: usize = 8;
pub const HEIGHT: usize = 16;

/// Cuánto tapa la letra cada píxel de su celda, de 0 a 255.
pub type Shape = [[u8; WIDTH]; HEIGHT];

static CHARS: &[char] = &include!(concat!(env!("OUT_DIR"), "/letras.rs"));
static SHAPES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/letras.bin"));

pub fn shape(c: char) -> Shape {
    let (rows, _) = SHAPES.as_chunks::<WIDTH>();
    let (shapes, _) = rows.as_chunks::<HEIGHT>();
    if let Ok(index) = CHARS.binary_search(&c) {
        return shapes[index];
    }
    // Cada fila de esa fuente, de 8x8, vale por dos.
    let bits = font::glyph(c);
    core::array::from_fn(|y| core::array::from_fn(|x| (bits[y / 2] >> x & 1) * 255))
}
