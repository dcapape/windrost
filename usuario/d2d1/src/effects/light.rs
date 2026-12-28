//! Lights: the opacity of the image is taken as a relief, and it is seen how the light falls on it.
//! These are the `feDiffuseLighting` and `feSpecularLighting` calculations.

use super::{Call, Grid, Plan};
use crate::image::outer;
use crate::picture::{Cells, Picture, Pixel};
use core::f32::consts::PI;

type Vector = [f32; 3];

fn dot(a: &Vector, b: &Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// With length one.
fn even(vector: Vector) -> Vector {
    let size = libm::sqrtf(dot(&vector, &vector));
    if size > 0.0 {
        vector.map(|part| part / size)
    } else {
        vector
    }
}

/// Which way the relief faces at a pixel. At the edges only what is inside counts.
pub fn normal(
    high: impl Fn(i32, i32) -> f32,
    area: &Cells,
    (x, y): (i32, i32),
    scale: f32,
) -> Vector {
    // One step to each side, if it fits, along one axis and with those at the sides of the other.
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

/// Where the light comes from.
enum Lamp {
    /// From very far away, always from the same side.
    Distant(Vector),
    Point(Vector),
    /// With a spotlight that points at a place, and how narrow it is.
    Spot {
        at: Vector,
        to: Vector,
        focus: f32,
        least: f32,
    },
}

impl Lamp {
    /// Which way the light is from a point, and how much arrives.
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
                // The edge of the spotlight fades within a hair, not abruptly.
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

/// A point, in pixels. The height goes with the width.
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

/// The properties go in the same order in all of them: after those of the light, those of the
/// shine.
struct Surface {
    /// How concentrated the shine is. Without it, the surface is matte.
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
            // Halfway between the light and the viewer, who is right above.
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
