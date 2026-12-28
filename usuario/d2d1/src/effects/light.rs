//! Las luces: la opacidad de la imagen se toma como un relieve, y se ve cómo le da la luz.
//! Son las cuentas de `feDiffuseLighting` y `feSpecularLighting`.

use super::{Call, Grid, Plan};
use crate::image::outer;
use crate::picture::{Cells, Picture, Pixel};
use core::f32::consts::PI;

type Vector = [f32; 3];

fn dot(a: &Vector, b: &Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Con longitud uno.
fn even(vector: Vector) -> Vector {
    let size = libm::sqrtf(dot(&vector, &vector));
    if size > 0.0 {
        vector.map(|part| part / size)
    } else {
        vector
    }
}

/// Hacia dónde mira el relieve en un píxel. En los bordes solo cuenta lo que hay dentro.
pub fn normal(
    high: impl Fn(i32, i32) -> f32,
    area: &Cells,
    (x, y): (i32, i32),
    scale: f32,
) -> Vector {
    // Un paso a cada lado, si cabe, a lo largo de un eje y con los de los lados del otro.
    let slope = |at: &dyn Fn(i32, i32) -> f32, along: (i32, i32, i32), sides: (i32, i32, i32)| {
        let (own, first, last) = along;
        let (before, after) = ((own - 1).max(first), (own + 1).min(last - 1));
        let (mut sum, mut weights) = (0.0, 0.0);
        for (side, weight) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
            let line = sides.0 + side;
            if line >= sides.1 && line < sides.2 {
                sum += (at(after, line) - at(before, line)) * weight;
                weights += weight * (after - before) as f32;
            }
        }
        if weights > 0.0 {
            2.0 * sum / weights
        } else {
            0.0
        }
    };
    let columns = (x, area.left, area.right);
    let rows = (y, area.top, area.bottom);
    let across = slope(&|x, y| high(x, y), columns, rows);
    let along = slope(&|y, x| high(x, y), rows, columns);
    even([-scale * across, -scale * along, 1.0])
}

/// De dónde viene la luz.
enum Lamp {
    /// De muy lejos, siempre del mismo lado.
    Distant(Vector),
    Point(Vector),
    /// Con un foco que apunta a un sitio, y lo que se cierra.
    Spot {
        at: Vector,
        to: Vector,
        focus: f32,
        least: f32,
    },
}

impl Lamp {
    /// Hacia dónde queda la luz desde un punto, y cuánta llega.
    fn from(&self, place: &Vector) -> (Vector, f32) {
        let toward = |at: &Vector| even(core::array::from_fn(|part| at[part] - place[part]));
        match self {
            Self::Distant(light) => (*light, 1.0),
            Self::Point(at) => (toward(at), 1.0),
            Self::Spot {
                at,
                to,
                focus,
                least,
            } => {
                let light = toward(at);
                let axis = even(core::array::from_fn(|part| to[part] - at[part]));
                let near = -dot(&light, &axis);
                // El borde del foco se apaga en un pelo, no de golpe.
                const EDGE: f32 = 0.016;
                let inside = super::unit((near - *least) / EDGE + 1.0);
                let share = match near > 0.0 {
                    true => libm::powf(near, *focus) * inside,
                    false => 0.0,
                };
                (light, share)
            }
        }
    }
}

/// Un punto, en píxeles. La altura va con el ancho.
fn place(call: &Call, index: usize, unit: [f32; 2]) -> Vector {
    let [x, y, z] = call.some::<3>(index);
    let [right, down] = call.scene.scale;
    [x * right / unit[0], y * down / unit[1], z * right / unit[0]]
}

fn distant(call: &Call, _: [f32; 2]) -> Lamp {
    let [turn, rise] = [0, 1].map(|index| call.float(index) * PI / 180.0);
    let flat = libm::cosf(rise);
    Lamp::Distant([
        flat * libm::cosf(turn),
        flat * libm::sinf(turn),
        libm::sinf(rise),
    ])
}

fn point(call: &Call, unit: [f32; 2]) -> Lamp {
    Lamp::Point(place(call, 0, unit))
}

fn spot(call: &Call, unit: [f32; 2]) -> Lamp {
    Lamp::Spot {
        at: place(call, 0, unit),
        to: place(call, 1, unit),
        focus: call.float(2),
        least: libm::cosf(call.float(3).clamp(0.0, 90.0) * PI / 180.0),
    }
}

/// Las propiedades van en el mismo orden en todas: detrás de las de la luz, las del brillo.
struct Surface {
    /// Cuánto se concentra el brillo. Sin él, la superficie es mate.
    shine: Option<f32>,
    much: f32,
    scale: f32,
    color: Vector,
}

fn lit<'a>(
    call: &'a Call,
    lamp: fn(&Call, [f32; 2]) -> Lamp,
    first: usize,
    shines: bool,
) -> Result<Plan<'a>, i32> {
    let after = first + shines as usize;
    let surface = Surface {
        shine: shines.then(|| call.float(first)),
        much: call.float(after),
        scale: call.float(after + 1),
        color: call.some::<3>(after + 2),
    };
    let unit = call.pair(after + 3);
    let grid = Grid::new(call, unit, libm::floorf)?;
    let lamp = lamp(call, grid.unit);
    let bounds = grid.area;
    let area = outer(&bounds);
    let whole = Grid {
        call,
        unit: grid.unit,
        area: bounds,
    };
    let make = move |cells: Cells| {
        let source = grid.pixels(cells.grown(1, 1).within(&area))?;
        let high = |x, y| source.at(x, y)[3];
        Ok(Picture::made(cells, |x, y| -> Pixel {
            let normal = normal(high, &area, (x, y), surface.scale);
            let place = [x as f32 + 0.5, y as f32 + 0.5, surface.scale * high(x, y)];
            let (light, share) = lamp.from(&place);
            let Some(shine) = surface.shine else {
                let much = surface.much * share * dot(&normal, &light).max(0.0);
                let [red, green, blue] = surface.color.map(|part| super::unit(part * much));
                return [red, green, blue, 1.0];
            };
            // A medio camino entre la luz y quien mira, que está justo encima.
            let half = even([light[0], light[1], light[2] + 1.0]);
            let near = dot(&normal, &half).max(0.0);
            let much = surface.much * share * libm::powf(near, shine);
            let [red, green, blue] = surface.color.map(|part| super::unit(part * much));
            super::multiplied([red, green, blue, red.max(green).max(blue)])
        }))
    };
    Ok(whole.plan(bounds, make, false))
}

pub fn distant_diffuse<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, distant, 2, false)
}

pub fn distant_specular<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, distant, 2, true)
}

pub fn point_diffuse<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, point, 1, false)
}

pub fn point_specular<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, point, 1, true)
}

pub fn spot_diffuse<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, spot, 4, false)
}

pub fn spot_specular<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    lit(call, spot, 4, true)
}
