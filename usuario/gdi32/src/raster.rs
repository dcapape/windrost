//! Pasa unas figuras a píxeles suavizados: cuánto tapan de cada uno.

use crate::matrix::Spot;
use crate::path::Line;
use alloc::vec::Vec;
use comun::window::Rect;

/// El rectángulo de píxeles que tocan.
pub fn bounds(lines: &[Line]) -> Rect {
    let points = || lines.iter().flat_map(|line| line.points.iter());
    if points().next().is_none() {
        return Rect::default();
    }
    let least = |of: fn(&Spot) -> f64| points().map(of).fold(f64::MAX, f64::min);
    let most = |of: fn(&Spot) -> f64| points().map(of).fold(f64::MIN, f64::max);
    Rect::new(
        libm::floor(least(|p| p.0)) as i32,
        libm::floor(least(|p| p.1)) as i32,
        libm::ceil(most(|p| p.0)) as i32,
        libm::ceil(most(|p| p.1)) as i32,
    )
}

/// Cuánto tapan de cada píxel de `area`, de 0 a 1, por filas.
pub fn cover(lines: &[Line], area: &Rect) -> Vec<f32> {
    let columns = area.width().max(0) as usize;
    let rows = area.height().max(0) as usize;
    // Una columna más, para lo que queda a la derecha del último.
    let mut changes = alloc::vec![0.0; (columns + 1) * rows];
    let place = |(x, y): Spot| (x - area.left as f64, y - area.top as f64);
    for line in lines {
        for (at, &from) in line.points.iter().enumerate() {
            let to = line.points[(at + 1) % line.points.len()];
            edge(&mut changes, (columns, rows), place(from), place(to));
        }
    }
    let mut covered = Vec::with_capacity(columns * rows);
    for row in changes.chunks_exact(columns + 1) {
        let mut total = 0.0;
        covered.extend(row[..columns].iter().map(|change| {
            total += change;
            f64::abs(total).min(1.0) as f32
        }));
    }
    covered
}

/// Apunta en cada fila lo que una recta cambia lo tapado a partir de cada columna.
fn edge(changes: &mut [f64], (columns, rows): (usize, usize), a: Spot, b: Spot) {
    if a.1 == b.1 {
        return;
    }
    let (direction, from, to) = if a.1 < b.1 { (1.0, a, b) } else { (-1.0, b, a) };
    let slope = (to.0 - from.0) / (to.1 - from.1);
    let x_at = |y: f64| from.0 + (y - from.1) * slope;
    let first = libm::floor(from.1).max(0.0) as usize;
    let last = (libm::ceil(to.1).max(0.0) as usize).min(rows);
    for row in first..last {
        let top = from.1.max(row as f64);
        let bottom = to.1.min((row + 1) as f64);
        let mut add = |column: f64, amount: f64| {
            let column = (column.max(0.0) as usize).min(columns);
            changes[row * (columns + 1) + column] += amount * direction;
        };
        // Lo que se sale por un lado cuenta entero en el borde.
        let limit = |x: f64| x.clamp(0.0, columns as f64);
        let (start, end) = (limit(x_at(top)), limit(x_at(bottom)));
        let (left, right) = (start.min(end), start.max(end));
        // Se parte por las columnas que cruza.
        let mut x = left;
        loop {
            let column = libm::floor(x);
            let next = right.min(column + 1.0);
            let part = if right > left {
                (next - x) / (right - left)
            } else {
                1.0
            };
            let height = (bottom - top) * part;
            // Lo que queda a la izquierda de la recta dentro de su columna.
            let inside = (x + next) / 2.0 - column;
            add(column, height * (1.0 - inside));
            add(column + 1.0, height * inside);
            if next >= right {
                break;
            }
            x = next;
        }
    }
}
