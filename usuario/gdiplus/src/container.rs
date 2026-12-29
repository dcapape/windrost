//! Containers, which are drawings inside others, and what is asked about where one is drawing.

use crate::brush::Brush;
use crate::graphics::{Graphics, Saved, pixels};
use crate::matrix::Matrix;
use crate::region::Region;
use crate::{Failure, Point, Rect, Result, WholePoint, WholeRect, api, at, list, put};

impl Graphics {
    /// Starts another drawing: what is in `source` falls in `target`.
    pub fn contain(&mut self, target: Rect, source: Rect, unit: i32) -> Result<u32> {
        // Neither those of the program nor those of the screen are valid.
        if !(2..=6).contains(&unit) || source.width == 0.0 || source.height == 0.0 {
            return Err(Failure::InvalidParameter);
        }
        let size = 1.0 / pixels(unit, self.density);
        let base = Matrix::scaling(size, size)
            .then(&Matrix::moving(-source.x, -source.y))
            .then(&Matrix::scaling(
                target.width / source.width,
                target.height / source.height,
            ))
            .then(&Matrix::moving(target.x, target.y))
            .then(&self.view());
        Ok(self.enter(base))
    }

    pub fn enter(&mut self, base: Matrix) -> u32 {
        let saved = self.save(Saved::Container);
        self.state = self.state.inside(base);
        saved
    }

    /// From some coordinates to others: 0 are those of the program, 1 those of the page and 2 the
    /// pixels.
    fn between(&self, to: i32, from: i32) -> Result<Matrix> {
        let state = &self.state;
        let size = state.page(self.density);
        let page = Matrix::scaling(size, size).then(&state.base);
        let to_pixels = |space: i32| match space {
            0 => Ok(state.world.then(&page)),
            1 => Ok(page),
            2 => Ok(Matrix::SAME),
            _ => Err(Failure::InvalidParameter),
        };
        let (to, from) = (to_pixels(to)?, to_pixels(from)?);
        let back = to.inverse().ok_or(Failure::Generic)?;
        Ok(from.then(&back))
    }

    pub fn fill_region(&mut self, region: &Region, brush: &Brush) -> Result {
        if self.is_recording() {
            return self.record(
                |recorder| recorder.fill_region(region, brush),
                |shadow| shadow.fill_region(region, brush),
            );
        }
        let scans = region.scans(&self.view());
        let paint = brush.ready(&self.lens());
        self.draw(scans.area(), |surface, state, area| {
            let mut mask = alloc::vec![0; area.width()];
            for y in area.top..area.bottom {
                mask.fill(255);
                scans.clip(y, area.left, &mut mask);
                state.clip.clip(y, area.left, &mut mask);
                let color = |x: usize| paint.color(area.left + x as i32, y);
                // SAFETY: the row is inside `area`.
                unsafe { surface.paint(area.left, y, &mask, state.mode, color) };
            }
        })
    }
}

api! {
    fn GdipBeginContainer(
        graphics: *mut Graphics, target: *const Rect, source: *const Rect, unit: i32,
        container: *mut u32,
    ) {
        let target = *target.as_ref().ok_or(Failure::InvalidParameter)?;
        let source = *source.as_ref().ok_or(Failure::InvalidParameter)?;
        put(container, at(graphics)?.contain(target, source, unit)?)?;
    }

    fn GdipBeginContainerI(
        graphics: *mut Graphics, target: *const WholeRect, source: *const WholeRect, unit: i32,
        container: *mut u32,
    ) {
        let target = *target.as_ref().ok_or(Failure::InvalidParameter)?;
        let source = *source.as_ref().ok_or(Failure::InvalidParameter)?;
        put(container, at(graphics)?.contain(target.into(), source.into(), unit)?)?;
    }

    fn GdipBeginContainer2(graphics: *mut Graphics, container: *mut u32) {
        let graphics = at(graphics)?;
        let view = graphics.view();
        put(container, graphics.enter(view))?;
    }

    fn GdipEndContainer(graphics: *mut Graphics, container: u32) {
        at(graphics)?.restore(Saved::Container, container);
    }

    fn GdipResetPageTransform(graphics: *mut Graphics) {
        let state = &mut at(graphics)?.state;
        (state.unit, state.scale) = (1, 1.0);
    }

    fn GdipTransformPoints(
        graphics: *mut Graphics, to: i32, from: i32, points: *mut Point, count: i32,
    ) {
        let matrix = at(graphics)?.between(to, from)?;
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            *point = matrix.apply(*point);
        }
    }

    fn GdipTransformPointsI(
        graphics: *mut Graphics, to: i32, from: i32, points: *mut WholePoint, count: i32,
    ) {
        let matrix = at(graphics)?.between(to, from)?;
        for index in 0..list(points, count)?.len() {
            let point = &mut *points.add(index);
            *point = matrix.apply((*point).into()).rounded();
        }
    }

    fn GdipFillRegion(graphics: *mut Graphics, brush: *mut Brush, region: *mut Region) {
        at(graphics)?.fill_region(at(region)?, at(brush)?)?;
    }

    fn GdipSetTextContrast(graphics: *mut Graphics, contrast: u32) {
        const MOST: u32 = 12;
        if contrast > MOST {
            return Err(Failure::InvalidParameter);
        }
        at(graphics)?.state.contrast = contrast;
    }

    fn GdipGetTextContrast(graphics: *mut Graphics, target: *mut u32) {
        put(target, at(graphics)?.state.contrast)?;
    }

    /// Drawing does not lose colors here.
    fn GdipGetNearestColor(graphics: *mut Graphics, color: *mut u32) {
        at(graphics)?;
        at(color)?;
    }

    /// Only metafiles have where to put them.
    fn GdipComment(graphics: *mut Graphics, size: u32, data: *const u8) {
        let data = list(data, size as i32)?;
        at(graphics)?.recorder().ok_or(Failure::InvalidParameter)?.comment(data)?;
    }

    fn GdipGraphicsSetAbort(graphics: *mut Graphics, _abort: u64) {
        at(graphics)?;
    }
}
