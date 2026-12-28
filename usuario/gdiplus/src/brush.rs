//! What to fill with and what to stroke with.

use crate::surface::{divide, multiply};
use crate::{Failure, api, at, discard, give, list, put};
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
}

/// The hatches available, out of the 53 of GDI+: the six that GDI also has.
const HATCHES: i32 = 6;

impl Brush {
    pub fn color(&self, x: i32, y: i32) -> u32 {
        match *self {
            Self::Solid(color) => color,
            Self::Hatch { style, front, back } => {
                /// The diagonal ones are antialiased: what they cover in place and beside it.
                const SLANTED: [u32; 8] = [232, 63, 0, 0, 0, 0, 0, 63];
                let slanted = |away: i32| SLANTED[(away & 7) as usize];
                let straight = |at: i32| if at & 7 == 0 { 255 } else { 0 };
                let covered = match style {
                    0 => straight(y),
                    1 => straight(x),
                    2 => slanted(x - y),
                    3 => slanted(x + y + 1),
                    4 => straight(x).max(straight(y)),
                    _ => slanted(x - y).max(slanted(x + y + 1)),
                };
                between(back, front, covered)
            }
        }
    }

    /// A `BrushType` number.
    fn kind(&self) -> i32 {
        matches!(self, Self::Hatch { .. }) as i32
    }
}

/// A color between two others: with 0, the first; with 255, the second.
fn between(one: u32, other: u32, covered: u32) -> u32 {
    let (one, other) = (multiply(one), multiply(other));
    let mix = |shift: u32| {
        let of = |color: u32, weight: u32| (color >> shift & 0xFF) * weight;
        (of(one, 255 - covered) + of(other, covered) + 127) / 255 << shift
    };
    divide(mix(24) | mix(16) | mix(8) | mix(0))
}

#[derive(Clone)]
pub struct Pen {
    pub brush: Brush,
    pub width: f32,
    pub unit: i32,
    /// `DashStyle`; 5 is the one given by the program.
    style: i32,
    /// What each dash and each gap measures, in pen widths.
    dashes: Vec<f32>,
    pub offset: f32,
    pub start: i32,
    pub end: i32,
    pub join: i32,
    pub miter: f32,
    /// `PenAlignment`: it is stored, but it is always stroked centered.
    alignment: i32,
}

impl Pen {
    fn new(brush: Brush, width: f32, unit: i32) -> Self {
        Self {
            brush,
            width,
            unit,
            style: 0,
            dashes: Vec::new(),
            offset: 0.0,
            start: 0,
            end: 0,
            join: 0,
            miter: 10.0,
            alignment: 0,
        }
    }

    /// Dashes and gaps, if it has them.
    pub fn dashes(&self) -> &[f32] {
        match self.style {
            1 => &[3.0, 1.0],
            2 => &[1.0, 1.0],
            3 => &[3.0, 1.0, 1.0, 1.0],
            4 => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            5 => &self.dashes,
            _ => &[],
        }
    }
}

api! {
    fn GdipCreateSolidFill(color: u32, target: *mut *mut Brush) {
        give(target, Brush::Solid(color))?;
    }

    fn GdipSetSolidFillColor(brush: *mut Brush, color: u32) {
        *at(brush)? = Brush::Solid(color);
    }

    fn GdipGetSolidFillColor(brush: *mut Brush, target: *mut u32) {
        put(target, at(brush)?.color(0, 0))?;
    }

    fn GdipCreateHatchBrush(style: i32, front: u32, back: u32, target: *mut *mut Brush) {
        if !(0..HATCHES).contains(&style) {
            return Err(Failure::NotImplemented);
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

    fn GdipCreatePen1(color: u32, width: f32, unit: i32, target: *mut *mut Pen) {
        give(target, Pen::new(Brush::Solid(color), width, unit))?;
    }

    fn GdipCreatePen2(brush: *mut Brush, width: f32, unit: i32, target: *mut *mut Pen) {
        give(target, Pen::new(at(brush)?.clone(), width, unit))?;
    }

    fn GdipClonePen(pen: *mut Pen, target: *mut *mut Pen) {
        give(target, at(pen)?.clone())?;
    }

    fn GdipDeletePen(pen: *mut Pen) {
        discard(pen)?;
    }

    fn GdipSetPenWidth(pen: *mut Pen, width: f32) {
        at(pen)?.width = width;
    }

    fn GdipGetPenWidth(pen: *mut Pen, target: *mut f32) {
        put(target, at(pen)?.width)?;
    }

    fn GdipGetPenUnit(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.unit)?;
    }

    fn GdipSetPenColor(pen: *mut Pen, color: u32) {
        at(pen)?.brush = Brush::Solid(color);
    }

    fn GdipGetPenColor(pen: *mut Pen, target: *mut u32) {
        match at(pen)?.brush {
            Brush::Solid(color) => put(target, color)?,
            Brush::Hatch { .. } => return Err(Failure::WrongState),
        }
    }

    fn GdipSetPenBrushFill(pen: *mut Pen, brush: *mut Brush) {
        at(pen)?.brush = at(brush)?.clone();
    }

    fn GdipGetPenBrushFill(pen: *mut Pen, target: *mut *mut Brush) {
        give(target, at(pen)?.brush.clone())?;
    }

    fn GdipSetPenDashStyle(pen: *mut Pen, style: i32) {
        at(pen)?.style = style;
    }

    fn GdipGetPenDashStyle(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.style)?;
    }

    fn GdipSetPenDashOffset(pen: *mut Pen, offset: f32) {
        at(pen)?.offset = offset;
    }

    fn GdipGetPenDashOffset(pen: *mut Pen, target: *mut f32) {
        put(target, at(pen)?.offset)?;
    }

    fn GdipSetPenDashArray(pen: *mut Pen, dashes: *const f32, count: i32) {
        let dashes = list(dashes, count)?;
        if dashes.is_empty() || dashes.iter().any(|&dash| dash <= 0.0) {
            return Err(Failure::InvalidParameter);
        }
        let pen = at(pen)?;
        pen.dashes = dashes.to_vec();
        pen.style = 5;
    }

    fn GdipSetPenStartCap(pen: *mut Pen, cap: i32) {
        at(pen)?.start = cap;
    }

    fn GdipSetPenEndCap(pen: *mut Pen, cap: i32) {
        at(pen)?.end = cap;
    }

    fn GdipSetPenLineCap197819(pen: *mut Pen, start: i32, end: i32, _dash: i32) {
        let pen = at(pen)?;
        (pen.start, pen.end) = (start, end);
    }

    fn GdipSetPenLineJoin(pen: *mut Pen, join: i32) {
        at(pen)?.join = join;
    }

    fn GdipSetPenMiterLimit(pen: *mut Pen, limit: f32) {
        at(pen)?.miter = limit.max(1.0);
    }

    fn GdipSetPenMode(pen: *mut Pen, alignment: i32) {
        at(pen)?.alignment = alignment;
    }

    fn GdipGetPenMode(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.alignment)?;
    }
}
