//! Glyphs: `dwrite.dll` says which ones, where and with what outline, and here they are painted.

use crate::brush;
use crate::lazy::lazy;
use crate::object::{Object, Table, method, query};
use crate::owned::{Owned, ask, id_bytes};
use crate::paint::Op;
use crate::shape::Shape;
use crate::types::{BRUSH, Color, Matrix, Point, Rect, SAME, multiplied};
use crate::{S_OK, sink, target};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;

lazy! { c"dwrite.dll":
    fn DWriteCreateFactory(kind: u32, id: *const u8, target: *mut u64) -> i32;
}

const DWRITE: u128 = 0xB859EE5A_D838_4B5B_A2E8_1ADC7D93DB48;
const SNAPPING: u128 = 0xEAF3A2DA_ECF4_4D24_B644_B34F6842024B;
const RENDERER: u128 = 0xEF8A8135_5CC6_45FE_8825_C5A0724EB819;
/// The one that knows about sideways glyphs.
const RENDERER_1: u128 = 0xD3E0E934_22A0_427E_AAE4_7D9574B59DB1;
/// `IDWriteFactory2`, which separates color glyphs.
const DWRITE_2: u128 = 0x0439FC60_CA44_4994_8DEE_3A9AF7B732EC;

/// `D2D1_DRAW_TEXT_OPTIONS`.
const NO_SNAP: u32 = 1;
const CLIP: u32 = 2;
const COLORS: u32 = 4;

/// `DWRITE_GLYPH_RUN`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GlyphRun {
    face: u64,
    size: f32,
    count: u32,
    glyphs: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    is_sideways: i32,
    level: u32,
}

/// Some glyphs with their own copies of everything.
#[derive(Clone)]
pub struct Run {
    face: Owned,
    size: f32,
    glyphs: Vec<u16>,
    advances: Option<Vec<f32>>,
    offsets: Option<Vec<[f32; 2]>>,
    is_sideways: i32,
    level: u32,
    pub measuring: u32,
}

impl Run {
    pub unsafe fn new(run: &GlyphRun, measuring: u32) -> Option<Self> {
        if run.face == 0 || run.count == 0 || run.glyphs.is_null() {
            return None;
        }
        let count = run.count as usize;
        // SAFETY: the caller guarantees it.
        unsafe {
            let advances = !run.advances.is_null();
            let offsets = !run.offsets.is_null();
            Some(Self {
                face: Owned::new(run.face),
                size: run.size,
                glyphs: core::slice::from_raw_parts(run.glyphs, count).to_vec(),
                advances: advances
                    .then(|| core::slice::from_raw_parts(run.advances, count).to_vec()),
                offsets: offsets.then(|| core::slice::from_raw_parts(run.offsets, count).to_vec()),
                is_sideways: run.is_sideways,
                level: run.level,
                measuring,
            })
        }
    }

    /// The same ones, the way the others want them.
    pub fn with<T>(&self, make: impl FnOnce(&GlyphRun) -> T) -> T {
        make(&GlyphRun {
            face: self.face.0,
            size: self.size,
            count: self.glyphs.len() as u32,
            glyphs: self.glyphs.as_ptr(),
            advances: self
                .advances
                .as_ref()
                .map_or(ptr::null(), |all| all.as_ptr()),
            offsets: self
                .offsets
                .as_ref()
                .map_or(ptr::null(), |all| all.as_ptr()),
            is_sideways: self.is_sideways,
            level: self.level,
        })
    }

    /// Their outline, from the start of the line.
    pub fn outline(&self) -> Option<Shape> {
        type Outline = unsafe extern "system" fn(
            u64,
            f32,
            *const u16,
            *const f32,
            *const [f32; 2],
            u32,
            i32,
            i32,
            u64,
        ) -> i32;
        let state = sink::Shared::default();
        let into = Owned(sink::create(&state));
        // SAFETY: everything lasts until the call ends.
        let status = self.with(|run| unsafe {
            method::<Outline>(run.face, 14)(
                run.face,
                run.size,
                run.glyphs,
                run.advances,
                run.offsets,
                run.count,
                run.is_sideways,
                (run.level & 1) as i32,
                into.0,
            )
        });
        drop(into);
        match Arc::try_unwrap(state) {
            Ok(state) if status >= 0 => Some(core::mem::take(&mut state.lock().shape)),
            _ => None,
        }
    }
}

pub unsafe extern "system" fn draw_text(
    this: u64,
    text: *const u16,
    length: u32,
    format: u64,
    area: *const Rect,
    brush: u64,
    options: u32,
    _measuring: u32,
) {
    type CreateLayout =
        unsafe extern "system" fn(u64, *const u16, u32, u64, f32, f32, *mut u64) -> i32;
    unsafe {
        let area = &*area;
        let mut factory = 0;
        // SAFETY: the identifier and the target last for the whole call.
        if DWriteCreateFactory(0, id_bytes(DWRITE).as_ptr(), &mut factory) < 0 {
            return;
        }
        let factory = Owned(factory);
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let create = method::<CreateLayout>(factory.0, 18);
        let mut layout = 0;
        let (width, height) = (width.max(0.0), height.max(0.0));
        if create(factory.0, text, length, format, width, height, &mut layout) < 0 {
            return;
        }
        let layout = Owned(layout);
        if options & CLIP != 0 {
            target::take(this, Op::PushClip(*area, 0));
        }
        let origin = Point {
            x: area.left,
            y: area.top,
        };
        draw_layout(this, origin, layout.0, brush, options & !CLIP);
        if options & CLIP != 0 {
            target::take(this, Op::PopClip);
        }
    }
}

pub unsafe extern "system" fn draw_layout(
    this: u64,
    origin: Point,
    layout: u64,
    brush: u64,
    options: u32,
) {
    type Draw = unsafe extern "system" fn(u64, u64, u64, f32, f32) -> i32;
    if layout == 0 || brush == 0 {
        return;
    }
    unsafe {
        let data = Data {
            target: target::keep(this),
            brush: Owned::new(brush),
            options,
        };
        let renderer = Owned(Renderer::create(&TABLE, data));
        method::<Draw>(layout, 58)(layout, 0, renderer.0, origin.x, origin.y);
    }
}

pub unsafe extern "system" fn draw_glyphs(
    this: u64,
    origin: Point,
    run: *const GlyphRun,
    brush: u64,
    measuring: u32,
) {
    unsafe {
        if let Some(run) = Run::new(&*run, measuring) {
            target::take(this, Op::Glyphs(run, origin, Owned::new(brush)));
        }
    }
}

/// That of the contexts, which can also be told which text they belong to.
pub unsafe extern "system" fn draw_described(
    this: u64,
    origin: Point,
    run: *const GlyphRun,
    _description: u64,
    brush: u64,
    measuring: u32,
) {
    unsafe { draw_glyphs(this, origin, run, brush, measuring) }
}

/// `DWRITE_COLOR_GLYPH_RUN`.
#[repr(C)]
struct ColorRun {
    run: GlyphRun,
    _description: u64,
    origin: Point,
    color: Color,
    palette: u16,
}

/// Draws some color glyphs, layer by layer. False, if they have none.
unsafe fn draw_colors(
    this: u64,
    origin: Point,
    run: *const GlyphRun,
    brush: u64,
    measuring: u32,
) -> bool {
    type Translate = unsafe extern "system" fn(
        u64,
        f32,
        f32,
        *const GlyphRun,
        u64,
        u32,
        *const Matrix,
        u32,
        *mut u64,
    ) -> i32;
    type Next = unsafe extern "system" fn(u64, *mut i32) -> i32;
    type Current = unsafe extern "system" fn(u64, *mut *const ColorRun) -> i32;
    /// The layer goes in the color of the text.
    const OWN: u16 = 0xFFFF;
    unsafe {
        let mut factory = 0;
        // SAFETY: the identifier and the target last for the whole call.
        if DWriteCreateFactory(0, id_bytes(DWRITE_2).as_ptr(), &mut factory) < 0 {
            return false;
        }
        let factory = Owned(factory);
        let mut all = 0;
        let translate = method::<Translate>(factory.0, 28);
        let Point { x, y } = origin;
        if translate(factory.0, x, y, run, 0, measuring, ptr::null(), 0, &mut all) < 0 {
            return false;
        }
        let all = Owned(all);
        loop {
            let (mut is_more, mut layer) = (0, ptr::null());
            if method::<Next>(all.0, 3)(all.0, &mut is_more) < 0 || is_more == 0 {
                return true;
            }
            if method::<Current>(all.0, 4)(all.0, &mut layer) < 0 {
                return true;
            }
            let layer = &*layer;
            let brush = match layer.palette {
                OWN => Owned::new(brush),
                _ => {
                    let factory = target::own_factory(this);
                    Owned(brush::new_solid(factory, layer.color, ptr::null()))
                }
            };
            draw_glyphs(this, layer.origin, &layer.run, brush.0, measuring);
        }
    }
}

// --- The one that receives a text already laid out (`IDWriteTextRenderer`) ---

struct Data {
    target: Owned,
    brush: Owned,
    options: u32,
}

type Renderer = Object<Data>;

static TABLE: Table<14> = Table([
    query_renderer as *const (),
    Renderer::add_reference as *const (),
    Renderer::release as *const (),
    is_loose as *const (),
    matrix as *const (),
    scale as *const (),
    glyphs as *const (),
    line as *const (),
    line as *const (),
    object as *const (),
    // The same, with which way each thing goes (`IDWriteTextRenderer1`).
    turned_glyphs as *const (),
    turned_line as *const (),
    turned_line as *const (),
    turned_object as *const (),
]);

unsafe extern "system" fn query_renderer(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SNAPPING, RENDERER, RENDERER_1]) }
}

unsafe extern "system" fn is_loose(this: u64, _context: u64, target: *mut i32) -> i32 {
    unsafe { *target = (Renderer::at(this).data.options & NO_SNAP != 0) as i32 };
    S_OK
}

unsafe extern "system" fn matrix(this: u64, _context: u64, target: *mut Matrix) -> i32 {
    type Get = unsafe extern "system" fn(u64, *mut Matrix);
    unsafe {
        let own = Renderer::at(this).data.target.0;
        method::<Get>(own, 31)(own, target);
    }
    S_OK
}

unsafe extern "system" fn scale(this: u64, _context: u64, target: *mut f32) -> i32 {
    type Get = unsafe extern "system" fn(u64, *mut f32, *mut f32);
    unsafe {
        let (own, mut dpi) = (Renderer::at(this).data.target.0, [0.0; 2]);
        let [x, y] = &mut dpi;
        method::<Get>(own, 52)(own, x, y);
        *target = dpi[0] / 96.0;
    }
    S_OK
}

/// The brush of a piece, if the program has set one for it, or that of the whole text.
unsafe fn brush_of(this: u64, effect: u64) -> Owned {
    unsafe {
        let own = || Renderer::at(this).data.brush.clone();
        ask(effect, BRUSH).unwrap_or_else(own)
    }
}

unsafe extern "system" fn glyphs(
    this: u64,
    _context: u64,
    x: f32,
    y: f32,
    measuring: u32,
    run: *const GlyphRun,
    _description: u64,
    effect: u64,
) -> i32 {
    unsafe {
        let brush = brush_of(this, effect);
        let own = &Renderer::at(this).data;
        let (target, origin) = (own.target.0, Point { x, y });
        let is_done =
            own.options & COLORS != 0 && draw_colors(target, origin, run, brush.0, measuring);
        if !is_done {
            draw_glyphs(target, origin, run, brush.0, measuring);
        }
    }
    S_OK
}

/// An underline or a strikethrough: both start with the length, the thickness and the height it is
/// at.
unsafe extern "system" fn line(
    this: u64,
    _context: u64,
    x: f32,
    y: f32,
    line: *const [f32; 3],
    effect: u64,
) -> i32 {
    unsafe {
        let [width, thickness, offset] = *line;
        let rect = Rect {
            left: 0.0,
            top: offset,
            right: width,
            bottom: offset + thickness,
        };
        let brush = brush_of(this, effect);
        let target = Renderer::at(this).data.target.0;
        target::take(target, Op::Bar(rect, Point { x, y }, brush));
    }
    S_OK
}

unsafe extern "system" fn object(
    this: u64,
    context: u64,
    x: f32,
    y: f32,
    object: u64,
    is_sideways: i32,
    is_backwards: i32,
    effect: u64,
) -> i32 {
    type Draw = unsafe extern "system" fn(u64, u64, u64, f32, f32, i32, i32, u64) -> i32;
    if object == 0 {
        return S_OK;
    }
    unsafe {
        let draw = method::<Draw>(object, 3);
        draw(
            object,
            context,
            this,
            x,
            y,
            is_sideways,
            is_backwards,
            effect,
        )
    }
}

// --- The same, with which way each thing goes ---

/// Does something rotated about a point, in quarter turns (`DWRITE_GLYPH_ORIENTATION_ANGLE`).
unsafe fn turn(this: u64, angle: u32, x: f32, y: f32, make: impl FnOnce() -> i32) -> i32 {
    let turned = match angle {
        1 => [0.0, 1.0, -1.0, 0.0, x + y, y - x],
        2 => [-1.0, 0.0, 0.0, -1.0, 2.0 * x, 2.0 * y],
        3 => [0.0, -1.0, 1.0, 0.0, x - y, y + x],
        _ => return make(),
    };
    // SAFETY: the caller guarantees it. Between one thing and the next the lock is released.
    unsafe {
        let target = Renderer::at(this).data.target.0;
        let mut before = SAME;
        target::draw(target, |state| {
            before = state.drawing.matrix;
            state.drawing.matrix = multiplied(&turned, &before);
        });
        let status = make();
        target::draw(target, |state| state.drawing.matrix = before);
        status
    }
}

unsafe extern "system" fn turned_glyphs(
    this: u64,
    context: u64,
    x: f32,
    y: f32,
    angle: u32,
    measuring: u32,
    run: *const GlyphRun,
    description: u64,
    effect: u64,
) -> i32 {
    unsafe {
        turn(this, angle, x, y, || {
            glyphs(this, context, x, y, measuring, run, description, effect)
        })
    }
}

unsafe extern "system" fn turned_line(
    this: u64,
    context: u64,
    x: f32,
    y: f32,
    angle: u32,
    given: *const [f32; 3],
    effect: u64,
) -> i32 {
    unsafe {
        turn(this, angle, x, y, || {
            line(this, context, x, y, given, effect)
        })
    }
}

unsafe extern "system" fn turned_object(
    this: u64,
    context: u64,
    x: f32,
    y: f32,
    _angle: u32,
    given: u64,
    is_sideways: i32,
    is_backwards: i32,
    effect: u64,
) -> i32 {
    unsafe {
        object(
            this,
            context,
            x,
            y,
            given,
            is_sideways,
            is_backwards,
            effect,
        )
    }
}
