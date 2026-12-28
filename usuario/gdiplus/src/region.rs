//! Regions: for clipping what is drawn and for saying what space a text takes up.
//!
//! A region is a list of rectangles that do not overlap, by rows and from left to right. Those that
//! come from a path are converted to pixels.

use crate::graphics::Graphics;
use crate::matrix::Matrix;
use crate::path::{Path, WINDING};
use crate::raster::{Area, cover};
use crate::{Failure, Point, Rect, Result, WholeRect, api, at, discard, gdi, give, put};
use alloc::vec::Vec;

/// Left, top, right and bottom.
type Edges = [f32; 4];

#[derive(Clone, PartialEq)]
pub struct Region(Vec<Edges>);

/// The region without limits is, as in GDI+, a huge rectangle.
const FAR: f32 = 4_194_304.0;
const EVERYTHING: Edges = [-FAR, -FAR, FAR, FAR];

/// `CombineMode`.
#[derive(Clone, Copy, PartialEq)]
enum Combine {
    Replace,
    Intersect,
    Union,
    Xor,
    Exclude,
    Complement,
}

impl Combine {
    fn new(mode: i32) -> Result<Self> {
        const MODES: [Combine; 6] = [
            Combine::Replace,
            Combine::Intersect,
            Combine::Union,
            Combine::Xor,
            Combine::Exclude,
            Combine::Complement,
        ];
        let mode = usize::try_from(mode).ok().and_then(|mode| MODES.get(mode));
        mode.copied().ok_or(Failure::InvalidParameter)
    }

    fn keeps(self, one: bool, other: bool) -> bool {
        match self {
            Self::Replace => other,
            Self::Intersect => one && other,
            Self::Union => one || other,
            Self::Xor => one != other,
            Self::Exclude => one && !other,
            Self::Complement => other && !one,
        }
    }
}

impl Region {
    pub fn everything() -> Self {
        Self(alloc::vec![EVERYTHING])
    }

    pub const fn nothing() -> Self {
        Self(Vec::new())
    }

    pub fn is_everything(&self) -> bool {
        self.0 == [EVERYTHING]
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The one covered by several rectangles.
    pub fn of(rects: impl IntoIterator<Item = Rect>) -> Self {
        let mut region = Self::nothing();
        for rect in rects {
            if rect.width > 0.0 && rect.height > 0.0 {
                let edges = [rect.x, rect.y, rect.right(), rect.bottom()];
                region = region.combined(&Self(alloc::vec![edges]), Combine::Union);
            }
        }
        region
    }

    /// That of a path, after passing it through the matrix.
    pub fn of_path(path: &Path, matrix: &Matrix) -> Self {
        let mut polygons = path.polygons(matrix);
        for point in polygons.iter_mut().flatten() {
            *point = Point::new(point.x + 0.5, point.y + 0.5);
        }
        /// There is no bitmap beyond this.
        const FAR: i32 = 1 << 16;
        let area = Area::around(&polygons).within(&Area {
            left: -FAR,
            top: -FAR,
            right: FAR,
            bottom: FAR,
        });
        let mut rows: Vec<Edges> = Vec::new();
        // Where the previous row starts, to extend it if the next one is the same.
        let mut last = 0;
        cover(&polygons, path.mode == WINDING, false, &area, |y, mask| {
            let start = rows.len();
            let mut x = 0;
            for run in mask.chunk_by(|a, b| a == b) {
                if run[0] != 0 {
                    let left = area.left + x as i32;
                    let right = left + run.len() as i32;
                    rows.push([left, y, right, y + 1].map(|value| value as f32));
                }
                x += run.len();
            }
            let (above, new) = rows[last..].split_at(start - last);
            let is_same = above.len() == new.len()
                && above
                    .iter()
                    .zip(new)
                    .all(|(a, b)| (a[0], a[2], a[3]) == (b[0], b[2], b[1]));
            if is_same {
                rows.truncate(start);
                for row in &mut rows[last..] {
                    row[3] += 1.0;
                }
            } else {
                last = start;
            }
        });
        Self(rows)
    }

    /// That of a rectangle of the program, which the matrix may have rotated.
    pub fn of_rect(rect: Rect, matrix: &Matrix) -> Self {
        let mut path = Path::new(WINDING);
        path.rectangle(rect);
        match matrix.is_square() {
            true => Self::of([path.bounds(matrix)]),
            false => Self::of_path(&path, matrix),
        }
    }

    fn combined(&self, other: &Self, combine: Combine) -> Self {
        let mut levels: Vec<f32> = [&self.0, &other.0]
            .into_iter()
            .flatten()
            .flat_map(|edges| [edges[1], edges[3]])
            .collect();
        levels.sort_unstable_by(f32::total_cmp);
        levels.dedup();
        let mut result: Vec<Edges> = Vec::new();
        let mut last = 0;
        for level in levels.windows(2) {
            let (top, bottom) = (level[0], level[1]);
            let start = result.len();
            // The edges of both in this band: which one they belong to, and whether they enter or
            // leave.
            let mut borders: Vec<(f32, usize)> = Vec::new();
            for (which, region) in [self, other].into_iter().enumerate() {
                let here = region.0.iter().filter(|e| e[1] <= top && bottom <= e[3]);
                borders.extend(here.flat_map(|e| [(e[0], which), (e[2], which)]));
            }
            borders.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut inside = [false; 2];
            let mut from = None;
            for at in 0..borders.len() {
                let (x, which) = borders[at];
                inside[which] = !inside[which];
                if borders.get(at + 1).is_some_and(|next| next.0 == x) {
                    continue;
                }
                match (from, combine.keeps(inside[0], inside[1])) {
                    (None, true) => from = Some(x),
                    (Some(left), false) => {
                        result.push([left, top, x, bottom]);
                        from = None;
                    }
                    _ => {}
                }
            }
            // If it is the same as the band above, they are joined.
            let (above, new) = result[last..].split_at(start - last);
            let is_same = !new.is_empty()
                && above.len() == new.len()
                && above
                    .iter()
                    .zip(new)
                    .all(|(a, b)| (a[0], a[2], a[3]) == (b[0], b[2], b[1]));
            if is_same {
                result.truncate(start);
                for edges in &mut result[last..] {
                    edges[3] = bottom;
                }
            } else {
                last = start;
            }
        }
        Self(result)
    }

    fn join(&mut self, other: &Self, mode: i32) -> Result {
        *self = self.combined(other, Combine::new(mode)?);
        Ok(())
    }

    pub fn within(&self, other: &Self) -> Self {
        self.combined(other, Combine::Intersect)
    }

    pub fn bounds(&self) -> Rect {
        let corners = self.0.iter().flat_map(|&[left, top, right, bottom]| {
            [Point::new(left, top), Point::new(right, bottom)]
        });
        Rect::around(corners)
    }

    /// The pixels between its edges.
    pub fn area(&self) -> Area {
        let bounds = self.bounds();
        pixels([bounds.x, bounds.y, bounds.right(), bounds.bottom()])
    }

    /// Removes from a row, which starts at `left`, what is outside.
    pub fn clip(&self, y: i32, left: i32, mask: &mut [u8]) {
        if self.is_everything() {
            return;
        }
        let mut done = 0;
        for &edges in &self.0 {
            let area = pixels(edges);
            if !(area.top..area.bottom).contains(&y) {
                continue;
            }
            let place = |x: i32| (x - left).clamp(0, mask.len() as i32) as usize;
            let (from, to) = (place(area.left), place(area.right));
            if from > done {
                mask[done..from].fill(0);
            }
            done = done.max(to);
        }
        mask[done..].fill(0);
    }

    fn moved(&mut self, x: f32, y: f32) {
        if self.is_everything() {
            return;
        }
        for [left, top, right, bottom] in &mut self.0 {
            *left += x;
            *right += x;
            *top += y;
            *bottom += y;
        }
    }

    fn contains(&self, point: Point) -> bool {
        let is_inside = |&[left, top, right, bottom]: &Edges| {
            (left..right).contains(&point.x) && (top..bottom).contains(&point.y)
        };
        self.0.iter().any(is_inside)
    }
}

/// The first pixel whose center, which is at its number, is past an edge. GDI+ only looks at the
/// sixteenths.
pub fn edge(at: f32) -> i32 {
    libm::ceilf(libm::roundf(at * 16.0) / 16.0) as i32
}

/// The pixels that are inside.
fn pixels(edges: Edges) -> Area {
    let [left, top, right, bottom] = edges.map(edge);
    Area {
        left,
        top,
        right,
        bottom,
    }
}

api! {
    fn GdipCreateRegion(target: *mut *mut Region) {
        give(target, Region::everything())?;
    }

    fn GdipCreateRegionRect(rect: *const Rect, target: *mut *mut Region) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        give(target, Region::of([rect]))?;
    }

    fn GdipCreateRegionRectI(rect: *const WholeRect, target: *mut *mut Region) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        give(target, Region::of([rect.into()]))?;
    }

    fn GdipCreateRegionPath(path: *mut Path, target: *mut *mut Region) {
        give(target, Region::of_path(at(path)?, &Matrix::SAME))?;
    }

    /// Only the rectangle of a GDI region is known: with the others it is not possible.
    fn GdipCreateRegionHrgn(handle: u64, target: *mut *mut Region) {
        let rect = gdi::rect_of_region(handle)?;
        give(target, Region::of([rect.into()]))?;
    }

    fn GdipCloneRegion(region: *mut Region, target: *mut *mut Region) {
        give(target, at(region)?.clone())?;
    }

    fn GdipDeleteRegion(region: *mut Region) {
        discard(region)?;
    }

    fn GdipSetInfinite(region: *mut Region) {
        *at(region)? = Region::everything();
    }

    fn GdipSetEmpty(region: *mut Region) {
        *at(region)? = Region::nothing();
    }

    fn GdipCombineRegionRect(region: *mut Region, rect: *const Rect, mode: i32) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        at(region)?.join(&Region::of([rect]), mode)?;
    }

    fn GdipCombineRegionRectI(region: *mut Region, rect: *const WholeRect, mode: i32) {
        let rect = *rect.as_ref().ok_or(Failure::InvalidParameter)?;
        at(region)?.join(&Region::of([rect.into()]), mode)?;
    }

    fn GdipCombineRegionPath(region: *mut Region, path: *mut Path, mode: i32) {
        at(region)?.join(&Region::of_path(at(path)?, &Matrix::SAME), mode)?;
    }

    fn GdipCombineRegionRegion(region: *mut Region, other: *mut Region, mode: i32) {
        let other = at(other)?.clone();
        at(region)?.join(&other, mode)?;
    }

    fn GdipTranslateRegion(region: *mut Region, x: f32, y: f32) {
        at(region)?.moved(x, y);
    }

    fn GdipTranslateRegionI(region: *mut Region, x: i32, y: i32) {
        at(region)?.moved(x as f32, y as f32);
    }

    fn GdipGetRegionBounds(region: *mut Region, graphics: *mut Graphics, target: *mut Rect) {
        at(graphics)?;
        put(target, at(region)?.bounds())?;
    }

    fn GdipGetRegionBoundsI(
        region: *mut Region, graphics: *mut Graphics, target: *mut WholeRect,
    ) {
        at(graphics)?;
        let Area { left, top, right, bottom } = at(region)?.area();
        put(target, WholeRect { x: left, y: top, width: right - left, height: bottom - top })?;
    }

    /// The region as GDI uses it. The one without limits is a zero, which means the same in GDI.
    fn GdipGetRegionHRgn(region: *mut Region, graphics: *mut Graphics, target: *mut u64) {
        at(graphics)?;
        let region = at(region)?;
        let handle = match region.is_everything() {
            true => 0,
            false => gdi::region(region.0.iter().map(|&edges| pixels(edges)))?,
        };
        put(target, handle)?;
    }

    fn GdipIsEmptyRegion(region: *mut Region, graphics: *mut Graphics, answer: *mut i32) {
        at(graphics)?;
        put(answer, at(region)?.is_empty() as i32)?;
    }

    fn GdipIsInfiniteRegion(region: *mut Region, graphics: *mut Graphics, answer: *mut i32) {
        at(graphics)?;
        put(answer, at(region)?.is_everything() as i32)?;
    }

    fn GdipIsEqualRegion(
        region: *mut Region, other: *mut Region, graphics: *mut Graphics, answer: *mut i32,
    ) {
        at(graphics)?;
        put(answer, (at(region)? == at(other)?) as i32)?;
    }

    fn GdipIsVisibleRegionPoint(
        region: *mut Region, x: f32, y: f32, _graphics: *mut Graphics, answer: *mut i32,
    ) {
        put(answer, at(region)?.contains(Point::new(x, y)) as i32)?;
    }

    fn GdipSetClipRegion(graphics: *mut Graphics, region: *mut Region, mode: i32) {
        // The coordinates of the region are those of the program; here it can only be moved.
        let graphics = at(graphics)?;
        let view = graphics.view();
        let mut region = at(region)?.clone();
        if !region.is_everything() && view != Matrix::SAME {
            let rects = region.0.iter().map(|&[left, top, right, bottom]| {
                Rect::new(left, top, right - left, bottom - top)
            });
            region = rects.fold(Region::nothing(), |all, rect| {
                all.combined(&Region::of_rect(rect, &view), Combine::Union)
            });
        }
        graphics.state.clip.join(&region, mode)?;
    }

    fn GdipSetClipRect(
        graphics: *mut Graphics, x: f32, y: f32, width: f32, height: f32, mode: i32,
    ) {
        let graphics = at(graphics)?;
        let region = Region::of_rect(Rect::new(x, y, width, height), &graphics.view());
        graphics.state.clip.join(&region, mode)?;
    }

    fn GdipSetClipRectI(
        graphics: *mut Graphics, x: i32, y: i32, width: i32, height: i32, mode: i32,
    ) {
        let graphics = at(graphics)?;
        let rect = WholeRect { x, y, width, height };
        let region = Region::of_rect(rect.into(), &graphics.view());
        graphics.state.clip.join(&region, mode)?;
    }

    fn GdipSetClipPath(graphics: *mut Graphics, path: *mut Path, mode: i32) {
        let graphics = at(graphics)?;
        let region = Region::of_path(at(path)?, &graphics.view());
        graphics.state.clip.join(&region, mode)?;
    }

    fn GdipResetClip(graphics: *mut Graphics) {
        at(graphics)?.state.clip = Region::everything();
    }

    fn GdipTranslateClip(graphics: *mut Graphics, x: f32, y: f32) {
        at(graphics)?.state.clip.moved(x, y);
    }

    fn GdipGetClip(graphics: *mut Graphics, region: *mut Region) {
        let graphics = at(graphics)?;
        let mut clip = graphics.state.clip.clone();
        if !clip.is_everything() {
            let back = graphics.view().inverse().ok_or(Failure::Generic)?;
            let rects = clip.0.iter().map(|&[left, top, right, bottom]| {
                Region::of_rect(Rect::new(left, top, right - left, bottom - top), &back)
            });
            clip = rects.fold(Region::nothing(), |all, rect| {
                all.combined(&rect, Combine::Union)
            });
        }
        *at(region)? = clip;
    }

    fn GdipIsClipEmpty(graphics: *mut Graphics, answer: *mut i32) {
        put(answer, at(graphics)?.state.clip.is_empty() as i32)?;
    }

    fn GdipGetClipBounds(graphics: *mut Graphics, target: *mut Rect) {
        let graphics = at(graphics)?;
        let back = graphics.view().inverse().ok_or(Failure::Generic)?;
        let mut path = Path::new(WINDING);
        path.rectangle(graphics.state.clip.bounds());
        put(target, path.bounds(&back))?;
    }
}
