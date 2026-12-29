//! How the pen goes over a figure: the caps, the corners and the dashes (`ID2D1StrokeStyle1`).

use crate::object::{Object, Table, query};
use crate::owned::Owned;
use crate::shape::{Shape, Spot};
use crate::types::{RESOURCE, STROKE, STROKE_1};
use crate::{E_INVALIDARG, S_OK, give};
use alloc::vec::Vec;
use tiny_skia::{LineCap, LineJoin, Path, PathBuilder, PathStroker, Stroke};

const FLAT: u32 = 0;
const SQUARE: u32 = 1;
const ROUND: u32 = 2;

const CUSTOM: u32 = 5;

/// `D2D1_STROKE_STYLE_PROPERTIES1`. The old one does not have the last part.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Properties {
    start: u32,
    end: u32,
    dash: u32,
    join: u32,
    miter: f32,
    pattern: u32,
    offset: f32,
    /// Whether the width follows the transformation (0), does not follow it (1) or is always one
    /// pixel (2).
    pub scaling: u32,
}

impl Properties {
    /// The same cap everywhere, with its own dashes if there are any.
    pub fn new(cap: u32, join: u32, miter: f32, dashes: &[f32], offset: f32) -> Self {
        Self {
            start: cap,
            end: cap,
            dash: cap,
            join,
            miter,
            pattern: if dashes.is_empty() { 0 } else { CUSTOM },
            offset,
            scaling: 0,
        }
    }
}

#[derive(Clone)]
pub struct Style {
    pub properties: Properties,
    /// Painted stretches and gaps, in pen widths.
    dashes: Vec<f32>,
}

/// The one for those who give none.
pub const PLAIN: Style = Style {
    properties: Properties {
        start: FLAT,
        end: FLAT,
        dash: FLAT,
        join: 0,
        miter: 10.0,
        pattern: 0,
        offset: 0.0,
        scaling: 0,
    },
    dashes: Vec::new(),
};

/// The outline of what it paints, for filling it whole. `scale` is how much it is going to be
/// enlarged.
pub fn outline(shape: &Shape, width: f32, style: &Style, scale: f32) -> Option<Path> {
    let properties = &style.properties;
    let caps = (properties.start, properties.end);
    let mut pen = Stroke {
        width,
        miter_limit: properties.miter.max(1.0),
        line_cap: LineCap::Butt,
        line_join: match properties.join {
            0 => LineJoin::MiterClip,
            1 => LineJoin::Bevel,
            2 => LineJoin::Round,
            _ => LineJoin::Miter,
        },
        dash: None,
    };
    let mut stroker = PathStroker::new();
    let path = shape.path(true)?;
    if style.dashes.is_empty() {
        let usual = match caps {
            (FLAT, FLAT) => Some(LineCap::Butt),
            (SQUARE, SQUARE) => Some(LineCap::Square),
            (ROUND, ROUND) => Some(LineCap::Round),
            _ => None,
        };
        if let Some(cap) = usual {
            pen.line_cap = cap;
            return stroker.stroke(&path, &pen, scale);
        }
    }
    // Different caps and dashes are done separately, each with its line.
    let mut all = PathBuilder::new();
    for line in Shape::from_path(&path).flat(0.1 / scale.max(0.01)) {
        let mut points = line.points;
        if line.closed && !style.dashes.is_empty() {
            points.push(points[0]);
        }
        points.dedup();
        let is_closed = line.closed && style.dashes.is_empty();
        let whole = (points[0], points[points.len() - 1]);
        let parts = match style.dashes.is_empty() {
            true => alloc::vec![points],
            false => dashed(&points, &style.dashes, properties.offset, width),
        };
        let count = parts.len();
        for (at, part) in parts.into_iter().enumerate() {
            let last = part.len() - 1;
            let has_length = part[0] != part[last] || last > 1;
            if has_length {
                let mut one = PathBuilder::new();
                one.move_to(part[0].0 as f32, part[0].1 as f32);
                for point in &part[1..] {
                    one.line_to(point.0 as f32, point.1 as f32);
                }
                if is_closed {
                    one.close();
                }
                let made = one.finish();
                let made = made.and_then(|one| stroker.stroke(&one, &pen, scale));
                if let Some(made) = made {
                    all.push_path(&made);
                }
            }
            if is_closed {
                continue;
            }
            let is_edge = |end: Spot, which: Spot| !line.closed && end == which;
            let first = match at == 0 && is_edge(part[0], whole.0) {
                true => caps.0,
                false => properties.dash,
            };
            let second = match at + 1 == count && is_edge(part[last], whole.1) {
                true => caps.1,
                false => properties.dash,
            };
            cap(&mut all, first, part[1], part[0], width);
            cap(&mut all, second, part[last - 1], part[last], width);
        }
    }
    all.finish()
}

/// The painted stretches of a line. Each has at least two points: those of a stretch without length
/// are almost the same one, and say which way it was going.
fn dashed(points: &[Spot], dashes: &[f32], offset: f32, width: f32) -> Vec<Vec<Spot>> {
    const MOST: usize = 20_000;
    let lengths: Vec<f64> = dashes
        .iter()
        .map(|dash| (dash * width).max(0.0) as f64)
        .collect();
    // With an odd count, the second round swaps painted for gap.
    let cycle = lengths.iter().sum::<f64>() * if lengths.len() % 2 == 1 { 2.0 } else { 1.0 };
    if cycle <= 1e-6 {
        return alloc::vec![points.to_vec()];
    }
    let mut skipped = libm::fmod((offset * width) as f64, cycle);
    if skipped < 0.0 {
        skipped += cycle;
    }
    let mut index = 0;
    // With nothing to skip, the first one is valid even if it is a point without length.
    while skipped > 0.0 && skipped >= lengths[index % lengths.len()] {
        skipped -= lengths[index % lengths.len()];
        index += 1;
    }
    let mut left = lengths[index % lengths.len()] - skipped;
    let mut parts: Vec<Vec<Spot>> = Vec::new();
    if index % 2 == 0 {
        parts.push(alloc::vec![points[0]]);
    }
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let length = libm::hypot(to.0 - from.0, to.1 - from.1);
        let way = ((to.0 - from.0) / length, (to.1 - from.1) / length);
        let at = |far: f64| (from.0 + way.0 * far, from.1 + way.1 * far);
        let mut done = 0.0;
        while length - done > left && parts.len() < MOST {
            done += left;
            match parts.last_mut() {
                Some(part) if index % 2 == 0 => {
                    let start = part[part.len() - 1];
                    let end = at(done);
                    let is_dot =
                        part.len() == 1 && libm::hypot(end.0 - start.0, end.1 - start.1) < 1e-6;
                    part.push(if is_dot { at(done + 1e-5) } else { end });
                }
                _ => parts.push(alloc::vec![at(done)]),
            }
            index += 1;
            left = lengths[index % lengths.len()];
        }
        left -= length - done;
        if index % 2 == 0
            && let Some(part) = parts.last_mut()
        {
            part.push(to);
        }
    }
    parts.retain(|part| part.len() > 1);
    parts
}

/// The cap of a line that reaches `at` from `from`.
fn cap(all: &mut PathBuilder, kind: u32, from: Spot, at: Spot, width: f32) {
    let length = libm::hypot(at.0 - from.0, at.1 - from.1);
    if kind == FLAT || length == 0.0 {
        return;
    }
    let half = width as f64 / 2.0;
    let (dx, dy) = (
        (at.0 - from.0) / length * half,
        (at.1 - from.1) / length * half,
    );
    // It goes a hair into the line, so that no streak is left between the two.
    let back = 0.01;
    let place = |along: f64, across: f64| {
        (
            (at.0 + dx * along - dy * across) as f32,
            (at.1 + dy * along + dx * across) as f32,
        )
    };
    let points: &[(f64, f64)] = match kind {
        SQUARE => &[(-back, 1.0), (-back, -1.0), (1.0, -1.0), (1.0, 1.0)],
        ROUND => &[(-back, 1.0), (-back, -1.0), (0.0, -1.0)],
        _ => &[
            (-back, 1.0),
            (-back, -1.0),
            (0.0, -1.0),
            (1.0, 0.0),
            (0.0, 1.0),
        ],
    };
    for (index, (along, across)) in points.iter().enumerate() {
        let (x, y) = place(*along, *across);
        match index {
            0 => all.move_to(x, y),
            _ => all.line_to(x, y),
        }
    }
    if kind == ROUND {
        const OUT: f64 = 0.552_284_8;
        let mut curve = |points: [(f64, f64); 3]| {
            let [a, b, c] = points.map(|(along, across)| place(along, across));
            all.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        };
        curve([(OUT, -1.0), (1.0, -OUT), (1.0, 0.0)]);
        curve([(1.0, OUT), (OUT, 1.0), (0.0, 1.0)]);
    }
    all.close();
}

// --- The object ---

pub struct Data {
    factory: Owned,
    pub style: Style,
}

type StrokeStyle = Object<Data>;

static TABLE: Table<14> = Table([
    query_style as *const (),
    StrokeStyle::add_reference as *const (),
    StrokeStyle::release as *const (),
    factory as *const (),
    start_cap as *const (),
    end_cap as *const (),
    dash_cap as *const (),
    miter as *const (),
    join as *const (),
    offset as *const (),
    pattern as *const (),
    count as *const (),
    dashes as *const (),
    scaling as *const (),
]);

/// That of an object, or the ordinary one if it is null.
pub unsafe fn of<'a>(style: u64) -> &'a Style {
    static USUAL: Style = PLAIN;
    match style {
        0 => &USUAL,
        // SAFETY: the caller guarantees it.
        _ => unsafe { &StrokeStyle::at(style).data.style },
    }
}

pub unsafe fn create(
    factory: Owned,
    properties: Properties,
    dashes: *const f32,
    count: u32,
    target: *mut u64,
) -> i32 {
    let own: Vec<f32> = match count {
        0 => Vec::new(),
        // SAFETY: the caller guarantees it.
        _ => unsafe { core::slice::from_raw_parts(dashes, count as usize) }.to_vec(),
    };
    // The dashes are only valid if they are stated to be custom.
    let is_custom = properties.pattern == CUSTOM;
    let is_bad = own.iter().any(|dash| !dash.is_finite());
    if is_custom != (count != 0)
        || is_custom == dashes.is_null()
        || is_bad
        || properties.pattern > CUSTOM
    {
        return E_INVALIDARG;
    }
    let dashes = match properties.pattern {
        0 => Vec::new(),
        1 => alloc::vec![2.0, 2.0],
        2 => alloc::vec![0.0, 2.0],
        3 => alloc::vec![2.0, 2.0, 0.0, 2.0],
        4 => alloc::vec![2.0, 2.0, 0.0, 2.0, 0.0, 2.0],
        _ => own,
    };
    let style = Style { properties, dashes };
    let made = StrokeStyle::create(&TABLE, Data { factory, style });
    // SAFETY: the caller guarantees it.
    unsafe { *target = made };
    S_OK
}

unsafe extern "system" fn query_style(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, STROKE, STROKE_1]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&StrokeStyle::at(this).data.factory, target) }
}

unsafe extern "system" fn start_cap(this: u64) -> u32 {
    unsafe { of(this) }.properties.start
}

unsafe extern "system" fn end_cap(this: u64) -> u32 {
    unsafe { of(this) }.properties.end
}

unsafe extern "system" fn dash_cap(this: u64) -> u32 {
    unsafe { of(this) }.properties.dash
}

unsafe extern "system" fn miter(this: u64) -> f32 {
    unsafe { of(this) }.properties.miter
}

unsafe extern "system" fn join(this: u64) -> u32 {
    unsafe { of(this) }.properties.join
}

unsafe extern "system" fn offset(this: u64) -> f32 {
    unsafe { of(this) }.properties.offset
}

unsafe extern "system" fn pattern(this: u64) -> u32 {
    unsafe { of(this) }.properties.pattern
}

unsafe extern "system" fn count(this: u64) -> u32 {
    unsafe { of(this) }.dashes.len() as u32
}

unsafe extern "system" fn dashes(this: u64, target: *mut f32, count: u32) {
    unsafe {
        let dashes = &of(this).dashes;
        for at in 0..count as usize {
            *target.add(at) = dashes.get(at).copied().unwrap_or(0.0);
        }
    }
}

unsafe extern "system" fn scaling(this: u64) -> u32 {
    unsafe { of(this) }.properties.scaling
}
