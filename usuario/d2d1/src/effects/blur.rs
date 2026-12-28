//! The ones that look at the surrounding pixels: blurring, sharpening, finding edges.

use super::{Call, Grid, Plan, gray, multiplied, straight, unit};
use crate::image::outer;
use crate::lean::Border;
use crate::picture::{CLEAR, Cells, Picture, Pixel, mix, scaled};
use crate::types::Rect;
use alloc::vec::Vec;

/// `D2D1_GAUSSIANBLUR_OPTIMIZATION_QUALITY`.
const QUALITY: u32 = 2;

/// The weight of each pixel from the center, on one side.
fn weights(deviation: f32, optimization: u32) -> Vec<f32> {
    const LEAST: f32 = 0.15;
    const MOST: f32 = 250.0;
    let deviation = deviation.min(MOST);
    if deviation < LEAST {
        return alloc::vec![1.0];
    }
    // How far it looks, always an odd number of pixels.
    let reach = if optimization == QUALITY { 3.0 } else { 2.5 };
    let count = 2 * libm::ceilf(reach * deviation / 2.0 - 1e-3) as usize - 1;
    let own = |at: usize| {
        let at = at as f32 / deviation;
        libm::expf(-at * at / 2.0)
    };
    let mut all: Vec<f32> = (0..=count).map(own).collect();
    let whole = all.iter().sum::<f32>() * 2.0 - all[0];
    all.iter_mut().for_each(|part| *part /= whole);
    all
}

fn reach(weights: &[f32]) -> i32 {
    weights.len() as i32 - 1
}

/// The pixels that have to be requested to look around, and how they are read. With a hard edge,
/// what is outside is like the last pixel.
struct Around {
    picture: Picture,
    edges: Option<Cells>,
}

impl Around {
    fn new(call: &Call, cells: Cells, [x, y]: [i32; 2], border: Border) -> Result<Self, i32> {
        let area = outer(&call.area(0)?);
        let edges = (border == Border::Hard && !area.is_empty()).then_some(area);
        // If the piece is far from the image, the last pixel is still needed.
        let near = match edges {
            Some(edges) => Cells {
                left: cells.left.clamp(edges.left, edges.right - 1),
                top: cells.top.clamp(edges.top, edges.bottom - 1),
                right: cells.right.clamp(edges.left + 1, edges.right),
                bottom: cells.bottom.clamp(edges.top + 1, edges.bottom),
            },
            None => cells,
        };
        let picture = call.pixels(0, near.grown(x, y).within(&area))?;
        Ok(Self { picture, edges })
    }

    fn at(&self, x: i32, y: i32) -> Pixel {
        match self.edges {
            Some(edges) => self.picture.at(
                x.clamp(edges.left, edges.right - 1),
                y.clamp(edges.top, edges.bottom - 1),
            ),
            None => self.picture.at(x, y),
        }
    }

    fn straight(&self) -> Self {
        let data = self.picture.data.iter().map(|pixel| straight(*pixel));
        Self {
            picture: Picture {
                area: self.picture.area,
                data: data.collect(),
            },
            edges: self.edges,
        }
    }
}

/// Adds up what is on both sides of a point.
fn spread(weights: &[f32], at: impl Fn(i32) -> Pixel) -> Pixel {
    let mut sum = scaled(at(0), weights[0]);
    for (far, weight) in weights.iter().enumerate().skip(1) {
        let (one, other) = (at(far as i32), at(-(far as i32)));
        for part in 0..4 {
            sum[part] += (one[part] + other[part]) * weight;
        }
    }
    sum
}

/// Blurs horizontally and vertically.
fn blurred(source: &Around, cells: Cells, across: &[f32], along: &[f32]) -> Picture {
    let tall = cells.grown(0, reach(along));
    let first = Picture::made(tall, |x, y| spread(across, |far| source.at(x + far, y)));
    Picture::made(cells, |x, y| spread(along, |far| first.at(x, y + far)))
}

pub fn gaussian_blur<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [across, along] = call.length(0).map(|size| weights(size, call.number(1)));
    let border = Border::of(call.number(2));
    let sizes = [reach(&across), reach(&along)];
    let area = call.area(0)?;
    let bounds = match border {
        Border::Hard => area,
        Border::Soft => grown(&area, sizes),
    };
    Ok(Plan::new(bounds, move |cells| {
        let source = Around::new(call, cells, sizes, border)?;
        Ok(blurred(&source, cells, &across, &along))
    }))
}

fn grown(area: &Rect, [x, y]: [i32; 2]) -> Rect {
    match area.is_empty() {
        true => *area,
        false => area.grown(x as f32, y as f32),
    }
}

pub fn directional_blur<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let angle = call.float(1) * core::f32::consts::PI / 180.0;
    let (down, right) = (-libm::sinf(angle), libm::cosf(angle));
    let [x, y] = call.length(0);
    let size = libm::hypotf(right * x, down * y);
    let weights = weights(size, call.number(2));
    let border = Border::of(call.number(3));
    let far = reach(&weights) as f32;
    // A hair less: in straight directions the neighboring pixel is not needed.
    let sizes = [right, down].map(|part| libm::ceilf(part.abs() * far - 1e-3) as i32);
    let area = call.area(0)?;
    let bounds = match border {
        Border::Hard => area,
        Border::Soft => grown(&area, sizes),
    };
    Ok(Plan::new(bounds, move |cells| {
        let source = Around::new(call, cells, sizes.map(|size| size + 1), border)?;
        Ok(Picture::made(cells, |x, y| {
            spread(&weights, |far| {
                let place = |start: i32, part: f32| {
                    let at = far as f32 * part;
                    let low = libm::floorf(at + 1e-4);
                    (start + low as i32, (at - low).max(0.0))
                };
                let ((left, over), (top, under)) = (place(x, right), place(y, down));
                let row = |y| match over < 1e-3 {
                    true => source.at(left, y),
                    false => mix(source.at(left, y), source.at(left + 1, y), over),
                };
                match under < 1e-3 {
                    true => row(top),
                    false => mix(row(top), row(top + 1), under),
                }
            })
        }))
    }))
}

/// What the image covers, blurred and in one color.
pub fn shadow<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [across, along] = call.length(0).map(|size| weights(size, call.number(2)));
    let sizes = [reach(&across), reach(&along)];
    let color = multiplied(call.some::<4>(1));
    let bounds = grown(&call.area(0)?, sizes);
    Ok(Plan::new(bounds, move |cells| {
        let source = Around::new(call, cells, sizes, Border::Soft)?;
        let mut made = blurred(&source, cells, &across, &along);
        for pixel in &mut made.data {
            *pixel = scaled(color, pixel[3]);
        }
        Ok(made)
    }))
}

/// The blur used to see what stands out.
const FINE: f32 = 0.667;

pub fn sharpen<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let much = call.float(0).clamp(0.0, 10.0);
    let least = unit(call.float(1));
    Ok(Plan::new(call.area(0)?, move |cells| {
        if much == 0.0 {
            return call.pixels(0, cells);
        }
        let weights = weights(FINE, QUALITY);
        let far = reach(&weights);
        let source = Around::new(call, cells, [far; 2], Border::Hard)?.straight();
        let soft = blurred(&source, cells, &weights, &weights);
        Ok(Picture::made(cells, |x, y| {
            let (own, soft) = (source.at(x, y), soft.at(x, y));
            // What stands out is the lightness, and it is added equally to the three colors.
            let above = gray(&own) - gray(&soft);
            let share = if least > 0.0 {
                (above.abs() / least).min(1.0)
            } else {
                1.0
            };
            let [red, green, blue, _] = own.map(|part| unit(part + much * above * share));
            multiplied([red, green, blue, own[3]])
        }))
    }))
}

/// How much each color changes horizontally and vertically.
fn slopes(source: &Around, x: i32, y: i32, middle: f32) -> [[f32; 2]; 3] {
    core::array::from_fn(|part| {
        let at = |right: i32, down: i32| source.at(x + right, y + down)[part];
        let across = |down| at(1, down) - at(-1, down);
        let along = |right| at(right, 1) - at(right, -1);
        [
            across(-1) + middle * across(0) + across(1),
            along(-1) + middle * along(0) + along(1),
        ]
    })
}

pub fn edge_detection<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    const PREWITT: u32 = 1;
    let much = unit(call.float(0));
    let middle = if call.number(2) == PREWITT { 1.0 } else { 2.0 };
    let covers = call.is_on(3);
    let soft = call.length(1).map(|size| weights(size, 1));
    Ok(Plan::new(call.area(0)?, move |cells| {
        let sizes = [reach(&soft[0]) + 1, reach(&soft[1]) + 1];
        let own = Around::new(call, cells, sizes, Border::Hard)?.straight();
        let around = cells.grown(1, 1);
        let source = Around {
            picture: blurred(&own, around, &soft[0], &soft[1]),
            edges: None,
        };
        Ok(Picture::made(cells, |x, y| {
            let edges = slopes(&source, x, y, middle);
            let [red, green, blue] = edges.map(|[x, y]| unit(much * (x * x + y * y)));
            if !covers {
                return [red, green, blue, 1.0];
            }
            let own = own.at(x, y);
            let part = |at: usize, edge: f32| unit(own[at] - edge);
            multiplied([part(0, red), part(1, green), part(2, blue), own[3]])
        }))
    }))
}

/// A relief, with the light at fifty degrees from the ground.
pub fn emboss<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    const RISE: f32 = 50.0 * core::f32::consts::PI / 180.0;
    let high = call.float(0).clamp(0.0, 10.0);
    let turn = call.float(1) * core::f32::consts::PI / 180.0;
    let (flat, up) = (libm::cosf(RISE), libm::sinf(RISE));
    let light = [flat * libm::cosf(turn), flat * libm::sinf(turn), up];
    let area = call.area(0)?;
    Ok(Plan::new(area, move |cells| {
        let area = outer(&area);
        let source = call.pixels(0, cells.grown(1, 1).within(&area))?;
        Ok(Picture::made(cells, |x, y| {
            let at = |x, y| super::join::gray_of(source.at(x, y));
            let normal = super::light::normal(at, &area, (x, y), high);
            let value = unit((0..3).map(|at| normal[at] * light[at]).sum());
            [value, value, value, 1.0]
        }))
    }))
}

/// Thickens or thins: the largest or the smallest of a rectangle.
pub fn morphology<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    const DILATE: u32 = 1;
    let grows = call.number(0) == DILATE;
    let [wide, high] = [0, 1].map(|axis| {
        let size = call.number(axis + 1).clamp(1, 100) as f32;
        (super::rounded(size * call.scene.scale[axis]) as i32).max(1)
    });
    let area = call.area(0)?;
    // How far it looks to the left and to the right.
    let ends = |size: i32| (size / 2, (size - 1) / 2);
    let (across, along) = (ends(wide), ends(high));
    let sides = [across.1, along.1, across.0, along.0].map(|side| side as f32);
    let bounds = if grows {
        Rect {
            left: area.left - sides[0],
            top: area.top - sides[1],
            right: area.right + sides[2],
            bottom: area.bottom + sides[3],
        }
    } else {
        Rect {
            left: area.left + sides[2],
            top: area.top + sides[3],
            right: area.right - sides[0],
            bottom: area.bottom - sides[1],
        }
    };
    if area.is_empty() || bounds.is_empty() {
        return Ok(Plan::nothing());
    }
    Ok(Plan::new(bounds, move |cells| {
        let source = call.pixels(0, cells.grown(wide, high))?;
        let better = |a: f32, b: f32| if grows { a.max(b) } else { a.min(b) };
        let best = |ends: (i32, i32), at: &dyn Fn(i32) -> Pixel| {
            (1 - ends.0..=ends.1).fold(at(-ends.0), |best, far| {
                let other = at(far);
                core::array::from_fn(|part| better(best[part], other[part]))
            })
        };
        let first = Picture::made(cells.grown(0, high), |x, y| {
            best(across, &|far| source.at(x + far, y))
        });
        Ok(Picture::made(cells, |x, y| {
            best(along, &|far| first.at(x, y + far))
        }))
    }))
}

pub fn convolve_matrix<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let grid = Grid::new(call, call.pair(0), libm::ceilf)?;
    let [wide, high] = [2, 3].map(|index| call.number(index).clamp(1, 100) as i32);
    let mut matrix = call.all(4);
    matrix.resize((wide * high) as usize, 0.0);
    let (divisor, bias) = (call.float(5), call.float(6));
    let [right, down] = call.some::<2>(7);
    let (keeps_alpha, is_hard, is_limited) = (call.is_on(8), call.is_on(9), call.is_on(10));
    let half = [(wide - 1) as f32 / 2.0, (high - 1) as f32 / 2.0];
    let area = grid.area;
    let bounds = match is_hard || area.is_empty() {
        true => area,
        false => {
            // It reaches as far as each nonzero number takes it, unless the opacity does not
            // change.
            let is_plain = matrix.iter().enumerate().all(|(index, &weight)| {
                let center = index as i32 == high / 2 * wide + wide / 2;
                weight == if center { divisor } else { 0.0 }
            });
            let is_all = keeps_alpha && !is_plain || matrix.iter().all(|&weight| weight == 0.0);
            let used = |index: usize| is_all || matrix[index] != 0.0;
            let mut far = [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ];
            for index in (0..matrix.len()).filter(|&index| used(index)) {
                let x = (index as i32 % wide) as f32 - half[0];
                let y = (index as i32 / wide) as f32 - half[1];
                far[0] = far[0].min(libm::floorf(x));
                far[1] = far[1].min(libm::floorf(y));
                far[2] = far[2].max(libm::ceilf(x));
                far[3] = far[3].max(libm::ceilf(y));
            }
            let rect = Rect {
                left: area.left + far[0],
                top: area.top + far[1],
                right: area.right + far[2],
                bottom: area.bottom + far[3],
            };
            rect.moved(-libm::floorf(right), -libm::floorf(down))
        }
    };
    let edges = outer(&area);
    let unit_size = grid.unit;
    let plan_grid = Grid {
        call,
        unit: unit_size,
        area,
    };
    let make = move |cells: Cells| {
        let more = |size: i32, far: f32| size + libm::ceilf(far.abs()) as i32 + 1;
        let around = cells.grown(more(wide, right), more(high, down));
        let source = grid.pixels(around.within(&edges))?;
        let one = |x: i32, y: i32| match is_hard && !edges.is_empty() {
            true => source.at(
                x.clamp(edges.left, edges.right - 1),
                y.clamp(edges.top, edges.bottom - 1),
            ),
            false => source.at(x, y),
        };
        let color = |x, y| {
            if keeps_alpha {
                straight(one(x, y))
            } else {
                one(x, y)
            }
        };
        // Between two pixels, if the matrix does not have one at the center.
        let at = |x: f32, y: f32| {
            let (left, top) = (libm::floorf(x), libm::floorf(y));
            let (over, under) = (x - left, y - top);
            let (left, top) = (left as i32, top as i32);
            if over == 0.0 && under == 0.0 {
                return color(left, top);
            }
            mix(
                mix(color(left, top), color(left + 1, top), over),
                mix(color(left, top + 1), color(left + 1, top + 1), over),
                under,
            )
        };
        Ok(Picture::made(cells, |x, y| {
            let mut sum = CLEAR;
            for (index, weight) in matrix.iter().enumerate() {
                let (column, row) = (index as i32 % wide, index as i32 / wide);
                let pixel = at(
                    x as f32 + half[0] - column as f32 + right,
                    y as f32 + half[1] - row as f32 + down,
                );
                for (sum, part) in sum.iter_mut().zip(pixel) {
                    *sum += part * weight;
                }
            }
            let mut made = sum.map(|part| part / divisor + bias);
            if is_limited {
                made = made.map(unit);
            }
            if keeps_alpha {
                made[3] = one(x, y)[3];
                made = multiplied(made);
            }
            made
        }))
    };
    Ok(plan_grid.plan(bounds, make, true))
}

/// Moves each pixel by whatever another image says.
pub fn displacement_map<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let much = call.float(0);
    let far = call.scene.scale.map(|scale| much * scale);
    let channels = [1, 2].map(|index| call.number(index).min(3) as usize);
    let area = call.area(0)?;
    call.area(1)?;
    let sizes = far.map(|far| libm::ceilf(far.abs() / 2.0) as i32);
    Ok(Plan::new(grown(&area, sizes), move |cells| {
        let more = sizes.map(|size| size + 1);
        let source = Around::new(call, cells, more, Border::Soft)?;
        let map = call.pixels(1, cells)?;
        let middle = |x: i32, y: i32| (x as f32 + 0.5, y as f32 + 0.5);
        Ok(Picture::made(cells, |x, y| {
            let by = straight(map.at(x, y));
            let shift = |axis: usize| far[axis] * (by[channels[axis]] - 0.5);
            let (u, v) = middle(x, y);
            crate::lean::pick(&source.picture, u + shift(0), v + shift(1), 1, None)
        }))
    }))
}

/// Lightens or darkens the highlights and shadows of a photo, looking at how light each place is.
///
/// Microsoft does not document the formula: the curves resemble what Windows does, without being
/// identical.
pub fn highlights_shadows<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [light, dark, clear] = [0, 1, 2].map(|index| call.float(index).clamp(-1.0, 1.0));
    let size = call.length(4).map(|size| size.min(10.0));
    Ok(Plan::new(call.area(0)?, move |cells| {
        let soft = size.map(|size| weights(size, 1));
        let mut source = Around::new(
            call,
            cells,
            [reach(&soft[0]), reach(&soft[1])],
            Border::Hard,
        )?;
        for pixel in &mut source.picture.data {
            let light = gray(&straight(*pixel));
            *pixel = [light, light, light, pixel[3]];
        }
        let map = blurred(&source, cells, &soft[0], &soft[1]);
        let own = call.pixels(0, cells)?;
        Ok(Picture::made(cells, |x, y| {
            let color = straight(own.at(x, y));
            let around = unit(map.at(x, y)[0]);
            let power = lights(around, light) + shadows(around, dark);
            // The lightness is changed with a curve, and the three colors go along with it.
            let light_by = libm::powf(gray(&color).max(1e-3), power);
            let made = color.map(|part| {
                let part = part * light_by;
                // More or less contrast, and what stands out from its surroundings.
                let bend = match part < 0.5 {
                    true => -part * (0.5 - part),
                    false => (part - 0.5) * (1.0 - part),
                };
                unit(part + clear * (1.5 * bend + 0.3 * (part - around)))
            });
            multiplied([made[0], made[1], made[2], color[3]])
        }))
    }))
}

/// The power the lightness of a place is raised to, depending on that of its surroundings.
fn lights(at: f32, much: f32) -> f32 {
    let at = at.max(1e-3);
    let (half, whole) = (0.52 * at + 1.35 * at * at, 6.1 * at * at);
    match much {
        much if much >= 0.0 => -much * (2.1 - 1.1 * much) * (0.07 + 0.9 * at),
        much if much > -0.5 => -2.0 * much * half,
        much => half + (-2.0 * much - 1.0) * (whole - half),
    }
}

fn shadows(at: f32, much: f32) -> f32 {
    let at = at.max(1e-3);
    let left = 1.0 - at;
    match much >= 0.0 {
        true => -much * (1.1 - 0.1 * much) * 0.42 * left * left * left,
        false => -much * (1.2 + 0.2 * much) * 0.52 * libm::powf(left, 1.8),
    }
}
