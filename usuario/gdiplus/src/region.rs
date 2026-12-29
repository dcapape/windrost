//! Regions: for clipping what is drawn and for saying what space a text takes up.
//!
//! A region remembers what it is made of, and only when it is used is it known which pixels it has:
//! it depends on the scale of the drawing.

use crate::graphics::Graphics;
use crate::matrix::{Matrix, or_same};
use crate::path::{Path, WINDING};
use crate::records::{MAGIC, Reader, floats, number, read_path, write_path};
use crate::scans::{Combine, Scans};
use crate::{Failure, Point, Rect, Result, WholeRect, api, at, discard, gdi, give, put};
use alloc::boxed::Box;
use alloc::vec::Vec;

#[derive(Clone)]
pub enum Region {
    Rect(Rect),
    Path(Path),
    Nothing,
    Everything,
    Joined(Combine, Box<Region>, Box<Region>),
}

/// How they are written: the operations take the first numbers, in the order of `Combine`.
const RECT: u32 = 0x1000_0000;
const PATH: u32 = 0x1000_0001;
const NOTHING: u32 = 0x1000_0002;
const EVERYTHING: u32 = 0x1000_0003;

impl Region {
    /// The one that has those rectangles.
    pub fn of(scans: &Scans) -> Self {
        if scans.is_everything() {
            return Self::Everything;
        }
        let mut rects = scans.rects();
        match (rects.next(), rects.next()) {
            (None, _) => Self::Nothing,
            (Some(rect), None) => Self::Rect(rect),
            _ => {
                let mut path = Path::new(WINDING);
                scans.rects().for_each(|rect| path.rectangle(rect));
                Self::Path(path)
            }
        }
    }

    pub fn scans(&self, matrix: &Matrix) -> Scans {
        match self {
            Self::Rect(rect) => Scans::of_rect(*rect, matrix),
            Self::Path(path) => Scans::of_path(path, matrix),
            Self::Nothing => Scans::nothing(),
            Self::Everything => Scans::everything(),
            Self::Joined(combine, one, other) => {
                one.scans(matrix).combined(&other.scans(matrix), *combine)
            }
        }
    }

    fn join(&mut self, other: Self, mode: i32) -> Result {
        let combine = Combine::new(mode)?;
        *self = match combine {
            Combine::Replace => other,
            _ => {
                let own = core::mem::replace(self, Self::Nothing);
                Self::Joined(combine, Box::new(own), Box::new(other))
            }
        };
        Ok(())
    }

    fn transform(&mut self, matrix: &Matrix) {
        match self {
            Self::Rect(rect) => {
                let mut path = Path::new(0);
                let (right, bottom) = (rect.right(), rect.bottom());
                path.lines(&[
                    Point::new(rect.x, rect.y),
                    Point::new(right, rect.y),
                    Point::new(right, bottom),
                    Point::new(rect.x, bottom),
                ]);
                path.transform(matrix);
                match matrix.is_square() {
                    true => *rect = path.bounds(&Matrix::SAME),
                    false => *self = Self::Path(path),
                }
            }
            Self::Path(path) => path.transform(matrix),
            Self::Nothing | Self::Everything => {}
            Self::Joined(_, one, other) => {
                one.transform(matrix);
                other.transform(matrix);
            }
        }
    }

    /// How many regions there are inside, without itself.
    fn inside(&self) -> u32 {
        match self {
            Self::Joined(_, one, other) => 2 + one.inside() + other.inside(),
            _ => 0,
        }
    }

    fn write(&self, target: &mut Vec<u8>) {
        match self {
            Self::Rect(rect) => {
                number(target, RECT);
                floats(target, &[rect.x, rect.y, rect.width, rect.height]);
            }
            Self::Path(path) => {
                let mut own = Vec::new();
                write_path(path, &mut own);
                number(target, PATH);
                number(target, own.len() as u32);
                target.extend(own);
            }
            Self::Nothing => number(target, NOTHING),
            Self::Everything => number(target, EVERYTHING),
            Self::Joined(combine, one, other) => {
                number(target, *combine as u32);
                one.write(target);
                other.write(target);
            }
        }
    }

    /// The nodes, after the version and how many there are. `depth` is how many more can be nested.
    fn read(reader: &mut Reader, depth: u32) -> Result<Self> {
        Ok(match reader.number()? {
            RECT => Self::Rect(reader.rect()?),
            PATH => {
                let size = reader.number()? as usize;
                Self::Path(read_path(&mut reader.piece(size)?)?)
            }
            NOTHING => Self::Nothing,
            EVERYTHING => Self::Everything,
            mode @ 1..=5 if depth > 0 => {
                let combine = Combine::new(mode as i32)?;
                let one = Self::read(reader, depth - 1)?;
                let other = Self::read(reader, depth - 1)?;
                Self::Joined(combine, Box::new(one), Box::new(other))
            }
            _ => return Err(Failure::InvalidParameter),
        })
    }

    /// The same as `write_all`, without its size and its sum.
    pub fn read_all(reader: &mut Reader) -> Result<Self> {
        /// More than any program nests, and less than the stack can hold.
        const DEPTH: u32 = 500;
        reader.version()?;
        reader.number()?;
        Self::read(reader, DEPTH)
    }

    pub fn write_all(&self, target: &mut Vec<u8>) {
        target.extend(MAGIC.to_le_bytes());
        target.extend(self.inside().to_le_bytes());
        self.write(target);
    }

    /// `GdipGetRegionData`: the size of the rest, its sum and the region.
    fn data(&self) -> Vec<u8> {
        let mut own = Vec::new();
        self.write_all(&mut own);
        let mut data = Vec::with_capacity(own.len() + 8);
        data.extend((own.len() as u32).to_le_bytes());
        data.extend(crate::codec::sum(0, &own).to_le_bytes());
        data.extend(own);
        data
    }
}

/// In which pixels the coordinates of a drawing fall. Without one, they are the same.
unsafe fn view(graphics: *mut Graphics) -> Matrix {
    unsafe { graphics.as_ref() }.map_or(Matrix::SAME, Graphics::view)
}

unsafe fn rect<R: Copy + Into<Rect>>(rect: *const R) -> Result<Region> {
    let rect = unsafe { rect.as_ref() }.ok_or(Failure::InvalidParameter)?;
    Ok(Region::Rect((*rect).into()))
}

unsafe fn from_gdi(handle: u64) -> Result<Region> {
    let areas = unsafe { gdi::areas(handle) }?;
    let rects = areas.into_iter().map(|area| area.rect());
    Ok(Region::of(&Scans::of(rects)))
}

/// Does something of a region fall inside a rectangle of the program?
fn is_seen(scans: &Scans, x: f32, y: f32, width: f32, height: f32, view: &Matrix) -> i32 {
    if width <= 0.0 || height <= 0.0 {
        return 0;
    }
    let other = Scans::of_rect(Rect::new(x, y, width, height), view);
    !scans.within(&other).is_empty() as i32
}

/// The limits of a region. Those of a rectangle are its own, wherever it falls.
fn limits(region: &Region, view: &Matrix) -> Result<Rect> {
    match region {
        Region::Rect(rect) => Ok(*rect),
        _ => bounds(&region.scans(view), view),
    }
}

/// The bounds of some pixels, in the coordinates of the program.
fn bounds(scans: &Scans, view: &Matrix) -> Result<Rect> {
    let back = view.inverse().ok_or(Failure::Generic)?;
    let mut path = Path::new(WINDING);
    path.rectangle(scans.bounds());
    Ok(path.bounds(&back))
}

impl Graphics {
    pub fn move_clip(&mut self, x: f32, y: f32) {
        let [a, b, c, d, ..] = self.view().0;
        self.state.clip.moved(x * a + y * c, x * b + y * d);
    }

    /// What can be seen: neither what is outside the clip nor what is outside the drawing.
    fn seen(&self) -> Scans {
        let limits = Scans::of([self.limits().rect()]);
        self.state.clipped().within(&limits)
    }
}

api! {
    fn GdipCreateRegion(target: *mut *mut Region) {
        give(target, Region::Everything)?;
    }

    fn GdipCreateRegionRect(area: *const Rect, target: *mut *mut Region) {
        give(target, rect(area)?)?;
    }

    fn GdipCreateRegionRectI(area: *const WholeRect, target: *mut *mut Region) {
        give(target, rect(area)?)?;
    }

    fn GdipCreateRegionPath(path: *mut Path, target: *mut *mut Region) {
        give(target, Region::Path(at(path)?.clone()))?;
    }

    fn GdipCreateRegionHrgn(handle: u64, target: *mut *mut Region) {
        give(target, from_gdi(handle)?)?;
    }

    fn GdipCreateRegionRgnData(data: *const u8, size: i32, target: *mut *mut Region) {
        let mut reader = Reader::new(crate::list(data, size)?);
        // What it measures and its sum.
        reader.number()?;
        reader.number()?;
        give(target, Region::read_all(&mut reader)?)?;
    }

    fn GdipGetRegionDataSize(region: *mut Region, target: *mut u32) {
        put(target, at(region)?.data().len() as u32)?;
    }

    fn GdipGetRegionData(region: *mut Region, target: *mut u8, size: u32, filled: *mut u32) {
        let data = at(region)?.data();
        if target.is_null() {
            return Err(Failure::InvalidParameter);
        }
        if (size as usize) < data.len() {
            return Err(Failure::InsufficientBuffer);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        if !filled.is_null() {
            put(filled, data.len() as u32)?;
        }
    }

    fn GdipCloneRegion(region: *mut Region, target: *mut *mut Region) {
        give(target, at(region)?.clone())?;
    }

    fn GdipDeleteRegion(region: *mut Region) {
        discard(region)?;
    }

    fn GdipSetInfinite(region: *mut Region) {
        *at(region)? = Region::Everything;
    }

    fn GdipSetEmpty(region: *mut Region) {
        *at(region)? = Region::Nothing;
    }

    fn GdipCombineRegionRect(region: *mut Region, area: *const Rect, mode: i32) {
        at(region)?.join(rect(area)?, mode)?;
    }

    fn GdipCombineRegionRectI(region: *mut Region, area: *const WholeRect, mode: i32) {
        at(region)?.join(rect(area)?, mode)?;
    }

    fn GdipCombineRegionPath(region: *mut Region, path: *mut Path, mode: i32) {
        at(region)?.join(Region::Path(at(path)?.clone()), mode)?;
    }

    fn GdipCombineRegionRegion(region: *mut Region, other: *mut Region, mode: i32) {
        let other = at(other)?.clone();
        at(region)?.join(other, mode)?;
    }

    fn GdipTransformRegion(region: *mut Region, matrix: *const Matrix) {
        let matrix = matrix.as_ref().ok_or(Failure::InvalidParameter)?;
        at(region)?.transform(matrix);
    }

    fn GdipTranslateRegion(region: *mut Region, x: f32, y: f32) {
        at(region)?.transform(&Matrix::moving(x, y));
    }

    fn GdipTranslateRegionI(region: *mut Region, x: i32, y: i32) {
        at(region)?.transform(&Matrix::moving(x as f32, y as f32));
    }

    fn GdipGetRegionBounds(region: *mut Region, graphics: *mut Graphics, target: *mut Rect) {
        let view = at(graphics)?.view();
        put(target, limits(at(region)?, &view)?)?;
    }

    fn GdipGetRegionBoundsI(
        region: *mut Region, graphics: *mut Graphics, target: *mut WholeRect,
    ) {
        let view = at(graphics)?.view();
        put(target, limits(at(region)?, &view)?.rounded())?;
    }

    fn GdipGetRegionScansCount(region: *mut Region, target: *mut u32, matrix: *const Matrix) {
        put(target, at(region)?.scans(&or_same(matrix)).rects().count() as u32)?;
    }

    fn GdipGetRegionScans(
        region: *mut Region, target: *mut Rect, count: *mut i32, matrix: *const Matrix,
    ) {
        let scans = at(region)?.scans(&or_same(matrix));
        put(count, scans.rects().count() as i32)?;
        if !target.is_null() {
            for (index, rect) in scans.rects().enumerate() {
                target.add(index).write(rect);
            }
        }
    }

    fn GdipGetRegionScansI(
        region: *mut Region, target: *mut WholeRect, count: *mut i32, matrix: *const Matrix,
    ) {
        let scans = at(region)?.scans(&or_same(matrix));
        put(count, scans.rects().count() as i32)?;
        if !target.is_null() {
            for (index, rect) in scans.rects().enumerate() {
                target.add(index).write(rect.rounded());
            }
        }
    }

    /// The region as GDI uses it. The one without limits is a zero, which means the same in GDI.
    fn GdipGetRegionHRgn(region: *mut Region, graphics: *mut Graphics, target: *mut u64) {
        let scans = at(region)?.scans(&view(graphics));
        let handle = match scans.is_everything() {
            true => 0,
            false => gdi::region(scans.areas())?,
        };
        put(target, handle)?;
    }

    fn GdipIsEmptyRegion(region: *mut Region, graphics: *mut Graphics, answer: *mut i32) {
        let view = at(graphics)?.view();
        put(answer, at(region)?.scans(&view).is_empty() as i32)?;
    }

    fn GdipIsInfiniteRegion(region: *mut Region, graphics: *mut Graphics, answer: *mut i32) {
        let view = at(graphics)?.view();
        put(answer, at(region)?.scans(&view).is_everything() as i32)?;
    }

    fn GdipIsEqualRegion(
        region: *mut Region, other: *mut Region, graphics: *mut Graphics, answer: *mut i32,
    ) {
        let view = at(graphics)?.view();
        put(answer, (at(region)?.scans(&view) == at(other)?.scans(&view)) as i32)?;
    }

    fn GdipIsVisibleRegionPoint(
        region: *mut Region, x: f32, y: f32, graphics: *mut Graphics, answer: *mut i32,
    ) {
        let view = view(graphics);
        let point = view.apply(Point::new(x, y));
        put(answer, at(region)?.scans(&view).contains(point) as i32)?;
    }

    fn GdipIsVisibleRegionPointI(
        region: *mut Region, x: i32, y: i32, graphics: *mut Graphics, answer: *mut i32,
    ) {
        let view = view(graphics);
        let point = view.apply(Point::new(x as f32, y as f32));
        put(answer, at(region)?.scans(&view).contains(point) as i32)?;
    }

    fn GdipIsVisibleRegionRect(
        region: *mut Region, x: f32, y: f32, width: f32, height: f32, graphics: *mut Graphics,
        answer: *mut i32,
    ) {
        let view = view(graphics);
        put(answer, is_seen(&at(region)?.scans(&view), x, y, width, height, &view))?;
    }

    fn GdipIsVisibleRegionRectI(
        region: *mut Region, x: i32, y: i32, width: i32, height: i32, graphics: *mut Graphics,
        answer: *mut i32,
    ) {
        let view = view(graphics);
        let [x, y, width, height] = [x, y, width, height].map(|value| value as f32);
        put(answer, is_seen(&at(region)?.scans(&view), x, y, width, height, &view))?;
    }

    fn GdipSetClipRegion(graphics: *mut Graphics, region: *mut Region, mode: i32) {
        let graphics = at(graphics)?;
        let scans = at(region)?.scans(&graphics.view());
        graphics.state.clip.join(&scans, mode)?;
    }

    fn GdipSetClipRect(
        graphics: *mut Graphics, x: f32, y: f32, width: f32, height: f32, mode: i32,
    ) {
        let graphics = at(graphics)?;
        let scans = Scans::of_rect(Rect::new(x, y, width, height), &graphics.view());
        graphics.state.clip.join(&scans, mode)?;
    }

    fn GdipSetClipRectI(
        graphics: *mut Graphics, x: i32, y: i32, width: i32, height: i32, mode: i32,
    ) {
        let graphics = at(graphics)?;
        let rect = WholeRect { x, y, width, height };
        let scans = Scans::of_rect(rect.into(), &graphics.view());
        graphics.state.clip.join(&scans, mode)?;
    }

    fn GdipSetClipPath(graphics: *mut Graphics, path: *mut Path, mode: i32) {
        let graphics = at(graphics)?;
        let scans = Scans::of_path(at(path)?, &graphics.view());
        graphics.state.clip.join(&scans, mode)?;
    }

    fn GdipSetClipGraphics(graphics: *mut Graphics, other: *mut Graphics, mode: i32) {
        let scans = at(other)?.state.clipped();
        at(graphics)?.state.clip.join(&scans, mode)?;
    }

    fn GdipSetClipHrgn(graphics: *mut Graphics, handle: u64, mode: i32) {
        let scans = from_gdi(handle)?.scans(&Matrix::SAME);
        at(graphics)?.state.clip.join(&scans, mode)?;
    }

    fn GdipResetClip(graphics: *mut Graphics) {
        at(graphics)?.state.clip = Scans::everything();
    }

    fn GdipTranslateClip(graphics: *mut Graphics, x: f32, y: f32) {
        at(graphics)?.move_clip(x, y);
    }

    fn GdipTranslateClipI(graphics: *mut Graphics, x: i32, y: i32) {
        at(graphics)?.move_clip(x as f32, y as f32);
    }

    fn GdipGetClip(graphics: *mut Graphics, region: *mut Region) {
        let graphics = at(graphics)?;
        let mut clip = Region::of(&graphics.state.clip);
        let view = graphics.view();
        if view != Matrix::SAME {
            clip.transform(&view.inverse().ok_or(Failure::Generic)?);
        }
        *at(region)? = clip;
    }

    fn GdipIsClipEmpty(graphics: *mut Graphics, answer: *mut i32) {
        put(answer, at(graphics)?.state.clip.is_empty() as i32)?;
    }

    fn GdipIsVisibleClipEmpty(graphics: *mut Graphics, answer: *mut i32) {
        put(answer, at(graphics)?.seen().is_empty() as i32)?;
    }

    fn GdipGetClipBounds(graphics: *mut Graphics, target: *mut Rect) {
        let graphics = at(graphics)?;
        put(target, bounds(&graphics.state.clip, &graphics.view())?)?;
    }

    fn GdipGetClipBoundsI(graphics: *mut Graphics, target: *mut WholeRect) {
        let graphics = at(graphics)?;
        put(target, bounds(&graphics.state.clip, &graphics.view())?.rounded())?;
    }

    fn GdipGetVisibleClipBounds(graphics: *mut Graphics, target: *mut Rect) {
        let graphics = at(graphics)?;
        put(target, bounds(&graphics.seen(), &graphics.view())?)?;
    }

    fn GdipGetVisibleClipBoundsI(graphics: *mut Graphics, target: *mut WholeRect) {
        let graphics = at(graphics)?;
        put(target, bounds(&graphics.seen(), &graphics.view())?.rounded())?;
    }

    fn GdipIsVisiblePoint(graphics: *mut Graphics, x: f32, y: f32, answer: *mut i32) {
        let graphics = at(graphics)?;
        let point = graphics.view().apply(Point::new(x, y));
        put(answer, graphics.seen().contains(point) as i32)?;
    }

    fn GdipIsVisiblePointI(graphics: *mut Graphics, x: i32, y: i32, answer: *mut i32) {
        let graphics = at(graphics)?;
        let point = graphics.view().apply(Point::new(x as f32, y as f32));
        put(answer, graphics.seen().contains(point) as i32)?;
    }

    fn GdipIsVisibleRect(
        graphics: *mut Graphics, x: f32, y: f32, width: f32, height: f32, answer: *mut i32,
    ) {
        let graphics = at(graphics)?;
        put(answer, is_seen(&graphics.seen(), x, y, width, height, &graphics.view()))?;
    }

    fn GdipIsVisibleRectI(
        graphics: *mut Graphics, x: i32, y: i32, width: i32, height: i32, answer: *mut i32,
    ) {
        let graphics = at(graphics)?;
        let [x, y, width, height] = [x, y, width, height].map(|value| value as f32);
        put(answer, is_seen(&graphics.seen(), x, y, width, height, &graphics.view()))?;
    }
}
