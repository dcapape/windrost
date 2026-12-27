//! Qué parte de cada píxel tapan unos polígonos.
//!
//! Con los bordes suavizados se mira, como GDI+, una cuadrícula de 8 puntos de ancho por 4 de
//! alto en cada píxel. Sin suavizar, solo su centro.

use crate::Point;
use alloc::vec::Vec;

/// Un rectángulo de píxeles: izquierda, arriba, derecha y abajo, estos dos sin contar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn within(&self, other: &Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    pub fn width(&self) -> usize {
        (self.right - self.left).max(0) as usize
    }

    /// Los píxeles que tocan esos polígonos.
    pub fn around(polygons: &[Vec<Point>]) -> Self {
        let bounds = crate::Rect::around(polygons.iter().flatten().copied());
        Self {
            left: libm::floorf(bounds.x) as i32,
            top: libm::floorf(bounds.y) as i32,
            right: (libm::ceilf(bounds.right()) as i32).saturating_add(1),
            bottom: (libm::ceilf(bounds.bottom()) as i32).saturating_add(1),
        }
    }
}

/// Columnas y filas que se miran en cada píxel.
const FINE: (i32, i32) = (8, 4);
const COARSE: (i32, i32) = (1, 1);

struct Edge {
    top: f32,
    bottom: f32,
    /// Dónde corta la fila cero, y lo que avanza por fila.
    x: f32,
    slope: f32,
    direction: i32,
}

/// Da cada fila de `area` con algo tapado, de 0 a 255 por píxel. Los polígonos se cierran
/// solos, y el píxel (0, 0) va de 0 a 1.
pub fn cover(
    polygons: &[Vec<Point>],
    is_winding: bool,
    is_smooth: bool,
    area: &Area,
    mut row_done: impl FnMut(i32, &mut [u8]),
) {
    let (across, down) = if is_smooth { FINE } else { COARSE };
    /// Los puntos se redondean, para que un error de cálculo no cambie nada.
    const STEP: f32 = 256.0;
    let snap = |point: &Point| {
        Point::new(
            libm::roundf(point.x * STEP) / STEP,
            libm::roundf(point.y * STEP) / STEP,
        )
    };
    let mut edges = Vec::new();
    for polygon in polygons {
        let next = polygon.iter().cycle().skip(1);
        for (a, b) in polygon.iter().map(snap).zip(next.map(snap)) {
            if a.y == b.y {
                continue;
            }
            let (direction, from, to) = if a.y < b.y { (1, a, b) } else { (-1, b, a) };
            let slope = (to.x - from.x) / (to.y - from.y);
            edges.push(Edge {
                top: from.y,
                bottom: to.y,
                x: from.x - from.y * slope,
                slope,
                direction,
            });
        }
    }
    edges.sort_unstable_by(|a, b| a.top.total_cmp(&b.top));

    let width = area.width();
    let whole = across * down;
    // Lo que cambia lo tapado a partir de cada píxel, y lo que solo es suyo.
    let mut change = alloc::vec![0i32; width + 1];
    let mut alone = alloc::vec![0i32; width + 1];
    let mut row = alloc::vec![0u8; width];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    let (mut waiting, mut active) = (0, Vec::<usize>::new());
    for y in area.top..area.bottom {
        let mut is_touched = false;
        for part in 0..down {
            let level = y as f32 + (part as f32 + 0.5) / down as f32;
            while edges.get(waiting).is_some_and(|edge| edge.top <= level) {
                active.push(waiting);
                waiting += 1;
            }
            active.retain(|&index| edges[index].bottom > level);
            crossings.clear();
            crossings.extend(active.iter().map(|&index| {
                let edge = &edges[index];
                (edge.x + level * edge.slope, edge.direction)
            }));
            crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

            let mut turns = 0;
            let mut start = 0.0;
            for &(x, direction) in &crossings {
                let was_inside = turns != 0;
                turns = if is_winding {
                    turns + direction
                } else {
                    turns ^ 1
                };
                match (was_inside, turns != 0) {
                    (false, true) => start = x,
                    (true, false) => {
                        // De puntos dentro del píxel a puntos desde el borde de `area`.
                        let place = |x: f32| {
                            let x = (x - area.left as f32) * across as f32 - 0.5;
                            libm::ceilf(x).clamp(0.0, (width as i32 * across) as f32) as i32
                        };
                        let (from, to) = (place(start), place(x));
                        if from >= to {
                            continue;
                        }
                        is_touched = true;
                        let (first, last) = ((from / across) as usize, (to / across) as usize);
                        if first == last {
                            alone[first] += to - from;
                        } else {
                            alone[first] += across - from % across;
                            change[first + 1] += across;
                            change[last] -= across;
                            alone[last] += to % across;
                        }
                    }
                    _ => {}
                }
            }
        }
        if !is_touched {
            continue;
        }
        let mut total = 0;
        for (index, pixel) in row.iter_mut().enumerate() {
            total += change[index];
            let points = (total + alone[index]).min(whole);
            *pixel = ((points * 255 * 2 + whole) / (whole * 2)) as u8;
        }
        change.fill(0);
        alone.fill(0);
        row_done(y, &mut row);
    }
}
