//! Regions: lists of rectangles that do not touch each other.

use crate::context::Context;
use crate::matrix::{Matrix, Spot, spot};
use crate::objects::{Object, table};
use crate::path::{EVERYWHERE, Path, fill};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

const ERROR: i32 = 0;
const NULL: i32 = 1;
const SIMPLE: i32 = 2;
const COMPLEX: i32 = 3;

#[derive(Clone, Default)]
pub struct Region(pub Vec<Rect>);

/// Adds what is left of `area` after removing `hole` from it.
fn subtract(area: &Rect, hole: &Rect, rest: &mut Vec<Rect>) {
    let common = area.intersect(hole);
    if common.is_empty() {
        rest.push(*area);
        return;
    }
    let parts = [
        Rect::new(area.left, area.top, area.right, common.top),
        Rect::new(area.left, common.top, common.left, common.bottom),
        Rect::new(common.right, common.top, area.right, common.bottom),
        Rect::new(area.left, common.bottom, area.right, area.bottom),
    ];
    rest.extend(parts.iter().filter(|part| !part.is_empty()));
}

impl Region {
    pub fn rectangle(area: Rect) -> Self {
        // The edges may come reversed.
        let area = Rect::new(
            area.left.min(area.right),
            area.top.min(area.bottom),
            area.left.max(area.right),
            area.top.max(area.bottom),
        );
        Self(if area.is_empty() {
            Vec::new()
        } else {
            alloc::vec![area]
        })
    }

    pub fn bounds(&self) -> Rect {
        self.0.iter().fold(Rect::default(), |all, r| all.union(r))
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let pairs = self
            .0
            .iter()
            .flat_map(|a| other.0.iter().map(|b| a.intersect(b)));
        Self(pairs.filter(|area| !area.is_empty()).collect())
    }

    pub fn subtract(&self, other: &Self) -> Self {
        let mut left = self.0.clone();
        for hole in &other.0 {
            let mut rest = Vec::with_capacity(left.len());
            left.iter().for_each(|area| subtract(area, hole, &mut rest));
            left = rest;
        }
        Self(left)
    }

    pub fn union(&self, other: &Self) -> Self {
        let mut all = self.subtract(other);
        all.0.extend(&other.0);
        // If together they fill the bounds, it is a single rectangle.
        let bounds = all.bounds();
        let area = |r: &Rect| r.width() as i64 * r.height() as i64;
        if all.0.iter().map(area).sum::<i64>() == area(&bounds) {
            return Self::rectangle(bounds);
        }
        all
    }

    pub fn offset(&self, x: i32, y: i32) -> Self {
        Self(self.0.iter().map(|area| area.offset(x, y)).collect())
    }

    /// What the Windows functions return about a region.
    pub fn complexity(&self) -> i32 {
        match self.0.len() {
            0 => NULL,
            1 => SIMPLE,
            _ => COMPLEX,
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.0.iter().any(|area| area.contains(x, y))
    }

    /// The same pixels in bands: sorted from top to bottom and from left to right, with those in
    /// the same band equally tall. It is how Windows gives them.
    pub fn banded(&self) -> Vec<Rect> {
        let mut edges: Vec<i32> = self.0.iter().flat_map(|r| [r.top, r.bottom]).collect();
        edges.sort_unstable();
        edges.dedup();
        let mut all: Vec<Rect> = Vec::new();
        let mut above = 0;
        for band in edges.windows(2) {
            let (top, bottom) = (band[0], band[1]);
            let inside = self.0.iter().filter(|r| r.top <= top && bottom <= r.bottom);
            let mut spans: Vec<(i32, i32)> = inside.map(|r| (r.left, r.right)).collect();
            spans.sort_unstable();
            let first = all.len();
            for (left, right) in spans {
                match all[first..].last_mut() {
                    Some(last) if last.right >= left => last.right = last.right.max(right),
                    _ => all.push(Rect::new(left, top, right, bottom)),
                }
            }
            let same = all.len() - first == first - above
                && (0..first - above).all(|at| {
                    let (old, new) = (&all[above + at], &all[first + at]);
                    old.bottom == top && (old.left, old.right) == (new.left, new.right)
                });
            if same {
                all.truncate(first);
                all[above..]
                    .iter_mut()
                    .for_each(|area| area.bottom = bottom);
            } else {
                above = first;
            }
        }
        all
    }

    /// One by rows: for each one, where it starts and where it ends.
    pub fn rows(top: i32, spans: impl Iterator<Item = (i32, i32)>) -> Self {
        let mut areas: Vec<Rect> = Vec::new();
        for (row, (left, right)) in (top..).zip(spans) {
            if left >= right {
                continue;
            }
            match areas.last_mut() {
                Some(last) if last.bottom == row && (last.left, last.right) == (left, right) => {
                    last.bottom += 1;
                }
                _ => areas.push(Rect::new(left, row, right, row + 1)),
            }
        }
        Self(areas)
    }
}

pub fn add(region: Region) -> u64 {
    table().add(Object::Region(region))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64 {
    add(Region::rectangle(Rect::new(left, top, right, bottom)))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRectRgnIndirect(area: *const Rect) -> u64 {
    add(Region::rectangle(unsafe { *area }))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEllipticRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64 {
    // Unlike `Ellipse`, it does not include the right or bottom edge.
    add(crate::draw::ellipse(Rect::new(
        left,
        top,
        right - 1,
        bottom - 1,
    )))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRoundRectRgn(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    width: i32,
    height: i32,
) -> u64 {
    // Unlike `RoundRect`, it does not include the right or bottom edge.
    let area = Rect::new(left, top, right - 1, bottom - 1);
    add(crate::draw::rounded(area, width, height))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePolygonRgn(points: *const Point, count: i32, mode: i32) -> u64 {
    const WINDING: i32 = 2;
    let points = unsafe { core::slice::from_raw_parts(points, count.max(0) as usize) };
    add(crate::draw::polygon(points, mode == WINDING))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetRectRgn(
    region: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> Bool {
    match table().get_mut(region) {
        Some(Object::Region(region)) => {
            *region = Region::rectangle(Rect::new(left, top, right, bottom));
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CombineRgn(target: u64, first: u64, second: u64, mode: i32) -> i32 {
    const COPY: i32 = 5;
    let mut table = table();
    let Some(a) = table.region(first) else {
        return ERROR;
    };
    let result = if mode == COPY {
        a.clone()
    } else {
        let Some(b) = table.region(second) else {
            return ERROR;
        };
        match mode {
            1 => a.intersect(b),
            2 => a.union(b),
            3 => a.subtract(b).union(&b.subtract(a)),
            4 => a.subtract(b),
            _ => return ERROR,
        }
    };
    let complexity = result.complexity();
    match table.get_mut(target) {
        Some(Object::Region(region)) => *region = result,
        _ => return ERROR,
    }
    complexity
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetRgn(region: u64, x: i32, y: i32) -> i32 {
    match table().get_mut(region) {
        Some(Object::Region(region)) => {
            *region = region.offset(x, y);
            region.complexity()
        }
        _ => ERROR,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRgnBox(region: u64, area: *mut Rect) -> i32 {
    match table().region(region) {
        Some(region) => {
            unsafe { *area = region.bounds() };
            region.complexity()
        }
        None => ERROR,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EqualRgn(first: u64, second: u64) -> Bool {
    let table = table();
    match (table.region(first), table.region(second)) {
        (Some(a), Some(b)) => (a.subtract(b).0.is_empty() && b.subtract(a).0.is_empty()) as Bool,
        _ => ERROR,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PtInRegion(region: u64, x: i32, y: i32) -> Bool {
    table().region(region).is_some_and(|r| r.contains(x, y)) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectInRegion(region: u64, area: *const Rect) -> Bool {
    let area = Region::rectangle(unsafe { *area });
    let table = table();
    let region = table.region(region);
    region.is_some_and(|region| !region.intersect(&area).0.is_empty()) as Bool
}

/// Changes where drawing is possible. `change` receives the current one, in context coordinates.
fn with_clip(context: u64, change: impl FnOnce(&Region, &Context) -> Region) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let clip = match &context.state.clip {
        Some(clip) => clip.clone(),
        None => Region::rectangle(context.area.offset(-context.area.left, -context.area.top)),
    };
    let clip = change(&clip, context);
    context.select_clip(Some(clip))
}

/// The pixels touched by a rectangle of the program, in context coordinates.
fn placed(context: &Context, area: &Rect) -> Region {
    let region = context.place_region(area);
    region.offset(-context.area.left, -context.area.top)
}

#[unsafe(no_mangle)]
pub extern "system" fn IntersectClipRect(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let area = Rect::new(left, top, right, bottom);
    crate::record::clip_area(context, crate::record::INTERSECT_CLIP_RECT, &area);
    with_clip(context, |clip, at| clip.intersect(&placed(at, &area)))
}

#[unsafe(no_mangle)]
pub extern "system" fn ExcludeClipRect(
    context: u64,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> i32 {
    let area = Rect::new(left, top, right, bottom);
    crate::record::clip_area(context, crate::record::EXCLUDE_CLIP_RECT, &area);
    with_clip(context, |clip, at| clip.subtract(&placed(at, &area)))
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetClipRgn(context: u64, x: i32, y: i32) -> i32 {
    crate::record::point(context, crate::record::OFFSET_CLIP_RGN, x, y);
    with_clip(context, |clip, at| {
        let linear = at.state.mapping.matrix().linear();
        let moved = linear.point(Point { x, y });
        clip.offset(moved.x, moved.y)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectClipRgn(context: u64, region: u64) -> i32 {
    ExtSelectClipRgn(context, region, 5)
}

#[unsafe(no_mangle)]
pub extern "system" fn ExtSelectClipRgn(context: u64, region: u64, mode: i32) -> i32 {
    const COPY: i32 = 5;
    if region == 0 {
        crate::record::clip(context, None, mode);
        return match table().context(context) {
            Some(context) if mode == COPY => {
                context.select_clip(None);
                SIMPLE
            }
            _ => ERROR,
        };
    }
    let Some(region) = table().region(region).cloned() else {
        return ERROR;
    };
    crate::record::clip(context, Some(&region), mode);
    combine_clip(context, region, mode)
}

/// Combines a region with where drawing is possible.
pub fn combine_clip(context: u64, region: Region, mode: i32) -> i32 {
    with_clip(context, |clip, _| match mode {
        1 => clip.intersect(&region),
        2 => clip.union(&region),
        3 => clip.subtract(&region).union(&region.subtract(clip)),
        4 => clip.subtract(&region),
        _ => region,
    })
}

/// Where drawing is possible becomes the limit, and it starts again.
#[unsafe(no_mangle)]
pub extern "system" fn SetMetaRgn(context: u64) -> i32 {
    crate::record::simple(context, crate::record::SET_META_RGN);
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let state = &mut context.state;
    let meta = match (state.meta.take(), state.clip.take()) {
        (Some(meta), Some(clip)) => Some(meta.intersect(&clip)),
        (meta, clip) => meta.or(clip),
    };
    let complexity = meta.as_ref().map_or(SIMPLE, Region::complexity);
    state.meta = meta;
    complexity
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipBox(context: u64, area: *mut Rect) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let visible = Region(context.visible());
    unsafe { *area = context.back(&visible.bounds()) };
    visible.complexity()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipRgn(context: u64, target: u64) -> i32 {
    let mut table = table();
    let clip = match table.context(context) {
        Some(context) => context.state.clip.clone(),
        None => return -1,
    };
    match (clip, table.get_mut(target)) {
        (Some(clip), Some(Object::Region(region))) => {
            *region = clip;
            1
        }
        (None, _) => 0,
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectVisible(context: u64, area: *const Rect) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return ERROR;
    };
    let area = context.place_area(unsafe { &*area });
    let visible = context.visible();
    visible.iter().any(|part| !part.intersect(&area).is_empty()) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn PtVisible(context: u64, x: i32, y: i32) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return FALSE;
    };
    let at = context.place(Point { x, y });
    Region(context.visible()).contains(at.x, at.y) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEllipticRgnIndirect(area: *const Rect) -> u64 {
    // SAFETY: the caller guarantees it.
    let area = unsafe { *area };
    CreateEllipticRgn(area.left, area.top, area.right, area.bottom)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePolyPolygonRgn(
    points: *const Point,
    counts: *const i32,
    count: i32,
    mode: i32,
) -> u64 {
    const WINDING: i32 = 2;
    if points.is_null() || counts.is_null() || count <= 0 {
        return fail(INVALID_PARAMETER) as u64;
    }
    let mut points = points;
    let mut all: Vec<Vec<Spot>> = Vec::new();
    for index in 0..count as usize {
        // SAFETY: the caller guarantees that they are all there.
        unsafe {
            let count = (*counts.add(index)).max(0) as usize;
            let these = core::slice::from_raw_parts(points, count);
            all.push(these.iter().copied().map(spot).collect());
            points = points.add(count);
        }
    }
    let polygons = all.iter().map(|points| &points[..]);
    add(fill(polygons, mode == WINDING, &EVERYWHERE))
}

/// `RGNDATAHEADER`, which goes before the rectangles.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    size: u32,
    kind: u32,
    count: u32,
    bytes: u32,
    bounds: Rect,
}

const HEADER: usize = size_of::<Header>();
const RECTANGLES: u32 = 1;

/// A region as `RGNDATA`.
pub fn data_of(region: &Region) -> Vec<u8> {
    let areas = region.banded();
    let header = Header {
        size: HEADER as u32,
        kind: RECTANGLES,
        count: areas.len() as u32,
        bytes: (areas.len() * size_of::<Rect>()) as u32,
        bounds: region.bounds(),
    };
    let bounds = header.bounds;
    let mut data = Vec::with_capacity(HEADER + header.bytes as usize);
    for part in [header.size, header.kind, header.count, header.bytes] {
        data.extend(part.to_le_bytes());
    }
    for area in core::iter::once(&bounds).chain(&areas) {
        for side in [area.left, area.top, area.right, area.bottom] {
            data.extend(side.to_le_bytes());
        }
    }
    data
}

/// The opposite. The rectangles may overlap.
pub fn from_data(data: &[u8]) -> Option<Region> {
    let part = |at: usize| Some(i32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let (start, count) = (part(0)? as usize, part(8)? as usize);
    if start < HEADER || count > data.len() / size_of::<Rect>() {
        return None;
    }
    let mut region = Region::default();
    let mut last = Rect::default();
    for index in 0..count {
        let at = start + index * size_of::<Rect>();
        let area = Rect::new(part(at)?, part(at + 4)?, part(at + 8)?, part(at + 12)?);
        if area.is_empty() {
            continue;
        }
        // In bands they do not overlap, which is how they almost always arrive.
        let follows = area.top >= last.bottom || (area.top == last.top && area.left >= last.right);
        match follows {
            true => region.0.push(area),
            false => region = region.union(&Region::rectangle(area)),
        }
        last = area;
    }
    Some(region)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRegionData(region: u64, size: u32, target: *mut u8) -> u32 {
    let Some(data) = table().region(region).map(data_of) else {
        return fail(INVALID_HANDLE) as u32;
    };
    if target.is_null() {
        return data.len() as u32;
    }
    if (size as usize) < data.len() {
        return fail(INVALID_PARAMETER) as u32;
    }
    // SAFETY: cabe entera.
    unsafe { target.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
    data.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtCreateRegion(
    change: *const [f32; 6],
    size: u32,
    data: *const u8,
) -> u64 {
    if data.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: the caller guarantees the size.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    let Some(region) = from_data(data) else {
        return fail(INVALID_PARAMETER) as u64;
    };
    if change.is_null() {
        return add(region);
    }
    // SAFETY: the caller guarantees it.
    let matrix = Matrix::from_xform(unsafe { change.read_unaligned() });
    let paths: Vec<Vec<Spot>> = region
        .0
        .iter()
        .flat_map(|area| Path::rectangle(area).moved(&matrix).flat())
        .map(|line| line.points)
        .collect();
    // They all turn the same way, so they are valid together.
    add(fill(
        paths.iter().map(|points| &points[..]),
        true,
        &EVERYWHERE,
    ))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMetaRgn(context: u64, target: u64) -> i32 {
    let mut table = table();
    let meta = match table.context(context) {
        Some(context) => context.state.meta.clone(),
        None => return -1,
    };
    give_region(&mut table, target, meta)
}

fn give_region(table: &mut crate::objects::Table, target: u64, given: Option<Region>) -> i32 {
    match (given, table.get_mut(target)) {
        (Some(given), Some(Object::Region(region))) => {
            *region = given;
            1
        }
        (None, _) => 0,
        _ => -1,
    }
}

/// The regions of a context: 1 and 2, those of the program; 3, both together; and 4, where the
/// system allows drawing, in screen coordinates.
#[unsafe(no_mangle)]
pub extern "system" fn GetRandomRgn(context: u64, target: u64, which: i32) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return -1;
    };
    let state = &context.state;
    let given = match which {
        1 => state.clip.clone(),
        2 => state.meta.clone(),
        3 => match (&state.clip, &state.meta) {
            (Some(clip), Some(meta)) => Some(clip.intersect(meta)),
            (clip, meta) => clip.clone().or(meta.clone()),
        },
        4 => {
            let origin = context.screen_origin();
            Some(Region::rectangle(context.allowed()).offset(origin.x, origin.y))
        }
        _ => return -1,
    };
    give_region(&mut table, target, given)
}

/// Where it is on the screen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDCOrgEx(context: u64, target: *mut Point) -> Bool {
    match table().context(context) {
        Some(context) if !target.is_null() => {
            // SAFETY: the caller guarantees it.
            unsafe { target.write_unaligned(context.screen_origin()) };
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}
