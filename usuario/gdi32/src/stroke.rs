//! El contorno de lo que pinta un lápiz ancho al pasar por una línea.

use crate::matrix::Spot;
use crate::objects::Pen;
use crate::path::Line;
use alloc::vec::Vec;
use core::f64::consts::PI;

#[derive(Clone, Copy, PartialEq)]
enum Cap {
    Round,
    Square,
    Flat,
}

#[derive(Clone, Copy, PartialEq)]
enum Join {
    Round,
    Bevel,
    Miter,
}

pub struct Stroke {
    /// La mitad del ancho.
    half: f64,
    cap: Cap,
    join: Join,
    miter: f64,
    /// Tramos pintados y huecos, en píxeles. Vacía si es continuo.
    dashes: Vec<f64>,
}

impl Stroke {
    /// El de un lápiz, o `None` si pinta líneas de un píxel. `growth` es lo que agranda la
    /// transformación.
    pub fn of(pen: &Pen, growth: f64, miter: f32) -> Option<Self> {
        let width = pen.width as f64 * growth;
        if width < 1.5 || (pen.extended && !pen.geometric) {
            return None;
        }
        // Los tramos de siempre van en anchos del lápiz; los del programa, en unidades. Los de
        // `CreatePen` más anchos de un píxel son continuos.
        let usual: &[f64] = match pen.style {
            _ if !pen.extended => &[],
            1 => &[3.0, 1.0],
            2 => &[1.0, 1.0],
            3 => &[3.0, 1.0, 1.0, 1.0],
            4 => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            _ => &[],
        };
        let own = pen
            .own_dashes()
            .iter()
            .map(|&length| length as f64 * growth);
        Some(Self {
            half: width / 2.0,
            cap: match pen.cap {
                1 => Cap::Square,
                2 => Cap::Flat,
                _ => Cap::Round,
            },
            join: match pen.join {
                1 => Join::Bevel,
                2 => Join::Miter,
                _ => Join::Round,
            },
            miter: (miter as f64).max(1.0),
            dashes: usual
                .iter()
                .map(|length| length * width)
                .chain(own)
                .collect(),
        })
    }

    /// Los polígonos que rodean una línea: se rellenan todos juntos.
    pub fn around(&self, line: &Line) -> Vec<Vec<Spot>> {
        let mut points = line.points.clone();
        points.dedup_by(|a, b| distance(*a, *b) < 1e-6);
        let closed = line.closed;
        if closed && points.len() > 1 && distance(points[0], points[points.len() - 1]) < 1e-6 {
            points.pop();
        }
        if self.dashes.iter().sum::<f64>() > 0.01 {
            if closed {
                points.push(points[0]);
            }
            let parts = self.dashed(&points);
            return parts.iter().map(|part| self.open(part)).collect();
        }
        if closed && points.len() > 2 {
            let mut inner = points.clone();
            inner.reverse();
            return alloc::vec![self.side(&points, true), self.side(&inner, true)];
        }
        alloc::vec![self.open(&points)]
    }

    /// Los tramos pintados de una línea a trazos.
    fn dashed(&self, points: &[Spot]) -> Vec<Vec<Spot>> {
        const MOST: usize = 20_000;
        let mut parts: Vec<Vec<Spot>> = alloc::vec![alloc::vec![points[0]]];
        let (mut index, mut left) = (0, self.dashes[0]);
        for pair in points.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let length = distance(from, to);
            let mut done = 0.0;
            while length - done > left && parts.len() < MOST {
                done += left;
                let share = done / length;
                let at = (
                    from.0 + (to.0 - from.0) * share,
                    from.1 + (to.1 - from.1) * share,
                );
                if index % 2 == 0 {
                    if let Some(part) = parts.last_mut() {
                        part.push(at);
                    }
                } else {
                    parts.push(alloc::vec![at]);
                }
                index += 1;
                left = self.dashes[index % self.dashes.len()].max(1e-3);
            }
            left -= length - done;
            if index % 2 == 0
                && let Some(part) = parts.last_mut()
            {
                part.push(to);
            }
        }
        parts
    }

    /// Una línea abierta: un lado, el remate, el otro lado y el otro remate.
    fn open(&self, points: &[Spot]) -> Vec<Spot> {
        let (first, last) = (points[0], points[points.len() - 1]);
        if points.len() < 2 {
            // Un punto solo: el remate entero, salvo que sea plano.
            let h = self.half;
            return match self.cap {
                Cap::Flat => Vec::new(),
                Cap::Square => alloc::vec![
                    (first.0 - h, first.1 - h),
                    (first.0 + h, first.1 - h),
                    (first.0 + h, first.1 + h),
                    (first.0 - h, first.1 + h),
                ],
                Cap::Round => {
                    let mut all = Vec::new();
                    self.sweep(&mut all, first, 0.0, 2.0 * PI);
                    all
                }
            };
        }
        let mut back = points.to_vec();
        back.reverse();
        let mut all = self.side(points, false);
        self.end(&mut all, points[points.len() - 2], last);
        all.extend(self.side(&back, false));
        self.end(&mut all, back[back.len() - 2], first);
        all
    }

    /// El remate de una línea que llega a `at` desde `from`.
    fn end(&self, all: &mut Vec<Spot>, from: Spot, at: Spot) {
        let normal = normal(from, at);
        let angle = libm::atan2(normal.1, normal.0);
        match self.cap {
            Cap::Flat => {}
            Cap::Round => self.sweep(all, at, angle, PI),
            Cap::Square => {
                // Medio ancho más, en la dirección de la línea.
                let (dx, dy) = (-normal.1 * self.half, normal.0 * self.half);
                let (nx, ny) = (normal.0 * self.half, normal.1 * self.half);
                all.push((at.0 + nx + dx, at.1 + ny + dy));
                all.push((at.0 - nx + dx, at.1 - ny + dy));
            }
        }
    }

    /// Un arco del lápiz alrededor de un punto.
    fn sweep(&self, all: &mut Vec<Spot>, at: Spot, start: f64, sweep: f64) {
        let parts = libm::ceil(libm::sqrt(self.half) * libm::fabs(sweep) * 1.5).clamp(2.0, 200.0);
        for part in 0..=parts as i32 {
            let (sin, cos) = libm::sincos(start + sweep * part as f64 / parts);
            all.push((at.0 + cos * self.half, at.1 + sin * self.half));
        }
    }

    /// La línea, apartada medio ancho hacia un lado.
    fn side(&self, points: &[Spot], closed: bool) -> Vec<Spot> {
        let mut all = Vec::new();
        let count = points.len();
        let off =
            |at: Spot, normal: Spot| (at.0 + normal.0 * self.half, at.1 + normal.1 * self.half);
        let segments = if closed { count } else { count - 1 };
        for index in 0..segments {
            let (from, to) = (points[index], points[(index + 1) % count]);
            let here = normal(from, to);
            all.push(off(from, here));
            all.push(off(to, here));
            if !closed && index + 1 == segments {
                break;
            }
            let after = points[(index + 2) % count];
            let next = normal(to, after);
            let turn = here.0 * next.1 - here.1 * next.0;
            let along = here.0 * next.0 + here.1 * next.1;
            // Por dentro de la esquina pasa por el punto mismo, y no sobra nada.
            if turn < 0.0 {
                all.push(to);
                continue;
            }
            match self.join {
                Join::Round => {
                    let start = libm::atan2(here.1, here.0);
                    self.sweep(&mut all, to, start, libm::atan2(turn, along));
                }
                Join::Miter if (1.0 + along) * self.miter * self.miter >= 2.0 => {
                    let share = 1.0 / (1.0 + along);
                    let middle = ((here.0 + next.0) * share, (here.1 + next.1) * share);
                    all.push(off(to, middle));
                }
                _ => {}
            }
        }
        all
    }
}

fn distance(a: Spot, b: Spot) -> f64 {
    libm::hypot(a.0 - b.0, a.1 - b.1)
}

/// La perpendicular de una recta, de largo uno.
fn normal(from: Spot, to: Spot) -> Spot {
    let length = distance(from, to).max(1e-12);
    ((to.1 - from.1) / length, -(to.0 - from.0) / length)
}
