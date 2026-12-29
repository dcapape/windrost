//! `GpPathIterator`: goes through a path figure by figure, or mark by mark.

use crate::path::{CLOSE, CURVE, KIND, MARK, Path, START};
use crate::{Point, Result, api, at, discard, give, put};
use core::ops::Range;

pub struct Walk {
    path: Path,
    /// The last figure given, and how far its kinds have been told.
    figure: Range<usize>,
    kind: usize,
    /// Where the last mark is.
    mark: usize,
}

impl Walk {
    fn count(&self) -> usize {
        self.path.points().len()
    }

    /// From a point to the last one before another figure.
    fn next_figure(&mut self) -> Option<Range<usize>> {
        let start = self.figure.end;
        if start >= self.count() {
            return None;
        }
        let kinds = self.path.kinds();
        let is_start = |&at: &usize| kinds[at] & KIND == START;
        let end = (start + 1..self.count()).find(is_start);
        self.figure = start..end.unwrap_or(self.count());
        self.kind = start;
        Some(self.figure.clone())
    }

    fn is_closed(&self, figure: &Range<usize>) -> i32 {
        (self.path.kinds()[figure.end - 1] & CLOSE != 0) as i32
    }

    fn next_mark(&mut self) -> Option<Range<usize>> {
        let start = self.mark;
        if start >= self.count() {
            return None;
        }
        let is_mark = |kind: &u8| kind & MARK != 0;
        let found = self.path.kinds()[start..].iter().position(is_mark);
        self.mark = found.map_or(self.count(), |found| start + found + 1);
        Some(start..self.mark)
    }

    /// The next points that are reached in the same way.
    fn next_kind(&mut self) -> Option<(u8, Range<usize>)> {
        let start = self.kind;
        if start + 1 >= self.figure.end {
            return None;
        }
        let kinds = self.path.kinds();
        let kind = |at: usize| kinds[at] & KIND;
        let other = (start + 1..self.figure.end).find(|&at| kind(at) != kind(start + 1));
        let end = other.unwrap_or(self.figure.end);
        self.kind = end - 1;
        Some((kind(start + 1), start..end))
    }

    fn piece(&self, range: Range<usize>, mode: i32) -> Path {
        let points = self.path.points()[range.clone()].to_vec();
        Path::of(points, self.path.kinds()[range].to_vec(), mode)
    }

    unsafe fn copy(&self, range: Range<usize>, points: *mut Point, kinds: *mut u8) -> Result<i32> {
        let count = range.len();
        unsafe {
            at(points)?;
            at(kinds)?;
            points.copy_from_nonoverlapping(self.path.points()[range.clone()].as_ptr(), count);
            kinds.copy_from_nonoverlapping(self.path.kinds()[range].as_ptr(), count);
        }
        Ok(count as i32)
    }
}

/// Says from which point to which one, both included.
unsafe fn tell(range: &Range<usize>, first: *mut i32, last: *mut i32) -> Result {
    unsafe {
        put(first, range.start as i32)?;
        put(last, range.end as i32 - 1)
    }
}

api! {
    fn GdipCreatePathIter(target: *mut *mut Walk, path: *const Path) {
        let path = path.as_ref().map_or_else(|| Path::new(0), Path::clone);
        give(target, Walk { path, figure: 0..0, kind: 0, mark: 0 })?;
    }

    fn GdipDeletePathIter(walk: *mut Walk) {
        discard(walk)?;
    }

    fn GdipPathIterRewind(walk: *mut Walk) {
        let walk = at(walk)?;
        (walk.figure, walk.kind, walk.mark) = (0..0, 0, 0);
    }

    fn GdipPathIterIsValid(walk: *mut Walk, answer: *mut i32) {
        at(walk)?;
        put(answer, 1)?;
    }

    fn GdipPathIterGetCount(walk: *mut Walk, target: *mut i32) {
        put(target, at(walk)?.count() as i32)?;
    }

    fn GdipPathIterGetSubpathCount(walk: *mut Walk, target: *mut i32) {
        let kinds = at(walk)?.path.kinds().iter();
        put(target, kinds.filter(|&kind| kind & KIND == START).count() as i32)?;
    }

    fn GdipPathIterHasCurve(walk: *mut Walk, answer: *mut i32) {
        let mut kinds = at(walk)?.path.kinds().iter();
        put(answer, kinds.any(|kind| kind & KIND == CURVE) as i32)?;
    }

    fn GdipPathIterNextSubpath(
        walk: *mut Walk, count: *mut i32, first: *mut i32, last: *mut i32, is_closed: *mut i32,
    ) {
        let walk = at(walk)?;
        if let Some(figure) = walk.next_figure() {
            put(count, figure.len() as i32)?;
            tell(&figure, first, last)?;
            put(is_closed, walk.is_closed(&figure))?;
        } else {
            put(count, 0)?;
            if walk.count() > 0 {
                put(first, 0)?;
                put(last, 0)?;
                put(is_closed, 1)?;
            }
        }
    }

    fn GdipPathIterNextSubpathPath(
        walk: *mut Walk, count: *mut i32, path: *mut Path, is_closed: *mut i32,
    ) {
        let walk = at(walk)?;
        if let Some(figure) = walk.next_figure() {
            put(count, figure.len() as i32)?;
            put(is_closed, walk.is_closed(&figure))?;
            if let Some(path) = path.as_mut() {
                *path = walk.piece(figure, path.mode);
            }
        } else {
            put(count, 0)?;
            if walk.count() > 0 {
                put(is_closed, 1)?;
            }
        }
    }

    fn GdipPathIterNextPathType(
        walk: *mut Walk, count: *mut i32, kind: *mut u8, first: *mut i32, last: *mut i32,
    ) {
        match at(walk)?.next_kind() {
            Some((found, range)) => {
                put(count, range.len() as i32)?;
                put(kind, found)?;
                tell(&range, first, last)?;
            }
            None => put(count, 0)?,
        }
    }

    fn GdipPathIterNextMarker(
        walk: *mut Walk, count: *mut i32, first: *mut i32, last: *mut i32,
    ) {
        match at(walk)?.next_mark() {
            Some(range) => {
                put(count, range.len() as i32)?;
                tell(&range, first, last)?;
            }
            None => put(count, 0)?,
        }
    }

    fn GdipPathIterNextMarkerPath(walk: *mut Walk, count: *mut i32, path: *mut Path) {
        let walk = at(walk)?;
        let range = walk.next_mark();
        put(count, range.as_ref().map_or(0, |range| range.len() as i32))?;
        if let (Some(range), Some(path)) = (range, path.as_mut()) {
            *path = walk.piece(range, path.mode);
        }
    }

    /// From the last figure given to the end.
    fn GdipPathIterEnumerate(
        walk: *mut Walk, copied: *mut i32, points: *mut Point, kinds: *mut u8, count: i32,
    ) {
        let walk = at(walk)?;
        let start = walk.figure.start;
        let end = walk.count().min(start + count.max(0) as usize);
        put(copied, walk.copy(start..end, points, kinds)?)?;
    }

    fn GdipPathIterCopyData(
        walk: *mut Walk, copied: *mut i32, points: *mut Point, kinds: *mut u8, first: i32,
        last: i32,
    ) {
        let walk = at(walk)?;
        let is_right = first >= 0 && first <= last && (last as usize) < walk.count();
        let count = match is_right {
            true => walk.copy(first as usize..last as usize + 1, points, kinds)?,
            false => 0,
        };
        put(copied, count)?;
    }
}
