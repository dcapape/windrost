//! What to stroke with.

use crate::brush::Brush;
use crate::caps::{Cap, Custom};
use crate::matrix::Matrix;
use crate::records::{MAGIC, Reader, floats, matrix, number};
use crate::{Failure, Result, api, at, discard, give, list, put};
use alloc::boxed::Box;
use alloc::vec::Vec;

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
    pub start: Cap,
    pub end: Cap,
    /// `DashCap`, with the same numbers as the caps of the line.
    pub dash_cap: i32,
    pub join: i32,
    pub miter: f32,
    /// `PenAlignment`.
    pub alignment: i32,
    /// Where the stripes of a pen that has several start and end, from 0 to 1.
    pub bands: Vec<f32>,
    pub matrix: Matrix,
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
            start: Cap::Simple(0),
            end: Cap::Simple(0),
            dash_cap: 0,
            join: 0,
            miter: 10.0,
            alignment: 0,
            bands: Vec::new(),
            matrix: Matrix::SAME,
        }
    }

    /// One of any color, only for its shape.
    pub fn plain(width: f32) -> Self {
        Self::new(Brush::Solid(0), width, 0)
    }

    /// It paints a line without anything else.
    pub fn is_plain(&self) -> bool {
        let is_flat = |cap: &Cap| matches!(cap, Cap::Simple(0));
        self.dashes().is_empty() && is_flat(&self.start) && is_flat(&self.end)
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

/// `PenData`: what is written of a pen, in this order.
const HAS_MATRIX: u32 = 1;
const HAS_START: u32 = 2;
const HAS_END: u32 = 4;
const HAS_JOIN: u32 = 8;
const HAS_MITER: u32 = 0x10;
const HAS_STYLE: u32 = 0x20;
const HAS_DASH_CAP: u32 = 0x40;
const HAS_OFFSET: u32 = 0x80;
const HAS_DASHES: u32 = 0x100;
const HAS_ALIGNMENT: u32 = 0x200;
const HAS_BANDS: u32 = 0x400;
const HAS_CUSTOM_START: u32 = 0x800;
const HAS_CUSTOM_END: u32 = 0x1000;

/// The style of the dashes given by the program.
const CUSTOM: i32 = 5;

fn write_list(target: &mut Vec<u8>, list: &[f32]) {
    number(target, list.len() as u32);
    floats(target, list);
}

fn read_list(reader: &mut Reader) -> Result<Vec<f32>> {
    let count = reader.count()?;
    (0..count).map(|_| reader.float()).collect()
}

impl Pen {
    pub fn write(&self, target: &mut Vec<u8>) {
        let usual = Self::plain(0.0);
        let is_custom = |cap: &Cap| matches!(cap, Cap::Custom(_));
        let has_dashes = self.style == CUSTOM && !self.dashes.is_empty();
        let mut flags = 0;
        for (flag, is_there) in [
            (HAS_MATRIX, self.matrix != Matrix::SAME),
            (HAS_START, self.start.kind() != 0),
            (HAS_END, self.end.kind() != 0),
            (HAS_JOIN, self.join != 0),
            (HAS_MITER, self.miter != usual.miter),
            (HAS_STYLE, self.style != 0 && !has_dashes),
            (HAS_DASH_CAP, self.dash_cap != 0),
            (HAS_OFFSET, self.offset != 0.0),
            (HAS_DASHES, has_dashes),
            (HAS_ALIGNMENT, self.alignment != 0),
            (HAS_BANDS, !self.bands.is_empty()),
            (HAS_CUSTOM_START, is_custom(&self.start)),
            (HAS_CUSTOM_END, is_custom(&self.end)),
        ] {
            flags |= if is_there { flag } else { 0 };
        }
        let has = |flag: u32| flags & flag != 0;
        [MAGIC, 0, flags, self.unit as u32]
            .into_iter()
            .for_each(|value| number(target, value));
        floats(target, &[self.width]);
        if has(HAS_MATRIX) {
            floats(target, &self.matrix.0);
        }
        for (flag, value) in [
            (HAS_START, self.start.kind() as u32),
            (HAS_END, self.end.kind() as u32),
            (HAS_JOIN, self.join as u32),
            (HAS_MITER, self.miter.to_bits()),
            (HAS_STYLE, self.style as u32),
            (HAS_DASH_CAP, self.dash_cap as u32),
            (HAS_OFFSET, self.offset.to_bits()),
        ] {
            if has(flag) {
                number(target, value);
            }
        }
        if has(HAS_DASHES) {
            write_list(target, &self.dashes);
        }
        if has(HAS_ALIGNMENT) {
            number(target, self.alignment as u32);
        }
        if has(HAS_BANDS) {
            write_list(target, &self.bands);
        }
        for cap in [&self.start, &self.end] {
            if let Some(custom) = cap.custom() {
                let mut own = Vec::new();
                custom.write(&mut own);
                number(target, own.len() as u32);
                target.extend(own);
            }
        }
        self.brush.write(target);
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        reader.version()?;
        reader.number()?;
        let flags = reader.number()?;
        let has = |flag: u32| flags & flag != 0;
        let unit = unit_of(reader.whole()?)?;
        let mut pen = Self::new(Brush::Solid(0), reader.float()?, unit);
        if has(HAS_MATRIX) {
            pen.matrix = matrix(reader)?;
        }
        for (flag, cap) in [(HAS_START, &mut pen.start), (HAS_END, &mut pen.end)] {
            if has(flag) {
                *cap = Cap::Simple(reader.whole()?);
            }
        }
        if has(HAS_JOIN) {
            pen.join = reader.whole()?;
        }
        if has(HAS_MITER) {
            pen.miter = reader.float()?;
        }
        if has(HAS_STYLE) {
            pen.style = reader.whole()?;
        }
        if has(HAS_DASH_CAP) {
            pen.dash_cap = reader.whole()?;
        }
        if has(HAS_OFFSET) {
            pen.offset = reader.float()?;
        }
        if has(HAS_DASHES) {
            pen.dashes = read_list(reader)?;
            let is_right = |dash: &f32| *dash > 0.0;
            if !pen.dashes.iter().all(is_right) {
                return Err(Failure::InvalidParameter);
            }
            pen.style = if pen.dashes.is_empty() { 0 } else { CUSTOM };
        }
        if has(HAS_ALIGNMENT) {
            pen.alignment = reader.whole()?;
        }
        if has(HAS_BANDS) {
            pen.bands = read_list(reader)?;
        }
        for (flag, cap) in [
            (HAS_CUSTOM_START, &mut pen.start),
            (HAS_CUSTOM_END, &mut pen.end),
        ] {
            if has(flag) {
                let size = reader.count()?;
                *cap = Cap::Custom(Box::new(Custom::read(&mut reader.piece(size)?)?));
            }
        }
        pen.brush = Brush::read(reader)?;
        Ok(pen)
    }
}

/// `UnitDisplay` is not valid for pens.
fn unit_of(unit: i32) -> Result<i32> {
    const DISPLAY: i32 = 1;
    match (0..=6).contains(&unit) && unit != DISPLAY {
        true => Ok(unit),
        false => Err(Failure::InvalidParameter),
    }
}

unsafe fn give_custom(cap: &Cap, target: *mut *mut Custom) -> Result {
    unsafe {
        match cap.custom() {
            Some(custom) => give(target, custom),
            None => put(target, core::ptr::null_mut()),
        }
    }
}

crate::matrices! {
    Pen, |pen: &'static mut Pen| Result::Ok(&mut pen.matrix), GdipSetPenTransform
        GdipGetPenTransform GdipResetPenTransform GdipMultiplyPenTransform
        GdipTranslatePenTransform GdipScalePenTransform GdipRotatePenTransform;
}

api! {
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, target: *mut *mut Pen) {
        give(target, Pen::new(Brush::Solid(color), width, unit_of(unit)?))?;
    }

    fn GdipCreatePen2(brush: *mut Brush, width: f32, unit: i32, target: *mut *mut Pen) {
        give(target, Pen::new(at(brush)?.clone(), width, unit_of(unit)?))?;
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
            _ => return Err(Failure::InvalidParameter),
        }
    }

    fn GdipSetPenBrushFill(pen: *mut Pen, brush: *mut Brush) {
        at(pen)?.brush = at(brush)?.clone();
    }

    fn GdipGetPenFillType(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.brush.kind())?;
    }

    fn GdipGetPenBrushFill(pen: *mut Pen, target: *mut *mut Brush) {
        give(target, at(pen)?.brush.clone())?;
    }

    fn GdipSetPenDashStyle(pen: *mut Pen, style: i32) {
        // The others are accepted, but do nothing.
        if (0..=5).contains(&style) {
            let pen = at(pen)?;
            if style == 5 && pen.style != 5 {
                pen.dashes = pen.dashes().to_vec();
            }
            pen.style = style;
        }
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

    fn GdipGetPenDashCount(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.dashes().len() as i32)?;
    }

    fn GdipGetPenDashArray(pen: *mut Pen, target: *mut f32, count: i32) {
        let dashes = at(pen)?.dashes();
        if target.is_null() || count < 0 {
            return Err(Failure::InvalidParameter);
        }
        if dashes.is_empty() || dashes.len() < count as usize {
            return Err(Failure::OutOfMemory);
        }
        target.copy_from_nonoverlapping(dashes.as_ptr(), count as usize);
    }

    fn GdipSetPenStartCap(pen: *mut Pen, cap: i32) {
        at(pen)?.start = Cap::Simple(cap);
    }

    fn GdipSetPenEndCap(pen: *mut Pen, cap: i32) {
        at(pen)?.end = Cap::Simple(cap);
    }

    fn GdipGetPenStartCap(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.start.kind())?;
    }

    fn GdipGetPenEndCap(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.end.kind())?;
    }

    fn GdipSetPenCustomStartCap(pen: *mut Pen, cap: *mut Custom) {
        at(pen)?.start = Cap::Custom(Box::new(at(cap)?.clone()));
    }

    fn GdipSetPenCustomEndCap(pen: *mut Pen, cap: *mut Custom) {
        at(pen)?.end = Cap::Custom(Box::new(at(cap)?.clone()));
    }

    fn GdipGetPenCustomStartCap(pen: *mut Pen, target: *mut *mut Custom) {
        give_custom(&at(pen)?.start, target)?;
    }

    fn GdipGetPenCustomEndCap(pen: *mut Pen, target: *mut *mut Custom) {
        give_custom(&at(pen)?.end, target)?;
    }

    fn GdipSetPenLineCap197819(pen: *mut Pen, start: i32, end: i32, dash: i32) {
        let pen = at(pen)?;
        (pen.start, pen.end) = (Cap::Simple(start), Cap::Simple(end));
        pen.dash_cap = dash_cap(dash);
    }

    fn GdipSetPenDashCap197819(pen: *mut Pen, cap: i32) {
        at(pen)?.dash_cap = dash_cap(cap);
    }

    fn GdipGetPenDashCap197819(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.dash_cap)?;
    }

    fn GdipSetPenCompoundArray(pen: *mut Pen, places: *const f32, count: i32) {
        let places = list(places, count)?;
        let is_right = places.iter().all(|place| (0.0..=1.0).contains(place))
            && places.is_sorted()
            && places.len() % 2 == 0;
        if places.is_empty() || !is_right {
            return Err(Failure::InvalidParameter);
        }
        at(pen)?.bands = places.to_vec();
    }

    fn GdipGetPenCompoundCount(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.bands.len() as i32)?;
    }

    fn GdipGetPenCompoundArray(pen: *mut Pen, target: *mut f32, count: i32) {
        let bands = &at(pen)?.bands;
        if target.is_null() || count <= 0 || bands.len() < count as usize {
            return Err(Failure::InvalidParameter);
        }
        target.copy_from_nonoverlapping(bands.as_ptr(), count as usize);
    }

    fn GdipSetPenUnit(pen: *mut Pen, unit: i32) {
        at(pen)?.unit = unit_of(unit)?;
    }

    fn GdipGetPenLineJoin(pen: *mut Pen, target: *mut i32) {
        put(target, at(pen)?.join)?;
    }

    fn GdipGetPenMiterLimit(pen: *mut Pen, target: *mut f32) {
        put(target, at(pen)?.miter)?;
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

/// Only the round one and the triangle; the others are flat.
fn dash_cap(cap: i32) -> i32 {
    match cap {
        2 | 3 => cap,
        _ => 0,
    }
}
