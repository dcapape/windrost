//! Los que juntan dos imágenes o más.

use super::{Call, Plan, gray, multiplied, straight, unit};
use crate::image::outer;
use crate::lean::{Border, Lean, lean_with, placed};
use crate::picture::{Cells, Picture, Pixel, composite, mix, scaled};
use crate::types::Rect;

/// Junta las dos que entran, píxel a píxel.
fn both<'a>(call: &'a Call, bounds: Rect, join: impl Fn(Pixel, Pixel) -> Pixel + 'a) -> Plan<'a> {
    Plan::new(bounds, move |cells| {
        let mut made = call.pixels(0, cells)?;
        let other = call.pixels(1, cells)?;
        for (pixel, other) in made.data.iter_mut().zip(other.data) {
            *pixel = join(*pixel, other);
        }
        Ok(made)
    })
}

fn areas(call: &Call) -> Result<[Rect; 2], i32> {
    Ok([call.area(0)?, call.area(1)?])
}

pub fn alpha_mask<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [image, mask] = areas(call)?;
    let join = |pixel, mask: Pixel| scaled(pixel, mask[3]);
    Ok(both(call, image.within(&mask), join))
}

pub fn cross_fade<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let share = unit(call.float(0));
    let [first, second] = areas(call)?;
    let join = move |first, second| mix(second, first, share);
    Ok(both(call, first.joined(&second), join))
}

pub fn arithmetic_composite<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [product, first, second, add] = call.some::<4>(0);
    let is_limited = call.is_on(1);
    let [a, b] = areas(call)?;
    let bounds = match [product, first, second, add].map(|part| part != 0.0) {
        [false, false, false, false] => Rect::default(),
        [true, false, false, false] => a.within(&b),
        [false, true, false, false] => a,
        [false, false, true, false] => b,
        _ => a.joined(&b),
    };
    Ok(both(call, bounds, move |a, b| {
        let made: Pixel = core::array::from_fn(|part| {
            product * a[part] * b[part] + first * a[part] + second * b[part] + add
        });
        if is_limited { made.map(unit) } else { made }
    }))
}

/// Lo que queda de lo que hay y de lo que se pone encima.
fn left_of(mode: u32, under: &Rect, over: &Rect) -> Rect {
    match mode {
        // Solo donde están los dos.
        2 | 3 => under.within(over),
        4 | 7 | 10 => *over,
        5 | 6 => *under,
        _ => under.joined(over),
    }
}

pub fn composite_all<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    /// Lo de fuera de la imagen no se toca.
    const BOUNDED_COPY: u32 = crate::picture::BOUNDED_COPY;
    let mode = call.number(0);
    let mut bounds = call.area(0)?;
    for index in 1..call.inputs.len() {
        bounds = left_of(mode, &bounds, &call.area(index)?);
    }
    Ok(Plan::new(bounds, move |cells| {
        let mut made = call.pixels(0, cells)?;
        for index in 1..call.inputs.len() {
            let inside = outer(&call.area(index)?);
            let over = call.pixels(index, cells)?;
            let width = cells.width().max(1);
            for (at, (pixel, over)) in made.data.iter_mut().zip(over.data).enumerate() {
                let x = cells.left + (at % width) as i32;
                let y = cells.top + (at / width) as i32;
                if mode != BOUNDED_COPY || inside.has(x, y) {
                    *pixel = composite(mode, over, *pixel);
                }
            }
        }
        Ok(made)
    }))
}

// --- Las mezclas de colores ---

pub fn blend<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    /// Deja unos píxeles sí y otros no.
    const DISSOLVE: u32 = 4;
    let mode = call.number(0);
    let [under, over] = areas(call)?;
    let bounds = under.joined(&over);
    if mode != DISSOLVE {
        return Ok(both(call, bounds, move |under, over| {
            let (below, above) = (straight(under), straight(over));
            let color = blended(mode, &below, &above);
            let (alpha, over_alpha) = (under[3], over[3]);
            core::array::from_fn(|part| {
                let own = over[part] * (1.0 - alpha) + under[part] * (1.0 - over_alpha);
                own + alpha * over_alpha * if part == 3 { 1.0 } else { color[part] }
            })
        }));
    }
    Ok(Plan::new(bounds, move |cells| {
        let (under, over) = (call.pixels(0, cells)?, call.pixels(1, cells)?);
        Ok(Picture::made(cells, |x, y| {
            let above = straight(over.at(x, y));
            match above[3] >= 1.0 || above[3] > chance(x, y) {
                true => multiplied([above[0], above[1], above[2], 1.0]),
                false => under.at(x, y),
            }
        }))
    }))
}

/// Un número de cero a uno que parece al azar, siempre el mismo para cada píxel.
fn chance(x: i32, y: i32) -> f32 {
    let mut value = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    value = (value ^ (value >> 15)).wrapping_mul(0x2C1B_3C6D);
    value = (value ^ (value >> 12)).wrapping_mul(0x297A_2D39);
    (value ^ (value >> 15)) as f32 / u32::MAX as f32
}

/// `D2D1_BLEND_MODE`: el color que sale donde están los dos.
fn blended(mode: u32, below: &Pixel, above: &Pixel) -> Pixel {
    let light = |color: &Pixel| 0.3 * color[0] + 0.59 * color[1] + 0.11 * color[2];
    match mode {
        7 => {
            return if light(above) < light(below) {
                *above
            } else {
                *below
            };
        }
        8 => {
            return if light(above) > light(below) {
                *above
            } else {
                *below
            };
        }
        20 => return lit(spread(above, range(below)), light(below)),
        21 => return lit(spread(below, range(above)), light(below)),
        22 => return lit(*above, light(below)),
        23 => return lit(*below, light(above)),
        _ => (),
    }
    core::array::from_fn(|part| each(mode, below[part], above[part]))
}

fn each(mode: u32, b: f32, s: f32) -> f32 {
    // Oscurece dividiendo, o aclara.
    let burn = |b: f32, s: f32| match (b >= 1.0, s <= 0.0) {
        (true, _) => 1.0,
        (_, true) => 0.0,
        _ => 1.0 - ((1.0 - b) / s).min(1.0),
    };
    let dodge = |b: f32, s: f32| match (b <= 0.0, s >= 1.0) {
        (true, _) => 0.0,
        (_, true) => 1.0,
        _ => (b / (1.0 - s)).min(1.0),
    };
    let screen = |b: f32, s: f32| b + s - b * s;
    let hard = |b: f32, s: f32| match s <= 0.5 {
        true => b * 2.0 * s,
        false => screen(b, 2.0 * s - 1.0),
    };
    match mode {
        0 => b * s,
        1 => screen(b, s),
        2 => b.min(s),
        3 => b.max(s),
        5 => burn(b, s),
        6 => (b + s - 1.0).max(0.0),
        9 => dodge(b, s),
        10 => (b + s).min(1.0),
        11 => hard(s, b),
        12 => {
            let curve = match b <= 0.25 {
                true => ((16.0 * b - 12.0) * b + 4.0) * b,
                false => libm::sqrtf(b),
            };
            match s <= 0.5 {
                true => b - (1.0 - 2.0 * s) * b * (1.0 - b),
                false => b + (2.0 * s - 1.0) * (curve - b),
            }
        }
        13 => hard(b, s),
        14 => match s < 0.5 {
            true => burn(b, 2.0 * s),
            false => dodge(b, 2.0 * s - 1.0),
        },
        15 => unit(b + 2.0 * s - 1.0),
        16 => match s < 0.5 {
            true => b.min(2.0 * s),
            false => b.max(2.0 * s - 1.0),
        },
        17 => f32::from(b + s >= 0.9999),
        18 => (b - s).abs(),
        19 => b + s - 2.0 * b * s,
        24 => (b - s).max(0.0),
        25 if s > 0.0 => (b / s).min(1.0),
        25 => 1.0,
        _ => s,
    }
}

fn range(color: &Pixel) -> f32 {
    let [red, green, blue, _] = *color;
    red.max(green).max(blue) - red.min(green).min(blue)
}

/// Un color igual de vivo que otro.
fn spread(color: &Pixel, wide: f32) -> Pixel {
    let own = range(color);
    let least = color[0].min(color[1]).min(color[2]);
    color.map(|part| {
        if own > 0.0 {
            (part - least) * wide / own
        } else {
            0.0
        }
    })
}

/// Un color igual de claro que otro, sin salirse.
fn lit(color: Pixel, light: f32) -> Pixel {
    let weigh = |color: &Pixel| 0.3 * color[0] + 0.59 * color[1] + 0.11 * color[2];
    let add = light - weigh(&color);
    let color = color.map(|part| part + add);
    let light = weigh(&color);
    let least = color[0].min(color[1]).min(color[2]);
    let most = color[0].max(color[1]).max(color[2]);
    let mut color = color;
    if least < 0.0 {
        color = color.map(|part| light + (part - light) * light / (light - least));
    }
    if most > 1.0 {
        color = color.map(|part| light + (part - light) * (1.0 - light) / (most - light));
    }
    color
}

/// La claridad por un lado y los colores por otro, que pueden venir a la mitad de tamaño.
pub fn ycb_cr<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let [light, tone] = areas(call)?;
    // Si no se dice cuánto más pequeños son los colores, se ve por el tamaño.
    let times = |own: f32, other: f32| {
        if other * 2.0 - own < 1.5 && other < own {
            2.0
        } else {
            1.0
        }
    };
    let sizes = [
        times(light.right - light.left, tone.right - tone.left),
        times(light.bottom - light.top, tone.bottom - tone.top),
    ];
    let make = move |cells: Cells| {
        let grown = Lean::flat(&[sizes[0], 0.0, 0.0, sizes[1], 0.0, 0.0]);
        let source = call.pixels(1, outer(&tone))?;
        let tones = match sizes == [1.0; 2] {
            true => call.pixels(1, cells)?,
            false => super::place::clamped(&source, &grown, cells),
        };
        let mut made = call.pixels(0, cells)?;
        for (pixel, tone) in made.data.iter_mut().zip(tones.data) {
            /// El cero de los colores, que va en bytes.
            const MIDDLE: f32 = 128.0 / 255.0;
            let light = pixel[0];
            let [blue, red] = [tone[0], tone[1]].map(|part| part - MIDDLE);
            *pixel = [
                unit(light + 1.402 * red),
                unit(light - 0.344_136 * blue - 0.714_136 * red),
                unit(light + 1.772 * blue),
                pixel[3],
            ];
        }
        Ok(made)
    };
    let matrix = call.some::<6>(1);
    if matrix == crate::types::SAME {
        return Ok(Plan::new(light, make));
    }
    let lean = super::place::scaled_matrix(call, &matrix);
    let how = call.number(2);
    let border = Border::Hard;
    let bounds = placed(&lean, &light, how, border);
    Ok(Plan::new(bounds, move |cells| {
        lean_with(&make, &light, &lean, cells, how, border)
    }))
}

/// Un gris hecho con los tres colores.
pub fn gray_of(pixel: Pixel) -> f32 {
    gray(&straight(pixel))
}
