//! Effects on images: blurring, sharpening and changing the colors.
//!
//! Microsoft documents what each one does, but not its exact formula. These come from comparing
//! what comes out in Windows for each value; the curves are approximate, and so is the correction
//! of red eyes.

use crate::attributes::Attributes;
use crate::bitmap::Image;
use crate::graphics::Graphics;
use crate::matrix::Matrix;
use crate::metafile::{Flat, moved};
use crate::startup::GdipAlloc;
use crate::surface::{ARGB, divide, is_indexed, multiply};
use crate::{Failure, Rect, Result, WholeRect, api, at, discard, give, put, sample};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Blur,
    Sharpen,
    Mixer,
    Table,
    Brightness,
    Hue,
    Levels,
    Tint,
    Balance,
    RedEye,
    Curve,
}

/// The `GUID` of each one, with the words of its parameters when it is created.
const KINDS: [(Kind, [u32; 4], &[u32]); 11] = [
    (
        Kind::Blur,
        [0x633C_80A4, 0x482B_1843, 0x28BE_F29E, 0xD4FD_C534],
        &[TEN, 0],
    ),
    (
        Kind::Sharpen,
        [0x63CB_F3EE, 0x402C_C526, 0xC562_718F, 0x4251_BF40],
        &[TEN, 50f32.to_bits()],
    ),
    (
        Kind::Mixer,
        [0x718F_2615, 0x40E3_7933, 0x685F_11A5, 0x74DD_14FE],
        &{
            let mut words = [0; 25];
            let mut at = 0;
            while at < 25 {
                words[at] = 1f32.to_bits();
                at += 6;
            }
            words
        },
    ),
    (
        Kind::Table,
        [0xA7CE_72A9, 0x40D7_0F7F, 0xC0D0_CCB3, 0x1232_5C2D],
        &{
            let mut words = [0; 256];
            let mut at = 0;
            while at < 256 {
                // Each byte, its own number.
                words[at] = (at as u32 % 64 * 4) * 0x0101_0101 + 0x0302_0100;
                at += 1;
            }
            words
        },
    ),
    (
        Kind::Brightness,
        [0xD3A1_DBE1, 0x4C17_8EC4, 0x97EA_4C9F, 0x3D34_1CAD],
        &[0; 2],
    ),
    (
        Kind::Hue,
        [0x8B2D_D6C3, 0x4D87_EB07, 0x0871_F0A5, 0x5F9C_6AE2],
        &[0; 3],
    ),
    (
        Kind::Levels,
        [0x99C3_54EC, 0x4F3A_2A31, 0xA817_348C, 0x253A_B303],
        &[100, 0, 0],
    ),
    (
        Kind::Tint,
        [0x1077_AF00, 0x4441_2848, 0xAD44_8994, 0x2C7A_2D4C],
        &[0; 2],
    ),
    (
        Kind::Balance,
        [0x537E_597D, 0x48DA_251E, 0xCA29_6496, 0xF870_6B49],
        &[0; 3],
    ),
    (
        Kind::RedEye,
        [0x74D2_9D05, 0x4266_69A4, 0xC53C_4995, 0x32B6_3628],
        &[0; 4],
    ),
    (
        Kind::Curve,
        [0xDD6A_0022, 0x4A67_58E4, 0x8ED4_9B9D, 0x3DA5_81B8],
        &[2, 0, 0],
    ),
];

const TEN: u32 = 10f32.to_bits();

pub struct Effect {
    kind: Kind,
    /// The structure of its parameters.
    words: Vec<u32>,
    /// Those of the red eyes.
    areas: Vec<Edges>,
}

/// `RECT`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Edges {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// For each value of blue, green, red and alpha, the one that comes out.
type Table = [[u8; 256]; 4];
/// Red, green, blue and alpha, from 0 to 1.
type Color = [f32; 4];

/// Its place in `Color`; in `Table` they go the other way around.
const BLUE: usize = 2;
const ALPHA: usize = 3;

/// The points of a line, and what is worth between them.
fn between(points: &[(f32, f32)], x: f32) -> f32 {
    for pair in points.windows(2) {
        let [(from, first), (to, last)] = [pair[0], pair[1]];
        if x <= to {
            return first + (last - first) * ((x - from) / (to - from)).max(0.0);
        }
    }
    points.last().map_or(0.0, |point| point.1)
}

/// The exponent of the middle tones, from -100 to 100.
fn middle(amount: i32) -> f32 {
    const POINTS: [(f32, f32); 8] = [
        (0.0, 1.0),
        (50.0, 2.0),
        (75.0, 3.0),
        (85.0, 3.8),
        (90.0, 4.4),
        (95.0, 5.35),
        (99.0, 7.8),
        (100.0, 10.0),
    ];
    let by = between(&POINTS, amount.unsigned_abs() as f32);
    if amount > 0 { 1.0 / by } else { by }
}

/// The contrast curve: each half, like a hyperbola.
fn contrast(x: f32, amount: i32) -> f32 {
    const MIDDLE: f32 = 128.0;
    const REST: f32 = 127.0;
    const POINTS: [(f32, f32); 7] = [
        (0.0, 0.0),
        (10.0, 0.124),
        (25.0, 0.303),
        (50.0, 0.573),
        (75.0, 0.783),
        (90.0, 0.875),
        (100.0, 0.917),
    ];
    let much = between(&POINTS, amount.unsigned_abs() as f32);
    let much = if amount < 0 { -much } else { much };
    let by = (1.0 + much) / (1.0 - much);
    let bent = |x: f32| x / (x + by * (1.0 - x));
    if x < MIDDLE {
        MIDDLE * bent(x / MIDDLE)
    } else {
        255.0 - REST * bent((255.0 - x) / REST)
    }
}

/// `CurveAdjustments`: the value that comes out of another one, both up to 255.
fn curve(kind: u32, amount: i32, x: f32) -> f32 {
    const EXPOSURE: u32 = 0;
    const DENSITY: u32 = 1;
    const CONTRAST: u32 = 2;
    const HIGHLIGHT: u32 = 3;
    const SHADOW: u32 = 4;
    const MIDTONE: u32 = 5;
    const WHITE: u32 = 6;
    /// How much of the contrast is noticed, from the dark ones to the middle.
    const DARK: [(f32, f32); 4] = [(0.0, 0.95), (0.5, 0.91), (0.75, 0.82), (1.0, 0.5)];
    /// And from the middle to the light ones, darkening them and lightening them.
    const DARKER: [(f32, f32); 5] = [
        (0.0, 0.25),
        (0.25, 0.42),
        (0.5, 0.65),
        (0.75, 0.86),
        (1.0, 0.92),
    ];
    const LIGHTER: [(f32, f32); 5] = [
        (0.0, 0.05),
        (0.2, 0.25),
        (0.4, 0.75),
        (0.55, 0.91),
        (1.0, 1.0),
    ];
    match kind {
        EXPOSURE | DENSITY => x + amount as f32,
        CONTRAST => contrast(x, amount),
        HIGHLIGHT if x >= 128.0 => {
            let ramp = if amount < 0 { &DARKER } else { &LIGHTER };
            x + (contrast(x, amount) - x) * between(ramp, (x - 128.0) / 127.0)
        }
        SHADOW if x < 128.0 => x + (contrast(x, -amount) - x) * between(&DARK, x / 128.0),
        HIGHLIGHT | SHADOW => x,
        MIDTONE => 255.0 * libm::powf(x / 255.0, middle(amount)),
        WHITE => stretch(x, 0.0, amount as f32) * 255.0,
        _ => stretch(x, amount as f32, 255.0) * 255.0,
    }
}

/// Where it is between two others, from 0 to 1.
fn stretch(x: f32, low: f32, high: f32) -> f32 {
    match high == low {
        true => (x >= low) as i32 as f32,
        false => ((x - low) / (high - low)).clamp(0.0, 1.0),
    }
}

/// Hue, from 0 to 6, saturation and lightness.
fn to_hue([red, green, blue]: [f32; 3]) -> [f32; 3] {
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (light, range) = ((most + least) / 2.0, most - least);
    if range == 0.0 {
        return [0.0, 0.0, light];
    }
    let hue = if most == red {
        (green - blue) / range + if green < blue { 6.0 } else { 0.0 }
    } else if most == green {
        (blue - red) / range + 2.0
    } else {
        (red - green) / range + 4.0
    };
    [hue, range / (1.0 - f32::abs(2.0 * light - 1.0)), light]
}

/// The most vivid color of a hue.
fn vivid(hue: f32) -> [f32; 3] {
    [0.0, 4.0, 2.0].map(|start| {
        let place = libm::fmodf(hue + start, 6.0);
        (f32::abs(place - 3.0) - 1.0).clamp(0.0, 1.0)
    })
}

fn from_hue([hue, saturation, light]: [f32; 3]) -> [f32; 3] {
    let range = (1.0 - f32::abs(2.0 * light - 1.0)) * saturation;
    vivid(hue).map(|part| light + (part - 0.5) * range)
}

/// How much each color counts in what is seen as light.
const WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];

fn light(color: [f32; 3]) -> f32 {
    color.iter().zip(WEIGHTS).map(|(part, by)| part * by).sum()
}

/// How far a blur reaches, and how much each point counts on each side.
fn bell(radius: f32) -> Vec<f32> {
    let spread = radius / 2.0;
    let reach = libm::ceilf(radius) as usize;
    let height = |away: usize| match away {
        0 => 1.0,
        _ => libm::expf(-((away * away) as f32) / (2.0 * spread * spread)),
    };
    let heights: Vec<f32> = (0..=reach).map(height).collect();
    let total = 2.0 * heights.iter().sum::<f32>() - 1.0;
    heights.iter().map(|height| height / total).collect()
}

/// Points with decimals, by rows.
struct Points {
    width: usize,
    colors: Vec<Color>,
}

impl Points {
    /// Multiplied by their opacity, with `margin` transparent points on each side.
    fn of(image: &Image, margin: i32) -> Result<Self> {
        let width = (image.width + 2 * margin) as usize;
        let count = width * (image.height + 2 * margin) as usize;
        let mut colors = Vec::new();
        let reserved = colors.try_reserve_exact(count);
        reserved.map_err(|_| Failure::OutOfMemory)?;
        colors.resize(count, [0.0; 4]);
        for y in 0..image.height {
            let start = (y + margin) as usize * width + margin as usize;
            for (to, color) in colors[start..].iter_mut().zip(image.row(y)) {
                *to = multiply(color).to_be_bytes().map(f32::from);
            }
        }
        Ok(Self { width, colors })
    }

    /// Blurs the rows and leaves them as columns: doing it twice, it is the same way up again.
    fn blurred(&self, weights: &[f32], is_clamped: bool) -> Self {
        let height = self.colors.len() / self.width;
        let mut colors = alloc::vec![[0.0; 4]; self.colors.len()];
        let last = self.width as isize - 1;
        for (y, row) in self.colors.chunks_exact(self.width).enumerate() {
            for x in 0..self.width {
                let mut sum = [0.0; 4];
                let reach = weights.len() as isize - 1;
                for away in -reach..=reach {
                    let from = x as isize + away;
                    let from = if is_clamped {
                        from.clamp(0, last)
                    } else {
                        from
                    };
                    let Some(color) = usize::try_from(from).ok().and_then(|from| row.get(from))
                    else {
                        continue;
                    };
                    let weight = weights[away.unsigned_abs()];
                    for (total, part) in sum.iter_mut().zip(color) {
                        *total += part * weight;
                    }
                }
                colors[x * height + y] = sum;
            }
        }
        Self {
            width: height,
            colors,
        }
    }

    fn image(&self) -> Result<Image> {
        let height = self.colors.len() / self.width;
        let colors: Vec<u32> = self.colors.iter().map(|&color| packed(color)).collect();
        Image::from_colors(self.width as i32, height as i32, ARGB, &colors)
    }
}

fn packed(color: Color) -> u32 {
    let parts = color.map(|part| (part.clamp(0.0, 255.0) + 0.5) as u8);
    divide(u32::from_be_bytes(parts))
}

impl Effect {
    fn new(kind: Kind, words: &[u32]) -> Self {
        Self {
            kind,
            words: words.to_vec(),
            areas: Vec::new(),
        }
    }

    fn size(&self) -> usize {
        self.words.len() * 4
    }

    fn whole(&self, at: usize) -> i32 {
        self.words[at] as i32
    }

    fn real(&self, at: usize) -> f32 {
        f32::from_bits(self.words[at])
    }

    fn is_right(&self) -> bool {
        let wholes = |most: &[(i32, i32)]| {
            let mut parts = most.iter().enumerate();
            parts.all(|(at, &(low, high))| (low..=high).contains(&self.whole(at)))
        };
        const PERCENT: (i32, i32) = (0, 100);
        const SIGNED: (i32, i32) = (-100, 100);
        const LIGHT: (i32, i32) = (-255, 255);
        const TURN: (i32, i32) = (-180, 180);
        match self.kind {
            Kind::Blur => (0.0..=255.0).contains(&self.real(0)),
            Kind::Sharpen => {
                (0.0..=255.0).contains(&self.real(0)) && (0.0..=100.0).contains(&self.real(1))
            }
            Kind::Mixer | Kind::Table | Kind::RedEye => true,
            Kind::Brightness => wholes(&[LIGHT, SIGNED]),
            Kind::Hue => wholes(&[TURN, SIGNED, SIGNED]),
            Kind::Levels => wholes(&[PERCENT, SIGNED, PERCENT]),
            Kind::Tint => wholes(&[TURN, SIGNED]),
            Kind::Balance => wholes(&[SIGNED; 3]),
            Kind::Curve => {
                let amount = match self.whole(0) {
                    0 | 1 => LIGHT,
                    2..=5 => SIGNED,
                    _ => (0, 255),
                };
                wholes(&[(0, 7), (0, 3), amount])
            }
        }
    }

    /// Those that change each channel on its own.
    fn table(&self) -> Option<Table> {
        let mut table: Table = [[0; 256]; 4];
        let mut fill = |of: &dyn Fn(usize, f32) -> f32| {
            for (channel, values) in table.iter_mut().enumerate() {
                for (x, value) in values.iter_mut().enumerate() {
                    let new = match channel {
                        ALPHA => x as f32,
                        _ => of(BLUE - channel, x as f32),
                    };
                    *value = (new.clamp(0.0, 255.0) + 0.5) as u8;
                }
            }
        };
        match self.kind {
            Kind::Table => {
                let bytes = self.words.iter().flat_map(|word| word.to_le_bytes());
                let places = table.iter_mut().flatten();
                places.zip(bytes).for_each(|(to, from)| *to = from);
            }
            Kind::Brightness => {
                const MIDDLE: f32 = 127.5;
                let (more, amount) = (self.whole(0) as f32, self.whole(1) as f32 / 100.0);
                fill(&|_, x| {
                    if amount == 1.0 {
                        return if x > MIDDLE - more / 2.0 { 255.0 } else { 0.0 };
                    }
                    let by = match amount > 0.0 {
                        true => 1.0 / (1.0 - amount),
                        false => 1.0 + amount,
                    };
                    (x - MIDDLE) * by + MIDDLE + more * (1.0 + by) / 2.0
                });
            }
            Kind::Levels => {
                let place = |at: usize| self.whole(at) as f32 * 2.55;
                let (high, power, low) = (place(0), middle(self.whole(1)), place(2));
                fill(&|_, x| 255.0 * libm::powf(stretch(x, low, high), power));
            }
            Kind::Balance => fill(&|channel, x| x * (1.0 + self.whole(channel) as f32 / 100.0)),
            Kind::Curve => {
                let (channel, amount) = (self.whole(1), self.whole(2));
                fill(
                    &|own, x| match channel == 0 || channel as usize == own + 1 {
                        true => curve(self.words[0], amount, x),
                        false => x,
                    },
                );
            }
            _ => return None,
        }
        Some(table)
    }

    /// Those that have to look at the whole color.
    fn color(&self, color: Color) -> Color {
        let [red, green, blue, alpha] = color;
        let parts = [red, green, blue];
        let [red, green, blue] = match self.kind {
            Kind::Mixer => {
                let from = [red, green, blue, alpha, 1.0];
                return core::array::from_fn(|to| {
                    let rows = from.iter().enumerate();
                    let sum: f32 = rows.map(|(row, part)| part * self.real(row * 5 + to)).sum();
                    sum
                });
            }
            Kind::Hue => {
                let [hue, saturation, light] = to_hue(parts);
                let turned = libm::fmodf(hue + 6.0 + self.whole(0) as f32 / 60.0, 6.0);
                let saturation = saturation * (1.0 + self.whole(1) as f32 / 100.0);
                let light = light + self.whole(2) as f32 / 100.0;
                from_hue([turned, saturation.min(1.0), light.clamp(0.0, 1.0)])
            }
            Kind::Tint => {
                // Towards the same light, but with that hue.
                let hue = vivid((self.whole(0) + 360) as f32 / 60.0);
                let by = self.whole(1) as f32 / 100.0;
                let most = red.max(green).max(blue);
                let gray = light(parts) - most * light(hue);
                core::array::from_fn(|at| parts[at] * (1.0 - by) + by * (gray + most * hue[at]))
            }
            _ => parts,
        };
        [red, green, blue, alpha]
    }

    /// Each color of the image, changed.
    fn recolored(&self, image: &mut Image) {
        let table = self.table();
        let change = |color: u32| {
            if let Some(table) = &table {
                let bytes = color.to_le_bytes();
                let new = core::array::from_fn(|at| table[at][bytes[at] as usize]);
                return u32::from_le_bytes(new);
            }
            let [alpha, red, green, blue] = color.to_be_bytes().map(|part| part as f32 / 255.0);
            let new = self.color([red, green, blue, alpha]);
            let [red, green, blue, alpha] =
                new.map(|part| (part.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            u32::from_be_bytes([alpha, red, green, blue])
        };
        let mut last = (0, change(0));
        for y in 0..image.height {
            for x in 0..image.width {
                let color = image.get(x, y);
                if color != last.0 {
                    last = (color, change(color));
                }
                image.set(x, y, last.1);
            }
        }
    }

    /// Where there is much more red than the rest, it becomes almost gray. The areas are measured
    /// from the corner of the whole image, and `image` starts at `(left, top)`.
    fn without_red_eyes(&self, image: &mut Image, (left, top): (i32, i32)) {
        for area in &self.areas {
            for y in (area.top - top).max(0)..(area.bottom - top).min(image.height) {
                for x in (area.left - left).max(0)..(area.right - left).min(image.width) {
                    let [alpha, red, green, blue] = image.get(x, y).to_be_bytes();
                    let excess = red as f32 - green.max(blue) as f32;
                    // Skin is reddish too.
                    let by = (excess / red.max(1) as f32 - 0.3).clamp(0.0, 0.2) * 5.0 * excess;
                    let less = (red as f32 - by * 0.53) as u8;
                    let more = |part: u8| (part as f32 + by * 0.24).min(255.0) as u8;
                    let new = [alpha, less, more(green), more(blue)];
                    image.set(x, y, u32::from_be_bytes(new));
                }
            }
        }
    }

    /// How many more points the result has on each side.
    fn margin(&self) -> i32 {
        match self.kind == Kind::Blur && self.whole(1) != 0 {
            true => libm::ceilf(self.real(0)) as i32,
            false => 0,
        }
    }

    /// The effect on a piece of the image, which also gets the margin if it is asked for.
    fn applied(&self, image: &Image, part: WholeRect, has_margin: bool) -> Result<Image> {
        let mut piece = image.copy(part, ARGB)?;
        match self.kind {
            Kind::Blur | Kind::Sharpen => {
                let margin = if has_margin { self.margin() } else { 0 };
                let is_clamped = self.kind == Kind::Sharpen || self.whole(1) == 0;
                let points = Points::of(&piece, margin)?;
                let radius = self.real(0);
                if radius == 0.0 {
                    return Ok(piece);
                }
                let weights = bell(radius);
                let mut blurred = points.blurred(&weights, is_clamped);
                blurred = blurred.blurred(&weights, is_clamped);
                if self.kind == Kind::Sharpen {
                    let much = self.real(1) / 100.0;
                    let by = much / (2.0 - much).min(2.5 - 2.0 * much);
                    for (color, own) in blurred.colors.iter_mut().zip(&points.colors) {
                        for at in 1..4 {
                            color[at] = (own[at] + (own[at] - color[at]) * by).clamp(0.0, own[0]);
                        }
                        color[0] = own[0];
                    }
                }
                let mut result = blurred.image()?;
                result.density = image.density;
                return Ok(result);
            }
            Kind::RedEye => self.without_red_eyes(&mut piece, (part.x, part.y)),
            _ => self.recolored(&mut piece),
        }
        Ok(piece)
    }
}

/// The part of the image that is inside those edges.
unsafe fn inside(image: &Image, edges: *const Edges) -> Result<WholeRect> {
    let Some(edges) = (unsafe { edges.as_ref() }) else {
        return Ok(WholeRect {
            x: 0,
            y: 0,
            width: image.width,
            height: image.height,
        });
    };
    let (x, y) = (edges.left.max(0), edges.top.max(0));
    let (right, bottom) = (edges.right.min(image.width), edges.bottom.min(image.height));
    if right <= x || bottom <= y {
        return Err(Failure::InvalidParameter);
    }
    Ok(WholeRect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

/// Gives the program the table that has been used, if it asks for it and there is one.
unsafe fn tell(effect: &Effect, is_asked: i32, data: *mut *mut u8, size: *mut i32) -> Result {
    if is_asked == 0 {
        return Ok(());
    }
    unsafe {
        let Some(table) = effect.table() else {
            put(data, core::ptr::null_mut())?;
            return put(size, 0);
        };
        let place = GdipAlloc(size_of::<Table>());
        if place.is_null() {
            return Err(Failure::OutOfMemory);
        }
        place.cast::<Table>().write(table);
        put(data, place)?;
        put(size, size_of::<Table>() as i32)
    }
}

api! {
    fn GdipCreateEffect(class: *const [u32; 4], target: *mut *mut Effect) {
        let class = class.as_ref().ok_or(Failure::InvalidParameter)?;
        let found = const { &KINDS }.iter().find(|(_, own, _)| own == class);
        let (kind, _, words) = found.ok_or(Failure::Win32)?;
        give(target, Effect::new(*kind, words))?;
    }

    fn GdipDeleteEffect(effect: *mut Effect) {
        discard(effect)?;
    }

    fn GdipGetEffectParameterSize(effect: *mut Effect, target: *mut u32) {
        let effect = at(effect)?;
        put(target, (effect.size() + effect.areas.len() * size_of::<Edges>()) as u32)?;
    }

    fn GdipGetEffectParameters(effect: *mut Effect, size: *mut u32, target: *mut u32) {
        let effect = at(effect)?;
        let areas = effect.areas.len() * size_of::<Edges>();
        if target.is_null() || (*at(size)? as usize) < effect.size() + areas {
            return Err(Failure::InvalidParameter);
        }
        target.copy_from_nonoverlapping(effect.words.as_ptr(), effect.words.len());
        if effect.kind == Kind::RedEye {
            // The areas go after, and they are pointed to from what goes before.
            let place = target.add(effect.words.len()).cast::<Edges>();
            place.copy_from_nonoverlapping(effect.areas.as_ptr(), effect.areas.len());
            target.add(2).cast::<*mut Edges>().write_unaligned(place);
        }
    }

    fn GdipSetEffectParameters(effect: *mut Effect, parameters: *const u32, size: u32) {
        let effect = at(effect)?;
        if parameters.is_null() || (size as usize) < effect.size() {
            return Err(Failure::InvalidParameter);
        }
        let count = effect.words.len();
        let words = (0..count).map(|at| parameters.add(at).read_unaligned()).collect();
        let mut new = Effect { kind: effect.kind, words, areas: Vec::new() };
        if new.kind == Kind::RedEye {
            let count = new.words[0] as usize;
            if count > (size as usize - new.size()) / size_of::<Edges>() {
                return Err(Failure::InvalidParameter);
            }
            // The program copies them after the rest, whatever the pointer says.
            let first = parameters.add(new.words.len()).cast::<Edges>();
            new.areas = (0..count).map(|at| first.add(at).read_unaligned()).collect();
        }
        if !new.is_right() {
            return Err(Failure::InvalidParameter);
        }
        *effect = new;
    }

    fn GdipBitmapApplyEffect(
        image: *mut Image, effect: *mut Effect, edges: *const Edges, is_asked: i32,
        data: *mut *mut u8, size: *mut i32,
    ) {
        let (image, effect) = (at(image)?, at(effect)?);
        if is_indexed(image.format) {
            return Err(Failure::InvalidParameter);
        }
        let part = inside(image, edges)?;
        let result = effect.applied(image, part, false)?;
        for y in 0..part.height {
            for x in 0..part.width {
                image.set(part.x + x, part.y + y, result.get(x, y));
            }
        }
        tell(effect, is_asked, data, size)?;
    }

    fn GdipBitmapCreateApplyEffect(
        images: *const *mut Image, count: i32, effect: *mut Effect, edges: *mut Edges,
        output: *mut Edges, target: *mut *mut Image, is_asked: i32, data: *mut *mut u8,
        size: *mut i32,
    ) {
        if images.is_null() || count != 1 {
            return Err(Failure::InvalidParameter);
        }
        let (image, effect) = (at(*images)?, at(effect)?);
        let part = inside(image, edges)?;
        // With only a part, the result does not come out of it.
        let is_whole = edges.is_null();
        let result = effect.applied(image, part, is_whole)?;
        if let Some(output) = output.as_mut() {
            let margin = (result.width - part.width) / 2;
            *output = Edges {
                left: part.x - margin,
                top: part.y - margin,
                right: part.x + part.width + margin,
                bottom: part.y + part.height + margin,
            };
        }
        give(target, result)?;
        tell(effect, is_asked, data, size)?;
    }

    /// Without a matrix, the piece stays in the place it had in the image.
    fn GdipDrawImageFX(
        graphics: *mut Graphics, image: *mut Image, source: *const Rect, matrix: *const Matrix,
        effect: *mut Effect, attributes: *const Attributes, unit: i32,
    ) {
        let (graphics, image) = (at(graphics)?, at(image)?);
        let source = match source.as_ref() {
            Some(source) => sample::in_points(image, *source, unit)?,
            None => image.bounds(),
        };
        let matrix = matrix.as_ref().unwrap_or(&Matrix::SAME);
        let target = sample::in_rect(source).map(|corner| matrix.apply(corner));
        let attributes = attributes.as_ref();
        let Some(effect) = effect.as_ref() else {
            return sample::draw(graphics, image, target, source, attributes);
        };
        let source = moved(image, source);
        let image = &*Flat::new(image)?;
        let edges = Edges {
            left: libm::floorf(source.x) as i32,
            top: libm::floorf(source.y) as i32,
            right: libm::ceilf(source.right()) as i32,
            bottom: libm::ceilf(source.bottom()) as i32,
        };
        let part = inside(image, &edges)?;
        let changed = effect.applied(image, part, false)?;
        let (x, y) = (source.x - part.x as f32, source.y - part.y as f32);
        let source = Rect { x, y, ..source };
        sample::draw(graphics, &changed, target, source, attributes)?;
    }
}
