//! Lists of what has been drawn (`ID2D1CommandList`): each thing is stored and later repeated, or
//! told to an object of the program (`ID2D1CommandSink`).

use crate::bitmap::{Bitmap, in_units};
use crate::error::WRONG_STATE;
use crate::image::{Image, Scene};
use crate::object::{Object, Table, method, query};
use crate::owned::Owned;
use crate::paint::{Figure, Op, Step, around};
use crate::state::USUAL;
use crate::target::LayerParameters;
use crate::types::{COMMAND_SINK_2, COMMANDS, Color, IMAGE, Matrix, Point, RESOURCE, Rect, SAME};
use crate::{E_INVALIDARG, E_NOTIMPL, S_OK, geometry, give, metafile, patches, stroke, text};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

#[derive(Default)]
struct Kept {
    steps: Vec<Step>,
    is_closed: bool,
    /// If it has been closed twice it is no longer valid.
    is_spoiled: bool,
}

pub struct Data {
    factory: Owned,
    kept: Lock<Kept>,
}

pub type List = Object<Data>;

static TABLE: Table<6> = Table([
    query_list as *const (),
    List::add_reference as *const (),
    List::release as *const (),
    factory as *const (),
    stream as *const (),
    close as *const (),
]);

pub fn new(factory: &Owned) -> u64 {
    List::create(
        &TABLE,
        Data {
            factory: factory.clone(),
            kept: Lock::default(),
        },
    )
}

pub unsafe fn is_one(image: u64) -> bool {
    // SAFETY: the caller guarantees it.
    unsafe { List::is(image, &TABLE) }
}

/// Guarda otra cosa.
pub unsafe fn add(list: u64, step: Step) {
    // SAFETY: the caller guarantees it.
    let mut kept = unsafe { &List::at(list).data }.kept.lock();
    if !kept.is_closed {
        kept.steps.push(step);
    }
}

unsafe extern "system" fn query_list(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESOURCE, IMAGE, COMMANDS]) }
}

unsafe extern "system" fn factory(this: u64, target: *mut u64) {
    unsafe { give(&List::at(this).data.factory, target) }
}

unsafe extern "system" fn close(this: u64) -> i32 {
    let mut kept = unsafe { &List::at(this).data }.kept.lock();
    if core::mem::replace(&mut kept.is_closed, true) {
        kept.is_spoiled = true;
        return WRONG_STATE;
    }
    S_OK
}

impl Data {
    /// What it has, if it can be used already.
    pub fn steps(&self) -> Vec<Step> {
        self.kept.lock().steps.clone()
    }

    /// What it takes up, in the program's units.
    pub fn bounds(&self, scene: &Scene) -> Result<Rect, i32> {
        {
            let kept = self.kept.lock();
            if !kept.is_closed || kept.is_spoiled {
                return Err(WRONG_STATE);
            }
        }
        let (mut all, mut clip) = (Rect::default(), Rect::INFINITE);
        let mut before = Vec::new();
        let mut is_first = true;
        for Step { drawing, op } in self.steps() {
            let place = |rect: &Rect| match *rect == Rect::INFINITE {
                true => *rect,
                false => around(rect, &drawing.matrix),
            };
            match &op {
                Op::PushClip(rect, _) => {
                    before.push(clip);
                    clip = clip.within(&place(rect));
                }
                Op::PushLayer(layer) => {
                    before.push(clip);
                    clip = clip.within(&place(&layer.bounds));
                }
                Op::PopClip | Op::PopLayer => clip = before.pop().unwrap_or(Rect::INFINITE),
                _ => {
                    // SAFETY: the list keeps the objects alive.
                    let own = unsafe { extent(&op, scene) }?;
                    all = all.joined(&place(&own).within(&clip));
                    is_first = false;
                }
            }
        }
        // An empty one is nowhere, and this is how Windows says so.
        let nowhere = Rect::default().map(|_| f32::INFINITY);
        Ok(if is_first { nowhere } else { all })
    }
}

/// What one thing takes up, before its transformation.
unsafe fn extent(op: &Op, scene: &Scene) -> Result<Rect, i32> {
    Ok(match op {
        Op::Clear(_) => Rect::INFINITE,
        Op::Fill(figure, ..) => figure.shape()?.bounds().unwrap_or_default(),
        Op::Draw(figure, _, width, style) => {
            // SAFETY: the caller guarantees it.
            let style = unsafe { stroke::of(style.0) };
            let shape = figure.shape()?.widened(*width, style, 1.0);
            shape.bounds().unwrap_or_default()
        }
        Op::Mask(bitmap, _, area, _) | Op::Bitmap { bitmap, area, .. } => match area {
            Some(area) => *area,
            None if bitmap.0 == 0 => return Err(E_INVALIDARG),
            None => {
                // SAFETY: the caller guarantees it.
                let bitmap = unsafe { &Bitmap::at(bitmap.0).data };
                let size = in_units(bitmap.size, bitmap.dpi);
                Rect {
                    left: 0.0,
                    top: 0.0,
                    right: size.width,
                    bottom: size.height,
                }
            }
        },
        Op::Glyphs(run, origin, _) => {
            let shape = run.outline().and_then(|shape| shape.bounds());
            shape.unwrap_or_default().moved(origin.x, origin.y)
        }
        Op::Bar(rect, origin, _) => rect.moved(origin.x, origin.y),
        Op::Image {
            image, at, part, ..
        } => {
            // SAFETY: the caller guarantees it.
            let Some(image) = (unsafe { Image::of(image.0) }) else {
                return Err(E_INVALIDARG);
            };
            let own = image.bounds(scene)?;
            let (shown, corner) = match part {
                Some(part) => (part.within(&own), (part.left, part.top)),
                None => (own, (0.0, 0.0)),
            };
            let at = at.unwrap_or_default();
            shown.moved(at.x - corner.0, at.y - corner.1)
        }
        // SAFETY: the caller guarantees it.
        Op::Gradients(mesh) => match unsafe { patches::of(mesh.0) } {
            Some(patches) => patches::bounds(patches, &SAME),
            None => return Err(E_INVALIDARG),
        },
        Op::Metafile {
            file,
            at,
            area,
            part,
        } => {
            // SAFETY: the caller guarantees it.
            let data = unsafe { metafile::of(file.0) }?;
            let at = at.unwrap_or_default();
            let whole = metafile::taken(data).unwrap_or_default();
            area.unwrap_or(part.unwrap_or(whole).moved(at.x, at.y))
        }
        Op::PushClip(..) | Op::PopClip | Op::PushLayer(_) | Op::PopLayer => Rect::default(),
    })
}

// --- Telling it to an object of the program ---

type Plain = unsafe extern "system" fn(u64) -> i32;
type SetNumber = unsafe extern "system" fn(u64, u32) -> i32;
type SetTags = unsafe extern "system" fn(u64, u64, u64) -> i32;
type SetMatrix = unsafe extern "system" fn(u64, *const Matrix) -> i32;
type Clear = unsafe extern "system" fn(u64, *const Color) -> i32;
type Glyphs = unsafe extern "system" fn(u64, Point, *const text::GlyphRun, u64, u64, u32) -> i32;
type Line = unsafe extern "system" fn(u64, Point, Point, u64, f32, u64) -> i32;
type DrawGeometry = unsafe extern "system" fn(u64, u64, u64, f32, u64) -> i32;
type DrawRectangle = unsafe extern "system" fn(u64, *const Rect, u64, f32, u64) -> i32;
type DrawBitmap = unsafe extern "system" fn(
    u64,
    u64,
    *const Rect,
    f32,
    u32,
    *const Rect,
    *const [f32; 16],
) -> i32;
type DrawImage = unsafe extern "system" fn(u64, u64, *const Point, *const Rect, u32, u32) -> i32;
type Two = unsafe extern "system" fn(u64, u64, u64) -> i32;
type One = unsafe extern "system" fn(u64, u64) -> i32;
type Three = unsafe extern "system" fn(u64, u64, u64, u64) -> i32;
type Moved = unsafe extern "system" fn(u64, u64, *const Point) -> i32;
type Stretched = unsafe extern "system" fn(u64, u64, *const Rect, *const Rect) -> i32;
type Mask = unsafe extern "system" fn(u64, u64, u64, *const Rect, *const Rect) -> i32;
type FillGeometry = unsafe extern "system" fn(u64, u64, u64, u64) -> i32;
type FillRectangle = unsafe extern "system" fn(u64, *const Rect, u64) -> i32;
type PushClip = unsafe extern "system" fn(u64, *const Rect, u32) -> i32;
type PushLayer = unsafe extern "system" fn(u64, *const LayerParameters, u64) -> i32;

fn pointer<T>(value: &Option<T>) -> *const T {
    value.as_ref().map_or(ptr::null(), ptr::from_ref)
}

unsafe extern "system" fn stream(this: u64, sink: u64) -> i32 {
    unsafe {
        let own = &List::at(this).data;
        if sink == 0 {
            return E_INVALIDARG;
        }
        if !own.kept.lock().is_closed {
            return WRONG_STATE;
        }
        let status = method::<Plain>(sink, 3)(sink);
        if status < 0 {
            return status;
        }
        let mut now = USUAL;
        for step in own.steps() {
            let new = step.drawing;
            let set = |index: usize, old: u32, new: u32| match old == new {
                true => S_OK,
                false => method::<SetNumber>(sink, index)(sink, new),
            };
            let all = [
                set(5, now.is_rough, new.is_rough),
                set(7, now.text_mode, new.text_mode),
                match now.tags == new.tags {
                    true => S_OK,
                    false => method::<SetTags>(sink, 6)(sink, new.tags[0], new.tags[1]),
                },
                match now.matrix == new.matrix {
                    true => S_OK,
                    false => method::<SetMatrix>(sink, 9)(sink, &new.matrix),
                },
                set(10, now.blend, new.blend),
                set(11, now.in_pixels, new.in_pixels),
            ];
            now = new;
            let failed = all.into_iter().find(|status| *status < 0);
            let status = failed.unwrap_or_else(|| tell(&own.factory, sink, &step.op));
            if status < 0 {
                return status;
            }
        }
        method::<Plain>(sink, 4)(sink)
    }
}

/// The figure as an object, for what has no function of its own.
fn object(factory: &Owned, figure: &Figure) -> Owned {
    match figure {
        Figure::Rounded(rounded) => Owned(geometry::new_rounded(factory, rounded)),
        Figure::Ellipse(ellipse) => Owned(geometry::new_ellipse(factory, ellipse)),
        Figure::Rectangle(rect) => Owned(geometry::new_rectangle(factory, rect)),
        Figure::Geometry(object) | Figure::Mesh(object) => object.clone(),
        // For the sinks that do not know about ink.
        Figure::Ink(..) => {
            let shape = figure.shape().unwrap_or_default();
            Owned(geometry::from_shape(
                factory,
                geometry::joined(&shape, 0.05),
            ))
        }
        Figure::Line(..) => Owned(0),
    }
}

/// The sink as an `ID2D1CommandSink2`, if it is one.
unsafe fn newer(sink: u64) -> Option<Owned> {
    type Query = unsafe extern "system" fn(u64, *const [u8; 16], *mut u64) -> i32;
    let (id, mut found) = (metafile::bytes_of(COMMAND_SINK_2), 0);
    // SAFETY: the caller guarantees it.
    let status = unsafe { method::<Query>(sink, 0)(sink, &id, &mut found) };
    (status >= 0 && found != 0).then_some(Owned(found))
}

unsafe fn tell(factory: &Owned, sink: u64, op: &Op) -> i32 {
    // SAFETY: the caller guarantees it, and the list keeps the objects alive.
    unsafe {
        match op {
            Op::Clear(color) => method::<Clear>(sink, 12)(sink, pointer(color)),
            Op::Fill(Figure::Rectangle(rect), brush, opacity) if opacity.0 == 0 => {
                method::<FillRectangle>(sink, 23)(sink, rect, brush.0)
            }
            Op::Fill(Figure::Mesh(mesh), brush, _) => {
                method::<Two>(sink, 20)(sink, mesh.0, brush.0)
            }
            Op::Fill(Figure::Ink(line, style), brush, _) if let Some(sink) = newer(sink) => {
                method::<Three>(sink.0, 29)(sink.0, line.0, brush.0, style.0)
            }
            Op::Fill(figure, brush, opacity) => {
                let figure = object(factory, figure);
                method::<FillGeometry>(sink, 22)(sink, figure.0, brush.0, opacity.0)
            }
            Op::Draw(Figure::Line(from, to), brush, width, style) => {
                method::<Line>(sink, 14)(sink, *from, *to, brush.0, *width, style.0)
            }
            Op::Draw(Figure::Rectangle(rect), brush, width, style) => {
                method::<DrawRectangle>(sink, 16)(sink, rect, brush.0, *width, style.0)
            }
            Op::Draw(figure, brush, width, style) => {
                let figure = object(factory, figure);
                method::<DrawGeometry>(sink, 15)(sink, figure.0, brush.0, *width, style.0)
            }
            Op::Mask(mask, brush, area, part) => {
                let (area, part) = (pointer(area), pointer(part));
                method::<Mask>(sink, 21)(sink, mask.0, brush.0, area, part)
            }
            Op::Bitmap {
                bitmap,
                area,
                opacity,
                how,
                part,
                lean,
            } => method::<DrawBitmap>(sink, 17)(
                sink,
                bitmap.0,
                pointer(area),
                *opacity,
                *how,
                pointer(part),
                pointer(lean),
            ),
            Op::Glyphs(run, origin, brush) => {
                let measuring = run.measuring;
                let draw = method::<Glyphs>(sink, 13);
                run.with(|run| draw(sink, *origin, run, 0, brush.0, measuring))
            }
            Op::Bar(rect, origin, brush) => {
                let rect = rect.moved(origin.x, origin.y);
                method::<FillRectangle>(sink, 23)(sink, &rect, brush.0)
            }
            Op::Image {
                image,
                at,
                part,
                how,
                mode,
            } => {
                let (at, part) = (pointer(at), pointer(part));
                method::<DrawImage>(sink, 18)(sink, image.0, at, part, *how, *mode)
            }
            Op::PushClip(rect, is_rough) => method::<PushClip>(sink, 24)(sink, rect, *is_rough),
            Op::Gradients(mesh) => match newer(sink) {
                Some(sink) => method::<One>(sink.0, 30)(sink.0, mesh.0),
                None => E_NOTIMPL,
            },
            Op::Metafile {
                file,
                at,
                area: None,
                part: None,
            } => method::<Moved>(sink, 19)(sink, file.0, pointer(at)),
            Op::Metafile {
                file, area, part, ..
            } => match newer(sink) {
                Some(sink) => {
                    let (area, part) = (pointer(area), pointer(part));
                    method::<Stretched>(sink.0, 31)(sink.0, file.0, area, part)
                }
                None => E_NOTIMPL,
            },
            Op::PopClip => method::<Plain>(sink, 26)(sink),
            Op::PushLayer(layer) => {
                let given = LayerParameters {
                    bounds: layer.bounds,
                    mask: layer.mask.0,
                    is_rough: layer.is_rough,
                    matrix: layer.matrix,
                    opacity: layer.opacity,
                    brush: layer.brush.0,
                    options: 0,
                };
                method::<PushLayer>(sink, 25)(sink, &given, 0)
            }
            Op::PopLayer => method::<Plain>(sink, 27)(sink),
        }
    }
}
