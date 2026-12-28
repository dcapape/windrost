//! What is asked of a metafile context, recorded with EMF records. That of the old metafiles is
//! recorded in the same way and converted on closing.
//!
//! These functions do nothing in other contexts. They cannot be called with the object table held.

use crate::context::{Context, State};
use crate::matrix::Matrix;
use crate::objects::{BrushKind, Object, Table, table};
use crate::region::Region;
use crate::{Point, swap};
use alloc::vec::Vec;
use comun::window::Rect;

/// The numbers of the records.
macro_rules! kinds {
    ($($name:ident = $value:literal;)*) => { $( pub const $name: u32 = $value; )* };
}

kinds! {
    HEADER = 1; POLY_BEZIER = 2; POLYGON = 3; POLYLINE = 4; POLY_BEZIER_TO = 5;
    POLYLINE_TO = 6; POLY_POLYLINE = 7; POLY_POLYGON = 8; SET_WINDOW_EXTENT = 9;
    SET_WINDOW_ORIGIN = 10; SET_VIEWPORT_EXTENT = 11; SET_VIEWPORT_ORIGIN = 12;
    SET_BRUSH_ORIGIN = 13; END = 14; SET_PIXEL = 15; SET_MAPPER_FLAGS = 16; SET_MAP_MODE = 17;
    SET_BK_MODE = 18; SET_FILL_MODE = 19; SET_ROP2 = 20; SET_STRETCH_MODE = 21;
    SET_TEXT_ALIGN = 22; SET_COLOR_ADJUSTMENT = 23; SET_TEXT_COLOR = 24; SET_BK_COLOR = 25;
    OFFSET_CLIP_RGN = 26; MOVE_TO = 27; SET_META_RGN = 28; EXCLUDE_CLIP_RECT = 29;
    INTERSECT_CLIP_RECT = 30; SCALE_VIEWPORT = 31; SCALE_WINDOW = 32; SAVE_DC = 33;
    RESTORE_DC = 34; SET_WORLD = 35; MODIFY_WORLD = 36; SELECT_OBJECT = 37; CREATE_PEN = 38;
    CREATE_BRUSH = 39; DELETE_OBJECT = 40; ANGLE_ARC = 41; ELLIPSE = 42; RECTANGLE = 43;
    ROUND_RECT = 44; ARC = 45; CHORD = 46; PIE = 47; SELECT_PALETTE = 48; CREATE_PALETTE = 49;
    EXT_FLOOD_FILL = 53; LINE_TO = 54; ARC_TO = 55; POLY_DRAW = 56; SET_ARC_DIRECTION = 57;
    SET_MITER_LIMIT = 58; BEGIN_PATH = 59; END_PATH = 60; CLOSE_FIGURE = 61; FILL_PATH = 62;
    STROKE_AND_FILL_PATH = 63; STROKE_PATH = 64; FLATTEN_PATH = 65; WIDEN_PATH = 66;
    SELECT_CLIP_PATH = 67; ABORT_PATH = 68; COMMENT = 70; FILL_RGN = 71; FRAME_RGN = 72;
    INVERT_RGN = 73; PAINT_RGN = 74; EXT_SELECT_CLIP_RGN = 75; BIT_BLT = 76; STRETCH_BLT = 77;
    SET_DIBITS_TO_DEVICE = 80; STRETCH_DIBITS = 81;
    CREATE_FONT = 82; EXT_TEXT_OUT_A = 83; EXT_TEXT_OUT_W = 84; POLY_BEZIER_16 = 85;
    POLYGON_16 = 86; POLYLINE_16 = 87; POLY_BEZIER_TO_16 = 88; POLYLINE_TO_16 = 89;
    POLY_POLYLINE_16 = 90; POLY_POLYGON_16 = 91; POLY_DRAW_16 = 92; CREATE_MONO_BRUSH = 93;
    CREATE_PATTERN_BRUSH = 94; EXT_CREATE_PEN = 95; ALPHA_BLEND = 114; TRANSPARENT_BLT = 116;
    GRADIENT_FILL = 118; SET_TEXT_JUSTIFICATION = 120;
}

/// What a metafile context has recorded.
pub struct Recorder {
    /// An EMF, and not one of the old ones.
    pub enhanced: bool,
    /// The records, without the header.
    pub data: Vec<u8>,
    pub count: u32,
    /// The objects created, each in its place. Zero is not used.
    handles: Vec<u64>,
    /// What has been drawn, in pixels.
    pub bounds: Rect,
    /// What the program asked for, in hundredths of a millimeter.
    pub frame: Option<Rect>,
    /// The application and the title, with their nulls.
    pub description: Vec<u16>,
    /// Where to save it on closing, with its null.
    pub path: Option<Vec<u16>>,
    /// While it is not zero nothing is recorded: another function does it internally.
    paused: u32,
}

impl Recorder {
    pub fn new(
        enhanced: bool,
        frame: Option<Rect>,
        description: Vec<u16>,
        path: Option<Vec<u16>>,
    ) -> Self {
        Self {
            enhanced,
            data: Vec::new(),
            count: 0,
            handles: alloc::vec![0],
            bounds: Rect::default(),
            frame,
            description,
            path,
            paused: 0,
        }
    }

    pub fn object_type(&self) -> u32 {
        if self.enhanced { 12 } else { 4 }
    }

    pub fn handle_count(&self) -> usize {
        self.handles.len()
    }

    fn put(&mut self, kind: u32, body: &[u8]) {
        let size = 8 + body.len().next_multiple_of(4);
        self.data.extend(kind.to_le_bytes());
        self.data.extend((size as u32).to_le_bytes());
        self.data.extend(body);
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.count += 1;
    }

    fn words(&mut self, kind: u32, words: &[i32]) {
        self.put(kind, &bytes(words));
    }

    /// A place for an object about to be created.
    fn place_for(&mut self, handle: u64) -> i32 {
        match self.handles.iter().skip(1).position(|&slot| slot == 0) {
            Some(at) => {
                self.handles[at + 1] = handle;
                at as i32 + 1
            }
            None => {
                self.handles.push(handle);
                self.handles.len() as i32 - 1
            }
        }
    }

    /// The program has deleted an object.
    pub fn forget(&mut self, handle: u64) {
        if let Some(at) = self
            .handles
            .iter()
            .position(|&slot| slot == handle && slot != 0)
        {
            self.handles[at] = 0;
            self.words(DELETE_OBJECT, &[at as i32]);
        }
    }

    /// Like `touch`, with a rectangle whose right and bottom are not touched.
    fn touch_area(&mut self, state: &State, area: &Rect) -> [i32; 4] {
        let before = self.bounds;
        let [left, top, right, bottom] = self.touch(state, corners(area).into_iter());
        self.bounds = before.union(&Rect::new(left, top, right, bottom));
        [left, top, (right - 1).max(left), (bottom - 1).max(top)]
    }

    /// Counts some points of the program as drawn, and gives the rectangle of all of them.
    fn touch(&mut self, state: &State, points: impl Iterator<Item = Point>) -> [i32; 4] {
        let matrix = state.mapping.matrix();
        let mut all: Option<Rect> = None;
        for point in points {
            let at = matrix.point(point);
            let one = Rect::new(at.x, at.y, at.x, at.y);
            all = Some(all.map_or(one, |all| {
                Rect::new(
                    all.left.min(at.x),
                    all.top.min(at.y),
                    all.right.max(at.x),
                    all.bottom.max(at.y),
                )
            }));
        }
        let Some(all) = all else {
            return [0, 0, -1, -1];
        };
        self.bounds =
            self.bounds
                .union(&Rect::new(all.left, all.top, all.right + 1, all.bottom + 1));
        [all.left, all.top, all.right, all.bottom]
    }
}

pub fn bytes(words: &[i32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// Does something if the context belongs to a metafile and is not paused.
fn with<T>(context: u64, action: impl FnOnce(&mut Recorder, &State) -> T) -> Option<T> {
    let mut table = table();
    let Context {
        recorder, state, ..
    } = table.context(context)?;
    let recorder = recorder.as_mut().filter(|recorder| recorder.paused == 0)?;
    Some(action(recorder, state))
}

/// While it lives nothing is recorded.
pub struct Paused(u64);

pub fn pause(context: u64) -> Paused {
    shift(context, 1);
    Paused(context)
}

fn shift(context: u64, by: i32) {
    if let Some(context) = table().context(context)
        && let Some(recorder) = &mut context.recorder
    {
        recorder.paused = recorder.paused.saturating_add_signed(by);
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        shift(self.0, -1);
    }
}

pub fn simple(context: u64, kind: u32) {
    with(context, |recorder, _| recorder.words(kind, &[]));
}

pub fn number(context: u64, kind: u32, value: u32) {
    with(context, |recorder, _| recorder.words(kind, &[value as i32]));
}

pub fn point(context: u64, kind: u32, x: i32, y: i32) {
    with(context, |recorder, state| {
        if kind == LINE_TO {
            recorder.touch(state, [state.position, Point { x, y }].into_iter());
        }
        recorder.words(kind, &[x, y]);
    });
}

/// With the bounds of what is drawn at the front, which here are those of the path.
pub fn bounded(context: u64, kind: u32) {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return;
    };
    let points = context.path.as_ref().map(|path| {
        let points = path.points.iter();
        points
            .map(|&(at, _)| crate::matrix::whole(at))
            .collect::<Vec<_>>()
    });
    if let Some(recorder) = context.recorder.as_mut().filter(|r| r.paused == 0) {
        // They are already in pixels.
        let mut plain = context.state.clone();
        plain.mapping = Default::default();
        let area = recorder.touch(&plain, points.unwrap_or_default().into_iter());
        recorder.words(kind, &area);
    }
}

pub fn map_mode(context: u64, mode: i32) {
    if (1..=8).contains(&mode) {
        number(context, SET_MAP_MODE, mode as u32);
    }
}

pub fn world(context: u64) {
    with(context, |recorder, state| {
        let world = state.mapping.world.to_xform();
        recorder.words(SET_WORLD, &world.map(|part| part.to_bits() as i32));
    });
}

/// The coordinate data is recorded with the values it has ended up with.
macro_rules! mapping {
    ($($name:ident $kind:ident $field:ident;)*) => { $(
        pub fn $name(context: u64) {
            with(context, |recorder, state| {
                let Point { x, y } = state.mapping.$field;
                recorder.words($kind, &[x, y]);
            });
        }
    )* };
}

mapping! {
    window_extent SET_WINDOW_EXTENT window_extent;
    viewport_extent SET_VIEWPORT_EXTENT viewport_extent;
    window SET_WINDOW_ORIGIN window;
    viewport SET_VIEWPORT_ORIGIN viewport;
}

pub fn brush_origin(context: u64) {
    with(context, |recorder, state| {
        let Point { x, y } = state.brush_origin;
        recorder.words(SET_BRUSH_ORIGIN, &[x, y]);
    });
}

pub fn position(context: u64) {
    with(context, |recorder, state| {
        let Point { x, y } = state.position;
        recorder.words(MOVE_TO, &[x, y]);
    });
}

fn corners(area: &Rect) -> [Point; 4] {
    let at = |x, y| Point { x, y };
    [
        at(area.left, area.top),
        at(area.right, area.top),
        at(area.right, area.bottom),
        at(area.left, area.bottom),
    ]
}

pub fn area(context: u64, kind: u32, area: &Rect, rest: &[i32]) {
    with(context, |recorder, state| {
        recorder.touch_area(state, area);
        // In the record, the right and bottom edges are included.
        let less = !state.mapping.advanced as i32;
        let inside = [
            area.left.min(area.right),
            area.top.min(area.bottom),
            area.left.max(area.right) - less,
            area.top.max(area.bottom) - less,
        ];
        recorder.words(kind, &[&inside[..], rest].concat());
    });
}

/// Clips do not draw, and go with the rectangle as is.
pub fn clip_area(context: u64, kind: u32, area: &Rect) {
    with(context, |recorder, _| {
        recorder.words(kind, &[area.left, area.top, area.right, area.bottom]);
    });
}

pub fn angle_arc(context: u64, x: i32, y: i32, radius: u32, start: f32, sweep: f32) {
    with(context, |recorder, state| {
        let r = radius as i32;
        let area = Rect::new(x - r, y - r, x + r, y + r);
        recorder.touch_area(state, &area);
        let angles = [start.to_bits() as i32, sweep.to_bits() as i32];
        recorder.words(ANGLE_ARC, &[x, y, r, angles[0], angles[1]]);
    });
}

fn flat(points: &[Point]) -> impl Iterator<Item = i32> + '_ {
    points.iter().flat_map(|point| [point.x, point.y])
}

pub fn points(context: u64, kind: u32, points: &[Point]) {
    with(context, |recorder, state| {
        let mut body = recorder.touch(state, points.iter().copied()).to_vec();
        body.push(points.len() as i32);
        body.extend(flat(points));
        recorder.words(kind, &body);
    });
}

pub fn many(context: u64, kind: u32, points: &[Point], counts: &[i32]) {
    with(context, |recorder, state| {
        let mut body = recorder.touch(state, points.iter().copied()).to_vec();
        body.extend([counts.len() as i32, points.len() as i32]);
        body.extend(counts);
        body.extend(flat(points));
        recorder.words(kind, &body);
    });
}

pub fn mixed(context: u64, points: &[Point], kinds: &[u8]) {
    with(context, |recorder, state| {
        let mut body = recorder.touch(state, points.iter().copied()).to_vec();
        body.push(points.len() as i32);
        body.extend(flat(points));
        let mut body = bytes(&body);
        body.extend(kinds);
        recorder.put(POLY_DRAW, &body);
    });
}

pub fn pixel(context: u64, x: i32, y: i32, color: u32) {
    with(context, |recorder, state| {
        recorder.touch(state, [Point { x, y }].into_iter());
        recorder.words(SET_PIXEL, &[x, y, color as i32]);
    });
}

pub fn flood(context: u64, x: i32, y: i32, color: u32, kind: u32) {
    with(context, |recorder, _| {
        recorder.words(EXT_FLOOD_FILL, &[x, y, color as i32, kind as i32]);
    });
}

pub fn clip(context: u64, region: Option<&Region>, mode: i32) {
    with(context, |recorder, _| {
        let data = region.map(crate::region::data_of).unwrap_or_default();
        let mut body = bytes(&[data.len() as i32, mode]);
        body.extend(data);
        recorder.put(EXT_SELECT_CLIP_RGN, &body);
    });
}

/// A filled region. `rest` is what goes between its size and the region.
pub fn region(context: u64, kind: u32, region: u64, brush: Option<u64>, rest: &[i32]) {
    let Some(region) = table().region(region).cloned() else {
        return;
    };
    let brush = brush.map(|brush| object(context, brush));
    with(context, |recorder, state| {
        let mut body = recorder.touch_area(state, &region.bounds()).to_vec();
        let data = crate::region::data_of(&region);
        body.push(data.len() as i32);
        body.extend(brush);
        body.extend(rest);
        let mut body = bytes(&body);
        body.extend(data);
        recorder.put(kind, &body);
    });
}

/// Program data. Returns whether the context belongs to a modern metafile.
pub fn comment(context: u64, data: &[u8]) -> bool {
    let done = with(context, |recorder, _| {
        let mut body = bytes(&[data.len() as i32]);
        body.extend(data);
        recorder.put(COMMENT, &body);
        recorder.enhanced
    });
    done == Some(true)
}

pub fn text(
    context: u64,
    at: Point,
    options: u32,
    area: Option<&Rect>,
    units: &[u16],
    advances: &[i32],
) {
    const START: usize = 76;
    with(context, |recorder, state| {
        let width: i32 = advances.iter().sum();
        // The height is approximate: it is only used for the bounds of the drawing.
        let cell = Rect::new(at.x - width, at.y - 20, at.x + width, at.y + 20);
        let cell = area.map_or(cell, |area| area.union(&cell));
        let touched = recorder.touch_area(state, &cell);
        let area = area.copied().unwrap_or_default();
        let length = (units.len() * 2).next_multiple_of(4);
        let mut body = touched.to_vec();
        body.push(1 + state.mapping.advanced as i32);
        body.extend([1.0f32.to_bits() as i32; 2]);
        body.extend([at.x, at.y, units.len() as i32, START as i32, options as i32]);
        body.extend([area.left, area.top, area.right, area.bottom]);
        body.push((START + length) as i32);
        let mut body = bytes(&body);
        body.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        body.resize(START - 8 + length, 0);
        body.extend(bytes(advances));
        recorder.put(EXT_TEXT_OUT_W, &body);
    });
}

/// The number of an object in the metafile, after creating it there if needed.
fn object(context: u64, handle: u64) -> i32 {
    /// Those that always exist are not created.
    const STOCK: i32 = 0x8000_0000_u32 as i32;
    let mut table = table();
    if let Some(index) = crate::objects::stock_index(handle) {
        return STOCK | index as i32;
    }
    let known = |table: &mut Table| {
        let recorder = table.context(context)?.recorder.as_mut()?;
        let at = recorder.handles.iter().position(|&slot| slot == handle)?;
        Some(at as i32)
    };
    if let Some(at) = known(&mut table) {
        return at;
    }
    let Some((kind, body)) = table.get(handle).and_then(describe) else {
        return 0;
    };
    let Some(context) = table.context(context) else {
        return 0;
    };
    let Some(recorder) = &mut context.recorder else {
        return 0;
    };
    let place = recorder.place_for(handle);
    let mut whole = bytes(&[place]);
    whole.extend(body);
    recorder.put(kind, &whole);
    place
}

/// The record that creates an object, without its number.
fn describe(object: &Object) -> Option<(u32, Vec<u8>)> {
    Some(match object {
        Object::Pen(pen) if pen.extended => {
            let (style, hatch) = pen.brush();
            let dashes = pen.own_dashes();
            let mut body = alloc::vec![0; 4];
            body.extend([
                pen.whole_style() as i32,
                pen.width,
                style as i32,
                swap(pen.color) as i32,
                hatch as i32,
                dashes.len() as i32,
            ]);
            body.extend(dashes.iter().map(|&dash| dash as i32));
            (EXT_CREATE_PEN, bytes(&body))
        }
        Object::Pen(pen) => {
            let color = swap(pen.color) as i32;
            (CREATE_PEN, bytes(&[pen.style as i32, pen.width, 0, color]))
        }
        Object::Brush(brush) => match &brush.kind {
            BrushKind::Pattern {
                width,
                height,
                pixels,
                mono,
            } => {
                let colors: Vec<u32> = match mono {
                    true => pixels.iter().map(|&bit| bit * 0xFF_FFFF).collect(),
                    false => pixels.clone(),
                };
                let (header, bits) = crate::bitmap::packed(*width, *height, &colors);
                (CREATE_PATTERN_BRUSH, image_body(&[0], 12, &header, &bits))
            }
            _ => {
                let parts = [brush.style as i32, brush.color as i32, brush.hatch as i32];
                (CREATE_BRUSH, bytes(&parts))
            }
        },
        Object::Font(font) => {
            // `EXTLOGFONTW`, with everything but the font set to zero.
            const WHOLE: usize = 320;
            let start = &raw const font.log;
            let size = size_of_val(&font.log);
            // SAFETY: they are integers without gaps.
            let log = unsafe { core::slice::from_raw_parts(start.cast::<u8>(), size) };
            let mut body = log.to_vec();
            body.resize(WHOLE, 0);
            (CREATE_FONT, body)
        }
        Object::Palette(entries) => {
            let mut body = (0x300u32 | (entries.len() as u32) << 16)
                .to_le_bytes()
                .to_vec();
            body.extend(entries.iter().flat_map(|entry| entry.to_le_bytes()));
            (CREATE_PALETTE, body)
        }
        _ => return None,
    })
}

pub fn select(context: u64, handle: u64) {
    let is_recording = with(context, |_, _| ()).is_some();
    if !is_recording {
        return;
    }
    let index = object(context, handle);
    if index != 0 {
        number(context, SELECT_OBJECT, index as u32);
    }
}

/// What goes before an image, where it is and the image. `before` is what the part added by the
/// caller takes up in front of `fixed`, counting the header of the record.
fn image_body(
    fixed: &[i32],
    before: usize,
    header: &crate::bitmap::InfoHeader,
    bits: &[u8],
) -> Vec<u8> {
    let head = size_of_val(header);
    let start = before + fixed.len() * 4 + 16;
    let mut body = bytes(fixed);
    body.extend(bytes(&[
        start as i32,
        head as i32,
        (start + head) as i32,
        bits.len() as i32,
    ]));
    // SAFETY: they are integers without gaps.
    let header = unsafe { core::slice::from_raw_parts((&raw const *header).cast::<u8>(), head) };
    body.extend(header);
    body.extend(bits);
    body
}

/// An image being copied: the destination, the source and its pixels.
pub struct Image {
    pub target: (i32, i32, i32, i32),
    pub width: i32,
    pub height: i32,
    /// Empty if the operation does not use the source.
    pub pixels: Vec<u32>,
}

pub fn is_recording(context: u64) -> bool {
    with(context, |_, _| ()).is_some()
}

/// `kind` is `BIT_BLT`, `STRETCH_BLT`, `ALPHA_BLEND` or `TRANSPARENT_BLT`; `how`, the operation,
/// the blend or the color that is not copied.
pub fn image(context: u64, kind: u32, how: u32, image: &Image) {
    with(context, |recorder, state| {
        let (x, y, width, height) = image.target;
        let cell = Rect::new(x, y, x.wrapping_add(width), y.wrapping_add(height));
        let mut fixed = recorder.touch_area(state, &cell).to_vec();
        fixed.extend([x, y, width, height, how as i32, 0, 0]);
        fixed.extend(Matrix::SAME.to_xform().map(|part| part.to_bits() as i32));
        fixed.extend([0xFF_FFFF, 0]);
        // Those that stretch carry the size of the source after where the image is.
        let stretches = kind != BIT_BLT;
        let after = if stretches { 8 } else { 0 };
        let mut body;
        if image.pixels.is_empty() {
            body = bytes(&fixed);
            body.resize(body.len() + 16 + after, 0);
        } else {
            let (header, bits) = crate::bitmap::packed(image.width, image.height, &image.pixels);
            let fixed_size = fixed.len() * 4 + 16;
            body = image_body(&fixed, 8 + after, &header, &bits);
            if stretches {
                let sizes = bytes(&[image.width, image.height]);
                body.splice(fixed_size..fixed_size, sizes);
            }
        }
        recorder.put(kind, &body);
    });
}

/// `StretchDIBits`, with the image already cropped.
pub fn dib(context: u64, rop: u32, image: &Image) {
    with(context, |recorder, state| {
        let (x, y, width, height) = image.target;
        let cell = Rect::new(x, y, x.wrapping_add(width), y.wrapping_add(height));
        let mut fixed = recorder.touch_area(state, &cell).to_vec();
        fixed.extend([x, y, 0, 0, image.width, image.height]);
        let (header, bits) = crate::bitmap::packed(image.width, image.height, &image.pixels);
        let fixed_size = fixed.len() * 4 + 16;
        let mut body = image_body(&fixed, 8 + 16, &header, &bits);
        let rest = bytes(&[0, rop as i32, width, height]);
        body.splice(fixed_size..fixed_size, rest);
        recorder.put(STRETCH_DIBITS, &body);
    });
}

/// The vertices and the shapes of `GradientFill`.
pub fn gradient(context: u64, vertices: &[u8], corners: &[Point], mesh: &[u32], mode: u32) {
    with(context, |recorder, state| {
        let per = if mode == 2 { 3 } else { 2 };
        let mut body = recorder.touch(state, corners.iter().copied()).to_vec();
        body.extend([corners.len() as i32, (mesh.len() / per) as i32, mode as i32]);
        let mut body = bytes(&body);
        body.extend(vertices);
        body.extend(mesh.iter().flat_map(|index| index.to_le_bytes()));
        recorder.put(GRADIENT_FILL, &body);
    });
}
