//! The ones that make an image out of nothing, and the ones that look at the whole image.

use super::{Call, Plan, Shade, multiplied, straight, unit};
use crate::bitmap;
use crate::image::{Image, outer};
use crate::lean::{Border, Lean, lean_with, placed};
use crate::lookup;
use crate::owned::Owned;
use crate::picture::{Cells, Picture, Pixel, mix};
use crate::types::Rect;
use alloc::boxed::Box;
use alloc::vec::Vec;

pub fn flood<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let color = call.some::<4>(0);
    Ok(Plan::new(Rect::INFINITE, move |cells| {
        Ok(Picture::made(cells, |_, _| color))
    }))
}

/// A WIC image, rotated as the camera that took it says.
pub fn bitmap_source<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let source = call.object(0);
    if source == 0 {
        return Ok(Plan::nothing());
    }
    let mut made = 0;
    // SAFETY: the program gave a WIC object, which is still alive.
    let status = unsafe { bitmap::from_wic(&Owned(0), source, None, &mut made) };
    if status < 0 {
        return Err(status);
    }
    let bitmap = Owned(made);
    let size = {
        // SAFETY: it has just been created.
        let image = unsafe { Image::of(bitmap.0) }.ok_or(crate::E_INVALIDARG)?;
        crate::image::in_cells(&image.bounds(&call.scene)?, &call.scene)
    };
    let (wide, high) = (size.right, size.bottom);
    let turned = match call.number(5) {
        2 => [-1.0, 0.0, 0.0, 1.0, wide, 0.0],
        3 => [-1.0, 0.0, 0.0, -1.0, wide, high],
        4 => [1.0, 0.0, 0.0, -1.0, 0.0, high],
        5 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        6 => [0.0, 1.0, -1.0, 0.0, high, 0.0],
        7 => [0.0, -1.0, -1.0, 0.0, high, wide],
        8 => [0.0, -1.0, 1.0, 0.0, 0.0, wide],
        _ => crate::types::SAME,
    };
    let [x, y] = call.some::<2>(1);
    let lean = Lean::flat(&turned).then(&Lean::flat(&[x, 0.0, 0.0, y, 0.0, 0.0]));
    let how = call.number(2).min(5);
    let bounds = placed(&lean, &size, how, Border::Hard);
    Ok(Plan::new(bounds, move |cells| {
        let make = |cells| {
            // SAFETY: this same function stores it.
            let image = unsafe { Image::of(bitmap.0) }.ok_or(crate::E_INVALIDARG)?;
            image.render(cells, &call.scene)
        };
        lean_with(&make, &size, &lean, cells, how, Border::Hard)
    }))
}

/// Darkens the corners of a photo, or tints them.
pub fn vignette<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    let color = call.some::<4>(0);
    let [size, much] = [1, 2].map(|index| unit(call.float(index)));
    let area = call.area(0)?;
    let least = (area.right - area.left).min(area.bottom - area.top);
    // The corners are round, and at half the size it is no longer noticeable.
    let round = size / 2.0;
    Ok(Plan::new(area, move |cells| {
        let mut picture = call.pixels(0, cells)?;
        if size <= 0.0 || least <= 0.0 {
            return Ok(picture);
        }
        let width = cells.width().max(1);
        for (at, pixel) in picture.data.iter_mut().enumerate() {
            let x = (cells.left + (at % width) as i32) as f32 + 0.5;
            let y = (cells.top + (at / width) as i32) as f32 + 0.5;
            let across = (x - area.left).min(area.right - x) / least;
            let along = (y - area.top).min(area.bottom - y) / least;
            let (dx, dy) = ((round - across).max(0.0), (round - along).max(0.0));
            let far = round - libm::hypotf(dx, dy);
            let share = unit(far * 2.0 / size + 0.75 * (1.0 - much));
            let share = share * share * (3.0 - 2.0 * share);
            *pixel = mix(color, *pixel, share);
        }
        Ok(picture)
    }))
}

/// Without a table, the colors stay as they are.
pub fn lookup_table<'a>(call: &'a Call) -> Shade<'a> {
    /// The colors go into the table as they are, already multiplied by the opacity.
    const AS_IS: u32 = 2;
    // SAFETY: the effect keeps the object it was given.
    let Some(table) = (unsafe { lookup::of(call.object(0)) }) else {
        return Box::new(|color| color);
    };
    let is_plain = call.number(1) == AS_IS;
    Box::new(move |color| {
        if is_plain {
            let [red, green, blue, _] = table.find(color);
            return [red, green, blue, color[3]];
        }
        let [red, green, blue, _] = table.find(straight(color));
        multiplied([red, green, blue, color[3]])
    })
}

/// Takes what shines too brightly to what the screen gives: up to half of what it gives stays the
/// same, and from there it approaches the most it gives without reaching it.
pub fn hdr_tone_map<'a>(call: &'a Call) -> Shade<'a> {
    /// How brightly a normal white shines, in nits.
    const WHITE: f32 = 80.0;
    const TO_SDR: u32 = 1;
    let most = call.float(1).max(1.0) / WHITE;
    let gain = match call.number(2) {
        TO_SDR => 1.0,
        // On a screen that gives more than enough, normal content also looks somewhat lighter.
        _ => (most * 0.534).min(1.336),
    };
    let curve = move |value: f32| {
        let share = value * gain / most;
        if share <= 0.5 {
            return share * most;
        }
        let over = share - 0.5;
        most * (0.5 + 0.5 * over / (over + 0.42))
    };
    Box::new(move |[red, green, blue, alpha]| [curve(red), curve(green), curve(blue), alpha])
}

/// It only counts colors: what it draws is empty.
pub fn histogram<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    call.area(0)?;
    Ok(Plan::nothing())
}

/// What share of the pixels falls in each bin of one of the colors.
pub fn histogram_of(call: &Call) -> Result<Vec<f32>, i32> {
    let count = call.number(0).clamp(2, 1024) as usize;
    let channel = call.number(1).min(3) as usize;
    let picture = call.pixels(0, outer(&call.area(0)?))?;
    let mut all = alloc::vec![0.0; count];
    let share = 1.0 / picture.data.len().max(1) as f32;
    for pixel in &picture.data {
        let at = (unit(straight(*pixel)[channel]) * count as f32) as usize;
        all[at.min(count - 1)] += share;
    }
    Ok(all)
}

// --- The noise ---

/// How many different directions there are.
const COUNT: usize = 256;

/// The `feTurbulence` noise: at each corner of a grid there is a random direction, and between them
/// it changes gradually.
struct Noise {
    order: Vec<usize>,
    slopes: Vec<[[f32; 2]; 4]>,
}

impl Noise {
    /// With the same seed, the result is always the same.
    fn new(seed: i32) -> Self {
        const MODULUS: i64 = 0x7FFF_FFFF;
        const FACTOR: i64 = 16807;
        let mut value = match seed as i64 {
            seed if seed <= 0 => -(seed % (MODULUS - 1)) + 1,
            seed => seed.min(MODULUS - 1),
        };
        let mut next = || {
            value = value * FACTOR % MODULUS;
            value
        };
        let mut slopes = alloc::vec![[[0.0; 2]; 4]; COUNT];
        for channel in 0..4 {
            for slope in &mut slopes {
                let sizes = [next(), next()].map(|part| {
                    let part = part % (2 * COUNT as i64) - COUNT as i64;
                    part as f32 / COUNT as f32
                });
                let whole = libm::hypotf(sizes[0], sizes[1]);
                slope[channel] = sizes.map(|part| part / whole);
            }
        }
        let mut order: Vec<usize> = (0..COUNT).collect();
        for at in (1..COUNT).rev() {
            order.swap(at, next() as usize % COUNT);
        }
        Self { order, slopes }
    }

    fn at(&self, channel: usize, [x, y]: [f32; 2], stitch: Option<&Stitch>) -> f32 {
        /// So that there are no negative numbers.
        const FAR: f32 = 4096.0;
        let split = |value: f32, axis: usize| {
            let value = value + FAR;
            let low = libm::floorf(value);
            // When stitching, the last line is the first one again.
            let wrap = |line: i32| match stitch {
                Some(stitch) if line >= stitch.last[axis] => line - stitch.size[axis],
                _ => line,
            };
            let mask = |line: i32| wrap(line) as usize % COUNT;
            (mask(low as i32), mask(low as i32 + 1), value - low)
        };
        let ((left, right, across), (top, bottom, along)) = (split(x, 0), split(y, 1));
        let corner = |column: usize, row: usize, x: f32, y: f32| {
            let slope = self.order[(self.order[column] + row) % COUNT];
            let [a, b] = self.slopes[slope][channel];
            a * x + b * y
        };
        let ease = |part: f32| part * part * (3.0 - 2.0 * part);
        let line = |a: f32, b: f32, share: f32| a + (b - a) * share;
        let (over, under) = (ease(across), ease(along));
        line(
            line(
                corner(left, top, across, along),
                corner(right, top, across - 1.0, along),
                over,
            ),
            line(
                corner(left, bottom, across, along - 1.0),
                corner(right, bottom, across - 1.0, along - 1.0),
                over,
            ),
            under,
        )
    }
}

/// Where the noise is stitched so that it can be repeated.
#[derive(Clone, Copy)]
struct Stitch {
    size: [i32; 2],
    last: [i32; 2],
}

pub fn turbulence<'a>(call: &'a Call) -> Result<Plan<'a>, i32> {
    /// `D2D1_TURBULENCE_NOISE_TURBULENCE`.
    const ROUGH: u32 = 1;
    let ([x, y], [wide, high]) = (call.some::<2>(0), call.some::<2>(1));
    let mut frequency = call.some::<2>(2);
    let octaves = call.number(3).min(15);
    let noise = Noise::new(call.number(4) as i32);
    let is_rough = call.number(5) == ROUGH;
    let stitch = call.is_on(6).then(|| {
        // A whole number of cycles in what it takes up.
        let size = [0, 1].map(|axis| {
            let long = [wide, high][axis];
            let value = &mut frequency[axis];
            if *value > 0.0 && long > 0.0 {
                let low = libm::floorf(long * *value) / long;
                let above = libm::ceilf(long * *value) / long;
                *value = if low > 0.0 && *value / low < above / *value {
                    low
                } else {
                    above
                };
            }
            (long * *value + 0.5) as i32
        });
        let start = [x, y];
        let last = |axis: usize| (start[axis] * frequency[axis] + 4096.0) as i32 + size[axis];
        Stitch {
            size,
            last: [last(0), last(1)],
        }
    });
    let bounds = crate::image::in_cells(
        &Rect {
            left: x,
            top: y,
            right: x + wide,
            bottom: y + high,
        },
        &call.scene,
    );
    let [right, down] = call.scene.scale;
    Ok(Plan::new(bounds, move |cells: Cells| {
        Ok(Picture::made(cells, |x, y| {
            let place = [x as f32 / right, y as f32 / down];
            let made: Pixel = core::array::from_fn(|channel| {
                let mut at = [place[0] * frequency[0], place[1] * frequency[1]];
                let (mut sum, mut share, mut stitch) = (0.0, 1.0, stitch);
                for _ in 0..octaves {
                    let value = noise.at(channel, at, stitch.as_ref());
                    sum += if is_rough { value.abs() } else { value } * share;
                    at = at.map(|part| part * 2.0);
                    share /= 2.0;
                    if let Some(stitch) = &mut stitch {
                        stitch.size = stitch.size.map(|size| size * 2);
                        stitch.last = stitch.last.map(|last| last * 2 - 4096);
                    }
                }
                unit(if is_rough { sum } else { (sum + 1.0) / 2.0 })
            });
            multiplied(made)
        }))
    }))
}
