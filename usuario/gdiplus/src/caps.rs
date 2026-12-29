//! The caps of the lines that programs draw, among them the arrows.

use crate::path::{Path, WINDING};
use crate::records::{MAGIC, Reader, floats, number, read_path, write_path};
use crate::{Failure, Point, Result, api, at, discard, give, put};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// How a line ends.
#[derive(Clone)]
pub enum Cap {
    /// `LineCap`.
    Simple(i32),
    Custom(Box<Custom>),
}

/// `LineCapCustom`.
pub const CUSTOM: i32 = 0xFF;

impl Cap {
    pub fn kind(&self) -> i32 {
        match self {
            Self::Simple(kind) => *kind,
            Self::Custom(_) => CUSTOM,
        }
    }

    pub fn custom(&self) -> Option<Custom> {
        match self {
            Self::Simple(_) => None,
            Self::Custom(custom) => Some((**custom).clone()),
        }
    }
}

/// `AdjustableArrowCap`, in pen widths.
#[derive(Clone, Copy)]
struct Arrow {
    height: f32,
    width: f32,
    inset: f32,
    is_filled: bool,
}

#[derive(Clone)]
enum Shape {
    Arrow(Arrow),
    Filled(Path),
    Stroked(Path),
}

#[derive(Clone)]
pub struct Custom {
    shape: Shape,
    base: i32,
    base_inset: f32,
    pub start: i32,
    pub end: i32,
    pub join: i32,
    pub scale: f32,
}

const TRIANGLE: i32 = 3;

/// `CustomLineCapType`, and what a figure is used for.
const FIGURE: u32 = 0;
const ARROW: u32 = 1;
const IS_FILLED: u32 = 1;
const IS_STROKED: u32 = 2;
/// The longest corner, in line widths: it cannot be chosen.
const MITER: f32 = 10.0;

impl Custom {
    fn new(shape: Shape, base: i32, base_inset: f32) -> Self {
        Self {
            shape,
            base,
            base_inset,
            start: 0,
            end: 0,
            join: 0,
            scale: 1.0,
        }
    }

    fn arrow(arrow: Arrow) -> Self {
        let mut cap = Self::new(Shape::Arrow(arrow), TRIANGLE, 0.0);
        cap.fit();
        cap
    }

    /// The line of an arrow ends where the arrow is as wide as it.
    fn fit(&mut self) {
        if let Shape::Arrow(Arrow { height, width, .. }) = self.shape {
            self.base_inset = if width > 0.0 { height / width } else { 0.0 };
        }
    }

    pub fn write(&self, target: &mut Vec<u8>) {
        number(target, MAGIC);
        let own = [self.start, self.end, self.join];
        let path = match &self.shape {
            Shape::Arrow(arrow) => {
                number(target, ARROW);
                floats(target, &[arrow.width, arrow.height, arrow.inset]);
                number(target, arrow.is_filled as u32);
                None
            }
            Shape::Filled(path) | Shape::Stroked(path) => {
                let is_filled = matches!(self.shape, Shape::Filled(_));
                number(target, FIGURE);
                number(target, if is_filled { IS_FILLED } else { IS_STROKED });
                number(target, self.base as u32);
                floats(target, &[self.base_inset]);
                Some(path)
            }
        };
        own.into_iter()
            .for_each(|value| number(target, value as u32));
        // The points at the end are not used by anyone.
        floats(target, &[MITER, self.scale, 0.0, 0.0, 0.0, 0.0]);
        if let Some(path) = path {
            let mut own = Vec::new();
            write_path(path, &mut own);
            number(target, own.len() as u32);
            target.extend(own);
        }
    }

    pub fn read(reader: &mut Reader) -> Result<Self> {
        reader.version()?;
        let is_arrow = reader.number()? == ARROW;
        let mut flags = 0;
        let mut cap = if is_arrow {
            let [width, height, inset] = reader.floats()?;
            let is_filled = reader.number()? != 0;
            Self::arrow(Arrow {
                height,
                width,
                inset,
                is_filled,
            })
        } else {
            flags = reader.number()?;
            let base = reader.whole()?;
            Self::new(Shape::Filled(Path::new(WINDING)), base, reader.float()?)
        };
        for own in [&mut cap.start, &mut cap.end, &mut cap.join] {
            *own = reader.whole()?;
        }
        let [_, scale, ..] = reader.floats::<6>()?;
        cap.scale = scale;
        if !is_arrow {
            let size = reader.count()?;
            let path = read_path(&mut reader.piece(size)?)?;
            cap.shape = match flags & IS_FILLED {
                0 => Shape::Stroked(path),
                _ => Shape::Filled(path),
            };
        }
        Ok(cap)
    }

    /// How much of the line it covers, in pen widths.
    pub fn inset(&self) -> f32 {
        self.base_inset * self.scale
    }

    /// What is drawn, and whether it is filled.
    pub fn shape(&self) -> (Path, bool) {
        match &self.shape {
            Shape::Filled(path) => (path.clone(), true),
            Shape::Stroked(path) => (path.clone(), false),
            Shape::Arrow(arrow) => {
                let half = arrow.width / 2.0;
                let mut path = Path::new(WINDING);
                path.lines(&[
                    Point::new(half, -arrow.height),
                    Point::new(0.0, 0.0),
                    Point::new(-half, -arrow.height),
                ]);
                if arrow.is_filled {
                    if arrow.inset != 0.0 {
                        path.lines(&[Point::new(0.0, arrow.inset - arrow.height)]);
                    }
                    path.close();
                }
                (path, arrow.is_filled)
            }
        }
    }
}

fn arrow_of(cap: &mut Custom) -> Result<&mut Arrow> {
    match &mut cap.shape {
        Shape::Arrow(arrow) => Ok(arrow),
        _ => Err(Failure::InvalidParameter),
    }
}

/// `LineCap`, without the anchors.
fn is_simple(cap: i32) -> Result {
    match (0..=TRIANGLE).contains(&cap) {
        true => Ok(()),
        false => Err(Failure::InvalidParameter),
    }
}

/// A line that goes down from the tip has to cross the figure.
fn is_crossed(path: &Path) -> bool {
    let mut sides = path.marked().into_iter().flat_map(|figure| {
        let next = figure.clone().into_iter().cycle().skip(1);
        let pairs = figure.into_iter().zip(next);
        pairs
            .map(|((from, _), (to, _))| (from, to))
            .collect::<alloc::vec::Vec<_>>()
    });
    sides.any(|(from, to)| {
        if (from.x < 0.0) == (to.x < 0.0) {
            return from.x == 0.0 && from.y < 0.0;
        }
        from.y + (to.y - from.y) * (from.x / (from.x - to.x)) < 0.0
    })
}

api! {
    /// If there is a figure to be stroked, the one to be filled is not looked at.
    fn GdipCreateCustomLineCap(
        fill: *const Path, stroke: *const Path, base: i32, inset: f32, target: *mut *mut Custom,
    ) {
        let shape = match (fill.as_ref(), stroke.as_ref()) {
            (_, Some(stroke)) => Shape::Stroked(stroke.clone()),
            (Some(fill), None) if is_crossed(fill) => Shape::Filled(fill.clone()),
            (Some(_), None) => return Err(Failure::NotImplemented),
            (None, None) => return Err(Failure::InvalidParameter),
        };
        let base = if is_simple(base).is_ok() { base } else { 0 };
        give(target, Custom::new(shape, base, inset))?;
    }

    fn GdipCloneCustomLineCap(cap: *mut Custom, target: *mut *mut Custom) {
        give(target, at(cap)?.clone())?;
    }

    fn GdipDeleteCustomLineCap(cap: *mut Custom) {
        discard(cap)?;
    }

    /// `CustomLineCapType`.
    fn GdipGetCustomLineCapType(cap: *mut Custom, target: *mut i32) {
        put(target, matches!(at(cap)?.shape, Shape::Arrow(_)) as i32)?;
    }

    fn GdipSetCustomLineCapStrokeCaps(cap: *mut Custom, start: i32, end: i32) {
        is_simple(start)?;
        is_simple(end)?;
        let cap = at(cap)?;
        (cap.start, cap.end) = (start, end);
    }

    fn GdipGetCustomLineCapStrokeCaps(cap: *mut Custom, start: *mut i32, end: *mut i32) {
        let cap = at(cap)?;
        put(start, cap.start)?;
        put(end, cap.end)?;
    }

    fn GdipSetCustomLineCapStrokeJoin(cap: *mut Custom, join: i32) {
        at(cap)?.join = join;
    }

    fn GdipGetCustomLineCapStrokeJoin(cap: *mut Custom, target: *mut i32) {
        put(target, at(cap)?.join)?;
    }

    fn GdipSetCustomLineCapBaseCap(cap: *mut Custom, base: i32) {
        is_simple(base)?;
        at(cap)?.base = base;
    }

    fn GdipGetCustomLineCapBaseCap(cap: *mut Custom, target: *mut i32) {
        put(target, at(cap)?.base)?;
    }

    fn GdipSetCustomLineCapBaseInset(cap: *mut Custom, inset: f32) {
        at(cap)?.base_inset = inset;
    }

    fn GdipGetCustomLineCapBaseInset(cap: *mut Custom, target: *mut f32) {
        put(target, at(cap)?.base_inset)?;
    }

    fn GdipSetCustomLineCapWidthScale(cap: *mut Custom, scale: f32) {
        at(cap)?.scale = scale;
    }

    fn GdipGetCustomLineCapWidthScale(cap: *mut Custom, target: *mut f32) {
        put(target, at(cap)?.scale)?;
    }

    fn GdipCreateAdjustableArrowCap(
        height: f32, width: f32, is_filled: i32, target: *mut *mut Custom,
    ) {
        let arrow = Arrow { height, width, inset: 0.0, is_filled: is_filled != 0 };
        give(target, Custom::arrow(arrow))?;
    }

    fn GdipSetAdjustableArrowCapHeight(cap: *mut Custom, height: f32) {
        let cap = at(cap)?;
        arrow_of(cap)?.height = height;
        cap.fit();
    }

    fn GdipGetAdjustableArrowCapHeight(cap: *mut Custom, target: *mut f32) {
        put(target, arrow_of(at(cap)?)?.height)?;
    }

    fn GdipSetAdjustableArrowCapWidth(cap: *mut Custom, width: f32) {
        let cap = at(cap)?;
        arrow_of(cap)?.width = width;
        cap.fit();
    }

    fn GdipGetAdjustableArrowCapWidth(cap: *mut Custom, target: *mut f32) {
        put(target, arrow_of(at(cap)?)?.width)?;
    }

    fn GdipSetAdjustableArrowCapMiddleInset(cap: *mut Custom, inset: f32) {
        arrow_of(at(cap)?)?.inset = inset;
    }

    fn GdipGetAdjustableArrowCapMiddleInset(cap: *mut Custom, target: *mut f32) {
        put(target, arrow_of(at(cap)?)?.inset)?;
    }

    fn GdipSetAdjustableArrowCapFillState(cap: *mut Custom, is_filled: i32) {
        arrow_of(at(cap)?)?.is_filled = is_filled != 0;
    }

    fn GdipGetAdjustableArrowCapFillState(cap: *mut Custom, target: *mut i32) {
        put(target, arrow_of(at(cap)?)?.is_filled as i32)?;
    }
}
