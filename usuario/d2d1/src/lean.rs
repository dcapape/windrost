//! Las imágenes que se dibujan giradas, encogidas o en perspectiva: dónde acaba cada píxel y
//! qué color le toca.

use crate::brush;
use crate::image::outer;
use crate::picture::{CLEAR, Cells, Picture, Pixel, mix, scaled};
use crate::types::{Matrix, Rect};

/// Una transformación con perspectiva: lleva `(x, y, 1)` a `(x, y, w)`, por filas.
#[derive(Clone, Copy)]
pub struct Lean([[f32; 3]; 3]);

impl Lean {
    pub fn new(rows: [[f32; 3]; 3]) -> Self {
        Self(rows)
    }

    pub fn flat(&[a, b, c, d, x, y]: &Matrix) -> Self {
        Self([[a, b, 0.0], [c, d, 0.0], [x, y, 1.0]])
    }

    /// De una de cuatro por cuatro, para lo que está a altura cero.
    pub fn of(m: &[f32; 16]) -> Self {
        Self([
            [m[0], m[1], m[3]],
            [m[4], m[5], m[7]],
            [m[12], m[13], m[15]],
        ])
    }

    /// Primero esta y luego la otra.
    pub fn then(&self, next: &Self) -> Self {
        Self(self.0.map(|row| {
            core::array::from_fn(|at| (0..3).map(|other| row[other] * next.0[other][at]).sum())
        }))
    }

    pub fn invert(&self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.0.map(|row| row.map(|part| part as f64));
        let value = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if value == 0.0 || !value.is_finite() {
            return None;
        }
        let all = [
            [e * i - f * h, c * h - b * i, b * f - c * e],
            [f * g - d * i, a * i - c * g, c * d - a * f],
            [d * h - e * g, b * g - a * h, a * e - b * d],
        ];
        Some(Self(all.map(|row| row.map(|part| (part / value) as f32))))
    }

    /// Dónde acaba un punto. Nada, si queda detrás de quien mira.
    pub fn place(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let part = |at: usize| x * self.0[0][at] + y * self.0[1][at] + self.0[2][at];
        let w = part(2);
        (w > 1e-6).then(|| (part(0) / w, part(1) / w))
    }

    /// Lo que ocupa un rectángulo.
    pub fn around(&self, rect: &Rect) -> Rect {
        let rect = rect.limited();
        let corners = [
            (rect.left, rect.top),
            (rect.right, rect.top),
            (rect.left, rect.bottom),
            (rect.right, rect.bottom),
        ];
        let mut points = alloc::vec::Vec::new();
        for (x, y) in corners {
            match self.place(x, y) {
                Some((x, y)) => points.push(crate::types::Point { x, y }),
                None => return Rect::INFINITE,
            }
        }
        Rect::of(&points)
    }

    /// Una imagen transformada, en unos píxeles. `edges` es lo que se ve de ella, en los suyos.
    /// Con `is_soft`, el borde se funde con el vacío; si no, se corta y se suaviza el corte.
    pub fn sampled(
        &self,
        source: &Picture,
        edges: &Rect,
        cells: Cells,
        how: u32,
        is_soft: bool,
    ) -> Option<Picture> {
        let back = self.invert()?;
        let inside = Rect {
            left: source.area.left as f32,
            top: source.area.top as f32,
            right: source.area.right as f32,
            bottom: source.area.bottom as f32,
        };
        let (soft, hard) = (Rect::INFINITE, edges.within(&inside));
        let edges = if is_soft { &soft } else { &hard };
        Some(Picture::made(cells, |x, y| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let Some((u, v)) = back.place(x, y) else {
                return CLEAR;
            };
            // Lo que cambia de un píxel al siguiente.
            let step = |x: f32, y: f32| {
                let (a, b) = back.place(x, y).unwrap_or((u, v));
                (a - u, b - v)
            };
            let covered = if is_soft {
                1.0
            } else {
                let (right, down) = (step(x + 1.0, y), step(x, y + 1.0));
                let wide = libm::hypotf(right.0, down.0).max(1e-6);
                let high = libm::hypotf(right.1, down.1).max(1e-6);
                let part = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
                let across = part((u - edges.left) / wide).min(part((edges.right - u) / wide));
                let along = part((v - edges.top) / high).min(part((edges.bottom - v) / high));
                across * along
            };
            if covered <= 0.0 {
                return CLEAR;
            }
            scaled(
                pick(source, u, v, how, (!is_soft).then_some(edges)),
                covered,
            )
        }))
    }
}

/// El color de un punto que no cae justo en un píxel. Con `edges`, lo de fuera es como el borde.
pub fn pick(source: &Picture, u: f32, v: f32, how: u32, edges: Option<&Rect>) -> Pixel {
    let limits = edges.map(outer);
    let at = |x: i32, y: i32| match limits {
        Some(limits) if !limits.is_empty() => source.at(
            x.clamp(limits.left, limits.right - 1),
            y.clamp(limits.top, limits.bottom - 1),
        ),
        _ => source.at(x, y),
    };
    if how == 0 {
        // En el borde justo entre dos, el de la izquierda.
        return at(libm::floorf(u) as i32, libm::floorf(v) as i32);
    }
    let (left, top) = (libm::floorf(u - 0.5), libm::floorf(v - 0.5));
    let (right, down) = (u - 0.5 - left, v - 0.5 - top);
    let (left, top) = (left as i32, top as i32);
    if how == 2 || how == brush::BEST {
        return cubic(at, (left, top), (right, down));
    }
    mix(
        mix(at(left, top), at(left + 1, top), right),
        mix(at(left, top + 1), at(left + 1, top + 1), right),
        down,
    )
}

/// Con los dieciséis de alrededor, con la curva de Catmull y Rom.
fn cubic(
    at: impl Fn(i32, i32) -> Pixel,
    (left, top): (i32, i32),
    (right, down): (f32, f32),
) -> Pixel {
    let weights = |t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        [
            (-t + 2.0 * t2 - t3) / 2.0,
            (2.0 - 5.0 * t2 + 3.0 * t3) / 2.0,
            (t + 4.0 * t2 - 3.0 * t3) / 2.0,
            (t3 - t2) / 2.0,
        ]
    };
    let (across, along) = (weights(right), weights(down));
    let mut all = CLEAR;
    for (y, along) in along.iter().enumerate() {
        for (x, across) in across.iter().enumerate() {
            let pixel = at(left + x as i32 - 1, top + y as i32 - 1);
            for (sum, part) in all.iter_mut().zip(pixel) {
                *sum += part * across * along;
            }
        }
    }
    all
}

/// Cómo acaba la imagen (`D2D1_BORDER_MODE`).
#[derive(Clone, Copy, PartialEq)]
pub enum Border {
    /// Se funde con el vacío.
    Soft,
    /// Se corta, y el último píxel sigue igual hasta el corte.
    Hard,
}

impl Border {
    pub fn of(mode: u32) -> Self {
        match mode {
            0 => Self::Soft,
            _ => Self::Hard,
        }
    }
}

fn is_cubic(how: u32) -> bool {
    matches!(how, 2 | 5)
}

/// Los píxeles que ocupa algo ya transformado.
pub fn placed(lean: &Lean, area: &Rect, how: u32, border: Border) -> Rect {
    if area.is_empty() {
        return Rect::default();
    }
    if area.left.is_infinite() || area.top.is_infinite() {
        return Rect::INFINITE;
    }
    // Hasta dónde llega el último píxel al mezclarse.
    let reach = match border {
        Border::Hard => 0.0,
        Border::Soft if how == 0 => 0.0,
        Border::Soft if is_cubic(how) => 1.5,
        Border::Soft => 0.5,
    };
    centers(&lean.around(&area.grown(reach, reach)), border)
}

/// Los píxeles que tienen el centro dentro.
///
/// El que cae justo en el borde de la izquierda cuenta si la imagen se corta ahí, y si se funde
/// ya no tiene nada.
fn centers(rect: &Rect, border: Border) -> Rect {
    /// Lo que falla la cuenta.
    const LITTLE: f32 = 1e-3;
    let side = if border == Border::Hard {
        -LITTLE
    } else {
        LITTLE
    };
    Rect {
        left: libm::floorf(rect.left + 0.5 + side),
        top: libm::floorf(rect.top + 0.5 + side),
        right: libm::ceilf(rect.right - 0.5 - LITTLE),
        bottom: libm::ceilf(rect.bottom - 0.5 - LITTLE),
    }
}

/// Un trozo de algo transformado. `make` da un trozo de lo de antes, que ocupa `area`.
pub fn lean_with(
    make: &dyn Fn(Cells) -> Result<Picture, i32>,
    area: &Rect,
    lean: &Lean,
    cells: Cells,
    how: u32,
    border: Border,
) -> Result<Picture, i32> {
    let Some(back) = lean.invert() else {
        return Ok(Picture::new(cells));
    };
    let target = Rect {
        left: cells.left as f32,
        top: cells.top as f32,
        right: cells.right as f32,
        bottom: cells.bottom as f32,
    };
    let edges = outer(area);
    let source = make(outer(&back.around(&target)).grown(3, 3).within(&edges))?;
    let limits = (border == Border::Hard).then_some(area);
    Ok(Picture::made(cells, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let Some((u, v)) = back.place(x, y) else {
            return CLEAR;
        };
        if let Some(area) = limits {
            /// Lo que falla la cuenta.
            const LITTLE: f32 = 1e-3;
            let is_across = u > area.left - LITTLE && u < area.right - LITTLE;
            if !is_across || v < area.top - LITTLE || v > area.bottom - LITTLE {
                return CLEAR;
            }
        }
        let one = |u, v| pick(&source, u, v, if how == 5 { 2 } else { how }, limits);
        if how < 3 {
            return one(u, v);
        }
        // Al encoger, se mira todo lo que cae en el píxel, y no solo el centro.
        let step = |x, y| {
            let (a, b) = back.place(x, y).unwrap_or((u, v));
            (a - u, b - v)
        };
        let (across, along) = (step(x + 1.0, y), step(x, y + 1.0));
        let count = |(a, b): (f32, f32)| {
            const MOST: f32 = 16.0;
            libm::ceilf(libm::hypotf(a, b) - 0.01).clamp(1.0, MOST) as i32
        };
        let (wide, high) = (count(across), count(along));
        let mut sum = CLEAR;
        for row in 0..high {
            for column in 0..wide {
                let share = |at: i32, all: i32| (at as f32 + 0.5) / all as f32 - 0.5;
                let (right, down) = (share(column, wide), share(row, high));
                let pixel = one(
                    u + across.0 * right + along.0 * down,
                    v + across.1 * right + along.1 * down,
                );
                for (sum, part) in sum.iter_mut().zip(pixel) {
                    *sum += part;
                }
            }
        }
        scaled(sum, 1.0 / (wide * high) as f32)
    }))
}
