//! Los que cambian cada color por separado.

use super::{Call, Shade, gray, multiplied, straight, unit};
use crate::picture::{Pixel, scaled};
use alloc::boxed::Box;
use core::f32::consts::PI;

const STRAIGHT: u32 = 2;

/// Cambia el rojo, el verde y el azul, y deja la opacidad.
fn on_light(pixel: Pixel, change: impl Fn(f32) -> f32) -> Pixel {
    let [red, green, blue, alpha] = pixel;
    [change(red), change(green), change(blue), alpha]
}

/// Lo mismo, con los colores sin multiplicar.
fn on_straight(pixel: Pixel, change: impl Fn(f32) -> f32) -> Pixel {
    multiplied(on_light(straight(pixel), change))
}

pub fn exposure<'a>(call: &'a Call) -> Shade<'a> {
    let by = libm::exp2f(call.float(0).clamp(-2.0, 2.0));
    Box::new(move |pixel| on_light(pixel, |part| part * by))
}

pub fn premultiply<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(multiplied)
}

pub fn un_premultiply<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(straight)
}

pub fn opacity<'a>(call: &'a Call) -> Shade<'a> {
    let by = unit(call.float(0));
    Box::new(move |pixel| scaled(pixel, by))
}

pub fn opacity_metadata<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(|pixel| pixel)
}

/// Sin perfiles, los dos sitios usan los mismos colores. Entre los que se conocen por su
/// nombre solo cambia la curva.
pub fn color_management<'a>(call: &'a Call) -> Shade<'a> {
    /// `D2D1_COLOR_SPACE_SCRGB`, sin curva.
    const LINEAR: u32 = 2;
    let space = |index| match call.object(index) {
        0 => None,
        // SAFETY: lo dio el programa, y sigue vivo mientras lo tenga el efecto.
        colors => unsafe { crate::device::space_of(colors) },
    };
    let [from, to] = [space(0), space(2)].map(|space| space == Some(LINEAR));
    match (from, to) {
        (true, false) => Box::new(|pixel| on_straight(pixel, curved)),
        (false, true) => Box::new(|pixel| on_straight(pixel, flat)),
        _ => Box::new(|pixel| pixel),
    }
}

/// De la luz de verdad a sRGB.
pub fn curved(value: f32) -> f32 {
    match value <= 0.003_130_8 {
        true => value * 12.92,
        false => 1.055 * libm::powf(value, 1.0 / 2.4) - 0.055,
    }
}

pub fn flat(value: f32) -> f32 {
    match value <= 0.040_45 {
        true => value / 12.92,
        false => libm::powf((value + 0.055) / 1.055, 2.4),
    }
}

/// Una matriz de cinco filas, una por cada parte que entra y la última que se suma siempre.
fn by_matrix(matrix: &[f32; 20], pixel: Pixel) -> Pixel {
    let [red, green, blue, alpha] = pixel;
    let from = [red, green, blue, alpha, 1.0];
    core::array::from_fn(|to| (0..5).map(|row| from[row] * matrix[row * 4 + to]).sum())
}

pub fn color_matrix<'a>(call: &'a Call) -> Shade<'a> {
    let matrix = call.some::<20>(0);
    let (is_raw, is_limited) = (call.number(1) == STRAIGHT, call.is_on(2));
    let limit = move |pixel: Pixel| if is_limited { pixel.map(unit) } else { pixel };
    Box::new(move |pixel| match is_raw {
        true => limit(by_matrix(&matrix, pixel)),
        false => multiplied(limit(by_matrix(&matrix, straight(pixel)))),
    })
}

/// Tres filas de una matriz que no toca la opacidad: lo que da cada color a cada uno.
fn mixing(rows: [[f32; 3]; 3], add: [f32; 3]) -> impl Fn(Pixel) -> Pixel {
    move |[red, green, blue, alpha]| {
        let part = |to: usize| {
            let [r, g, b] = rows[to];
            r * red + g * green + b * blue + add[to] * alpha
        };
        [part(0), part(1), part(2), alpha]
    }
}

pub fn saturation<'a>(call: &'a Call) -> Shade<'a> {
    let share = call.float(0).clamp(0.0, 2.0);
    Box::new(mixing(turned_to([0.213, 0.715, 0.072], share), [0.0; 3]))
}

/// Entre el gris, con cero, y el color, con uno.
fn turned_to(light: [f32; 3], share: f32) -> [[f32; 3]; 3] {
    core::array::from_fn(|to| {
        core::array::from_fn(|from| {
            let own = if from == to { share } else { 0.0 };
            light[from] * (1.0 - share) + own
        })
    })
}

/// La cuenta de `feColorMatrix`.
pub fn hue_rotation<'a>(call: &'a Call) -> Shade<'a> {
    let angle = call.float(0) * PI / 180.0;
    let (sin, cos) = (libm::sinf(angle), libm::cosf(angle));
    let rows = [
        [
            0.213 + cos * 0.787 - sin * 0.213,
            0.715 - cos * 0.715 - sin * 0.715,
            0.072 - cos * 0.072 + sin * 0.928,
        ],
        [
            0.213 - cos * 0.213 + sin * 0.143,
            0.715 + cos * 0.285 + sin * 0.140,
            0.072 - cos * 0.072 - sin * 0.283,
        ],
        [
            0.213 - cos * 0.213 - sin * 0.787,
            0.715 - cos * 0.715 + sin * 0.715,
            0.072 + cos * 0.928 + sin * 0.072,
        ],
    ];
    Box::new(mixing(rows, [0.0; 3]))
}

pub fn sepia<'a>(call: &'a Call) -> Shade<'a> {
    let much = unit(call.float(0));
    let is_raw = call.number(1) == STRAIGHT;
    let add = [0.12 + 0.08 * much, 0.05 * much, -0.1 - 0.05 * much];
    let mixed = mixing([[0.3, 0.52, 0.12]; 3], add);
    Box::new(move |pixel| {
        if !is_raw {
            return mixed(pixel);
        }
        let [red, green, blue, alpha] = pixel;
        let [red, green, blue, _] = mixed([red, green, blue, 1.0]);
        [red, green, blue, alpha]
    })
}

pub fn grayscale<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(|pixel| {
        let light = gray(&pixel);
        [light, light, light, pixel[3]]
    })
}

pub fn invert<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(|pixel| on_light(pixel, |part| pixel[3] - part))
}

pub fn luminance_to_alpha<'a>(_: &'a Call) -> Shade<'a> {
    Box::new(|pixel| {
        let [red, green, blue, _] = straight(pixel);
        [0.0, 0.0, 0.0, 0.2125 * red + 0.7154 * green + 0.0721 * blue]
    })
}

pub fn tint<'a>(call: &'a Call) -> Shade<'a> {
    let color = call.some::<4>(0);
    let is_limited = call.is_on(1);
    Box::new(move |pixel| {
        let pixel = straight(pixel);
        let made: Pixel = core::array::from_fn(|part| pixel[part] * color[part]);
        multiplied(if is_limited { made.map(unit) } else { made })
    })
}

/// Quita un color. Con el borde suave, lo que está justo en el límite queda a medias.
pub fn chroma_key<'a>(call: &'a Call) -> Shade<'a> {
    const NEAR: f32 = 3e-3;
    let key = call.some::<3>(0);
    let most = unit(call.float(1));
    let (is_other, is_soft) = (call.is_on(2), call.is_on(3));
    Box::new(move |pixel| {
        let color = straight(pixel);
        let far = (0..3).map(|part| (color[part] - key[part]) * (color[part] - key[part]));
        let far = libm::sqrtf(far.sum());
        let share = match (is_soft, is_other) {
            (true, false) if (far - most).abs() < NEAR => 0.25,
            (true, true) if (far - most + 2.0 * NEAR).abs() < NEAR => 0.25,
            (_, is_other) if (far >= most - NEAR * 0.01) != is_other => 1.0,
            _ => 0.0,
        };
        scaled(pixel, share)
    })
}

pub fn posterize<'a>(call: &'a Call) -> Shade<'a> {
    let steps = [0, 1, 2].map(|index| call.number(index).clamp(2, 16) as f32);
    Box::new(move |pixel| {
        let color = straight(pixel);
        let [red, green, blue] = core::array::from_fn(|part| {
            let step = libm::floorf(unit(color[part]) * steps[part]);
            step.min(steps[part] - 1.0) / (steps[part] - 1.0)
        });
        multiplied([red, green, blue, pixel[3]])
    })
}

/// `D2D1_RGBTOHUE_OUTPUT_COLOR_SPACE`: con el valor o con la claridad.
const WITH_LIGHTNESS: u32 = 1;

pub fn rgb_to_hue<'a>(call: &'a Call) -> Shade<'a> {
    let has_lightness = call.number(0) == WITH_LIGHTNESS;
    Box::new(move |pixel| {
        let [red, green, blue, alpha] = straight(pixel).map(unit);
        let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
        let range = most - least;
        let hue = if range <= 0.0 {
            1.0
        } else if red == most {
            // Lo que no llega a cero da la vuelta.
            (green - blue) / range + if green < blue { 6.0 } else { 0.0 }
        } else if green == most {
            (blue - red) / range + 2.0
        } else {
            (red - green) / range + 4.0
        };
        let share = |whole: f32| if whole > 0.0 { range / whole } else { 0.0 };
        let (strength, light) = if has_lightness {
            let light = (most + least) / 2.0;
            let whole = 1.0 - (2.0 * light - 1.0).abs();
            // Del negro, como del más vivo.
            (if whole <= 0.0 { 1.0 } else { share(whole) }, light)
        } else {
            (if most <= 0.0 { 1.0 } else { share(most) }, most)
        };
        multiplied([hue / 6.0, strength, light, alpha])
    })
}

pub fn hue_to_rgb<'a>(call: &'a Call) -> Shade<'a> {
    let has_lightness = call.number(0) == WITH_LIGHTNESS;
    Box::new(move |pixel| {
        let [hue, strength, light, alpha] = straight(pixel);
        let (range, least) = if has_lightness {
            let range = (1.0 - (2.0 * light - 1.0).abs()) * strength;
            (range, light - range / 2.0)
        } else {
            (light * strength, light - light * strength)
        };
        let part = |turn: f32| {
            let place = hue + turn;
            let place = place - libm::floorf(place);
            unit((place * 6.0 - 3.0).abs() - 1.0) * range + least
        };
        multiplied([part(0.0), part(2.0 / 3.0), part(1.0 / 3.0), alpha])
    })
}

// --- Las curvas de cada color ---

/// Cambia cada parte con lo suyo. Las propiedades van de `each` en `each`, con la última para
/// no tocarla, y detrás de todas, si se limita lo que sale.
fn curves<'a, T: Fn(f32) -> f32 + 'a>(
    call: &'a Call,
    each: usize,
    make: impl Fn(usize) -> T,
) -> Shade<'a> {
    let curves: [T; 4] = core::array::from_fn(|part| make(part * each));
    let skips: [bool; 4] = core::array::from_fn(|part| call.is_on(part * each + each - 1));
    let is_limited = call.is_on(each * 4);
    Box::new(move |pixel| {
        let color = straight(pixel);
        let made: Pixel = core::array::from_fn(|part| match skips[part] {
            true => color[part],
            false => curves[part](color[part]),
        });
        multiplied(if is_limited { made.map(unit) } else { made })
    })
}

pub fn gamma_transfer<'a>(call: &'a Call) -> Shade<'a> {
    curves(call, 4, |at| {
        let [amplitude, exponent, offset] = [0, 1, 2].map(|part| call.float(at + part));
        move |value: f32| amplitude * libm::powf(value.abs(), exponent) + offset
    })
}

pub fn linear_transfer<'a>(call: &'a Call) -> Shade<'a> {
    curves(call, 3, |at| {
        let [first, slope] = [0, 1].map(|part| call.float(at + part));
        move |value: f32| value * slope + first
    })
}

pub fn table_transfer<'a>(call: &'a Call) -> Shade<'a> {
    curves(call, 2, |at| {
        let table = call.all(at);
        move |value: f32| {
            let last = table.len() - 1;
            let place = unit(value) * last as f32;
            let low = (place as usize).min(last);
            let high = (low + 1).min(last);
            table[low] + (table[high] - table[low]) * (place - low as f32)
        }
    })
}

pub fn discrete_transfer<'a>(call: &'a Call) -> Shade<'a> {
    curves(call, 2, |at| {
        let table = call.all(at);
        move |value: f32| {
            let step = (unit(value) * table.len() as f32) as usize;
            table[step.min(table.len() - 1)]
        }
    })
}

// --- Los de las fotos ---

/// Dos rectas: de un punto al otro, y siguen igual por los lados.
pub fn brightness<'a>(call: &'a Call) -> Shade<'a> {
    let ([white, high], [black, low]) = (call.some::<2>(0), call.some::<2>(1));
    let wide = white - black;
    let slope = if wide.abs() > 1e-6 {
        (high - low) / wide
    } else {
        0.0
    };
    Box::new(move |pixel| on_straight(pixel, |part| low + (part - black) * slope))
}

pub fn contrast<'a>(call: &'a Call) -> Shade<'a> {
    let much = call.float(0).clamp(-1.0, 1.0);
    let is_limited = call.is_on(1);
    Box::new(move |pixel| {
        on_straight(pixel, |part| {
            let part = if is_limited { unit(part) } else { part };
            let bend = match part < 0.5 {
                true => -part * (0.5 - part),
                false => (part - 0.5) * (1.0 - part),
            };
            part + 1.5 * much * bend
        })
    })
}

/// Cuánto cambian el rojo y el azul, en logaritmos, con lo que se pide a cada lado del cero.
pub fn temperature_tint<'a>(call: &'a Call) -> Shade<'a> {
    let [warm, tint] = [0, 1].map(|index| call.float(index).clamp(-1.0, 1.0));
    let red = warm * if warm < 0.0 { 0.688 } else { 0.346 } - tint * 0.232;
    let blue = -warm * if warm < 0.0 { 1.112 } else { 0.562 } - tint * 0.203;
    let [red, blue] = [red, blue].map(libm::expf);
    Box::new(move |[r, g, b, alpha]| [r * red, g, b * blue, alpha])
}

pub fn white_level_adjustment<'a>(call: &'a Call) -> Shade<'a> {
    let [from, to] = [0, 1].map(|index| call.float(index));
    let by = if to > 0.0 { from / to } else { 0.0 };
    Box::new(move |pixel| on_light(pixel, |part| part * by))
}
