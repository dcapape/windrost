//! Gives a laid out text to the program's `IDWriteTextRenderer`, which is what paints it, and the
//! sign that text is missing (`CreateEllipsisTrimmingSign`).

use crate::analysis::GlyphRun;
use crate::layout::{self, Laid, data};
use crate::object::{Object, Table, method, query};
use crate::place::Piece;
use crate::shape::{Kind, Look};
use crate::upright::Turn;
use crate::{E_INVALIDARG, NO_FONT, OLD_RENDERER, Reference, S_OK, face, format};
use alloc::vec::Vec;
use core::ptr;

/// `DWRITE_GLYPH_RUN_DESCRIPTION`.
#[repr(C)]
struct Description {
    locale: *const u16,
    text: *const u16,
    length: u32,
    map: *const u16,
    start: u32,
}

/// `DWRITE_UNDERLINE`.
#[repr(C)]
struct Underline {
    width: f32,
    thickness: f32,
    offset: f32,
    height: f32,
    reading: u32,
    flow: u32,
    locale: *const u16,
    measuring: u32,
}

/// `DWRITE_STRIKETHROUGH`.
#[repr(C)]
struct Strike {
    width: f32,
    thickness: f32,
    offset: f32,
    reading: u32,
    flow: u32,
    locale: *const u16,
    measuring: u32,
}

type DrawGlyphs = unsafe extern "system" fn(
    u64,
    u64,
    f32,
    f32,
    u32,
    *const GlyphRun,
    *const Description,
    u64,
) -> i32;
type DrawLine<T> = unsafe extern "system" fn(u64, u64, f32, f32, *const T, u64) -> i32;
type DrawObject = unsafe extern "system" fn(u64, u64, f32, f32, u64, i32, i32, u64) -> i32;

// Those of `IDWriteTextRenderer1`, which also say how many quarter turns what is painted is rotated
// by.
type TurnGlyphs = unsafe extern "system" fn(
    u64,
    u64,
    f32,
    f32,
    u32,
    u32,
    *const GlyphRun,
    *const Description,
    u64,
) -> i32;
type TurnLine<T> = unsafe extern "system" fn(u64, u64, f32, f32, u32, *const T, u64) -> i32;
type TurnObject = unsafe extern "system" fn(u64, u64, f32, f32, u32, u64, i32, i32, u64) -> i32;

const RENDERER_1: u128 = 0xD3E0E934_22A0_427E_AAE4_7D9574B59DB1;

const DRAW_GLYPHS: usize = 6;
const DRAW_UNDERLINE: usize = 7;
const DRAW_STRIKE: usize = 8;
const DRAW_OBJECT: usize = 9;
/// How much further on the same functions are, with the rotation.
const TURNED: usize = 4;

/// The one that paints, and how its baselines fall on the pixels.
struct Renderer {
    object: u64,
    /// The same one, if it can paint rotated glyphs.
    turned: Option<Reference>,
    context: u64,
    /// How many pixels there are per unit and where they start, if it has to snap to them.
    snap: Option<[f32; 2]>,
}

impl Renderer {
    unsafe fn new(object: u64, context: u64, is_vertical: bool) -> Self {
        type Ask<T> = unsafe extern "system" fn(u64, u64, *mut T) -> i32;
        let (mut is_free, mut matrix, mut density) = (0i32, [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0], 1.0);
        unsafe {
            method::<Ask<i32>>(object, 3)(object, context, &mut is_free);
            if is_free == 0 {
                method::<Ask<[f32; 6]>>(object, 4)(object, context, &mut matrix);
                method::<Ask<f32>>(object, 5)(object, context, &mut density);
            }
        }
        let [m11, m12, m21, m22, dx, dy] = matrix;
        let (scale, from) = if is_vertical { (m11, dx) } else { (m22, dy) };
        let is_straight = m12 == 0.0 && m21 == 0.0 && scale != 0.0 && density > 0.0;
        Self {
            object,
            turned: unsafe { ask(object, RENDERER_1) },
            context,
            snap: (is_free == 0 && is_straight).then_some([scale * density, from * density]),
        }
    }

    /// The baseline falls on a whole pixel, so that the glyphs come out sharp.
    fn snap(&self, y: f32) -> f32 {
        match self.snap {
            Some([scale, from]) if y.is_finite() => {
                let row = crate::raster::floor(y * scale + from + 0.5) as f32;
                (row - from) / scale
            }
            _ => y,
        }
    }

    /// Paints a straight line, with the rotation if it supports it.
    unsafe fn line<T>(
        &self,
        which: usize,
        [x, y]: [f32; 2],
        angle: u8,
        line: &T,
        effect: u64,
    ) -> Result<(), i32> {
        let context = self.context;
        check(unsafe {
            match &self.turned {
                Some(object) => method::<TurnLine<T>>(**object, which + TURNED)(
                    **object,
                    context,
                    x,
                    y,
                    angle as u32,
                    line,
                    effect,
                ),
                None => method::<DrawLine<T>>(self.object, which)(
                    self.object,
                    context,
                    x,
                    y,
                    line,
                    effect,
                ),
            }
        })
    }

    /// A distance, in whole pixels.
    fn round(&self, value: f32) -> f32 {
        match self.snap {
            Some([scale, _]) => crate::raster::floor(value * scale + 0.5) as f32 / scale,
            None => value,
        }
    }
}

/// The same object with another interface, if it has it.
pub unsafe fn ask(object: u64, id: u128) -> Option<Reference> {
    type Query = unsafe extern "system" fn(u64, *const [u8; 16], *mut u64) -> i32;
    let mut bytes = id.to_be_bytes();
    // The first three parts are stored reversed.
    for part in [0..4, 4..6, 6..8] {
        bytes[part].reverse();
    }
    let mut found = 0;
    let status = unsafe { method::<Query>(object, 0)(object, &bytes, &mut found) };
    (status >= 0 && found != 0).then_some(Reference(found))
}

/// While painting, the program can ask this object again: no lock is left held.
pub unsafe extern "system" fn draw(this: u64, context: u64, renderer: u64, x: f32, y: f32) -> i32 {
    if renderer == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let data = data(this);
        let laid = match data.placed() {
            Ok(laid) => laid,
            Err(status) => return status,
        };
        let is_vertical = laid.placed.axes.is_vertical();
        let renderer = Renderer::new(renderer, context, is_vertical);
        if is_vertical && renderer.turned.is_none() {
            return OLD_RENDERER;
        }
        let paragraph = data.format.lock().paragraph.clone();
        let painter = Painter {
            data,
            laid: &laid,
            renderer,
            x,
            y,
            flow: paragraph.flow,
        };
        match painter.all() {
            Ok(()) => S_OK,
            Err(status) => status,
        }
    }
}

struct Painter<'a> {
    data: &'a layout::LayoutData,
    laid: &'a Laid,
    renderer: Renderer,
    x: f32,
    y: f32,
    flow: u32,
}

fn check(status: i32) -> Result<(), i32> {
    if status < 0 { Err(status) } else { Ok(()) }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl Painter<'_> {
    fn look(&self, piece: &Piece) -> &Look {
        &self.laid.looks[self.laid.placed.runs[piece.run].look].1
    }

    /// `DWRITE_READING_DIRECTION` of a piece, which can go the opposite way to the others.
    fn reading(&self, piece: &Piece) -> u32 {
        self.angle() as u32 * 2 + piece.is_backwards() as u32
    }

    /// The rotation of what is not glyphs: that of the line.
    fn angle(&self) -> u8 {
        self.laid.placed.axes.is_vertical() as u8
    }

    /// The height of a line's baseline, without snapping, or in columns how far right it is.
    fn baseline(&self, line: usize, drop: f32, angle: u8) -> f32 {
        let placed = &self.laid.placed;
        let from = if placed.axes.is_vertical() {
            self.x
        } else {
            self.y
        };
        from + placed.baseline(&placed.lines[line], drop, angle)
    }

    /// The point on the page that is that far along the line and at that height.
    fn point(&self, along: f32, across: f32) -> [f32; 2] {
        match self.laid.placed.axes.is_vertical() {
            true => [across, self.y + along],
            false => [self.x + along, across],
        }
    }

    unsafe fn all(&self) -> Result<(), i32> {
        let placed = &self.laid.placed;
        let kind = |piece: &&Piece| placed.runs[piece.run].kind == Kind::Object;
        unsafe {
            for piece in placed.pieces.iter().filter(|piece| !kind(piece)) {
                self.glyphs(piece)?;
            }
            for piece in placed.pieces.iter().filter(kind) {
                let run = &placed.runs[piece.run];
                let look = self.look(piece);
                self.object(
                    *look.object,
                    piece.x,
                    piece.line,
                    [run.ascent + run.drop, run.drop],
                    piece.turn.order,
                    *look.effect,
                )?;
            }
            for (number, line) in placed.lines.iter().enumerate() {
                if let Some(sign) = &line.sign {
                    let object = *self.laid.sign;
                    let place = [placed.sign[2], placed.drop];
                    self.object(object, sign.x, number, place, sign.level, 0)?;
                }
            }
            for line in 0..placed.lines.len() {
                self.underlines(line)?;
            }
            for line in 0..placed.lines.len() {
                self.strikes(line)?;
            }
        }
        Ok(())
    }

    unsafe fn glyphs(&self, piece: &Piece) -> Result<(), i32> {
        let placed = &self.laid.placed;
        let run = &placed.runs[piece.run];
        let look = self.look(piece);
        let ids: Vec<u16> = piece.glyphs.iter().map(|glyph| glyph.id).collect();
        let advances: Vec<f32> = piece.glyphs.iter().map(|glyph| glyph.advance).collect();
        let offsets: Vec<[f32; 2]> = piece.glyphs.iter().map(|glyph| glyph.offset).collect();
        let face = Reference(face::face(run.font));
        let glyphs = GlyphRun {
            face: *face,
            size: run.size,
            count: ids.len() as u32,
            glyphs: ids.as_ptr(),
            advances: advances.as_ptr(),
            offsets: offsets.as_ptr(),
            is_sideways: piece.turn.is_upright as i32,
            level: piece.turn.level as u32,
        };
        let clusters = &placed.clusters[piece.clusters.clone()];
        let first = &clusters[0];
        let map: Vec<u16> = clusters
            .iter()
            .flat_map(|c| {
                let at = c.glyphs.start - first.glyphs.start;
                core::iter::repeat_n(at as u16, c.length)
            })
            .collect();
        let locale = wide(&look.locale);
        let description = Description {
            locale: locale.as_ptr(),
            text: self.data.text[first.start..].as_ptr(),
            length: map.len() as u32,
            map: map.as_ptr(),
            start: first.start as u32,
        };
        let Turn { angle, .. } = piece.turn;
        let edge = if piece.is_backwards() {
            piece.width
        } else {
            0.0
        };
        let baseline = self.baseline(piece.line, run.drop, angle);
        let [x, y] = self.point(piece.x + edge, self.renderer.snap(baseline));
        let Renderer {
            object, context, ..
        } = self.renderer;
        let (measuring, effect) = (self.data.measuring, *look.effect);
        check(unsafe {
            match &self.renderer.turned {
                Some(object) => method::<TurnGlyphs>(**object, DRAW_GLYPHS + TURNED)(
                    **object,
                    context,
                    x,
                    y,
                    angle as u32,
                    measuring,
                    &glyphs,
                    &description,
                    effect,
                ),
                None => method::<DrawGlyphs>(object, DRAW_GLYPHS)(
                    object,
                    context,
                    x,
                    y,
                    measuring,
                    &glyphs,
                    &description,
                    effect,
                ),
            }
        })
    }

    /// `ascent` is what it rises from the glyph baseline, which is at `drop` from its own.
    unsafe fn object(
        &self,
        inside: u64,
        x: f32,
        line: usize,
        [ascent, drop]: [f32; 2],
        level: u8,
        effect: u64,
    ) -> Result<(), i32> {
        let angle = self.angle();
        let baseline = self.renderer.snap(self.baseline(line, drop, angle));
        let [x, y] = self.point(
            x,
            if angle == 0 {
                baseline - ascent
            } else {
                baseline + ascent
            },
        );
        let is_backwards = (level % 2) as i32;
        let Renderer {
            object, context, ..
        } = self.renderer;
        check(unsafe {
            match &self.renderer.turned {
                Some(object) => method::<TurnObject>(**object, DRAW_OBJECT + TURNED)(
                    **object,
                    context,
                    x,
                    y,
                    angle as u32,
                    inside,
                    0,
                    is_backwards,
                    effect,
                ),
                None => method::<DrawObject>(object, DRAW_OBJECT)(
                    object,
                    context,
                    x,
                    y,
                    inside,
                    0,
                    is_backwards,
                    effect,
                ),
            }
        })
    }

    /// What is painted of a line, from left to right, without the trailing spaces.
    fn seen(&self, line: usize) -> Vec<&Piece> {
        let pieces = self.laid.placed.pieces.iter();
        let mut pieces: Vec<&Piece> = pieces
            .filter(|piece| piece.line == line && !piece.is_trailing)
            .collect();
        pieces.sort_by(|a, b| a.x.total_cmp(&b.x));
        pieces
    }

    /// A single line below each consecutive piece, even if the fonts change: it goes at the average
    /// of their heights and with the average of their thicknesses.
    unsafe fn underlines(&self, line: usize) -> Result<(), i32> {
        let mut rest = &self.seen(line)[..];
        while let Some(first) = rest.first() {
            let effect = *self.look(first).effect;
            let is_same = |piece: &&&Piece| {
                let look = self.look(piece);
                look.is_underlined && *look.effect == effect && piece.turn.order == first.turn.order
            };
            let count = rest.iter().take_while(is_same).count();
            let (pieces, next) = rest.split_at(count.max(1));
            rest = next;
            if count == 0 {
                continue;
            }
            let (mut width, mut thickness, mut offset, mut height) = (0.0, 0.0, 0.0, 0.0f32);
            for piece in pieces {
                let run = &self.laid.placed.runs[piece.run];
                let scale = run.size / run.font.units();
                let own = run.font.face.underline_metrics();
                let (position, thick) = own.map_or((0, 0), |own| (own.position, own.thickness));
                width += piece.width;
                offset -= position as f32 * scale * piece.width;
                thickness += thick as f32 * scale * piece.width;
                let capital = run.font.face.capital_height().unwrap_or(0);
                height = height.max(capital as f32 * scale);
            }
            if width <= 0.0 {
                continue;
            }
            let locale = wide(&self.look(first).locale);
            let underline = Underline {
                width,
                thickness: thickness / width,
                offset: self.renderer.round(offset / width),
                height,
                reading: self.reading(first),
                flow: self.flow,
                locale: locale.as_ptr(),
                measuring: self.data.measuring,
            };
            let drop = self.laid.placed.runs[first.run].drop;
            let baseline = self.renderer.snap(self.baseline(line, drop, self.angle()));
            let place = self.point(first.x, baseline);
            let angle = self.angle();
            unsafe {
                self.renderer
                    .line(DRAW_UNDERLINE, place, angle, &underline, effect)
            }?;
        }
        Ok(())
    }

    /// And over each run, at the height of its glyphs.
    unsafe fn strikes(&self, line: usize) -> Result<(), i32> {
        for piece in self.seen(line) {
            let look = self.look(piece);
            if !look.is_struck {
                continue;
            }
            let run = &self.laid.placed.runs[piece.run];
            let scale = run.size / run.font.units();
            let own = run.font.face.strikeout_metrics();
            let (position, thickness) = own.map_or((0, 0), |own| (own.position, own.thickness));
            let locale = wide(&look.locale);
            let strike = Strike {
                width: piece.width,
                thickness: thickness as f32 * scale,
                offset: match piece.turn.is_upright {
                    true => thickness as f32 * scale / -2.0,
                    false => -position as f32 * scale,
                },
                reading: self.reading(piece),
                flow: self.flow,
                locale: locale.as_ptr(),
                measuring: self.data.measuring,
            };
            // Upright ones are struck through the middle.
            let baseline = self.baseline(line, run.drop, piece.turn.angle);
            let place = self.point(piece.x, baseline);
            let (angle, effect) = (self.angle(), *look.effect);
            unsafe {
                self.renderer
                    .line(DRAW_STRIKE, place, angle, &strike, effect)
            }?;
        }
        Ok(())
    }
}

// --- The sign that text is missing ---

const INLINE: u128 = 0x8339FDE3_106F_47AB_8373_1C6295EB10B3;

/// The ellipsis, already laid out.
type Dots = Object<Reference>;

static DOTS: Table<7> = Table([
    query_dots as *const (),
    Dots::add_reference as *const (),
    Dots::release as *const (),
    draw_dots as *const (),
    dots_size as *const (),
    dots_ink as *const (),
    dots_breaks as *const (),
]);

pub unsafe fn dots(format: u64) -> u64 {
    // A copy without what depends on the box.
    let format = Reference(unsafe { format::plain(format) });
    let text = "…".encode_utf16().collect();
    let layout = unsafe { layout::create(text, *format, [0.0; 2], None, 0) };
    Dots::create(&DOTS, Reference(layout))
}

unsafe extern "system" fn query_dots(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[INLINE]) }
}

unsafe fn dots_line(this: u64) -> Option<(f32, f32)> {
    let laid = unsafe { data(*Dots::at(this).data).placed() }.ok()?;
    Some((laid.placed.area[3], laid.placed.lines[0].baseline))
}

unsafe extern "system" fn draw_dots(
    this: u64,
    context: u64,
    renderer: u64,
    x: f32,
    y: f32,
    _is_sideways: i32,
    _is_backwards: i32,
    _effect: u64,
) -> i32 {
    unsafe {
        let Some((_, baseline)) = dots_line(this) else {
            return NO_FONT;
        };
        draw(*Dots::at(this).data, context, renderer, x, y - baseline)
    }
}

/// `DWRITE_INLINE_OBJECT_METRICS`: it does not raise the line.
unsafe extern "system" fn dots_size(this: u64, target: *mut [f32; 4]) -> i32 {
    unsafe {
        let Some((width, _)) = dots_line(this) else {
            return NO_FONT;
        };
        *target = [width, 0.0, 0.0, 0.0];
    }
    S_OK
}

unsafe extern "system" fn dots_ink(this: u64, target: *mut [f32; 4]) -> i32 {
    unsafe {
        let laid = data(*Dots::at(this).data).placed();
        let (Ok(laid), Some((width, baseline))) = (laid, dots_line(this)) else {
            return NO_FONT;
        };
        let [left, top, right, bottom] = laid.placed.ink(&|_| 0, 0, None);
        *target = [-left, baseline - top, right - width, bottom - baseline];
    }
    S_OK
}

unsafe extern "system" fn dots_breaks(_: u64, before: *mut u32, after: *mut u32) -> i32 {
    unsafe {
        ptr::write(before, 0);
        ptr::write(after, 0);
    }
    S_OK
}
