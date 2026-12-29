//! What to fill with.

use crate::gradient::{Center, CenterPaint, Line, LinePaint};
use crate::graphics::Lens;
use crate::matrix::Matrix;
use crate::records::{MAGIC, Reader, number};
use crate::surface::{divide, multiply};
use crate::texture::{Texture, TexturePaint};
use crate::{Failure, Result, api, at, discard, give, put};
use alloc::boxed::Box;
use alloc::vec::Vec;

#[derive(Clone)]
pub enum Brush {
    Solid(u32),
    /// A hatch of 8 by 8 pixels, which does not move with the drawing.
    Hatch {
        style: i32,
        front: u32,
        back: u32,
    },
    Line(Line),
    Center(Center),
    Texture(Box<Texture>),
}

/// A brush ready to paint pixels in a certain drawing.
pub enum Paint {
    Solid(u32),
    /// The style, the colors and where it starts.
    Hatch(i32, [u32; 2], (i32, i32)),
    Line(LinePaint),
    Center(CenterPaint),
    Texture(Box<TexturePaint>),
    /// With a matrix that flattens everything there is nothing to see.
    Nothing,
}

/// `HatchStyle`: the pixels of each one that have the first color, by rows and with the left one in
/// the highest bit. The second, the third and the fifth are drawn smoothed instead.
const HATCHES: [[u8; 8]; 53] = [
    [0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0xFF, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x80, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00],
    [0x80, 0x00, 0x08, 0x00, 0x80, 0x00, 0x08, 0x00],
    [0x88, 0x00, 0x22, 0x00, 0x88, 0x00, 0x22, 0x00],
    [0x88, 0x22, 0x88, 0x22, 0x88, 0x22, 0x88, 0x22],
    [0xAA, 0x44, 0xAA, 0x11, 0xAA, 0x44, 0xAA, 0x11],
    [0xAA, 0x55, 0xAA, 0x51, 0xAA, 0x55, 0xAA, 0x15],
    [0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55],
    [0xEE, 0x55, 0xBB, 0x55, 0xEE, 0x55, 0xBB, 0x55],
    [0x77, 0xDD, 0x77, 0xDD, 0x77, 0xDD, 0x77, 0xDD],
    [0x77, 0xFF, 0xDD, 0xFF, 0x77, 0xFF, 0xDD, 0xFF],
    [0xEF, 0xFF, 0xFE, 0xFF, 0xEF, 0xFF, 0xFE, 0xFF],
    [0xFF, 0xFF, 0xFF, 0xF7, 0xFF, 0xFF, 0xFF, 0x7F],
    [0x88, 0x44, 0x22, 0x11, 0x88, 0x44, 0x22, 0x11],
    [0x11, 0x22, 0x44, 0x88, 0x11, 0x22, 0x44, 0x88],
    [0xCC, 0x66, 0x33, 0x99, 0xCC, 0x66, 0x33, 0x99],
    [0x33, 0x66, 0xCC, 0x99, 0x33, 0x66, 0xCC, 0x99],
    [0xC1, 0xE0, 0x70, 0x38, 0x1C, 0x0E, 0x07, 0x83],
    [0x83, 0x07, 0x0E, 0x1C, 0x38, 0x70, 0xE0, 0xC1],
    [0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88, 0x88],
    [0xFF, 0x00, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00],
    [0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55],
    [0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00],
    [0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC],
    [0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00],
    [0x00, 0x00, 0x88, 0x44, 0x22, 0x11, 0x00, 0x00],
    [0x00, 0x00, 0x11, 0x22, 0x44, 0x88, 0x00, 0x00],
    [0xF0, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00],
    [0x80, 0x80, 0x80, 0x80, 0x08, 0x08, 0x08, 0x08],
    [0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04],
    [0xB1, 0x30, 0x03, 0x1B, 0xD8, 0xC0, 0x0C, 0x8D],
    [0x81, 0x42, 0x24, 0x18, 0x81, 0x42, 0x24, 0x18],
    [0x00, 0x18, 0x25, 0xC0, 0x00, 0x18, 0x25, 0xC0],
    [0x01, 0x02, 0x04, 0x08, 0x18, 0x24, 0x42, 0x81],
    [0xFF, 0x80, 0x80, 0x80, 0xFF, 0x08, 0x08, 0x08],
    [0x88, 0x54, 0x22, 0x45, 0x88, 0x14, 0x22, 0x51],
    [0xAA, 0x55, 0xAA, 0x55, 0xF0, 0xF0, 0xF0, 0xF0],
    [0x00, 0x10, 0x08, 0x10, 0x00, 0x80, 0x01, 0x80],
    [0xAA, 0x00, 0x80, 0x00, 0x80, 0x00, 0x80, 0x00],
    [0x80, 0x00, 0x22, 0x00, 0x08, 0x00, 0x22, 0x00],
    [0x03, 0x84, 0x48, 0x30, 0x0C, 0x02, 0x01, 0x01],
    [0xFF, 0x66, 0xFF, 0x99, 0xFF, 0x66, 0xFF, 0x99],
    [0x77, 0x89, 0x8F, 0x8F, 0x77, 0x98, 0xF8, 0xF8],
    [0xFF, 0x88, 0x88, 0x88, 0xFF, 0x88, 0x88, 0x88],
    [0x99, 0x66, 0x66, 0x99, 0x99, 0x66, 0x66, 0x99],
    [0xF0, 0xF0, 0xF0, 0xF0, 0x0F, 0x0F, 0x0F, 0x0F],
    [0x82, 0x44, 0x28, 0x10, 0x28, 0x44, 0x82, 0x01],
    [0x10, 0x38, 0x7C, 0xFE, 0x7C, 0x38, 0x10, 0x00],
];

fn hatched(style: i32, [front, back]: [u32; 2], x: i32, y: i32) -> u32 {
    /// The diagonal ones are antialiased: what they cover in place and beside it.
    const SLANTED: [u32; 8] = [233, 63, 0, 0, 0, 0, 0, 63];
    let slanted = |away: i32| SLANTED[(away & 7) as usize];
    let covered = match style {
        2 => slanted(x - y),
        3 => slanted(x + y + 1),
        5 => slanted(x - y).max(slanted(x + y + 1)),
        _ => {
            let row = HATCHES[style as usize][(y & 7) as usize];
            (row << (x & 7) >> 7) as u32 * 255
        }
    };
    between(back, front, covered)
}

impl Paint {
    pub fn color(&self, x: i32, y: i32) -> u32 {
        match self {
            Self::Solid(color) => *color,
            Self::Hatch(style, colors, (left, top)) => hatched(*style, *colors, x - left, y - top),
            Self::Line(line) => line.color(x, y),
            Self::Center(center) => center.color(x, y),
            Self::Texture(texture) => texture.color(x, y),
            Self::Nothing => 0,
        }
    }
}

/// `BrushType`, in the metafiles too.
const SOLID: u32 = 0;
const HATCH: u32 = 1;
const TEXTURE: u32 = 2;
const CENTER: u32 = 3;
const LINE: u32 = 4;

impl Brush {
    pub fn write(&self, target: &mut Vec<u8>) {
        number(target, MAGIC);
        match self {
            Self::Solid(color) => [SOLID, *color]
                .into_iter()
                .for_each(|value| number(target, value)),
            Self::Hatch { style, front, back } => [HATCH, *style as u32, *front, *back]
                .into_iter()
                .for_each(|value| number(target, value)),
            Self::Texture(texture) => {
                number(target, TEXTURE);
                texture.write(target);
            }
            Self::Center(center) => {
                number(target, CENTER);
                center.write(target);
            }
            Self::Line(line) => {
                number(target, LINE);
                line.write(target);
            }
        }
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        reader.version()?;
        Ok(match reader.number()? {
            SOLID => Self::Solid(reader.number()?),
            HATCH => {
                let style = reader.whole()?;
                if !(0..HATCHES.len() as i32).contains(&style) {
                    return Err(Failure::InvalidParameter);
                }
                let (front, back) = (reader.number()?, reader.number()?);
                Self::Hatch { style, front, back }
            }
            TEXTURE => Self::Texture(Box::new(Texture::read(reader)?)),
            CENTER => Self::Center(Center::read(reader)?),
            LINE => Self::Line(Line::read(reader)?),
            _ => return Err(Failure::InvalidParameter),
        })
    }

    /// The only color it has, if it hides what is below.
    pub fn opaque(&self) -> Option<u32> {
        match self {
            Self::Solid(color) if color >> 24 == 255 => Some(*color),
            _ => None,
        }
    }

    pub fn ready(&self, lens: &Lens) -> Paint {
        let paint = match self {
            Self::Solid(color) => Some(Paint::Solid(*color)),
            Self::Hatch { style, front, back } => {
                Some(Paint::Hatch(*style, [*front, *back], lens.origin))
            }
            Self::Line(line) => line.ready(lens).map(Paint::Line),
            Self::Center(center) => center.ready(lens).map(Paint::Center),
            Self::Texture(texture) => texture.ready(lens).map(Box::new).map(Paint::Texture),
        };
        paint.unwrap_or(Paint::Nothing)
    }

    /// A `BrushType` number.
    pub fn kind(&self) -> i32 {
        match self {
            Self::Solid(_) => 0,
            Self::Hatch { .. } => 1,
            Self::Texture(_) => 2,
            Self::Center(_) => 3,
            Self::Line(_) => 4,
        }
    }

    /// The matrix of those that have one.
    fn matrix(&mut self) -> Result<&mut Matrix> {
        match self {
            Self::Line(line) => Ok(&mut line.matrix),
            Self::Center(center) => Ok(&mut center.matrix),
            Self::Texture(texture) => Ok(&mut texture.matrix),
            _ => Err(Failure::InvalidParameter),
        }
    }
}

/// A color between two others: with 0, the first; with 255, the second.
fn between(one: u32, other: u32, covered: u32) -> u32 {
    let (one, other) = (multiply(one), multiply(other));
    let mix = |shift: u32| {
        let of = |color: u32, weight: u32| (color >> shift & 0xFF) * weight;
        ((of(one, 255 - covered) + of(other, covered) + 127) / 255) << shift
    };
    divide(mix(24) | mix(16) | mix(8) | mix(0))
}

api! {
    fn GdipCreateSolidFill(color: u32, target: *mut *mut Brush) {
        give(target, Brush::Solid(color))?;
    }

    fn GdipSetSolidFillColor(brush: *mut Brush, color: u32) {
        *at(brush)? = Brush::Solid(color);
    }

    fn GdipGetSolidFillColor(brush: *mut Brush, target: *mut u32) {
        match *at(brush)? {
            Brush::Solid(color) => put(target, color)?,
            _ => return Err(Failure::InvalidParameter),
        }
    }

    fn GdipCreateHatchBrush(style: i32, front: u32, back: u32, target: *mut *mut Brush) {
        if !(0..HATCHES.len() as i32).contains(&style) {
            return Err(Failure::InvalidParameter);
        }
        give(target, Brush::Hatch { style, front, back })?;
    }

    fn GdipCloneBrush(brush: *mut Brush, target: *mut *mut Brush) {
        give(target, at(brush)?.clone())?;
    }

    fn GdipDeleteBrush(brush: *mut Brush) {
        discard(brush)?;
    }

    fn GdipGetBrushType(brush: *mut Brush, target: *mut i32) {
        put(target, at(brush)?.kind())?;
    }


    fn GdipGetHatchStyle(brush: *mut Brush, target: *mut i32) {
        put(target, hatch_of(at(brush)?)?.0)?;
    }

    fn GdipGetHatchForegroundColor(brush: *mut Brush, target: *mut u32) {
        put(target, hatch_of(at(brush)?)?.1)?;
    }

    fn GdipGetHatchBackgroundColor(brush: *mut Brush, target: *mut u32) {
        put(target, hatch_of(at(brush)?)?.2)?;
    }
}

fn hatch_of(brush: &Brush) -> Result<(i32, u32, u32)> {
    match *brush {
        Brush::Hatch { style, front, back } => Ok((style, front, back)),
        _ => Err(Failure::InvalidParameter),
    }
}

/// The matrix of an object, with the seven functions that each one that has it carries.
#[macro_export]
macro_rules! matrices {
    ($($object:ty, $place:expr, $set:ident $get:ident $reset:ident $multiply:ident $move:ident
        $scale:ident $turn:ident;)*) => { $crate::api! { $(
        fn $set(object: *mut $object, matrix: *const $crate::matrix::Matrix) {
            let matrix = *matrix.as_ref().ok_or($crate::Failure::InvalidParameter)?;
            *$place($crate::at(object)?)? = matrix;
        }

        fn $get(object: *mut $object, matrix: *mut $crate::matrix::Matrix) {
            $crate::put(matrix, *$place($crate::at(object)?)?)?;
        }

        fn $reset(object: *mut $object) {
            *$place($crate::at(object)?)? = $crate::matrix::Matrix::SAME;
        }

        fn $multiply(object: *mut $object, matrix: *const $crate::matrix::Matrix, order: i32) {
            let matrix = *matrix.as_ref().ok_or($crate::Failure::InvalidParameter)?;
            $place($crate::at(object)?)?.join(&matrix, order);
        }

        fn $move(object: *mut $object, x: f32, y: f32, order: i32) {
            $place($crate::at(object)?)?.join(&$crate::matrix::Matrix::moving(x, y), order);
        }

        fn $scale(object: *mut $object, x: f32, y: f32, order: i32) {
            $place($crate::at(object)?)?.join(&$crate::matrix::Matrix::scaling(x, y), order);
        }

        fn $turn(object: *mut $object, degrees: f32, order: i32) {
            $place($crate::at(object)?)?.join(&$crate::matrix::Matrix::turning(degrees), order);
        }
    )* } };
}

matrices! {
    Brush, Brush::matrix, GdipSetLineTransform GdipGetLineTransform GdipResetLineTransform
        GdipMultiplyLineTransform GdipTranslateLineTransform GdipScaleLineTransform
        GdipRotateLineTransform;
    Brush, Brush::matrix, GdipSetPathGradientTransform GdipGetPathGradientTransform
        GdipResetPathGradientTransform GdipMultiplyPathGradientTransform
        GdipTranslatePathGradientTransform GdipScalePathGradientTransform
        GdipRotatePathGradientTransform;
    Brush, Brush::matrix, GdipSetTextureTransform GdipGetTextureTransform
        GdipResetTextureTransform GdipMultiplyTextureTransform GdipTranslateTextureTransform
        GdipScaleTextureTransform GdipRotateTextureTransform;
}
