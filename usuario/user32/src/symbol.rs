//! El símbolo de un mensaje: un círculo o un triángulo con un signo. Lo comparten
//! `MessageBox` y el `TaskDialog` de `comctl32`.

pub const SIZE: i32 = 32;

/// Los números son los de `MessageBox`.
pub const WRONG: u32 = 0x10;
pub const QUESTION: u32 = 0x20;
pub const WARNING: u32 = 0x30;
pub const NOTE: u32 = 0x40;

pub struct Symbol {
    pub color: u32,
    pub sign: u16,
    pub sign_color: u32,
    /// Lo que baja el signo.
    pub sign_top: i32,
    /// La mitad de lo que ocupa cada fila, desde el centro.
    pub halves: [i32; SIZE as usize],
}

/// Lo que no se conoce es una nota.
pub fn symbol(kind: u32) -> Symbol {
    let (color, sign) = match kind {
        WRONG => (0x23_11E8, b'x'),
        QUESTION => (0xD7_7800, b'?'),
        WARNING => (0x00_B9FF, b'!'),
        _ => (0xD7_7800, b'i'),
    };
    let is_triangle = kind == WARNING;
    Symbol {
        color,
        sign: sign as u16,
        sign_color: if is_triangle { 0 } else { 0xFF_FFFF },
        sign_top: if is_triangle { 5 } else { 0 },
        halves: core::array::from_fn(|row| {
            let row = row as i32;
            match is_triangle {
                true => row / 2,
                // Del círculo, la mitad de la cuerda de esa fila.
                false => {
                    let from_middle = 2 * row - (SIZE - 1);
                    ((SIZE * SIZE - from_middle * from_middle).max(0) as u32).isqrt() as i32 / 2
                }
            }
        }),
    }
}
